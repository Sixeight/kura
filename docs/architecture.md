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
│  │     ├─ worktree.rs     # Isolated git worktree manager
│  │     ├─ runner.rs       # AgentRunner trait & RunnerEvent stream
│  │     ├─ claude_runner.rs# Claude Code CLI runner (stream-json, --json-schema, --resume)
│  │     ├─ codex_runner.rs # Codex CLI runner (exec --json, --output-schema, exec resume)
│  │     └─ seed.rs         # Demo dataset for `kura --demo`
│  └─ kura-tui/             # Thin ratatui UI layer
│     └─ src/
│        ├─ main.rs         # CLI (clap), daemon subcommands, terminal lifecycle, key dispatch
│        ├─ backend.rs      # KuraBackend (in-process Local for --demo vs Unix-socket Daemon for live)
│        ├─ app.rs          # View state, selection, folding, modal state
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
  - `WakeParent { issue_id, reason }`
  - `SendParentMessage { issue_id, message }`
  - `TogglePauseSession { session_id }`
  - `ResolveAttention { attention_id, answer }`
  - `Tick` (run every 250ms inside the daemon to drain Linear sync & Claude runner events)
- **Core → UI**: `IpcRequest::GetStatus` → `IpcResponse::Status { state: StateSnapshot, is_syncing, pid }`

In live mode, `kura` spawns `kura daemon run` in a detached POSIX session (`setsid`) with stdio redirected to `~/.local/share/kura/daemon.log`. Closing the TUI (`q`) or closing the terminal window only disconnects the UI client while the daemon and all Claude Code child processes keep running. Future UIs (Web UI, CLI scripts) can connect to the same `kura.sock` simultaneously.

---

## Agent Lifecycle & Rate-Limit Conservation

### 1. Stateless One-Shot Parent Orchestrator

Long-lived orchestrator sessions quickly exhaust API rate limits and accumulate stale context. Instead:

1. `kura-core` stays resident in Rust (0 LLM tokens/sec).
2. A parent agent wakes **only on concrete triggers**:
   - Operator starts a Parent Issue (`s`)
   - A Sub Worker finishes a task
   - Operator answers an `AttentionRequest` owned by the parent
   - Operator manually wakes the parent (`w`)
   - Operator sends a message to the parent (`c` in TUI or `kura message <KEY> <MSG>`)
3. On wake, `ClaudeCodeRunner` executes:
   ```bash
   claude -p "<compact handoff prompt>" \
     --output-format stream-json \
     --verbose \
     --model <parent_model> \
     --restricted \
     --json-schema '<PARENT_DECISION_SCHEMA>'
   ```
4. The parent returns a validated JSON object (`ParentDecisionOutput`):
   - `summary`: Updated concise handoff summary
   - `plan`: Ordered checklist of steps
   - `decisions_to_record`: Durable decisions appended to `ParentContext.decisions`
   - `dispatch_sub_keys`: Ready Sub Issue keys to launch now (capped by `max_concurrent_workers`)
   - `all_done`: Whether all Sub Issues are complete
   - `reply`: Optional direct reply to an operator message (stored in `ParentContext.messages`)
   - `attention_request`: Optional human decision request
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

### 4. Codex Harness

With `harness = "codex"`, `CodexRunner` replaces `ClaudeCodeRunner` for both parents and workers:

```bash
codex exec [resume] --json --skip-git-repo-check \
  [-m <codex.*_model>] \
  -c sandbox_mode="<read-only | codex.sandbox>" \
  [--output-schema <tmp file>]                 # parent only
  -- [<external_session_id>] "<kura instructions>\n\n<prompt>"
```

- Codex has no `--append-system-prompt`, so kura's instructions are prepended to the prompt.
- Parents run with `sandbox_mode = "read-only"` in place of `--restricted`; this blocks file writes and network for shell commands. Whether it also blocks MCP tools from the user's Codex config is unverified. `codex exec resume` has no `--sandbox`, so the sandbox is always set with `-c`.
- Codex requires every schema property to be in `required`, so `PARENT_DECISION_SCHEMA` is rewritten that way (optional fields stay nullable) and written to a temp file for `--output-schema`. The last `agent_message` is parsed as the structured output.
- `thread.started.thread_id` becomes `external_session_id`; `command_execution`, `file_change`, and `mcp_tool_call` items become tool `LogEntry` items; all `agent_message` texts are joined into `final_text` so an attention marker in any message is found; `turn.completed.usage` is cumulative per thread, so `CodexRunner` remembers each session's last `input_tokens + output_tokens` and reports only the increase (`cached_input_tokens` is part of `input_tokens`). The totals live in memory, so the first resume after a daemon restart counts the earlier turns again.
- Codex reports config and plugin warnings as `error` items on successful runs; kura logs them as warnings. A non-zero exit or `turn.failed` marks the run failed. Top-level `error` events (also sent for retried stream disconnects) only supply the failure message.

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
