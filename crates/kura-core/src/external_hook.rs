use crate::model::{AgentBackend, ExternalHookEventKind, ExternalHookPayload, TokenUsage};
use anyhow::{Context, Result};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};

/// Claude Code hook events installed by `kura hooks install claude`.
pub const CLAUDE_HOOK_EVENTS: &[&str] = &[
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PermissionRequest",
    "Notification",
    "Stop",
    "SessionEnd",
];

/// Marker substring used to recognize kura-managed hook commands inside `~/.claude/settings.json`.
pub const KURA_CLAUDE_HOOK_SUBCOMMAND: &str = "hook claude";

/// Process / terminal environment captured while running `kura hook claude`.
#[derive(Debug, Clone, Default)]
pub struct ClaudeHookEnv {
    pub rex_block_id: Option<String>,
    pub rex_session_id: Option<String>,
    pub tmux_pane: Option<String>,
    pub pid: Option<u32>,
    pub branch: Option<String>,
    pub git_common_dir: Option<String>,
}

/// Summary of the current Claude Code hook installation in `settings.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeHooksStatus {
    pub settings_path: PathBuf,
    pub installed_events: Vec<String>,
    pub missing_events: Vec<String>,
    pub commands: Vec<String>,
}

impl ClaudeHooksStatus {
    pub fn is_fully_installed(&self) -> bool {
        self.missing_events.is_empty()
    }
}

/// Result returned by [`install_claude_hooks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaudeHooksInstallResult {
    pub settings_path: PathBuf,
    pub command: String,
    pub added_events: Vec<String>,
    pub updated_events: Vec<String>,
}

pub fn default_claude_settings_path() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".claude")
        .join("settings.json")
}

/// Builds the command string written into `~/.claude/settings.json`.
/// Prefers bare `kura hook claude` when `kura` is on `PATH` so binary upgrades stay seamless;
/// otherwise embeds the current executable's absolute path.
pub fn resolve_claude_hook_command(current_exe: Option<&Path>, kura_in_path: bool) -> String {
    if kura_in_path {
        return format!("kura {KURA_CLAUDE_HOOK_SUBCOMMAND}");
    }
    if let Some(exe) = current_exe {
        let exe_str = exe.to_string_lossy();
        if exe_str.contains(char::is_whitespace) {
            return format!("'{}' {KURA_CLAUDE_HOOK_SUBCOMMAND}", exe_str.replace('\'', "'\\''"));
        }
        return format!("{exe_str} {KURA_CLAUDE_HOOK_SUBCOMMAND}");
    }
    format!("kura {KURA_CLAUDE_HOOK_SUBCOMMAND}")
}

/// Inspects `settings_path` (`~/.claude/settings.json`) and reports which kura hook events exist.
pub fn inspect_claude_hooks(settings_path: &Path) -> Result<ClaudeHooksStatus> {
    let root = read_settings_json(settings_path)?;
    let hooks = root.get("hooks").and_then(Value::as_object);

    let mut installed_events = Vec::new();
    let mut missing_events = Vec::new();
    let mut commands = Vec::new();

    for &event in CLAUDE_HOOK_EVENTS {
        let found_cmd = hooks
            .and_then(|h| h.get(event))
            .and_then(Value::as_array)
            .and_then(|entries| {
                entries.iter().find_map(|entry| {
                    entry
                        .get("hooks")
                        .and_then(Value::as_array)?
                        .iter()
                        .find_map(|hook| {
                            let cmd = hook.get("command").and_then(Value::as_str)?;
                            is_kura_claude_hook_command(cmd).then(|| cmd.to_string())
                        })
                })
            });

        if let Some(cmd) = found_cmd {
            installed_events.push(event.to_string());
            if !commands.contains(&cmd) {
                commands.push(cmd);
            }
        } else {
            missing_events.push(event.to_string());
        }
    }

    Ok(ClaudeHooksStatus {
        settings_path: settings_path.to_path_buf(),
        installed_events,
        missing_events,
        commands,
    })
}

/// Idempotently installs or updates kura's Claude Code hooks in `settings_path`,
/// preserving all unrelated settings and user hooks.
pub fn install_claude_hooks(
    settings_path: &Path,
    command: &str,
) -> Result<ClaudeHooksInstallResult> {
    let mut root = read_settings_json(settings_path)?;
    let root_obj = root
        .as_object_mut()
        .context("Claude settings.json root must be a JSON object")?;

    let hooks_val = root_obj
        .entry("hooks".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let hooks_obj = hooks_val
        .as_object_mut()
        .context("Claude settings.json `hooks` must be a JSON object")?;

    let mut added_events = Vec::new();
    let mut updated_events = Vec::new();

    for &event in CLAUDE_HOOK_EVENTS {
        let entry_val = hooks_obj
            .entry(event.to_string())
            .or_insert_with(|| Value::Array(Vec::new()));
        let entries = entry_val
            .as_array_mut()
            .with_context(|| format!("Claude settings.json `hooks.{event}` must be an array"))?;

        let mut updated = false;
        for matcher_entry in entries.iter_mut() {
            let Some(inner_hooks) = matcher_entry.get_mut("hooks").and_then(Value::as_array_mut)
            else {
                continue;
            };
            for hook in inner_hooks.iter_mut() {
                if hook
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(is_kura_claude_hook_command)
                {
                    if let Some(obj) = hook.as_object_mut() {
                        obj.insert("type".into(), Value::String("command".into()));
                        obj.insert("command".into(), Value::String(command.to_string()));
                    }
                    updated = true;
                }
            }
        }

        if updated {
            updated_events.push(event.to_string());
        } else {
            entries.push(json!({
                "hooks": [
                    {
                        "type": "command",
                        "command": command
                    }
                ]
            }));
            added_events.push(event.to_string());
        }
    }

    write_settings_json(settings_path, &root)?;

    Ok(ClaudeHooksInstallResult {
        settings_path: settings_path.to_path_buf(),
        command: command.to_string(),
        added_events,
        updated_events,
    })
}

/// Removes only kura's Claude Code hooks from `settings_path`, preserving all other hooks.
/// Returns the number of hook entries removed.
pub fn uninstall_claude_hooks(settings_path: &Path) -> Result<usize> {
    if !settings_path.exists() {
        return Ok(0);
    }
    let mut root = read_settings_json(settings_path)?;
    let Some(root_obj) = root.as_object_mut() else {
        return Ok(0);
    };
    let Some(hooks_obj) = root_obj.get_mut("hooks").and_then(Value::as_object_mut) else {
        return Ok(0);
    };

    let mut removed = 0usize;
    let mut empty_events = Vec::new();

    for (event, val) in hooks_obj.iter_mut() {
        let Some(entries) = val.as_array_mut() else {
            continue;
        };
        entries.retain_mut(|matcher_entry| {
            let Some(inner_hooks) = matcher_entry.get_mut("hooks").and_then(Value::as_array_mut)
            else {
                return true;
            };
            let before = inner_hooks.len();
            inner_hooks.retain(|hook| {
                !hook
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(is_kura_claude_hook_command)
            });
            removed += before - inner_hooks.len();
            !inner_hooks.is_empty()
        });
        if entries.is_empty() {
            empty_events.push(event.clone());
        }
    }

    for event in empty_events {
        hooks_obj.remove(&event);
    }

    if removed > 0 {
        write_settings_json(settings_path, &root)?;
    }
    Ok(removed)
}

fn is_kura_claude_hook_command(cmd: &str) -> bool {
    cmd.contains(KURA_CLAUDE_HOOK_SUBCOMMAND)
}

fn read_settings_json(path: &Path) -> Result<Value> {
    if !path.exists() {
        return Ok(Value::Object(Map::new()));
    }
    let raw = fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    if raw.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    serde_json::from_str(&raw).with_context(|| format!("Failed to parse {}", path.display()))
}

fn write_settings_json(path: &Path, value: &Value) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create {}", parent.display()))?;
    }
    let mut formatted = serde_json::to_string_pretty(value)?;
    formatted.push('\n');
    fs::write(path, formatted).with_context(|| format!("Failed to write {}", path.display()))
}

/// Parses a Claude Code hook JSON payload (stdin) into a normalized [`ExternalHookPayload`].
/// Returns `Ok(None)` for unknown hook events or payloads lacking a `session_id`.
pub fn parse_claude_hook_json(
    raw: &str,
    env: &ClaudeHookEnv,
) -> Result<Option<ExternalHookPayload>> {
    let val: Value =
        serde_json::from_str(raw.trim()).context("Invalid Claude Code hook JSON payload")?;

    let event_name = val
        .get("hook_event_name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let Some(event) = parse_claude_event_name(event_name) else {
        return Ok(None);
    };

    let session_id = val
        .get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let Some(external_session_id) = session_id else {
        return Ok(None);
    };

    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            std::env::current_dir()
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
        })
        .unwrap_or_default();

    let transcript_path = val
        .get("transcript_path")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let mut model = val
        .get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let prompt = val
        .get("prompt")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(s, 240));

    let tool_name = val
        .get("tool_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let tool_summary = tool_name
        .as_deref()
        .map(|name| summarize_claude_tool_call(name, val.get("tool_input")));

    let notification_type = val
        .get("notification_type")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);

    let mut message = val
        .get("message")
        .or_else(|| val.get("last_assistant_message"))
        .or_else(|| val.get("title"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(s, 500));

    let mut token_usage = None;
    if matches!(
        event,
        ExternalHookEventKind::Stop | ExternalHookEventKind::SessionEnd
    ) && let Some(tp) = transcript_path.as_deref()
        && let Ok(summary) = read_claude_transcript_summary(Path::new(tp))
    {
        if model.is_none() {
            model = summary.model;
        }
        if !summary.token_usage.is_zero() {
            token_usage = Some(summary.token_usage);
        }
        if message.is_none() {
            message = summary.last_assistant_text;
        }
    }

    Ok(Some(ExternalHookPayload {
        backend: AgentBackend::ClaudeCode,
        external_session_id,
        event,
        cwd,
        branch: env.branch.clone(),
        git_common_dir: env.git_common_dir.clone(),
        transcript_path,
        model,
        prompt,
        tool_name,
        tool_summary,
        message,
        notification_type,
        pid: env.pid,
        rex_block_id: env.rex_block_id.clone(),
        rex_session_id: env.rex_session_id.clone(),
        tmux_pane: env.tmux_pane.clone(),
        token_usage,
    }))
}

fn parse_claude_event_name(name: &str) -> Option<ExternalHookEventKind> {
    match name {
        "SessionStart" => Some(ExternalHookEventKind::SessionStart),
        "UserPromptSubmit" => Some(ExternalHookEventKind::UserPromptSubmit),
        "PreToolUse" => Some(ExternalHookEventKind::PreToolUse),
        "PostToolUse" => Some(ExternalHookEventKind::PostToolUse),
        "PermissionRequest" => Some(ExternalHookEventKind::PermissionRequest),
        "Notification" => Some(ExternalHookEventKind::Notification),
        "Stop" => Some(ExternalHookEventKind::Stop),
        "SessionEnd" => Some(ExternalHookEventKind::SessionEnd),
        _ => None,
    }
}

/// Formats a compact human-readable tool call summary compatible with
/// [`crate::model::SessionProgress::infer_phase_from_log`].
pub fn summarize_claude_tool_call(tool_name: &str, tool_input: Option<&Value>) -> String {
    let str_field = |key: &str| {
        tool_input
            .and_then(|v| v.get(key))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    };

    let detail = match tool_name {
        "Bash" => str_field("command"),
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => {
            str_field("file_path").or_else(|| str_field("notebook_path"))
        }
        "Grep" | "Glob" => str_field("pattern"),
        "WebFetch" => str_field("url"),
        "WebSearch" => str_field("query"),
        "Agent" | "Task" => str_field("description").or_else(|| str_field("prompt")),
        _ => str_field("file_path")
            .or_else(|| str_field("path"))
            .or_else(|| str_field("command"))
            .or_else(|| str_field("pattern")),
    };

    match detail {
        Some(arg) => {
            let first_line = arg.lines().next().unwrap_or(arg).trim();
            format!("{tool_name}: {}", truncate_chars(first_line, 110))
        }
        None => tool_name.to_string(),
    }
}

#[derive(Debug, Default)]
pub struct ClaudeTranscriptSummary {
    pub model: Option<String>,
    pub token_usage: TokenUsage,
    pub last_assistant_text: Option<String>,
}

/// Extracts cumulative token usage, latest model, and final assistant snippet from a
/// Claude Code session transcript JSONL file.
pub fn read_claude_transcript_summary(path: &Path) -> Result<ClaudeTranscriptSummary> {
    let file = fs::File::open(path)
        .with_context(|| format!("Failed to open transcript {}", path.display()))?;
    let reader = BufReader::new(file);

    let mut summary = ClaudeTranscriptSummary::default();
    let mut seen_msg_ids: HashSet<String> = HashSet::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if val.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(msg) = val.get("message") else {
            continue;
        };

        if let Some(m) = msg
            .get("model")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            summary.model = Some(m.to_string());
        }

        if let Some(content) = msg.get("content").and_then(Value::as_array) {
            let mut text_parts = Vec::new();
            for block in content {
                if block.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(t) = block
                        .get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                {
                    text_parts.push(t);
                }
            }
            if !text_parts.is_empty() {
                let joined = text_parts.join("\n");
                summary.last_assistant_text = Some(truncate_chars(&joined, 500));
            }
        }

        if let Some(usage) = msg.get("usage") {
            // Claude Code writes one JSONL line per streaming chunk sharing the same message.id
            // (or requestId); deduplicate by message.id so we don't double-count a single response.
            let dedup_key = msg
                .get("id")
                .and_then(Value::as_str)
                .or_else(|| val.get("requestId").and_then(Value::as_str));
            let should_count = match dedup_key {
                Some(k) => seen_msg_ids.insert(k.to_string()),
                None => true,
            };
            if should_count {
                let u = TokenUsage {
                    input_tokens: usage
                        .get("input_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    output_tokens: usage
                        .get("output_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    cache_creation_input_tokens: usage
                        .get("cache_creation_input_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    cache_read_input_tokens: usage
                        .get("cache_read_input_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    cost_usd: 0.0,
                };
                summary.token_usage.add_assign(&u);
            }
        }
    }

    Ok(summary)
}

/// Captures git, terminal multiplexer (Rex/tmux), and parent PID metadata for the current hook run.
/// Heavy probes (`rex whoami`) only run for lifecycle boundary events (`SessionStart`,
/// `UserPromptSubmit`, `PermissionRequest`, `Notification`) so frequent tool hooks stay <5ms.
pub fn collect_hook_env(cwd: &Path, resolve_terminal_session: bool) -> ClaudeHookEnv {
    let rex_block_id = env_non_empty("REX_BLOCK");
    let rex_session_id = if resolve_terminal_session {
        rex_block_id
            .as_deref()
            .and_then(resolve_rex_session_id_for_block)
    } else {
        None
    };
    let tmux_pane = env_non_empty("TMUX_PANE");
    let pid = detect_agent_ancestor_pid();
    let (branch, git_common_dir) = probe_git_context(cwd);

    ClaudeHookEnv {
        rex_block_id,
        rex_session_id,
        tmux_pane,
        pid,
        branch,
        git_common_dir,
    }
}

fn env_non_empty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn resolve_rex_session_id_for_block(block_id: &str) -> Option<String> {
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
    let val: Value = serde_json::from_slice(&output.stdout).ok()?;
    val.get("session_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn probe_git_context(cwd: &Path) -> (Option<String>, Option<String>) {
    if !cwd.exists() {
        return (None, None);
    }
    let output = ProcessCommand::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD", "--git-common-dir"])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();
    let Ok(out) = output else {
        return (None, None);
    };
    if !out.status.success() {
        return (None, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut lines = text.lines();
    let branch = lines
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "HEAD")
        .map(ToOwned::to_owned);
    let git_common_dir = lines
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|raw| {
            let p = Path::new(raw);
            let abs = if p.is_absolute() {
                p.to_path_buf()
            } else {
                cwd.join(p)
            };
            fs::canonicalize(&abs)
                .unwrap_or(abs)
                .to_string_lossy()
                .into_owned()
        });
    (branch, git_common_dir)
}

/// Walks up from `getppid()` to find the nearest non-shell ancestor process (typically `claude`),
/// since Claude Code invokes hook commands via `/bin/sh -c ...`.
fn detect_agent_ancestor_pid() -> Option<u32> {
    let ppid = unsafe { libc::getppid() };
    if ppid <= 1 {
        return None;
    }
    let mut current = ppid as u32;
    for _ in 0..4 {
        let Some((comm, parent)) = read_process_comm_and_ppid(current) else {
            return Some(current);
        };
        let lower = comm.to_ascii_lowercase();
        if !matches!(
            lower.as_str(),
            "sh" | "bash" | "zsh" | "fish" | "dash" | "ash" | "nu" | "pwsh"
        ) {
            return Some(current);
        }
        if parent <= 1 || parent == current {
            break;
        }
        current = parent;
    }
    Some(ppid as u32)
}

#[cfg(target_os = "linux")]
fn read_process_comm_and_ppid(pid: u32) -> Option<(String, u32)> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let comm = stat[open + 1..close].to_string();
    let rest = stat.get(close + 2..)?;
    // Fields after `)` start with state (index 0), ppid (index 1).
    let ppid: u32 = rest.split_whitespace().nth(1)?.parse().ok()?;
    Some((comm, ppid))
}

#[cfg(not(target_os = "linux"))]
fn read_process_comm_and_ppid(pid: u32) -> Option<(String, u32)> {
    let out = ProcessCommand::new("ps")
        .args(["-o", "ppid=,comm=", "-p", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut parts = text.split_whitespace();
    let ppid: u32 = parts.next()?.parse().ok()?;
    let comm_raw = parts.next()?;
    let comm = Path::new(comm_raw)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(comm_raw)
        .to_string();
    Some((comm, ppid))
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let taken: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_inspect_and_uninstall_claude_hooks_preserves_existing_settings() {
        let dir = std::env::temp_dir().join(format!(
            "kura-claude-hooks-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");

        fs::write(
            &path,
            r#"{
  "permissions": { "allow": ["Bash(git status)"] },
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash",
        "hooks": [{ "type": "command", "command": "echo existing" }]
      }
    ]
  }
}"#,
        )
        .unwrap();

        let before = inspect_claude_hooks(&path).unwrap();
        assert!(!before.is_fully_installed());
        assert_eq!(before.installed_events.len(), 0);
        assert_eq!(before.missing_events.len(), CLAUDE_HOOK_EVENTS.len());

        let res = install_claude_hooks(&path, "kura hook claude").unwrap();
        assert_eq!(res.added_events.len(), CLAUDE_HOOK_EVENTS.len());
        assert!(res.updated_events.is_empty());

        let after = inspect_claude_hooks(&path).unwrap();
        assert!(after.is_fully_installed());
        assert_eq!(after.commands, vec!["kura hook claude"]);

        // Re-running install is idempotent and updates command in place.
        let res2 = install_claude_hooks(&path, "/usr/local/bin/kura hook claude").unwrap();
        assert!(res2.added_events.is_empty());
        assert_eq!(res2.updated_events.len(), CLAUDE_HOOK_EVENTS.len());

        // Existing user hook must still be intact.
        let parsed: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(parsed["permissions"]["allow"][0], "Bash(git status)");
        assert_eq!(parsed["hooks"]["PreToolUse"].as_array().unwrap().len(), 2);

        let removed = uninstall_claude_hooks(&path).unwrap();
        assert_eq!(removed, CLAUDE_HOOK_EVENTS.len());

        let parsed_after: Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(
            parsed_after["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "echo existing"
        );
        assert!(parsed_after["hooks"].get("SessionStart").is_none());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_claude_hook_extracts_tool_summary_and_transcript_usage() {
        let dir = std::env::temp_dir().join(format!(
            "kura-claude-transcript-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let transcript = dir.join("sess.jsonl");
        fs::write(
            &transcript,
            concat!(
                r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-4-6","content":[{"type":"text","text":"Working..."}],"usage":{"input_tokens":100,"output_tokens":50,"cache_creation_input_tokens":20,"cache_read_input_tokens":300}}}"#,
                "\n",
                r#"{"type":"assistant","message":{"id":"m1","model":"claude-opus-4-6","content":[{"type":"text","text":"Working..."}],"usage":{"input_tokens":100,"output_tokens":50,"cache_creation_input_tokens":20,"cache_read_input_tokens":300}}}"#,
                "\n",
                r#"{"type":"assistant","message":{"id":"m2","model":"claude-opus-4-6","content":[{"type":"text","text":"Done!"}],"usage":{"input_tokens":40,"output_tokens":60,"cache_creation_input_tokens":0,"cache_read_input_tokens":100}}}"#,
                "\n"
            ),
        )
        .unwrap();

        let tool_json = r#"{
            "session_id": "abc-123",
            "cwd": "/tmp/repo",
            "hook_event_name": "PreToolUse",
            "tool_name": "Edit",
            "tool_input": { "file_path": "src/main.rs" }
        }"#;
        let payload = parse_claude_hook_json(tool_json, &ClaudeHookEnv::default())
            .unwrap()
            .unwrap();
        assert_eq!(payload.event, ExternalHookEventKind::PreToolUse);
        assert_eq!(payload.tool_summary.as_deref(), Some("Edit: src/main.rs"));

        let stop_json = serde_json::json!({
            "session_id": "abc-123",
            "cwd": "/tmp/repo",
            "transcript_path": transcript.to_string_lossy(),
            "hook_event_name": "Stop"
        })
        .to_string();
        let stop = parse_claude_hook_json(&stop_json, &ClaudeHookEnv::default())
            .unwrap()
            .unwrap();
        assert_eq!(stop.model.as_deref(), Some("claude-opus-4-6"));
        assert_eq!(stop.message.as_deref(), Some("Done!"));
        let usage = stop.token_usage.unwrap();
        // m1 was deduplicated, m2 added
        assert_eq!(usage.input_tokens, 140);
        assert_eq!(usage.output_tokens, 110);
        assert_eq!(usage.cache_creation_input_tokens, 20);
        assert_eq!(usage.cache_read_input_tokens, 400);

        let _ = fs::remove_dir_all(&dir);
    }
}
