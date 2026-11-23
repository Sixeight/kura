//! Opens interactive worker sessions in a Rex floating pane when `kura` runs inside Rex.

use crate::app::ExternalViewerLaunch;
use serde_json::{Value, json};
use std::process::{Command as ProcessCommand, Stdio};

const TERMINAL_SHELL_FLAVOR: &str = "com.superlogical.terminal.shell";
const FLOATING_PANE_BOUNDS: [f64; 4] = [0.1, 0.1, 0.8, 0.8];

/// Returns the active Rex session ID from `REX_SESSION`, or `None` when not running inside Rex.
pub fn current_session_id() -> Option<String> {
    parse_session_id(std::env::var("REX_SESSION").ok().as_deref())
}

fn parse_session_id(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

/// Builds the `session.new_layer` JSON arguments for launching `launch` in a floating terminal pane.
pub fn build_new_layer_payload(session_id: &str, launch: &ExternalViewerLaunch) -> Value {
    let mut command = Vec::with_capacity(1 + launch.args.len());
    command.push(launch.program.as_str());
    command.extend(launch.args.iter().map(String::as_str));

    json!({
        "session_id": session_id,
        "bounds": FLOATING_PANE_BOUNDS,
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

/// Opens `launch` in a new Rex floating pane in the active window of `session_id`.
pub fn open_floating_pane(session_id: &str, launch: &ExternalViewerLaunch) -> Result<(), String> {
    let payload = build_new_layer_payload(session_id, launch).to_string();
    let output = ProcessCommand::new("rex")
        .args(["api", "call", "--session", session_id, "session.new_layer"])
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
        }
    }

    #[test]
    fn parse_session_id_ignores_missing_or_blank_values() {
        assert_eq!(parse_session_id(None), None);
        assert_eq!(parse_session_id(Some("")), None);
        assert_eq!(parse_session_id(Some("   \t\n ")), None);
        assert_eq!(
            parse_session_id(Some(" session:abc-123 \n")),
            Some("session:abc-123".into())
        );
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
}
