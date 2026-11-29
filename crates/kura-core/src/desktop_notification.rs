use std::process::Command;
use std::thread;

/// Builds the OS command that shows a native desktop notification, or `None`
/// when `os` (a `std::env::consts::OS` value) has no supported notifier.
pub fn notification_command(os: &str, summary: &str, body: &str) -> Option<Command> {
    let mut cmd = match os {
        "linux" => {
            let mut cmd = Command::new("notify-send");
            cmd.args(["--app-name=kura", "--"]);
            cmd
        }
        "macos" => {
            // Text goes through argv, not the script source, so quotes in it cannot break the script.
            let mut cmd = Command::new("osascript");
            cmd.args([
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
            ]);
            cmd
        }
        _ => return None,
    };
    cmd.args([summary, body]);
    Some(cmd)
}

/// Formats a desktop notification summary with the issue key and optional Linear title,
/// e.g. `kura [BLOCKER] SIX-1 — Fix auth timeout`.
pub fn format_issue_summary(tag: &str, issue_key: &str, issue_title: Option<&str>) -> String {
    let Some(title) = issue_title.map(str::trim).filter(|t| !t.is_empty()) else {
        return format!("kura [{tag}] {issue_key}");
    };
    let mut chars = title.chars();
    let head: String = chars.by_ref().take(60).collect();
    if chars.next().is_some() {
        format!("kura [{tag}] {issue_key} — {head}…")
    } else {
        format!("kura [{tag}] {issue_key} — {head}")
    }
}

/// Shows a desktop notification on the current OS without blocking; failures are ignored.
pub fn notify(summary: String, body: String) {
    let Some(mut cmd) = notification_command(std::env::consts::OS, &summary, &body) else {
        return;
    };
    thread::spawn(move || {
        let _ = cmd.status();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(cmd: &Command) -> Vec<String> {
        cmd.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn linux_uses_notify_send_with_text_after_option_terminator() {
        let cmd = notification_command("linux", "kura [BLOCKER] SIX-1", "-rf title").unwrap();
        assert_eq!(cmd.get_program(), "notify-send");
        assert_eq!(
            args(&cmd),
            ["--app-name=kura", "--", "kura [BLOCKER] SIX-1", "-rf title"]
        );
    }

    #[test]
    fn macos_passes_text_as_osascript_argv_not_script_source() {
        let cmd =
            notification_command("macos", "kura [DECISION] SIX-2", "say \"hi\" \\ end").unwrap();
        assert_eq!(cmd.get_program(), "osascript");
        let a = args(&cmd);
        let statements: Vec<&String> = a
            .iter()
            .zip(a.iter().skip(1))
            .filter(|(flag, _)| *flag == "-e")
            .map(|(_, stmt)| stmt)
            .collect();
        assert_eq!(statements.len(), 3);
        assert!(
            statements
                .iter()
                .all(|s| !s.contains("SIX-2") && !s.contains("hi"))
        );
        assert_eq!(
            &a[a.len() - 2..],
            ["kura [DECISION] SIX-2", "say \"hi\" \\ end"]
        );
    }

    #[test]
    fn unsupported_os_has_no_command() {
        assert!(notification_command("windows", "s", "b").is_none());
    }

    #[test]
    fn format_issue_summary_includes_title_and_truncates_long_titles() {
        assert_eq!(
            format_issue_summary("BLOCKER", "SIX-1", Some("Fix auth timeout")),
            "kura [BLOCKER] SIX-1 — Fix auth timeout"
        );
        assert_eq!(
            format_issue_summary("BLOCKER", "SIX-1", None),
            "kura [BLOCKER] SIX-1"
        );
        assert_eq!(
            format_issue_summary("BLOCKER", "SIX-1", Some("   ")),
            "kura [BLOCKER] SIX-1"
        );
        let long = "a".repeat(80);
        let formatted = format_issue_summary("MERGED", "SIX-2", Some(&long));
        assert!(formatted.starts_with("kura [MERGED] SIX-2 — "));
        assert!(formatted.ends_with('…'));
        assert!(formatted.chars().count() < 90);
    }
}
