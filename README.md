# kura

**Linear-driven multi-agent control center** built in Rust (`ratatui` + SQLite + Claude Code).

`kura` organizes AI coding agents around **Linear Issues** rather than raw terminal panes. It separates a lightweight, UI-agnostic orchestration core (`kura-core`) from the terminal interface (`kura-tui`), manages multiple local repositories with isolated `git worktree`s, and keeps rate-limit consumption low by waking parent orchestrators only on events.

---

## Core Concepts

- **Linear as the Single Entry Point**
  Agent sessions are only spawned from Linear Parent Issues and their Sub Issues—no untracked ad-hoc sessions.
- **Rate-Limit-Safe Parent Orchestrator (Stateless & One-Shot)**
  A parent agent never sits idle burning tokens. `kura-core` watches events in Rust (0 tokens/sec) and wakes the parent agent on demand (`claude -p --restricted --json-schema`) with only a structured handoff memo (`ParentContext`). The parent decides which Sub Issues to dispatch, updates its memo, and immediately sleeps.
- **Isolated Sub-Issue Workers**
  Each Sub Issue runs its own Claude Code session inside a dedicated `git worktree` (`kura/<issue-key>`), enabling safe parallel work across multiple repositories.
- **Human-in-the-Loop Attention Inbox**
  When a worker or parent needs a product decision, migration approval, or error triage, it raises an `AttentionRequest` in the Inbox. Answering in `kura` records the decision into the parent handoff memo and automatically resumes the worker via `claude --resume`.
- **Core / UI Separation**
  All orchestration, persistence, and runner logic lives in `kura-core`, exposed via a clean `Command` + `StateSnapshot` boundary so future UIs (Web UI, CLI, daemon + IPC) can be plugged in without rewriting core logic.

---

## Requirements

- Rust toolchain (Edition 2024)
- SQLite 3 (`libsqlite3` headers/library)
- `git`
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
  daemon    Manage the background daemon (start | stop | status | run)

Options:
  -c, --config <PATH>   Path to config.toml [env: KURA_CONFIG]
      --demo            Run with built-in demo dataset instead of live Linear + Claude Code
```

### Background Daemon & Detaching

In live mode (`kura`), `kura` automatically starts a detached background daemon (`setsid`, Unix socket at `~/.local/share/kura/kura.sock`) if one is not already running, and attaches the TUI to it:

- Pressing `q` in the TUI **only detaches the UI**—Linear sync, parent wakeups, and Claude Code workers continue running in the background.
- When an agent needs human judgment while the TUI is closed, the daemon sends an OS desktop notification via `notify-send` (best-effort) and queues the request in SQLite.
- Re-run `kura` anytime to reattach, `kura daemon status` to inspect running workers, or `kura daemon stop` to gracefully stop the daemon and its child workers.

---

## Configuration Reference (`config.toml`)

Default location: `~/.config/kura/config.toml`

```toml
# Agent CLI for parent and worker sessions: "claude-code" (default) or "grok-build"
harness = "claude-code"

[linear]
api_key_env = "LINEAR_API_KEY"
# Optional: restrict synced parent issues to those having this label
label = "kura"
sync_interval_secs = 60

[claude]
binary = "claude"
parent_model = "sonnet"
worker_model = "opus"
permission_mode = "acceptEdits"
max_concurrent_workers = 3

[grok]
binary = "grok"
parent_model = "grok-4.7-build-fast"
worker_model = "grok-4.7"
permission_mode = "acceptEdits"

[storage]
db_path = "~/.local/share/kura/kura.db"
worktree_root = "~/.local/share/kura/worktrees"

[[repos]]
id = "api"
name = "api-server"
path = "~/src/acme/api-server"
default_branch = "main"
linear_team = "CORE"
linear_label = "repo:api"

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
| `sync_interval_secs` | `60` | Background polling interval in seconds. Set to `0` to disable automatic polling (manual `R` still works). |

### `[claude]`

| Key | Default | Description |
|---|---|---|
| `binary` | `"claude"` | Path or command name for the Claude Code CLI. |
| `parent_model` | `"sonnet"` | Model passed to `--model` for short-lived parent orchestrator wakes. |
| `worker_model` | `"opus"` | Model passed to `--model` for Sub Issue implementation workers. |
| `permission_mode` | `"acceptEdits"` | Value passed to `--permission-mode` for Sub Workers (e.g. `acceptEdits`, `auto`, `bypassPermissions`). |
| `max_concurrent_workers` | `3` | Maximum number of Sub Workers running concurrently across all repositories. Also applies when `harness = "grok-build"`. |

### `harness`

Top-level key that selects the agent CLI: `"claude-code"` (default, uses `[claude]`) or `"grok-build"` (uses `[grok]`). Put it above the first `[table]`; TOML reads a key placed after a table header as part of that table, and kura then keeps using Claude Code. Sessions started before switching keep the old CLI's session IDs, so resuming them after a switch fails.

### `[grok]`

Used when `harness = "grok-build"`. kura runs `grok --output-format streaming-messages-json ... -p -- "<prompt>"`, whose output has the same shape as Claude Code's `stream-json`.

| Key | Default | Description |
|---|---|---|
| `binary` | `"grok"` | Path or command name for the Grok Build CLI. |
| `parent_model` | `"grok-4.7-build-fast"` | Model for parent orchestrator wakes. Parents run with `--permission-mode plan` and `--json-schema`. |
| `worker_model` | `"grok-4.7"` | Model for Sub Issue workers. |
| `permission_mode` | `"acceptEdits"` | Value passed to `--permission-mode` for Sub Workers. Headless Grok refuses a tool call that needs approval under your Grok permission rules and still exits 0. If workers must run shell commands (tests, git) that your rules do not allow, use `bypassPermissions`. |

### `[storage]`

| Key | Default | Description |
|---|---|---|
| `db_path` | `"~/.local/share/kura/kura.db"` | SQLite (WAL mode) database path. Supports `~/` expansion. |
| `worktree_root` | `"~/.local/share/kura/worktrees"` | Root directory for per-Sub-Issue git worktrees (`<worktree_root>/<repo>/<issue-key>`). |
| `socket_path` | `"~/.local/share/kura/kura.sock"` | Unix Domain Socket path for daemon ↔ UI IPC. |
| `daemon_log_path` | `"~/.local/share/kura/daemon.log"` | Stdout/stderr log file for the detached background daemon. |

### `[[repos]]`

Repeat `[[repos]]` for each local repository managed by `kura`.

| Key | Required | Default | Description |
|---|---|---|---|
| `id` | Yes | — | Unique internal repository ID. |
| `name` | Yes | — | Display name in TUI and subdirectory name under `worktree_root`. |
| `path` | Yes | — | Path to the local git repository (`~/` expansion supported). |
| `default_branch` | No | `"main"` | Base branch used when creating worktrees (falls back to `HEAD` if missing locally). |
| `linear_team` | Yes | — | Linear team key (e.g. `"CORE"`, `"ENG"`). All configured teams are synced. |
| `linear_label` | No | *(unset)* | Optional label (e.g. `"repo:api"`) used to route issues when multiple repos share one Linear team. |

**Multi-repo routing priority**:
1. Issue label matches `repo.linear_label` (case-insensitive)
2. Issue team key matches `repo.linear_team`
3. First configured `[[repos]]` entry

---

## TUI Views & Keybindings

`kura` provides three switchable views over the same live state:

1. **Tree (`1`)** — Parent → Sub Issue hierarchy with repo tags, status indicators, and a tabbed detail panel (`Overview`, `Logs`, `Parent Memo`).
2. **Inbox (`2`)** — Prioritized human attention cards (`Blocker`, `Approval`, `Decision`), active sessions table, and orchestrator event log.
3. **Board (`3`)** — 4-column status board (`Needs Human`, `Running`, `Queued`, `Done / Review`) with card navigation.

### Keybindings

| Key | Action |
|---|---|
| `1` / `2` / `3` | Jump to Tree / Inbox / Board view |
| `Tab` / `Shift+Tab` | Cycle views forward / backward |
| `j` / `k` (`↑` / `↓`) | Move selection down / up |
| `gg` / `G` | Jump to top / bottom of list |
| `Ctrl+d` / `Ctrl+u` | Move half-page (5 rows) down / up |
| `{` / `}` | Jump to previous / next Parent Issue group (Tree) |
| `Space` | Fold / unfold selected Parent Issue group (Tree) |
| `h` / `l` (`←` / `→`) | Switch detail tab (Tree) / move column (Board) |
| `o` / `L` / `m` | Jump directly to Overview / Logs / Parent Memo tab (Tree) |
| `r` | Cycle repository filter (`All Repos` → individual repos) |
| `R` | Trigger immediate Linear sync |
| `Enter` / `a` | Open decision modal (or start a `Ready` parent in Tree) |
| `s` | Start orchestration for the selected Linear Parent Issue |
| `w` | Manually wake the Parent Orchestrator (one-shot) |
| `p` | Pause / resume the selected worker session |
| `?` | Toggle help overlay |
| `q` / `Ctrl+c` | Quit |

---

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

For internal architecture, SQLite schema, and agent protocol details, see [docs/architecture.md](docs/architecture.md).
