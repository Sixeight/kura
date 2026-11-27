use crate::claude_runner::truncate_line;
use crate::config::{SandboxConfig, format_generic_skill_prompt, normalize_skill_name};
use crate::model::{LogLevel, SessionId, TokenUsage};
use crate::runner::{AgentLaunchSpec, AgentRunner, RunnerEvent, RunnerHandle};
use crate::sandbox::{AgentSandbox, kill_process_group};
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::Child;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

/// Antigravity CLI runner (`antigravity -p ... --output-format stream-json`).
pub struct AntigravityRunner {
    binary: String,
    skip_permissions: bool,
    sandbox: AgentSandbox,
    tx: mpsc::Sender<RunnerEvent>,
    rx: Mutex<mpsc::Receiver<RunnerEvent>>,
    children: Arc<Mutex<HashMap<SessionId, Arc<Mutex<Child>>>>>,
}

impl AntigravityRunner {
    pub fn new(binary: impl Into<String>, skip_permissions: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            binary: binary.into(),
            skip_permissions,
            sandbox: AgentSandbox::default(),
            tx,
            rx: Mutex::new(rx),
            children: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Wrap every launch with the sandbox tool selected in `sandbox_config`.
    pub fn sandboxed(mut self, sandbox_config: SandboxConfig) -> Self {
        self.sandbox = AgentSandbox::new(sandbox_config);
        self
    }
}

/// Builds the inline `--settings` for one-shot parent runs: deny rules in place of Claude Code's
/// `--restricted`. When MCP servers are configured, allows `mcp(<server>/*)` so headless mode
/// does not auto-deny them.
fn parent_settings(spec: &AgentLaunchSpec) -> Value {
    let mut allow_rules: Vec<String> = spec
        .mcp_config_json
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        .and_then(|v| {
            v.get("mcpServers")
                .and_then(Value::as_object)
                .map(|servers| {
                    servers
                        .keys()
                        .map(|name| format!("mcp({name}/*)"))
                        .collect()
                })
        })
        .unwrap_or_default();
    allow_rules.sort();
    let mut permissions = serde_json::json!({ "deny": ["write_file(*)", "command(*)"] });
    if !allow_rules.is_empty() {
        permissions["allow"] = serde_json::json!(allow_rules);
    }
    serde_json::json!({ "permissions": permissions })
}

/// Builds CLI arguments. Antigravity has no `--append-system-prompt`, so the system prompt is prepended.
/// `--mode` and `--dangerously-skip-permissions` apply only to Sub Workers, never to one-shot parents.
/// Inside an outer sandbox such as nono, Antigravity's own terminal sandbox cannot re-execute the
/// CLI (`fork/exec ...: permission denied`), so `outer_sandbox` turns it off.
const OUTER_SANDBOX_NOTE: &str = "This session already runs inside an outer OS sandbox (nono) that confines every command. Antigravity's own terminal sandbox cannot start inside it: sandboxed run_command calls always fail with \"connecting to sandbox server\". Always call run_command with BypassSandbox: true; the outer sandbox still applies.";

pub fn build_args(
    spec: &AgentLaunchSpec,
    skip_permissions: bool,
    outer_sandbox: bool,
) -> Vec<String> {
    let mut prompt = String::new();
    if let Some(sys) = &spec.append_system_prompt {
        prompt.push_str(sys);
        prompt.push_str("\n\n");
    }
    // Landlock forbids the mounts Antigravity's own terminal sandbox needs, so sandboxed commands always fail.
    if outer_sandbox {
        prompt.push_str(OUTER_SANDBOX_NOTE);
        prompt.push_str("\n\n");
    }
    let effective_prompt = match (
        spec.skill.as_deref().and_then(normalize_skill_name),
        &spec.resume_session_id,
    ) {
        (Some(name), None) => format_generic_skill_prompt(&spec.prompt, &name),
        _ => spec.prompt.clone(),
    };
    prompt.push_str(&effective_prompt);
    let mut args = vec![
        "-p".to_string(),
        prompt,
        "--output-format".into(),
        "stream-json".into(),
    ];
    if !spec.model.is_empty() {
        args.extend(["--model".into(), spec.model.clone()]);
    }
    if let Some(effort) = &spec.effort {
        let trimmed = effort.trim();
        if !trimmed.is_empty() {
            args.extend(["--effort".into(), trimmed.to_string()]);
        }
    }
    let mut settings = if spec.one_shot {
        parent_settings(spec)
    } else {
        serde_json::json!({})
    };
    if outer_sandbox {
        settings["enableTerminalSandbox"] = Value::Bool(false);
    }
    if settings.as_object().is_some_and(|o| !o.is_empty()) {
        args.extend(["--settings".into(), settings.to_string()]);
    }
    if spec.one_shot {
        if let Some(schema) = &spec.json_schema {
            args.extend(["--json-schema".into(), schema.clone()]);
        }
    } else {
        if !spec.permission_mode.is_empty() {
            args.extend(["--mode".into(), spec.permission_mode.clone()]);
        }
        if skip_permissions {
            args.push("--dangerously-skip-permissions".into());
        }
    }
    for dir in &spec.add_dirs {
        args.extend(["--add-dir".into(), dir.clone()]);
    }
    if let Some(conversation_id) = &spec.resume_session_id {
        args.extend(["--conversation".into(), conversation_id.clone()]);
    }
    args
}

/// Accumulates one Antigravity stream-json run into the values kura needs at exit.
#[derive(Default)]
pub struct StreamState {
    pub final_text: String,
    pub structured_output: Option<Value>,
    pending_deltas: HashMap<u64, String>,
    result_status: Option<String>,
    result_response: String,
    denied_actions: Vec<String>,
}

impl StreamState {
    pub fn handle_line(
        &mut self,
        session_id: &SessionId,
        json: &Value,
        tx: &mpsc::Sender<RunnerEvent>,
    ) {
        let log = |level: LogLevel, message: String| {
            let _ = tx.send(RunnerEvent::Log {
                session_id: session_id.clone(),
                level,
                message,
            });
        };
        let bind = |conversation_id: Option<&str>| {
            if let Some(id) = conversation_id {
                let _ = tx.send(RunnerEvent::SessionBound {
                    session_id: session_id.clone(),
                    external_session_id: id.to_string(),
                });
            }
        };

        match json.get("event").and_then(Value::as_str).unwrap_or("") {
            "init" => {
                bind(json.get("conversation_id").and_then(Value::as_str));
                let model = json
                    .pointer("/init/model")
                    .and_then(Value::as_str)
                    .unwrap_or("default");
                log(
                    LogLevel::Info,
                    format!("Antigravity session initialized ({model})"),
                );
            }
            "step_update" => {
                let Some(step) = json.get("step_update") else {
                    return;
                };
                let state = step.get("state").and_then(Value::as_str).unwrap_or("");
                match step.get("step_type").and_then(Value::as_str).unwrap_or("") {
                    "agent_response" => {
                        let index = step.get("step_index").and_then(Value::as_u64).unwrap_or(0);
                        let buf = self.pending_deltas.entry(index).or_default();
                        if let Some(delta) = step.get("text_delta").and_then(Value::as_str) {
                            buf.push_str(delta);
                        }
                        if state == "DONE"
                            && let Some(text) = self.pending_deltas.remove(&index)
                        {
                            let trimmed = text.trim();
                            if !trimmed.is_empty() {
                                if !self.final_text.is_empty() {
                                    self.final_text.push('\n');
                                }
                                self.final_text.push_str(trimmed);
                                let first_line = trimmed.lines().next().unwrap_or(trimmed);
                                let summary = truncate_line(first_line, 140);
                                log(LogLevel::Info, summary.clone());
                                if !first_line.starts_with("<<<") && !first_line.starts_with("```")
                                {
                                    let _ = tx.send(RunnerEvent::Summary {
                                        session_id: session_id.clone(),
                                        text: summary,
                                    });
                                }
                            }
                        }
                    }
                    "tool" if state == "ACTIVE" => {
                        let name = step
                            .get("tool_name")
                            .and_then(Value::as_str)
                            .unwrap_or("tool");
                        let params = step.pointer("/tool_info/parameters");
                        log(LogLevel::Tool, summarize_tool(name, params));
                    }
                    _ => {}
                }
            }
            "result" => {
                let Some(result) = json.get("result") else {
                    return;
                };
                bind(result.get("conversation_id").and_then(Value::as_str));
                self.result_status = result
                    .get("status")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if let Some(response) = result.get("response").and_then(Value::as_str) {
                    self.result_response = response.to_string();
                    if !response.trim().is_empty() {
                        self.final_text = response.to_string();
                    }
                }
                if let Some(so) = result.get("structured_output")
                    && !so.is_null()
                {
                    self.structured_output = Some(so.clone());
                }
                if let Some(usage_json) = result.get("usage") {
                    let input = usage_json
                        .get("input_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let output = usage_json
                        .get("output_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        + usage_json
                            .get("thinking_tokens")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                    let cache_read = usage_json
                        .get("cache_read_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0);
                    let usage = TokenUsage {
                        input_tokens: input,
                        output_tokens: output,
                        cache_creation_input_tokens: 0,
                        cache_read_input_tokens: cache_read,
                        cost_usd: 0.0,
                    };
                    let total = usage_json
                        .get("total_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or_else(|| usage.total_tokens())
                        .max(usage.total_tokens());
                    if total > 0 {
                        let _ = tx.send(RunnerEvent::Tokens {
                            session_id: session_id.clone(),
                            tokens_used: total,
                            usage,
                        });
                    }
                }
                if let Some(denied) = result.get("denied_actions").and_then(Value::as_array) {
                    self.denied_actions = denied
                        .iter()
                        .map(|d| {
                            let action = d.get("action").and_then(Value::as_str).unwrap_or("?");
                            match d.get("display_name").and_then(Value::as_str) {
                                Some(display) => format!("{action} ({display})"),
                                None => action.to_string(),
                            }
                        })
                        .collect();
                    if !self.denied_actions.is_empty() {
                        log(
                            LogLevel::Warn,
                            format!(
                                "Headless mode denied permissions: {}",
                                self.denied_actions.join(", ")
                            ),
                        );
                    }
                }
            }
            _ => {}
        }
    }

    /// Returns `(success, error)` once the process has exited.
    /// Antigravity exits 0 even when a tool was auto-denied, so `status` and `denied_actions` decide too.
    pub fn finish(&self, exit_ok: bool, stderr: &str) -> (bool, Option<String>) {
        if !exit_ok {
            let msg = if stderr.trim().is_empty() {
                "Antigravity process exited with non-zero status".to_string()
            } else {
                truncate_line(stderr, 240)
            };
            return (false, Some(msg));
        }
        if let Some(status) = &self.result_status
            && status != "SUCCESS"
        {
            return (
                false,
                Some(format!("Antigravity run ended with status {status}")),
            );
        }
        if self.result_response.trim().is_empty() && !self.denied_actions.is_empty() {
            return (
                false,
                Some(format!(
                    "Antigravity produced no output because headless mode denied: {}. \
                     Allow them in Antigravity settings or set antigravity.dangerously_skip_permissions",
                    self.denied_actions.join(", ")
                )),
            );
        }
        (true, None)
    }
}

fn summarize_tool(name: &str, params: Option<&Value>) -> String {
    let display_name = name
        .strip_prefix("mcp__kura__")
        .or_else(|| name.strip_prefix("mcp_kura_"))
        .unwrap_or(name);
    let Some(obj) = params.and_then(Value::as_object) else {
        return display_name.to_string();
    };
    if let Some(issue_key) = obj.get("issue_key").and_then(Value::as_str) {
        return format!("{display_name} ({issue_key})");
    }
    if let Some(title) = obj.get("title").and_then(Value::as_str) {
        return format!("{display_name}: {}", truncate_line(title, 70));
    }
    for key in [
        "CommandLine",
        "TargetFile",
        "AbsolutePath",
        "SearchPath",
        "DirectoryPath",
    ] {
        if let Some(v) = obj.get(key).and_then(Value::as_str) {
            return format!("{display_name}: {}", truncate_line(v, 90));
        }
    }
    display_name.to_string()
}

/// Antigravity CLI discovers workspace MCP servers from `<workspace>/.agents/mcp_config.json`.
/// Creates an isolated temporary workspace for this run so the managed repository stays clean.
fn write_mcp_workspace(spec: &AgentLaunchSpec) -> Result<Option<PathBuf>> {
    #[cfg(unix)]
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

    let Some(mcp_json) = spec.mcp_config_json.as_deref() else {
        return Ok(None);
    };
    let dir = std::env::temp_dir().join(format!(
        "kura-antigravity-mcp-{}-{}",
        std::process::id(),
        spec.session_id.0
    ));
    // The path is predictable, so create it ourselves, owner-only: a non-recursive mkdir fails
    // on a directory or symlink another user planted there instead of reusing it.
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    builder
        .create(&dir)
        .with_context(|| format!("Failed to create {}", dir.display()))?;
    let agents_dir = dir.join(".agents");
    if let Err(err) = builder.create(&agents_dir) {
        let _ = fs::remove_dir_all(&dir);
        return Err(err).with_context(|| format!("Failed to create {}", agents_dir.display()));
    }
    let config_path = agents_dir.join("mcp_config.json");
    let mut options = fs::OpenOptions::new();
    // `create_new` refuses an existing file or symlink planted at the path.
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let write_res = options
        .open(&config_path)
        .and_then(|mut file| file.write_all(mcp_json.as_bytes()));
    if let Err(err) = write_res {
        let _ = fs::remove_dir_all(&dir);
        return Err(err).with_context(|| format!("Failed to write {}", config_path.display()));
    }
    Ok(Some(dir))
}

impl AgentRunner for AntigravityRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<RunnerHandle> {
        let mcp_workspace = write_mcp_workspace(spec)?;
        let effective_spec = if let Some(ref dir) = mcp_workspace {
            let mut s = spec.clone();
            let orig_working_dir = spec.working_dir.clone();
            s.working_dir = dir.to_string_lossy().into_owned();
            if !orig_working_dir.is_empty() && !s.add_dirs.contains(&orig_working_dir) {
                s.add_dirs.insert(0, orig_working_dir);
            }
            s
        } else {
            spec.clone()
        };

        let mut cmd = self.sandbox.command(
            &self.binary,
            build_args(
                &effective_spec,
                self.skip_permissions,
                self.sandbox.is_active(),
            ),
            &effective_spec,
        );

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                if let Some(dir) = &mcp_workspace {
                    let _ = fs::remove_dir_all(dir);
                }
                return Err(e).with_context(|| {
                    format!(
                        "Failed to spawn `{}` (sandbox: {}) in {}",
                        self.binary,
                        self.sandbox.name(),
                        effective_spec.working_dir
                    )
                });
            }
        };

        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let child_arc = Arc::new(Mutex::new(child));
        self.children
            .lock()
            .unwrap()
            .insert(spec.session_id.clone(), Arc::clone(&child_arc));

        let session_id = spec.session_id.clone();
        let tx = self.tx.clone();
        let children_map = Arc::clone(&self.children);

        let stderr_lines = Arc::new(Mutex::new(Vec::<String>::new()));
        let stderr_thread = stderr.map(|err_stream| {
            let err_buf = Arc::clone(&stderr_lines);
            thread::spawn(move || {
                let reader = BufReader::new(err_stream);
                for line in reader.lines().map_while(Result::ok) {
                    if !line.trim().is_empty() {
                        let mut guard = err_buf.lock().unwrap();
                        if guard.len() < 20 {
                            guard.push(line);
                        }
                    }
                }
            })
        });

        thread::spawn(move || {
            let mut state = StreamState::default();
            if let Some(out_stream) = stdout {
                let reader = BufReader::new(out_stream);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(json) = serde_json::from_str::<Value>(trimmed) {
                        state.handle_line(&session_id, &json, &tx);
                    } else {
                        let _ = tx.send(RunnerEvent::Log {
                            session_id: session_id.clone(),
                            level: LogLevel::Info,
                            message: truncate_line(trimmed, 160),
                        });
                    }
                }
            }

            let exit_ok = child_arc.lock().unwrap().wait().is_ok_and(|s| s.success());
            children_map.lock().unwrap().remove(&session_id);
            if let Some(handle) = stderr_thread {
                let _ = handle.join();
            }
            if let Some(dir) = mcp_workspace {
                let _ = fs::remove_dir_all(dir);
            }

            let stderr_text = stderr_lines.lock().unwrap().join(" | ");
            let (success, error) = state.finish(exit_ok, &stderr_text);
            let _ = tx.send(RunnerEvent::Finished {
                session_id,
                success,
                final_text: state.final_text,
                structured_output: state.structured_output,
                error,
            });
        });

        Ok(RunnerHandle {
            session_id: spec.session_id.clone(),
            external_session_id: spec.resume_session_id.clone(),
            pid: Some(pid),
        })
    }

    fn stop(&self, session_id: &SessionId) -> Result<()> {
        let child = self.children.lock().unwrap().remove(session_id);
        if let Some(child_arc) = child {
            kill_process_group(&mut child_arc.lock().unwrap());
        }
        Ok(())
    }

    fn drain_events(&self) -> Vec<RunnerEvent> {
        let rx = self.rx.lock().unwrap();
        let mut events = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            events.push(ev);
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude_runner::extract_attention_payload;
    use crate::model::{IssueId, RepoId, SessionRole};

    fn spec() -> AgentLaunchSpec {
        AgentLaunchSpec {
            session_id: SessionId("s-1".into()),
            issue_id: IssueId("i-1".into()),
            repo_id: RepoId("r-1".into()),
            role: SessionRole::SubWorker,
            working_dir: "/tmp".into(),
            repo_dir: "/tmp".into(),
            prompt: "Implement SIX-1".into(),
            append_system_prompt: Some("You are a worker.".into()),
            model: "gemini-4-neon-high".into(),
            permission_mode: "accept-edits".into(),
            one_shot: false,
            json_schema: None,
            resume_session_id: None,
            mcp_config_json: None,
            builtin_tools: None,
            allowed_tools: vec![],
            add_dirs: vec![],
            permission_prompts: None,
            effort: None,
            max_budget_usd: None,
            skill: None,
        }
    }

    fn feed(lines: &[&str]) -> (StreamState, Vec<RunnerEvent>) {
        let (tx, rx) = mpsc::channel();
        let sid = SessionId("s-1".into());
        let mut state = StreamState::default();
        for line in lines {
            let json: Value = serde_json::from_str(line).unwrap();
            state.handle_line(&sid, &json, &tx);
        }
        (state, rx.try_iter().collect())
    }

    #[test]
    fn worker_args_prepend_system_prompt_and_pass_mode() {
        let args = build_args(&spec(), false, false);
        assert_eq!(
            args,
            vec![
                "-p",
                "You are a worker.\n\nImplement SIX-1",
                "--output-format",
                "stream-json",
                "--model",
                "gemini-4-neon-high",
                "--mode",
                "accept-edits",
            ]
        );
    }

    #[test]
    fn effort_flag_is_passed_when_set() {
        let mut s = spec();
        s.effort = Some("high".into());
        let args = build_args(&s, false, false);
        assert!(args.windows(2).any(|w| w == ["--effort", "high"]));
    }

    #[test]
    fn empty_model_and_mode_are_omitted_and_skip_permissions_is_passed() {
        let mut s = spec();
        s.model = String::new();
        s.permission_mode = String::new();
        s.append_system_prompt = None;
        let args = build_args(&s, true, false);
        assert_eq!(
            args,
            vec![
                "-p",
                "Implement SIX-1",
                "--output-format",
                "stream-json",
                "--dangerously-skip-permissions",
            ]
        );
    }

    #[test]
    fn parent_args_pass_schema_and_resume_uses_conversation() {
        let mut s = spec();
        s.one_shot = true;
        s.json_schema = Some("{}".into());
        s.resume_session_id = Some("conv-1".into());
        let args = build_args(&s, true, false);
        assert!(args.windows(2).any(|w| w == ["--json-schema", "{}"]));
        assert!(args.windows(2).any(|w| w == ["--conversation", "conv-1"]));
        // Parent runs never auto-approve tools or change mode.
        assert!(!args.iter().any(|a| a == "--dangerously-skip-permissions"));
        assert!(!args.iter().any(|a| a == "--mode"));
        // Parent runs deny file writes and shell commands, like Claude Code's `--restricted`.
        assert!(args.windows(2).any(|w| w
            == [
                "--settings",
                r#"{"permissions":{"deny":["write_file(*)","command(*)"]}}"#
            ]));
    }

    #[test]
    fn parent_args_allow_configured_mcp_servers() {
        let mut s = spec();
        s.one_shot = true;
        s.mcp_config_json = Some(
            r#"{"mcpServers":{"kura":{"command":"/usr/bin/kura","args":["mcp","--parent-issue","p-1"]}}}"#
                .into(),
        );
        let args = build_args(&s, false, false);
        let idx = args
            .iter()
            .position(|a| a == "--settings")
            .expect("--settings flag");
        let parsed: Value = serde_json::from_str(&args[idx + 1]).unwrap();
        assert_eq!(
            parsed["permissions"]["allow"],
            serde_json::json!(["mcp(kura/*)"])
        );
        assert_eq!(
            parsed["permissions"]["deny"],
            serde_json::json!(["write_file(*)", "command(*)"])
        );
    }

    /// Another local user could pre-create the predictable temp path and read or swap the config.
    #[test]
    fn mcp_workspace_is_owner_only_and_refuses_a_pre_created_path() {
        use std::os::unix::fs::PermissionsExt;

        let mut s = spec();
        s.session_id = SessionId(format!("mcp-perm-{}", std::process::id()));
        s.mcp_config_json = Some(r#"{"mcpServers":{}}"#.into());

        let dir = write_mcp_workspace(&s).unwrap().unwrap();
        let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let modes = (mode(&dir), mode(&dir.join(".agents")));
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(modes, (0o700, 0o700));

        fs::create_dir_all(dir.join(".agents")).unwrap();
        let reused = write_mcp_workspace(&s);
        fs::remove_dir_all(&dir).unwrap();
        assert!(reused.is_err(), "reused a pre-created workspace");
    }

    #[test]
    fn launch_with_mcp_writes_temp_workspace_and_cleans_up() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::{Duration, Instant};

        let dir =
            std::env::temp_dir().join(format!("kura-antigravity-mcp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let fake = dir.join("fake-agy");
        let captured_cfg = dir.join("captured_mcp_config.json");
        let captured_args = dir.join("captured_args.txt");
        let captured_cwd = dir.join("captured_cwd.txt");
        fs::write(
            &fake,
            format!(
                "#!/bin/sh\npwd > \"{}\"\ncp .agents/mcp_config.json \"{}\"\nprintf '%s\\n' \"$@\" > \"{}\"\n",
                captured_cwd.display(),
                captured_cfg.display(),
                captured_args.display(),
            ),
        )
        .unwrap();
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();

        let repo_dir = dir.join("repo");
        fs::create_dir_all(&repo_dir).unwrap();

        let mcp_json = r#"{"mcpServers":{"kura":{"command":"/usr/bin/kura","args":["mcp","--parent-issue","p-1"]}}}"#;
        let mut s = spec();
        s.session_id = SessionId("s-mcp-ws".into());
        s.one_shot = true;
        s.working_dir = repo_dir.to_string_lossy().into_owned();
        s.repo_dir = repo_dir.to_string_lossy().into_owned();
        s.mcp_config_json = Some(mcp_json.into());

        let runner = AntigravityRunner::new(fake.to_string_lossy(), false);
        runner.launch(&s).unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut finished = false;
        while Instant::now() < deadline {
            if runner
                .drain_events()
                .iter()
                .any(|e| matches!(e, RunnerEvent::Finished { success: true, .. }))
            {
                finished = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(finished, "fake antigravity did not finish");

        // The temporary workspace held `.agents/mcp_config.json`, original repo stayed clean,
        // original repo was passed via `--add-dir`, and the temp workspace was cleaned up.
        assert_eq!(fs::read_to_string(&captured_cfg).unwrap(), mcp_json);
        assert!(!repo_dir.join(".agents").exists());
        let args: Vec<String> = fs::read_to_string(&captured_args)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        assert!(
            args.windows(2)
                .any(|w| w == ["--add-dir", repo_dir.to_str().unwrap()]),
            "{args:?}"
        );
        let temp_ws = PathBuf::from(fs::read_to_string(&captured_cwd).unwrap().trim());
        assert!(!temp_ws.exists(), "temp workspace was not cleaned up");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn add_dirs_are_passed_as_add_dir() {
        let mut s = spec();
        s.add_dirs = vec!["/repo/a".into(), "/repo/b".into()];
        let args = build_args(&s, false, false);
        assert!(args.windows(2).any(|w| w == ["--add-dir", "/repo/a"]));
        assert!(args.windows(2).any(|w| w == ["--add-dir", "/repo/b"]));
    }

    /// Antigravity's terminal sandbox re-executes the CLI, which fails with `permission denied`
    /// inside nono, so kura turns it off when an outer sandbox already confines the run.
    #[test]
    fn inside_an_outer_sandbox_runs_turn_off_the_terminal_sandbox() {
        let settings = |args: Vec<String>| -> Value {
            let idx = args
                .iter()
                .position(|a| a == "--settings")
                .expect("--settings");
            serde_json::from_str(&args[idx + 1]).unwrap()
        };
        assert_eq!(
            settings(build_args(&spec(), false, true)),
            serde_json::json!({"enableTerminalSandbox": false})
        );
        let mut parent = spec();
        parent.one_shot = true;
        let parent = settings(build_args(&parent, false, true));
        assert_eq!(parent["enableTerminalSandbox"], serde_json::json!(false));
        assert_eq!(
            parent["permissions"]["deny"],
            serde_json::json!(["write_file(*)", "command(*)"])
        );
    }

    #[test]
    fn inside_an_outer_sandbox_the_prompt_asks_for_bypassed_commands() {
        let prompt = |outer: bool| build_args(&spec(), false, outer)[1].clone();
        assert!(prompt(true).contains("BypassSandbox: true"));
        assert!(prompt(true).ends_with(&spec().prompt));
        assert!(!prompt(false).contains("BypassSandbox"));
    }

    #[test]
    fn worker_args_do_not_restrict_permissions() {
        assert!(
            !build_args(&spec(), false, false)
                .iter()
                .any(|a| a == "--settings")
        );
    }

    #[test]
    fn parses_stream_json_into_events_and_attention() {
        let (state, events) = feed(&[
            r#"{"event":"init","conversation_id":"conv-abc","init":{"model":"gemini-3.8-flash-low","cwd":"/tmp","tools":[],"permission_mode":"request-review"}}"#,
            r#"{"event":"step_update","step_update":{"conversation_id":"conv-abc","step_index":2,"state":"ACTIVE","step_type":"agent_response","text_delta":"Need "}}"#,
            r#"{"event":"step_update","step_update":{"conversation_id":"conv-abc","step_index":2,"state":"DONE","step_type":"agent_response","text_delta":"choice\n"}}"#,
            r#"{"event":"step_update","step_update":{"conversation_id":"conv-abc","step_index":3,"state":"ACTIVE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"cargo test"}}}}"#,
            r#"{"event":"step_update","step_update":{"conversation_id":"conv-abc","step_index":3,"state":"DONE","step_type":"tool","tool_name":"run_command","tool_info":{"name":"run_command","parameters":{"CommandLine":"cargo test"}}}}"#,
            r#"{"event":"result","result":{"conversation_id":"conv-abc","status":"SUCCESS","response":"Need choice\n<<<KURA_ATTENTION_JSON>>>{\"severity\":\"decision\",\"title\":\"API\",\"question\":\"REST or gRPC?\",\"context\":\"Both work\",\"options\":[\"REST\",\"gRPC\"]}<<<END_KURA_ATTENTION_JSON>>>","usage":{"input_tokens":1200,"output_tokens":300,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":1500}}}"#,
        ]);

        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::SessionBound { external_session_id, .. } if external_session_id == "conv-abc"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::Tokens {
                tokens_used: 1500,
                ..
            }
        )));
        let tool_logs: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                RunnerEvent::Log {
                    level: LogLevel::Tool,
                    message,
                    ..
                } => Some(message.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(tool_logs, vec!["run_command: cargo test"]);
        let text_logs: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                RunnerEvent::Log {
                    level: LogLevel::Info,
                    message,
                    ..
                } if message == "Need choice" => Some(()),
                _ => None,
            })
            .collect();
        assert_eq!(
            text_logs.len(),
            1,
            "deltas are logged once per finished step"
        );

        let att = extract_attention_payload(&state.final_text).unwrap();
        assert_eq!(att.options, vec!["REST", "gRPC"]);
        assert_eq!(state.finish(true, ""), (true, None));
    }

    #[test]
    fn structured_output_is_taken_from_result() {
        let (state, _) = feed(&[
            r#"{"event":"result","result":{"conversation_id":"c","status":"SUCCESS","response":"{\"count\":4}\n","structured_output":{"count":4},"usage":{"total_tokens":10}}}"#,
        ]);
        assert_eq!(
            state.structured_output,
            Some(serde_json::json!({"count": 4}))
        );
    }

    #[test]
    fn empty_response_falls_back_to_streamed_text() {
        let (state, _) = feed(&[
            r#"{"event":"step_update","step_update":{"conversation_id":"c","step_index":2,"state":"DONE","step_type":"agent_response","text_delta":"done"}}"#,
            r#"{"event":"result","result":{"conversation_id":"c","status":"SUCCESS","response":"","usage":{"total_tokens":10}}}"#,
        ]);
        assert_eq!(state.final_text, "done");
    }

    #[test]
    fn denied_actions_without_response_fail_the_run() {
        // Antigravity exits 0 with status SUCCESS when headless mode auto-denies a tool.
        let (state, events) = feed(&[
            r#"{"event":"result","result":{"conversation_id":"c","status":"SUCCESS","response":"","usage":{"total_tokens":10},"denied_actions":[{"action":"command","display_name":"Bash"}]}}"#,
        ]);
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::Log { level: LogLevel::Warn, message, .. } if message.contains("command")
        )));
        let (success, error) = state.finish(true, "");
        assert!(!success);
        assert!(error.unwrap().contains("command"));
    }

    #[test]
    fn non_success_status_fails_even_with_zero_exit() {
        let (state, _) = feed(&[
            r#"{"event":"result","result":{"conversation_id":"c","status":"ERROR","response":"boom"}}"#,
        ]);
        let (success, error) = state.finish(true, "");
        assert!(!success);
        assert!(error.unwrap().contains("ERROR"));
    }

    #[test]
    fn non_zero_exit_reports_stderr() {
        let state = StreamState::default();
        assert_eq!(
            state.finish(false, "auth required"),
            (false, Some("auth required".into()))
        );
    }

    /// nono supervises the agent as a child, so stop() must kill the whole process group.
    #[test]
    fn launch_runs_inside_sandbox_and_stop_kills_its_tree() {
        use crate::config::{SandboxBackendKind, SandboxConfig};
        use crate::sandbox::test_support::{exits, fake_sandbox, wait_for_launch};

        let dir =
            std::env::temp_dir().join(format!("kura-antigravity-sandbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let runner = AntigravityRunner::new("antigravity", false).sandboxed(SandboxConfig {
            backend: SandboxBackendKind::Nono,
            binary: Some(fake_sandbox(&dir).to_string_lossy().into_owned()),
            profile: Some("antigravity".into()),
            ..SandboxConfig::default()
        });
        let mut s = spec();
        s.working_dir = dir.to_string_lossy().into_owned();
        s.repo_dir = s.working_dir.clone();
        runner.launch(&s).unwrap();

        let (args, grandchild) = wait_for_launch(&dir);
        runner.stop(&s.session_id).unwrap();
        let stopped = exits(grandchild);
        let _ = std::fs::remove_dir_all(&dir);

        let sep = args
            .iter()
            .position(|a| a == "--")
            .expect("no `--` in sandbox args");
        assert_eq!(args[0], "run");
        assert!(
            args[..sep]
                .windows(2)
                .any(|w| w == ["--profile", "antigravity"]),
            "{args:?}"
        );
        assert_eq!(args[sep + 1], "antigravity");
        assert!(
            args.iter()
                .any(|a| a == r#"{"enableTerminalSandbox":false}"#),
            "{args:?}"
        );
        assert!(stopped, "grandchild {grandchild} survived stop()");
    }

    #[test]
    fn launch_inside_nono_with_mcp_add_dirs_and_unix_socket() {
        use crate::config::{SandboxBackendKind, SandboxConfig, expand_tilde};
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!(
            "kura-antigravity-nono-mcp-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();

        let repo_dir = dir.join("repo");
        let extra_dir = dir.join("extra-repo");
        fs::create_dir_all(&repo_dir).unwrap();
        fs::create_dir_all(&extra_dir).unwrap();

        let sock_path = dir.join("kura.sock");
        let _listener = UnixListener::bind(&sock_path).unwrap();

        let captured_args = dir.join("captured_args.txt");
        let captured_cwd = dir.join("captured_cwd.txt");
        let fake_nono = dir.join("fake-nono");
        fs::write(
            &fake_nono,
            format!(
                "#!/bin/sh\npwd > \"{}\"\nprintf '%s\\n' \"$@\" > \"{}\"\n",
                captured_cwd.display(),
                captured_args.display(),
            ),
        )
        .unwrap();
        fs::set_permissions(&fake_nono, fs::Permissions::from_mode(0o755)).unwrap();

        let mcp_json = serde_json::json!({
            "mcpServers": {
                "kura": {
                    "command": "/usr/bin/kura",
                    "args": ["mcp", "--parent-issue", "p-1", "--socket", sock_path.to_string_lossy()]
                }
            }
        })
        .to_string();

        let runner = AntigravityRunner::new("antigravity", false).sandboxed(SandboxConfig {
            backend: SandboxBackendKind::Nono,
            binary: Some(fake_nono.to_string_lossy().into_owned()),
            profile: Some("~/profiles/antigravity.json".into()),
            ..SandboxConfig::default()
        });

        let mut s = spec();
        s.session_id = SessionId("s-nono-mcp".into());
        s.one_shot = true;
        s.working_dir = repo_dir.to_string_lossy().into_owned();
        s.repo_dir = repo_dir.to_string_lossy().into_owned();
        s.add_dirs = vec![extra_dir.to_string_lossy().into_owned()];
        s.mcp_config_json = Some(mcp_json);

        runner.launch(&s).unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut finished = false;
        while Instant::now() < deadline {
            if runner
                .drain_events()
                .iter()
                .any(|e| matches!(e, RunnerEvent::Finished { success: true, .. }))
            {
                finished = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(finished, "fake nono did not finish");

        let expected_temp_ws = std::env::temp_dir().join(format!(
            "kura-antigravity-mcp-{}-{}",
            std::process::id(),
            s.session_id.0
        ));
        let temp_ws = PathBuf::from(fs::read_to_string(&captured_cwd).unwrap().trim());
        assert!(!temp_ws.exists(), "temp MCP workspace was not cleaned up");
        assert!(
            !expected_temp_ws.exists(),
            "temp MCP workspace was not cleaned up"
        );

        let args: Vec<String> = fs::read_to_string(&captured_args)
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        let sep = args
            .iter()
            .position(|a| a == "--")
            .expect("no `--` separator in nono args");
        let nono_args = &args[..sep];
        let inner_args = &args[sep + 1..];

        assert_eq!(nono_args[0], "run");
        assert!(
            nono_args
                .windows(2)
                .any(|w| w == ["--allow", expected_temp_ws.to_str().unwrap()]),
            "expected --allow temp MCP workspace {} in {nono_args:?}",
            expected_temp_ws.display()
        );
        assert!(
            nono_args
                .windows(2)
                .any(|w| w == ["--read", repo_dir.to_str().unwrap()]),
            "expected --read original working_dir in {nono_args:?}"
        );
        assert!(
            nono_args
                .windows(2)
                .any(|w| w == ["--read", extra_dir.to_str().unwrap()]),
            "expected --read extra add_dir in {nono_args:?}"
        );
        assert!(
            nono_args
                .windows(2)
                .any(|w| w == ["--allow-unix-socket", sock_path.to_str().unwrap()]),
            "expected --allow-unix-socket in {nono_args:?}"
        );
        let expected_profile = expand_tilde("~/profiles/antigravity.json")
            .to_string_lossy()
            .into_owned();
        assert!(
            nono_args
                .windows(2)
                .any(|w| w == ["--profile", expected_profile.as_str()]),
            "expected expanded --profile in {nono_args:?}"
        );

        assert_eq!(inner_args[0], "antigravity");
        assert!(
            inner_args
                .windows(2)
                .any(|w| w == ["--add-dir", repo_dir.to_str().unwrap()]),
            "expected --add-dir repo_dir in {inner_args:?}"
        );
        assert!(
            inner_args
                .windows(2)
                .any(|w| w == ["--add-dir", extra_dir.to_str().unwrap()]),
            "expected --add-dir extra_dir in {inner_args:?}"
        );
        let settings_idx = inner_args
            .iter()
            .position(|a| a == "--settings")
            .expect("--settings flag");
        let parsed: Value = serde_json::from_str(&inner_args[settings_idx + 1]).unwrap();
        assert_eq!(parsed["enableTerminalSandbox"], serde_json::json!(false));
        assert_eq!(
            parsed["permissions"]["allow"],
            serde_json::json!(["mcp(kura/*)"])
        );
        assert_eq!(
            parsed["permissions"]["deny"],
            serde_json::json!(["write_file(*)", "command(*)"])
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_args_injects_skill_instruction_only_on_fresh_runs() {
        let mut fresh = spec();
        fresh.skill = Some("repo-dev".into());
        let fresh_args = build_args(&fresh, false, false);
        let p_idx = fresh_args.iter().position(|a| a == "-p").unwrap();
        assert!(fresh_args[p_idx + 1].contains("Use the `repo-dev` skill"));

        let mut resumed = spec();
        resumed.resume_session_id = Some("conv-1".into());
        resumed.skill = Some("repo-dev".into());
        let resumed_args = build_args(&resumed, false, false);
        let p_idx = resumed_args.iter().position(|a| a == "-p").unwrap();
        assert!(!resumed_args[p_idx + 1].contains("Use the `repo-dev` skill"));
    }
}
