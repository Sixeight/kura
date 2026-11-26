//! Opens interactive worker sessions in a Rex floating pane when `kura` runs inside Rex.

use crate::app::ExternalViewerLaunch;
use serde_json::{Value, json};
use std::process::{Command as ProcessCommand, Stdio};

const TERMINAL_SHELL_FLAVOR: &str = "com.superlogical.terminal.shell";
const FLOATING_PANE_BOUNDS: [f64; 4] = [0.1, 0.1, 0.8, 0.8];
const COMPACT_FLOATING_PANE_BOUNDS: [f64; 4] = [0.02, 0.02, 0.96, 0.96];

/// Resolves the active Rex session ID from `REX_BLOCK` via `rex whoami --json`,
/// or `None` when not running inside Rex or the block cannot be resolved.
pub fn current_session_id() -> Option<String> {
    let block_id = parse_non_empty(std::env::var("REX_BLOCK").ok().as_deref())?;
    resolve_session_id_for_block(&block_id)
}

fn parse_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn resolve_session_id_for_block(block_id: &str) -> Option<String> {
    let output = ProcessCommand::new("rex")
        .args(["whoami", "--autostart=false", "--json"])
        .env("REX_BLOCK", block_id)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_whoami_session_id(&output.stdout)
}

fn parse_whoami_session_id(stdout: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(stdout).ok()?;
    parse_non_empty(value.get("session_id").and_then(Value::as_str))
}

/// Builds the `session.new_layer` JSON arguments for launching `launch` in a floating terminal pane.
#[allow(dead_code)]
pub fn build_new_layer_payload(session_id: &str, launch: &ExternalViewerLaunch) -> Value {
    build_new_layer_payload_with_bounds(session_id, launch, FLOATING_PANE_BOUNDS)
}

/// Builds the `session.new_layer` JSON arguments with explicit `[x, y, w, h]` bounds.
pub fn build_new_layer_payload_with_bounds(
    session_id: &str,
    launch: &ExternalViewerLaunch,
    bounds: [f64; 4],
) -> Value {
    let mut command = Vec::with_capacity(1 + launch.args.len());
    command.push(launch.program.as_str());
    command.extend(launch.args.iter().map(String::as_str));

    json!({
        "session_id": session_id,
        "bounds": bounds,
        "focus": true,
        "layout": {
            "block": {
                "flavor": TERMINAL_SHELL_FLAVOR,
                "label": launch.label,
                "options": {
                    "cwd": launch.working_dir,
                    "command": command,
                }
            }
        }
    })
}

/// Opens `launch` in a new Rex floating pane in the active window of `session_id`,
/// returning the first created block ID if reported by Rex.
/// Uses near-fullscreen bounds on compact/mobile viewports (e.g. Rex iPhone app).
pub fn open_floating_pane(
    session_id: &str,
    launch: &ExternalViewerLaunch,
    compact_viewport: bool,
) -> Result<Option<String>, String> {
    let bounds = if compact_viewport {
        COMPACT_FLOATING_PANE_BOUNDS
    } else {
        FLOATING_PANE_BOUNDS
    };
    let payload = build_new_layer_payload_with_bounds(session_id, launch, bounds).to_string();
    let output = ProcessCommand::new("rex")
        .args(["api", "call", "--session", session_id, "session.new_layer"])
        .arg(&payload)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("failed to run `rex`: {e}"))?;

    if output.status.success() {
        return Ok(parse_first_block_id(&output.stdout));
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stderr.is_empty() {
        Err(format!("`rex api call` exited with {}", output.status))
    } else {
        Err(stderr)
    }
}

fn parse_first_block_id(stdout: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(stdout).ok()?;
    value
        .get("block_ids")?
        .as_array()?
        .first()?
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

/// Focuses an existing Rex block in `session_id` (making its window active if needed).
pub fn focus_block(session_id: &str, block_id: &str) -> Result<(), String> {
    let payload = json!({
        "session_id": session_id,
        "block_id": block_id,
    })
    .to_string();
    let output = ProcessCommand::new("rex")
        .args([
            "api",
            "call",
            "--autostart=false",
            "--session",
            session_id,
            "session.focus_block",
        ])
        .arg(&payload)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("failed to run `rex`: {e}"))?;

    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stderr.is_empty() {
        Err(format!("`rex api call` exited with {}", output.status))
    } else {
        Err(stderr)
    }
}

/// Focuses an existing tmux pane (switching window/client if needed).
pub fn focus_tmux_pane(pane_id: &str) -> Result<(), String> {
    let _ = ProcessCommand::new("tmux")
        .args(["switch-client", "-t", pane_id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = ProcessCommand::new("tmux")
        .args(["select-window", "-t", pane_id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let output = ProcessCommand::new("tmux")
        .args(["select-pane", "-t", pane_id])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("failed to run `tmux`: {e}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("`tmux select-pane` exited with {}", output.status)
        } else {
            stderr
        })
    }
}

/// Waits in a background thread for a Rex terminal block's process to exit (or for the block to close),
/// then invokes `on_exit`. If spawning `rex wait` fails, `on_exit` is not called.
pub fn spawn_wait_for_block(
    session_id: String,
    block_id: String,
    on_exit: impl FnOnce() + Send + 'static,
) {
    std::thread::spawn(move || {
        let status = ProcessCommand::new("rex")
            .args(["wait", "--session", &session_id, &block_id])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if status.is_ok() {
            on_exit();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_launch() -> ExternalViewerLaunch {
        ExternalViewerLaunch {
            working_dir: "/tmp/worktree-eng-2".into(),
            program: "/opt/bin/claude".into(),
            args: vec!["--resume".into(), "ext-123".into()],
            label: "Claude Code session (ENG-2)".into(),
            interactive: true,
            prefer_rex_floating_pane: true,
            exit_note: Some("worker stays Paused, press p to resume it".into()),
            resume_session_on_exit: None,
        }
    }

    #[test]
    fn parse_first_block_id_extracts_first_non_empty_id() {
        assert_eq!(
            parse_first_block_id(
                br#"{"layer_id":"layer:1","block_ids":["block:abc","block:def"],"revision":3}"#
            ),
            Some("block:abc".into())
        );
        assert_eq!(parse_first_block_id(br#"{"block_ids":[]}"#), None);
        assert_eq!(parse_first_block_id(br#"{"block_ids":["  "]}"#), None);
        assert_eq!(parse_first_block_id(b"not json"), None);
    }

    #[test]
    fn parse_non_empty_ignores_missing_or_blank_values() {
        assert_eq!(parse_non_empty(None), None);
        assert_eq!(parse_non_empty(Some("")), None);
        assert_eq!(parse_non_empty(Some("   \t\n ")), None);
        assert_eq!(
            parse_non_empty(Some(" block:abc-123 \n")),
            Some("block:abc-123".into())
        );
    }

    #[test]
    fn parse_whoami_session_id_extracts_non_empty_session_id() {
        assert_eq!(
            parse_whoami_session_id(
                br#"{"session_id":"session:abc-123","window_id":"window:1","block_id":"block:1"}"#
            ),
            Some("session:abc-123".into())
        );
        assert_eq!(
            parse_whoami_session_id(br#"{"session_id":"  session:abc-123  "}"#),
            Some("session:abc-123".into())
        );
        assert_eq!(parse_whoami_session_id(br#"{"session_id":""}"#), None);
        assert_eq!(parse_whoami_session_id(br#"{"session_id":"   "}"#), None);
        assert_eq!(parse_whoami_session_id(br#"{"session_id":null}"#), None);
        assert_eq!(parse_whoami_session_id(br#"{"account":"user"}"#), None);
        assert_eq!(parse_whoami_session_id(b"not json"), None);
    }

    #[test]
    fn build_new_layer_payload_targets_floating_terminal_block() {
        let payload = build_new_layer_payload("session:abc-123", &sample_launch());

        assert_eq!(payload["session_id"], "session:abc-123");
        assert_eq!(payload["bounds"], json!([0.1, 0.1, 0.8, 0.8]));
        assert_eq!(payload["focus"], true);
        assert!(payload.get("window_id").is_none());

        let block = &payload["layout"]["block"];
        assert_eq!(block["flavor"], "com.superlogical.terminal.shell");
        assert_eq!(block["label"], "Claude Code session (ENG-2)");
        assert_eq!(block["options"]["cwd"], "/tmp/worktree-eng-2");
        assert_eq!(
            block["options"]["command"],
            json!(["/opt/bin/claude", "--resume", "ext-123"])
        );
    }

    #[test]
    fn build_new_layer_payload_with_compact_bounds_uses_near_fullscreen() {
        let payload = build_new_layer_payload_with_bounds(
            "session:mobile-1",
            &sample_launch(),
            COMPACT_FLOATING_PANE_BOUNDS,
        );
        assert_eq!(payload["bounds"], json!([0.02, 0.02, 0.96, 0.96]));
    }
}
