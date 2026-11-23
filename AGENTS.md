# Repository Guidelines (AGENTS.md)

This repository is frequently worked on in parallel across multiple branches and agents. Follow these structural conventions to avoid merge conflicts.

## Module Layout

Do not collapse features back into monolithic files or append unrelated code to the end of large files. Place new code and tests in the matching feature submodule:

### `crates/kura-core`
- `src/config/` — Configuration types split by domain:
  - `mod.rs` (`KuraConfig`, `StorageConfig`, `RepoConfig`, load/save)
  - `agents.rs` (harness configs & `AgentSettings`)
  - `linear.rs` (Linear & workspace configs)
  - `review.rs`, `sandbox.rs`, `ui.rs`
  - `tests/` — Put config unit tests in the matching feature file (`agents.rs`, `linear.rs`, `persistence.rs`, `review.rs`, `ui.rs`) or add a new test file.
- `src/engine/` — `KuraEngine` split across `impl KuraEngine` submodules:
  - `mod.rs` (struct, constructors, `dispatch`/`apply_command`, shared helpers)
  - `linear_sync.rs` (Linear sync, status push, config hot-reload)
  - `parent.rs` (parent lifecycle, decomposition, parent messaging)
  - `worker.rs` (worker launch, queue, pause/resume, attention)
  - `review.rs` (diffs, PR creation/drafting, review agent, conflict resolution, approve)
  - `mcp.rs` (MCP tool handlers)
  - `tick.rs` (live/demo tick loops & runner event handling)
  - `tests/` — Put engine tests in the matching feature file (`linear.rs`, `mcp.rs`, `parent.rs`, `review.rs`, `worker.rs`) or create a new sibling file for a new feature.

### `crates/kura-tui`
- `src/app/` — `App` state and actions split by responsibility:
  - `mod.rs`, `types.rs`, `navigation.rs`, `actions.rs`, `modals.rs`, `review.rs`, `settings.rs`, `attach.rs`
  - `tests/` (`attach.rs`, `browser.rs`, `ui_config.rs`)
- `src/i18n/` — `impl Text` split by view/feature (`enums.rs`, `chrome.rs`, `tree.rs`, `inbox.rs`, `board.rs`, `usage.rs`, `modals.rs`, `notifications.rs`, `toasts.rs`). Add new strings to the matching submodule rather than appending to a single file.
- `src/ui/` — UI rendering:
  - `mod.rs` (top-level `render()` only), `header.rs`, `footer.rs`, `helpers.rs`
  - `modal/` — One file per modal (`attention.rs`, `help.rs`, `notifications.rs`, `parent_message.rs`, `review.rs`, `worker_config.rs`). Add new modals as new files under `src/ui/modal/`.
  - `tests/` — Feature-scoped UI tests (`inbox.rs`, `layout.rs`, `modals.rs`, `tree.rs`, `views.rs`).
- `src/main.rs` — Keep focused on startup and the terminal event loop. Put CLI commands in `src/cli.rs`, diagnostics in `src/doctor.rs`, key dispatch in `src/input.rs`, and TUI integration tests in `src/tests/` (`actions.rs`, `keybindings.rs`, `search.rs`).

## Conflict-Avoidance Practices

1. **Use `..Default::default()` in struct literals** when constructing `KuraConfig`, `UiConfig`, `ReviewConfig`, `LinearConfig`, etc. in tests or helpers so adding a new config field does not cause merge conflicts or compile breaks across unrelated tests.
2. **Prefer adding a new test file** under the appropriate `tests/` directory for substantial new features rather than appending to the bottom of an existing test file.
3. **Avoid gratuitous edits to `README.md` and `docs/architecture.md`** in feature branches unless the task explicitly asks for documentation updates; these single files are frequent merge-conflict hotspots when multiple branches run concurrently.
4. **Run `cargo test --workspace`** before finishing changes.
