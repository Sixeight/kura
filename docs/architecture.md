# kura Architecture

## Workspace Layout

```text
kura/
├─ crates/
│  ├─ kura-core/            # UI-agnostic orchestration engine, persistence, Linear & Claude runners
│  │  └─ src/
│  │     ├─ model.rs        # Domain types (Repository, Issue, ParentContext, AgentSession, AttentionRequest)
│  │     ├─ command.rs      # Command boundary (UI -> Core)
│  │     ├─ engine.rs       # KuraEngine (Live mode + Demo mode)
│  │     ├─ ipc.rs          # Line-delimited JSON Unix Domain Socket IPC protocol & client
│  │     ├─ daemon.rs       # Resident daemon server + POSIX setsid detached auto-spawner
│  │     ├─ config.rs       # TOML config loader & `kura init` template generator
│  │     ├─ store.rs        # StateStore trait + InMemoryStore
│  │     ├─ sqlite_store.rs # SQLite (WAL) implementation of StateStore
│  │     ├─ linear.rs       # Linear GraphQL client & multi-repo routing
│  │     ├─ linear_status.rs# kura ↔ Linear status mapping & ordered status push (Todo / In Progress / In Review / Done)
│  │     ├─ mcp.rs          # Stdio JSON-RPC 2.0 MCP server bridging Parent tool calls to daemon IPC
│  │     ├─ worktree.rs     # Isolated git worktree manager
│  │     ├─ review.rs       # Git diff/commit/merge helpers, GitHub PR (gh) integration & auto-detection
│  │     ├─ runner.rs       # AgentRunner trait & RunnerEvent stream
│  │     ├─ claude_runner.rs# Claude Code CLI runner (stream-json, --json-schema, --resume)
│  │     ├─ antigravity_runner.rs # Antigravity CLI runner (stream-json, --json-schema, --conversation)
│  │     ├─ codex_runner.rs # Codex CLI runner (exec --json, --output-schema, exec resume)
│  │     ├─ grok_runner.rs  # Grok Build CLI arguments (streaming-messages-json), run by ClaudeCodeRunner
│  │     ├─ sandbox.rs      # SandboxBackend (none / nono / Agent Safehouse) wrapping every harness's agent launches
│  │     └─ seed.rs         # Demo dataset for `kura --demo`
│  └─ kura-tui/             # Thin ratatui UI layer
│     └─ src/
│        ├─ main.rs         # CLI (clap), daemon subcommands, terminal lifecycle, key dispatch
│        ├─ backend.rs      # KuraBackend (in-process Local for --demo vs Unix-socket Daemon for live)
│        ├─ app.rs          # View state, selection, folding, modal state
│        ├─ mouse.rs        # Click / wheel handling against regions recorded by the last render
│        └─ ui/             # Tree / Inbox / Board views & modals
└─ docs/
   └─ architecture.md
```

---

## Core / UI Boundary & Resident Daemon

`kura-tui` never talks directly to SQLite, Linear, git, or Claude Code processes:

- **UI → Core**: `IpcRequest::Dispatch(Command)` over Unix Domain Socket (`~/.local/share/kura/kura.sock`), or direct `KuraEngine::dispatch(Command)` in `--demo` mode:
  - `SyncLinear`
  - `StartParentIssue { issue_id }`
  - `DecomposeParentIssue { issue_id }`
  - `StartSubIssue { issue_id }`
  - `WakeParent { issue_id, reason }`
  - `SendParentMessage { issue_id, message }`
  - `TogglePauseSession { session_id }`
  - `ResolveAttention { attention_id, answer }`
  - `CreatePullRequest { issue_id, draft }`
  - `RequestChanges { issue_id, feedback }`
  - `ApproveIssue { issue_id }`
  - `DiscardWorktree { issue_id }`
  - `Tick` (run every 250ms inside the daemon to drain Linear sync, review jobs & Claude runner events)
- **Core → Linear status**: after every `dispatch`, kura compares each issue's status with the previous dispatch. A kura-side change to `InProgress`, `InReview`, or `Done`, and a `Backlog` → `Ready` change (moving an issue to Todo), is pushed to Linear in order on one background thread. Before writing, it reads the issue's current Linear state and skips the write if it already maps to the same status. Status changes that come from a Linear sync are never written back.
- **Core → UI**: `IpcRequest::GetStatus` → `IpcResponse::Status { state: StateSnapshot, is_syncing, pid }`, and `IpcRequest::GetIssueDiff { issue_id }` → `IpcResponse::IssueDiff(IssueDiff)` (fetched on demand for the TUI Diff tab)

In live mode, `kura` spawns `kura daemon run` in a detached POSIX session (`setsid`) with stdio redirected to `~/.local/share/kura/daemon.log`. Closing the TUI (`q`) or closing the terminal window only disconnects the UI client while the daemon and all Claude Code child processes keep running. Future UIs (Web UI, CLI scripts) can connect to the same `kura.sock` simultaneously.

---

## Agent Lifecycle & Rate-Limit Conservation

### 1. Stateless One-Shot Parent Orchestrator

Long-lived orchestrator sessions quickly exhaust API rate limits and accumulate stale context. Instead:

1. `kura-core` stays resident in Rust (0 LLM tokens/sec).
2. A parent agent wakes **only on concrete triggers**:
   - Operator starts a Parent Issue or Sub Issue (`s`)
   - Linear sync sees a Parent Issue move from Backlog/Todo to In Progress (a `started` state whose name does not contain "review") while its parent is still `Idle` (auto-start), or a Sub Issue make the same move while its parent is `Sleeping` (if the parent is `Awake`, it is woken again right after the current run). Only In Progress Sub Issues are dispatched; Backlog and Todo ones wait. Issues first seen already In Progress, and the sync echo of kura's own In Progress push, do not trigger a start
   - A Sub Worker finishes a task
   - Operator answers an `AttentionRequest` owned by the parent
   - Operator manually wakes the parent (`w`)
   - A GitHub Pull Request is requested (`P` or `pr_creation = "auto_draft" | "auto"`), where a one-shot parent run (`PR_DRAFT_SCHEMA`) inspects the worktree commits, git diff, PR template, repo guidelines, and recent commit style to author the PR title & body following the repository's conventions (language and format taken from recently merged PRs) before `kura-core` pushes and calls `gh pr create`
   - Operator sends a message to the parent (`c` in TUI or `kura message <KEY> <MSG>`)
3. On wake, `ClaudeCodeRunner` executes:
   ```bash
   claude -p "<compact handoff prompt>" \
     --output-format stream-json \
     --verbose \
     --model <parent_model> \
     --restricted \
     --tools "Read,Grep,Glob" \
     --mcp-config '{"mcpServers":{"kura":{"command":"<kura>","args":["mcp","--parent-issue","<id>","--socket","<kura.sock>"]}}}' \
     --strict-mcp-config \
     --allowedTools "Read,Grep,Glob,mcp__kura__*" \
     --permission-prompts none \
     --add-dir <other_repos_and_worktrees> \
     --json-schema '<PARENT_DECISION_SCHEMA>'
   ```
   This gives the parent read-only codebase visibility (`Read`, `Grep`, `Glob`) across configured repositories and active worktrees, plus scoped `mcp__kura__*` tools (bridged over `kura.sock` via `IpcRequest::McpCall`) to:
   - Inspect context, worker logs, and git diffs (`kura_get_context`, `kura_get_worker_logs`, `kura_get_issue_diff`)
   - Control child workers (`kura_dispatch_worker`, `kura_message_worker`, `kura_pause_worker`, `kura_resume_worker`, `kura_request_changes`, `kura_discard_worktree`, `kura_create_pr`, `kura_approve_issue`)
   - Read and edit this Linear parent issue and its sub-issues (`kura_linear_get_issue`, `kura_linear_create_sub_issue`, `kura_linear_update_issue`, `kura_linear_add_comment`)
   All MCP operations are strictly scoped inside `KuraEngine` to the bound `parent_issue_id` and its direct sub-issues.
4. The parent returns a validated JSON object (`ParentDecisionOutput`):
   - `summary`: Updated concise handoff summary
   - `plan`: Ordered checklist of steps
   - `decisions_to_record`: Durable decisions appended to `ParentContext.decisions`
   - `dispatch_sub_keys`: Ready Sub Issue keys to launch now. Keys over `max_concurrent_workers` wait in the worker queue (`Queued` worker sessions) and start first in first out when a worker slot frees up. A parent with no Sub Issues dispatches its own key; its worker's clean exit marks the parent `Completed` without another wake, and `all_done` is ignored until that worker has finished
   - `sub_issues_to_create`: Optional list of new Sub Issues (`title`, `description`, `repo_id`, `priority`, `labels`, `dispatch_now`) to create in Linear and immediately dispatch when `dispatch_now` is true (supports non-MCP harnesses like Grok Build as well as MCP harnesses)
   - `all_done`: Whether all Sub Issues are complete
   - `reply`: Optional direct reply to an operator message (stored in `ParentContext.messages`)
   - `attention_request`: Optional human decision request
   Initial starts of childless Parent Issues (`StartParentIssue`) and explicit decomposition runs (`DecomposeParentIssue` / `S`) wake the parent with the stronger `planner_model` (defaulting to `worker_model`) and `planner_effort` (defaulting to `worker_effort` on Claude Code); routine wakes use `parent_model` / `parent_effort`.
5. `KuraEngine` applies the decision, persists `ParentContext` to SQLite, spawns any requested Sub Workers, and transitions the parent back to `ParentState::Sleeping`.

### 2. Isolated Sub-Issue Workers

1. Before launching a Sub Worker, `worktree::ensure_worktree` creates (or reuses) a dedicated git worktree:
   - Path: `<worktree_root>/<repo-slug>/<issue-key-slug>`
   - Branch: `kura/<issue-key-slug>` (branched from `repo.default_branch` or `HEAD`)
2. `ClaudeCodeRunner` spawns:
   ```bash
   claude -p "<issue prompt + recorded parent decisions>" \
     --output-format stream-json \
     --verbose \
     --model <worker_model> \
     --permission-mode <permission_mode> \
     --append-system-prompt "<kura worker instructions>"
   ```
3. A reader thread parses `stream-json` lines in real time:
   - Captures `session_id` (`RunnerEvent::SessionBound`) for `--resume`
   - Converts `assistant` tool calls (`Read`, `Edit`, `Bash`, etc.) and text snippets into `LogEntry` items
   - Aggregates token usage from `result.usage`
4. On exit:
   - **Attention marker detected** (`<<<KURA_ATTENTION_JSON>>> ... <<<END_KURA_ATTENTION_JSON>>>`): creates a pending `AttentionRequest` in the Inbox and marks the issue/session `WaitingHuman`.
   - **Clean exit**: marks the Sub Issue `InReview`, marks the session `Completed`, and wakes the Parent Orchestrator to schedule the next step.
   - **Non-zero exit**: marks the session `Failed` and raises a `Blocker` `AttentionRequest` for operator intervention.

### 3. Human-in-the-Loop Resume

When the operator resolves an `AttentionRequest`:
1. The answer is recorded in `ParentContext.decisions` (visible in the `Parent Memo` tab and injected into future workers).
2. If the request came from a `SubWorker` with a bound `external_session_id`, `kura-core` resumes that exact Claude Code session via `--resume <external_session_id>` with the operator's answer.
3. If the request came from a `ParentOrchestrator`, `kura-core` triggers a fresh one-shot parent wake with the operator's decision.

### 4. Antigravity Harness

With `harness = "antigravity"`, `AntigravityRunner` replaces `ClaudeCodeRunner` for both parents and workers:

```bash
antigravity -p "<kura instructions>\n\n<prompt>" \
  --output-format stream-json \
  [--model <antigravity.*_model>] \
  [--settings '<deny write_file(*), command(*)>' --json-schema '<PARENT_DECISION_SCHEMA>']  # parent only
  [--mode <antigravity.mode>] [--dangerously-skip-permissions]  # worker only
  [--conversation <external_session_id>]            # resume
```

- Antigravity has no `--append-system-prompt`, so kura's instructions are prepended to the prompt.
- Antigravity has no `--restricted`; parent runs pass `--settings` deny rules for file writes and shell commands instead. When `mcp_config_json` is set, `--settings` also adds `permissions.allow` rules (`mcp(<server>/*)`) so headless mode does not auto-deny kura's MCP tools.
- Antigravity has no per-run `--mcp-config` flag and discovers workspace MCP servers from `<workspace>/.agents/mcp_config.json`. When `mcp_config_json` is set, `AntigravityRunner` creates a temporary workspace containing `.agents/mcp_config.json`, runs Antigravity there, adds the original `working_dir` to `--add-dir`, and deletes the temporary workspace when the run finishes.
- `add_dirs` maps to `--add-dir`. Claude-specific tool flags (`builtin_tools`, `allowed_tools`, `permission_prompts`) are ignored.
- `conversation_id` (from `init` / `result`) becomes `external_session_id`; `step_update` text deltas and tool steps become `LogEntry` items; `result.response`, `result.structured_output`, and `result.usage.total_tokens` feed the same `RunnerEvent`s as Claude Code.
- Headless mode cannot prompt for permissions: a denied tool still exits 0 with `status: SUCCESS`. kura logs `denied_actions` as a warning and treats a run with denied actions and an empty response as failed.

### 5. Codex Harness

With `harness = "codex"`, `CodexRunner` replaces `ClaudeCodeRunner` for both parents and workers:

```bash
codex exec [resume] --json --skip-git-repo-check \
  [-m <codex.*_model>] \
  -c sandbox_mode="<read-only | codex.sandbox>" \
  [--output-schema <tmp file>]                 # parent only
  [-c mcp_servers.kura.command=... -c mcp_servers.kura.args=[...]]  # parent only
  -- [<external_session_id>] "<kura instructions>\n\n<prompt>"
```

- Codex has no `--append-system-prompt`, so kura's instructions are prepended to the prompt.
- The parent's kura MCP server (`--mcp-config` for Claude Code) is passed as `mcp_servers.<name>.command` / `args` / `enabled=true` overrides. Codex has no `--tools` / `--allowedTools`; the read-only sandbox stands in for the `Read`, `Grep`, `Glob` restriction, and `add_dirs` is not needed because the read-only sandbox can read every path.
- Parents run with `sandbox_mode = "read-only"` in place of `--restricted`; this blocks file writes and network for shell commands while still allowing the `kura` MCP server to start and serve tool calls. `codex exec resume` has no `--sandbox`, so the sandbox is always set with `-c`.
- Codex requires every schema property to be in `required`, so `PARENT_DECISION_SCHEMA` is rewritten that way (optional fields stay nullable) and written to a temp file for `--output-schema`. The last `agent_message` is parsed as the structured output.
- `thread.started.thread_id` becomes `external_session_id`; `command_execution`, `file_change`, and `mcp_tool_call` items become tool `LogEntry` items; all `agent_message` texts are joined into `final_text` so an attention marker in any message is found; `turn.completed.usage` is cumulative per thread, so `CodexRunner` remembers each session's last `input_tokens + output_tokens` and reports only the increase (`cached_input_tokens` is part of `input_tokens`). The totals live in memory, so the first resume after a daemon restart counts the earlier turns again.
- Codex reports config and plugin warnings as `error` items on successful runs; kura logs them as warnings. A non-zero exit or `turn.failed` marks the run failed. Top-level `error` events (also sent for retried stream disconnects) only supply the failure message.

### 6. Grok Build Harness

With `harness = "grok-build"`, `ClaudeCodeRunner::grok_build` runs the `grok` CLI instead of `claude`:

```bash
grok --output-format streaming-messages-json --model <model> \
  --permission-mode <permission_mode | plan for parents> [--json-schema '<schema>'] \
  --rules "<system prompt addition>" [--resume <external_session_id>] \
  -p -- "<prompt>"
```

- `streaming-messages-json` has the same shape as Claude Code's `stream-json`, so the same stream reader handles both.
- `-p` joins every word after it into the prompt, so the prompt goes last.
- Grok has no `--restricted`; parents run with `--permission-mode plan`, which refuses state-changing tool calls.
- Grok parents get no `mcp__kura__*` tools and no `--add-dir`: Grok has no per-run MCP config flag, and fails the run on `--add-dir` when a session may only work in its cwd. They read only their working directory and act through the returned `ParentDecisionOutput` (`dispatch_sub_keys`, `attention_request`, ...).

---

## SQLite Persistence Schema

`SqliteStore` opens `db_path` with `PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;` and maintains six tables:

- `repositories` — Configured local repositories synced from `config.toml`
- `issues` — Cached Linear Parent & Sub Issues, repo routing, local status, branch/PR links
- `parent_contexts` — Stateless parent handoff memos (`summary`, `plan_json`, `decisions_json`, wake count, cumulative tokens)
- `parent_messages` — Operator ↔ Parent Orchestrator message history and delivery status
- `sessions` — Parent & Worker sessions including `external_session_id`, `worktree_path`, tokens, and `logs_json`
- `attention_requests` — Pending and resolved human decisions/approvals
- `system_events` — Orchestrator activity log

On startup in Live mode, any sessions left `Running` (e.g., after an abrupt exit) are safely transitioned to `Paused`, and `Awake` parents return to `Sleeping`.
