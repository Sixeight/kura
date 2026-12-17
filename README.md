# kura

> [!NOTE]
> **Concept / Experimental Prototype**
>
> `kura` was built as an experimental proof of concept to explore a **Linear-driven multi-agent control center**—organizing coding agents strictly around Linear issues, running stateless one-shot parent orchestrators, isolating sub-issue workers in `git worktree`s, and routing decisions through a TUI attention inbox.
>
> In practice, this workflow did not pan out well enough for day-to-day use, so active development has stopped. The repository is published as-is under the [MIT License](LICENSE) as a concept and reference implementation in case the architecture or ideas are useful to others.

**Linear-driven multi-agent control center** built in Rust (`ratatui` + SQLite + Claude Code).

`kura` organizes AI coding agents around **Linear Issues** rather than raw terminal panes. It separates a lightweight, UI-agnostic orchestration core (`kura-core`) from the terminal interface (`kura-tui`), manages multiple local repositories with isolated `git worktree`s, and keeps rate-limit consumption low by waking parent orchestrators only on events.

![kura Tree View](docs/screenshots/tree.png)

---

## Core Concepts

- **Linear as the Single Entry Point**
  Agent sessions are only spawned from Linear Parent Issues and their Sub Issues—no untracked ad-hoc sessions.
  When a Parent Issue without Sub Issues is started, the parent orchestrator wakes with the stronger `planner_model` (defaulting to `worker_model`), inspects the codebase, and either implements it directly or decomposes it into Linear Sub Issues and executes them right away. You can also explicitly trigger decomposition anytime with `S`.
- **Rate-Limit-Safe Parent Orchestrator (Stateless & One-Shot)**
  A parent agent never sits idle burning tokens. `kura-core` watches events in Rust (0 tokens/sec) and wakes the parent agent on demand (`claude -p --restricted --json-schema`) with only a structured handoff memo (`ParentContext`). The parent decides which Sub Issues to dispatch, updates its memo, and immediately sleeps.
- **Isolated Sub-Issue Workers**
  Each Sub Issue runs its own Claude Code session inside a dedicated `git worktree` (`kura/<issue-key>`), enabling safe parallel work across multiple repositories.
- **Human-in-the-Loop Attention Inbox**
  When a worker or parent needs a product decision, migration approval, or error triage, it raises an `AttentionRequest` in the Inbox. Answering in `kura` records the decision into the parent handoff memo and automatically resumes the worker via `claude --resume`.
- **Core / UI Separation**
  All orchestration, persistence, and runner logic lives in `kura-core`, exposed via a clean `Command` + `StateSnapshot` boundary so future UIs (Web UI, CLI, daemon + IPC) can be plugged in without rewriting core logic.

---

## Screenshots

Captured from built-in demo mode (`kura --demo`):

### Agent Progress Timeline

Track every active worker and waiting decision across a 4-stage pipeline (`Explore` → `Implement` → `Verify` → `Finish`).

![kura Agent Progress Timeline](docs/screenshots/timeline.png)

### Attention Inbox

Prioritized human-in-the-loop approvals, architectural decisions, and PR reviews in one place.

![kura Attention Inbox](docs/screenshots/inbox.png)

### Status Board

4-column kanban board across `Needs Human`, `Queued`, `Running`, and `Done / Review`.

![kura Status Board](docs/screenshots/board.png)

### Token & Cost Usage

Worker vs Parent token split, cache breakdown, and per-issue cost tracking.

![kura Token & Cost Usage](docs/screenshots/usage.png)

---

## Requirements

- Rust toolchain (Edition 2024)
- SQLite 3 (`libsqlite3` headers/library)
- `git`
- [`git-waku`](https://github.com/Sixeight/waku) available in `PATH` (used to create worktrees, so `waku.*` link/copy/hook settings apply)
- `claude` CLI (Claude Code) available in `PATH` (or configured via `claude.binary`), or the `grok` CLI (Grok Build) when `harness = "grok-build"`
- A Linear Personal API Key (for live mode)

---

## Quickstart

### 1. Preview with Built-in Demo Data

Try the TUI immediately without Linear or Claude Code credentials:

```bash
cargo run --bin kura -- --demo
```

### 2. Initialize Configuration (Live Mode)

Generate a starter config at `~/.config/kura/config.toml` (auto-detects the current directory as the first repository):

```bash
cargo run --bin kura -- init
```

Edit `~/.config/kura/config.toml` to register your local repositories and Linear team keys, export your Linear API key, and launch `kura`:

```bash
export LINEAR_API_KEY="lin_api_..."
cargo run --bin kura
```

### CLI Options

```text
kura [OPTIONS] [COMMAND]

Commands:
  init      Generate a starter ~/.config/kura/config.toml (--force to overwrite)
  doctor    Diagnose Linear connectivity, team keys, labels, and matching issues
  daemon    Manage the background daemon (start | stop | restart | status | run)
  message   Send a message to a Parent Issue's management agent (alias: msg)
  worker    Inspect or switch Sub Worker harness, model, and effort at runtime (status | set | reset)

Options:
  -c, --config <PATH>   Path to config.toml [env: KURA_CONFIG]
      --demo            Run with built-in demo dataset instead of live Linear + Claude Code
      --lang <LANG>     Override UI display language ("en" or "ja") [env: KURA_LANG]
```

### Background Daemon & Detaching

In live mode (`kura`), `kura` automatically starts a detached background daemon (`setsid`, Unix socket at `~/.local/share/kura/kura.sock`) if one is not already running, and attaches the TUI to it:

- Pressing `q` in the TUI **only detaches the UI**—Linear sync, parent wakeups, and Claude Code workers continue running in the background.
- When an agent needs human judgment while the TUI is closed, the daemon sends an OS desktop notification (best-effort; `notify-send` on Linux, `osascript` on macOS) and queues the request in SQLite.
- While the TUI is open, it reports each task's state (running, waiting on you, done, failed) to the terminal with the [Program Status Protocol (OSC 7501)](https://www.superlogical.com/rex/docs/build/program-status), so Rex shows it on tabs and in its notifications. Terminals without support ignore it. Not shown in `--demo`.
- Re-run `kura` anytime to reattach, `kura daemon status` to inspect running workers, `kura daemon restart` (with `--force` if agents are active, automatically resuming interrupted workers via `--resume`), or `kura daemon stop` to gracefully stop the daemon and its child workers.

---

## Configuration Reference (`config.toml`)

Default location: `~/.config/kura/config.toml`

```toml
# Agent CLI for parent and worker sessions: "claude-code" (default), "antigravity", "codex", or "grok-build"
harness = "claude-code"
max_concurrent_workers = 3
# Language for agent messages, reports, and attention requests (defaults to `[ui] language`)
# agent_language = "ja"

[linear]
api_key_env = "LINEAR_API_KEY"
# Optional: restrict synced parent issues to those having this label
label = "kura"
# Optional: restrict synced parent issues to specific assignee(s): "me", email, display name, or name
# assignee = "me"
sync_interval_secs = 60

[claude]
binary = "claude"
parent_model = "sonnet"
worker_model = "opus"
permission_mode = "acceptEdits"

[storage]
db_path = "~/.local/share/kura/kura.db"
worktree_root = "~/.local/share/kura/worktrees"

[review]
# "auto" (GitHub PR if origin is GitHub & gh is authenticated, else local) | "github_pr" | "local"
mode = "auto"
# "manual" (default, press P in TUI) | "auto_draft" | "auto"
pr_creation = "manual"
# Local approve strategy: "merge" | "squash" | "ff_only"
local_merge_strategy = "merge"
cleanup_worktree_on_approve = true
# Optional external viewer commands (defaults: `git diff | $PAGER` and `gh pr view --web`):
# viewer_command = "rui --local"       # or "lazygit", etc.
# pr_viewer_command = "rui {pr_url}"

[ui]
# Show Backlog issues in Tree and Board by default (toggle anytime with `b`)
show_backlog = true
# UI display language: "en" (default) | "ja" (also used as the default for `agent_language`)
language = "en"

[sandbox]
# "none" (default) | "nono" | "safehouse" (Agent Safehouse, macOS only)
backend = "nono"
profile = "claude"

[[repos]]
id = "api"
name = "api-server"
path = "~/src/acme/api-server"
default_branch = "main"
linear_team = "CORE"
linear_label = "repo:api"
# review_mode = "auto"

[[repos]]
id = "web"
name = "web-console"
path = "~/src/acme/web-console"
default_branch = "main"
linear_team = "CORE"
linear_label = "repo:web"
```

### `[linear]`

| Key | Default | Description |
|---|---|---|
| `api_key_env` | `"LINEAR_API_KEY"` | Environment variable name holding your Linear Personal API Key (recommended). |
| `api_key` | *(unset)* | Direct API key string (takes precedence over `api_key_env` if set). |
| `label` | *(unset)* | If set, only syncs Linear parent issues that have this exact label name (e.g. `"kura"`). |
| `assignee` | *(unset)* | If set, only syncs Linear parent issues assigned to the specified user(s). Accepts a single string or a list of strings: `"me"` (API key owner), email address, display name, or full name. |
| `sync_interval_secs` | `60` | Background polling interval in seconds. Set to `0` to disable automatic polling (manual `R` still works). |

#### Multiple Linear Workspaces (`[linear.workspaces.<name>]`)

To connect repositories to different Linear workspaces (separate API keys), define named workspaces under `[linear.workspaces.<name>]` and set `linear_workspace = "<name>"` on each `[[repos]]` entry:

```toml
[linear]
api_key_env = "LINEAR_API_KEY"
sync_interval_secs = 60

[linear.workspaces.work]
api_key_env = "LINEAR_WORK_API_KEY"
# Optional per-workspace filter overrides (inherit from `[linear]` when unset;
# set `label = ""` or `assignee = []` to disable an inherited filter):
# label = "kura"
# assignee = "me"

[[repos]]
id = "personal"
name = "kura"
path = "~/src/kura"
linear_team = "SIX"

[[repos]]
id = "company-api"
name = "company-api"
path = "~/src/company/api"
linear_workspace = "work"
linear_team = "ENG"
```

| Key | Default | Description |
|---|---|---|
| `api_key_env` | *(unset)* | Environment variable name holding this workspace's Linear Personal API Key. |
| `api_key` | *(unset)* | Direct API key string for this workspace (takes precedence over `api_key_env` if set). |
| `label` | *(`[linear] label`)* | Optional parent issue label filter override for this workspace. Set `""` to disable an inherited label filter. |
| `assignee` | *(`[linear] assignee`)* | Optional parent issue assignee filter override (string or list). Set `[]` or `""` to disable an inherited assignee filter. |

### `[claude]`

| Key | Default | Description |
|---|---|---|
| `binary` | `"claude"` | Path or command name for the Claude Code CLI. |
| `parent_model` | `"sonnet"` | Model passed to `--model` for routine parent orchestrator wakes. |
| `planner_model` | *(`worker_model`)* | Optional stronger model for task decomposition / Sub Issue planning wakes. Falls back to `worker_model` when unset. |
| `worker_model` | `"opus"` | Model passed to `--model` for Sub Issue implementation workers. |
| `permission_mode` | `"acceptEdits"` | Value passed to `--permission-mode` for Sub Workers (e.g. `acceptEdits`, `auto`, `bypassPermissions`). |
| `parent_effort` | `"low"` | Effort level passed to `--effort` for routine Parent Orchestrator & PR draft runs (`low`, `medium`, `high`). Set `""` to use CLI default. |
| `planner_effort` | *(`worker_effort`)* | Optional effort level passed to `--effort` for task decomposition / planning wakes. Falls back to `worker_effort` when unset. |
| `worker_effort` | *(unset)* | Optional effort level passed to `--effort` for Sub Workers. |
| `worker_max_budget_usd` | *(unset)* | Optional per-run USD budget cap passed to `--max-budget-usd` for Sub Workers. |
| `parent_max_decisions` | `20` | Maximum number of recent `Recorded Decisions` injected into parent/worker prompts (`0` = unlimited). |
| `sandbox_profile` | *(unset)* | nono profile used when `harness = "claude-code"`. Overrides `[sandbox] profile`. |

### Top-level (`harness`, `max_concurrent_workers`, `agent_language`)

Write top-level keys before the first `[section]`; TOML assigns any key written later to that section.

| Key | Default | Description |
|---|---|---|
| `harness` | `"claude-code"` | Agent CLI for parent and worker sessions: `"claude-code"` (uses `[claude]`), `"antigravity"` (uses `[antigravity]`), `"codex"` (uses `[codex]`), or `"grok-build"` (uses `[grok]`). |
| `max_concurrent_workers` | `3` | Maximum number of Sub Workers running concurrently across all repositories (applies to every harness). Dispatches over the limit wait in a queue and start automatically, first in first out, when a worker finishes or is paused. Legacy `[claude] max_concurrent_workers` is still accepted as a fallback when this key is unset. |
| `agent_language` | *(`[ui] language`)* | Language for agent messages, reports, and attention requests (e.g. `"ja"`, `"en"`, `"Japanese"`). Defaults to `[ui] language` when unset or blank; set it to override (for example, English UI with Japanese agent messages). |

### `[antigravity]`

| Key | Default | Description |
|---|---|---|
| `binary` | `"antigravity"` | Path or command name for the Antigravity CLI. |
| `parent_model` | `"gemini-4-neon-medium"` | Model passed to `--model` for routine parent wakes. Set to `""` to use the CLI default (see `antigravity models`). |
| `planner_model` | *(`worker_model`)* | Optional stronger model for task decomposition / Sub Issue planning wakes. Falls back to `worker_model` when unset. |
| `worker_model` | `"gemini-4-neon-high"` | Model passed to `--model` for Sub Workers. Set to `""` to use the CLI default. |
| `mode` | `""` | Value passed to `--mode` for Sub Workers (`accept-edits`, `auto`, `plan`). Empty uses the CLI default. Headless `accept-edits` auto-denies shell commands, so workers cannot run tests under it. |
| `dangerously_skip_permissions` | `false` | Pass `--dangerously-skip-permissions` to Sub Workers. Use it only when the CLI default mode still denies commands your workers need; allowing them in Antigravity's `settings.json` is narrower. |
| `sandbox_profile` | *(unset)* | nono profile used when `harness = "antigravity"`. Overrides `[sandbox] profile`. |

Parent wakes run with `--settings` deny rules for file writes and shell commands (Antigravity has no `--restricted`).

### `[codex]`

| Key | Default | Description |
|---|---|---|
| `binary` | `"codex"` | Path or command name for the Codex CLI. |
| `parent_model` | `"gpt-6.2-sol"` | Model passed to `-m` for routine parent wakes. Set to `""` to use the model in `~/.codex/config.toml`. |
| `planner_model` | *(`worker_model`)* | Optional stronger model for task decomposition / Sub Issue planning wakes. Falls back to `worker_model` when unset. |
| `worker_model` | `"gpt-6.2-astra"` | Model passed to `-m` for Sub Workers. Set to `""` to use the model in `~/.codex/config.toml`. |
| `sandbox` | `"workspace-write"` | Codex `sandbox_mode` for Sub Workers (`read-only`, `workspace-write`, `danger-full-access`). `workspace-write` has no network and keeps `.git` read-only, so workers cannot fetch dependencies or commit inside a kura worktree; use `danger-full-access` to allow both. |
| `sandbox_profile` | *(unset)* | nono profile used when `harness = "codex"`. Overrides `[sandbox] profile`. The parent's `--output-schema` file is written to the system temp directory, so the profile must allow reading it. |

Parent wakes always run with `sandbox_mode = "read-only"`.

### `[grok]`

Used when `harness = "grok-build"`. kura runs `grok --output-format streaming-messages-json ... -p -- "<prompt>"`, whose output has the same shape as Claude Code's `stream-json`.

| Key | Default | Description |
|---|---|---|
| `binary` | `"grok"` | Path or command name for the Grok Build CLI. |
| `parent_model` | `"grok-4.7-build-fast"` | Model for routine parent orchestrator wakes. Parents run with `--permission-mode plan` and `--json-schema`, without the `mcp__kura__*` tools or `--add-dir` that Claude Code parents get. |
| `planner_model` | *(`worker_model`)* | Optional stronger model for task decomposition / Sub Issue planning wakes. Falls back to `worker_model` when unset. |
| `worker_model` | `"grok-4.7"` | Model for Sub Issue workers. |
| `permission_mode` | `"acceptEdits"` | Value passed to `--permission-mode` for Sub Workers. Headless Grok refuses a tool call that needs approval under your Grok permission rules and still exits 0. If workers must run shell commands (tests, git) that your rules do not allow, use `bypassPermissions`. |
| `sandbox_profile` | *(unset)* | nono profile used when `harness = "grok-build"`. Overrides `[sandbox] profile`. |

### `[storage]`

| Key | Default | Description |
|---|---|---|
| `db_path` | `"~/.local/share/kura/kura.db"` | SQLite (WAL mode) database path. Supports `~/` expansion. |
| `worktree_root` | `"~/.local/share/kura/worktrees"` | Root directory for per-Sub-Issue git worktrees created with `git waku create` (`<worktree_root>/<repo>/kura-<issue-key>`). |
| `socket_path` | `"~/.local/share/kura/kura.sock"` | Unix Domain Socket path for daemon ↔ UI IPC. |
| `daemon_log_path` | `"~/.local/share/kura/daemon.log"` | Stdout/stderr log file for the detached background daemon. |

### `[review]`

| Key | Default | Description |
|---|---|---|
| `mode` | `"auto"` | Review mode: `"auto"` (GitHub PR when origin is GitHub & `gh` is authenticated, else local), `"github_pr"`, or `"local"`. |
| `pr_creation` | `"manual"` | Per-Sub-Issue PR creation timing (drafted by the Parent Agent following repository conventions, PR templates, and the language of recently merged PRs): `"manual"` (press `P` in TUI), `"auto_draft"`, or `"auto"`. |
| `local_merge_strategy` | `"merge"` | Merge strategy when approving locally: `"merge"`, `"squash"`, or `"ff_only"`. |
| `cleanup_worktree_on_approve` | `true` | Remove the Sub Issue's worktree and branch after approving/merging. |
| `auto_review` | `true` | Automatically launch a read-only Review Agent when a task moves to `In Review`. |
| `max_auto_fix_rounds` | `2` | Maximum automatic worker fix rounds triggered when the Review Agent requests changes (`0` = report only). |
| `viewer_command` | *(unset)* | Optional external command for local review (default: `git diff {base}...HEAD \| $PAGER`; e.g. `"rui --local"`, `"lazygit"`). Supports `{worktree}`, `{repo}`, `{base}`, `{branch}`, `{issue_key}`. |
| `pr_viewer_command` | *(unset)* | Optional external command for GitHub PR review (default: `gh pr view --web {pr_url}`; e.g. `"rui {pr_url}"`). |

### `[ui]`

| Key | Default | Description |
|---|---|---|
| `show_backlog` | `true` | Initial visibility of `Backlog` issues in Tree and Board on startup. Can still be toggled anytime with `b`. |
| `language` | `"en"` | UI display language: `"en"` (English) or `"ja"` (Japanese). Can be overridden per launch with `--lang` or `KURA_LANG`. Also serves as the default language for agents when `agent_language` is unset. |

### `[sandbox]`

Wraps every agent process (parent and workers) of every harness in a sandbox tool. Each agent CLI keeps its state in different directories, so set a nono profile per harness with `sandbox_profile` in `[claude]`, `[antigravity]`, `[codex]` or `[grok]`; `profile` here applies to harnesses without one. The agent's working directory is always writable. For a worker's linked worktree, the repository's shared `.git` directory is readable, and only its `objects/`, `refs/`, `logs/` and `worktrees/<name>/` are writable, so the worker can commit but cannot change `.git/hooks` or `.git/config`.

- With nono, git cannot create `.git/packed-refs.lock`. Commits, merges and rebases succeed but print `Unable to create '.../packed-refs.lock'`; deleting refs (`git branch -D`) fails, and `AUTO_MERGE` is left behind after a merge.
- The parent orchestrator runs in the main checkout, so its whole `.git` is writable.
- Agent Safehouse grants a linked worktree's whole shared `.git` read-write on its own, so the restriction above does not apply there.

| Key | Default | Description |
|---|---|---|
| `backend` | `"none"` | `"none"`, `"nono"` ([nono](https://nono.sh), runs `nono run --allow <dir>... -- claude ...`), or `"safehouse"` ([Agent Safehouse](https://agent-safehouse.dev), macOS only, runs `safehouse --workdir=<dir> --add-dirs=<dirs> -- claude ...`). |
| `binary` | `"nono"` / `"safehouse"` | Path or command name of the sandbox tool. |
| `profile` | *(unset)* | nono only: profile passed to `--profile` when the harness section has no `sandbox_profile`. nono's default profile cannot read `~/.claude` or `~/.config/git`, so set a profile that allows the agent CLI (e.g. `"claude"`). |
| `allow_dirs` | `[]` | Extra read-write directories (`~/` expansion supported). |
| `extra_args` | `[]` | Extra arguments for the sandbox tool, inserted before `--` (e.g. `["--silent"]` for nono, `["--env-pass=ANTHROPIC_API_KEY"]` for Safehouse). |

### `[[repos]]`

Repeat `[[repos]]` for each local repository managed by `kura`.

| Key | Required | Default | Description |
|---|---|---|---|
| `id` | Yes | — | Unique internal repository ID. |
| `name` | Yes | — | Display name in TUI and subdirectory name under `worktree_root`. |
| `path` | Yes | — | Path to the local git repository (`~/` expansion supported). |
| `default_branch` | No | `"main"` | Base branch used when creating worktrees (falls back to `HEAD` if missing locally). |
| `linear_workspace` | No | *(default `[linear]`)* | Optional Linear workspace name defined under `[linear.workspaces.<name>]`. |
| `linear_team` | Yes | — | Linear team key (e.g. `"CORE"`, `"ENG"`). All configured teams are synced. |
| `linear_label` | No | *(unset)* | Optional label (e.g. `"repo:api"`) used to route issues when multiple repos share one Linear team. |

**Multi-repo routing priority**:
1. Issue label matches `repo.linear_label` (case-insensitive)
2. Issue team key matches `repo.linear_team`
3. First configured `[[repos]]` entry

---

## TUI Views & Keybindings

`kura` provides six switchable views over the same live state:

1. **Tree (`1`)** — Parent → Sub Issue hierarchy with repo tags, status indicators, and a tabbed detail panel (`Overview`, `Logs`, `Parent Memo`, `Diff`). When a worker finishes, `Overview` shows its final report.
2. **Inbox (`2`)** — Prioritized human attention cards (`Blocker`, `Approval`, `Decision`, `Review`) with full decision details and quick options.
3. **Board (`3`)** — 4-column status board (`Needs Human`, `Queued`, `Running`, `Done / Review`) with card navigation.
4. **Timeline (`4`)** — Visual 4-stage agent progress pipeline (`Explore` → `Implement` → `Verify` → `Finish`) with checklist and step timing.
5. **Usage (`5`)** — Token consumption & cost dashboard: Worker vs Parent split, `cache_read` / `cache_write` / `output` / `input` stacked breakdown, sortable per-issue bar chart (`s`: tokens / cost / sessions, `a`: all vs active), and per-session history.
6. **Settings (`6`)** — Interactive configuration editor for harnesses, models, repositories, Linear, review, sandbox, and UI preferences.

### Keybindings

| Key | Action |
|---|---|
| `1` – `6` | Jump to Tree / Inbox / Board / Timeline / Usage / Settings view |
| `Tab` / `Shift+Tab` | Cycle views forward / backward |
| `j` / `k` (`↑` / `↓`) | Move selection down / up |
| `gg` / `G` | Jump to top / bottom of list |
| `Ctrl+d` / `Ctrl+u` | Move half-page (5 rows) down / up |
| `{` / `}` | Jump to previous / next Parent Issue group (Tree) |
| `Space` | Fold / unfold selected Parent Issue group (Tree) |
| `/` | Search tasks (Tree / Board): filters by issue key or title as you type, case-insensitive; every space-separated word must match. A matching Parent Issue shows all its Sub Issues. `Enter` keeps the filter, `Esc` clears it |
| `h` / `l` (`←` / `→`) | Switch detail tab (Tree) / move column (Board) |
| `o` / `L` / `m` / `d` | Jump directly to Overview / Logs / Parent Memo / Diff tab (Tree) |
| `J` / `K` | Scroll Diff tab down / up |
| `v` | Open external review viewer (`viewer_command` / `pr_viewer_command`, or default `git diff` / `gh pr view --web`) |
| `V` | Run / re-run the AI Review Agent on the selected `In Review` issue |
| `O` | Open the selected issue's Linear URL in the browser (`open` / `xdg-open`) |
| `P` | Create GitHub PR for selected Sub Issue (Draft or Ready) |
| `C` | Request changes on selected Sub Issue (resumes worker via `claude --resume`) |
| `A` | Approve & merge selected Sub Issue (GitHub PR or local branch) + cleanup worktree |
| `r` | Cycle repository filter (`All Repos` → individual repos) |
| `R` | Trigger immediate Linear sync |
| `b` | Show / hide `Backlog` issues in Tree / Board (a `Backlog` parent stays while it has a non-`Backlog` Sub Issue) |
| `T` | Move the selected `Backlog` issue to `Ready` and its Linear state to Todo |
| `Enter` / `a` | Open decision modal (or start a `Ready` parent in Tree) |
| `s` | Start the selected issue (Parent Issue or Sub Issue: moves to In Progress and wakes the parent; childless parents wake in planning mode with `planner_model`) |
| `S` | Explicitly decompose the selected Parent Issue into Sub Issues with `planner_model` and execute runnable ones |
| `w` | Manually wake the Parent Orchestrator (one-shot) |
| `W` | Open Worker Settings modal to switch worker harness, model, and effort at runtime without modifying `config.toml` |
| `n` | Open the notification history modal (up to 50 recent toasts since startup, newest first; `j` / `k` scroll, `Esc` closes). Not kept across restarts |
| `c` | Open message modal to chat with the Parent Orchestrator |
| `p` | Pause / resume the selected worker session |
| `t` | Attach to the selected worker's interactive agent session (`claude --resume`, `codex resume`, `antigravity --conversation`, or `grok --resume` in its worktree). Opens in a floating pane when running inside Rex. A running worker is paused while attached and automatically resumed when the session/pane closes |
| `?` | Toggle help overlay |
| Mouse click | Select a task, Inbox card, or Board card; switch view (header) or detail tab (Tree). Ignored while a modal is open |
| Mouse wheel | Move selection in the list under the pointer; scroll the Diff tab or the parent message history. In most terminals, hold `Shift` to select text |
| `Q` (Shift+q) / `Ctrl+c` | Quit from any screen (`Q` is typed as text while an input field is active) |

---

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

For internal architecture, SQLite schema, and agent protocol details, see [docs/architecture.md](docs/architecture.md).

---

## License

[MIT](LICENSE)
