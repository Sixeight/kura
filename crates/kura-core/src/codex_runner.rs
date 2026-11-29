use crate::claude_runner::truncate_line;
use crate::config::{SandboxConfig, format_codex_skill_prompt, normalize_skill_name};
use crate::model::{LogLevel, SessionId, TokenUsage};
use crate::runner::{AgentLaunchSpec, AgentRunner, RunnerEvent, RunnerHandle};
use crate::sandbox::{AgentSandbox, kill_process_group};
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

/// Codex CLI runner (`codex exec --json ...`).
pub struct CodexRunner {
    binary: String,
    sandbox: AgentSandbox,
    tx: mpsc::Sender<RunnerEvent>,
    rx: Mutex<mpsc::Receiver<RunnerEvent>>,
    children: Arc<Mutex<HashMap<SessionId, Arc<Mutex<Child>>>>>,
    /// Last cumulative thread usage per session, so a resume adds only its own tokens.
    token_totals: Arc<Mutex<HashMap<SessionId, (u64, TokenUsage)>>>,
}

impl CodexRunner {
    pub fn new(binary: impl Into<String>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            binary: binary.into(),
            sandbox: AgentSandbox::default(),
            tx,
            rx: Mutex::new(rx),
            children: Arc::new(Mutex::new(HashMap::new())),
            token_totals: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Wrap every launch with the sandbox tool selected in `sandbox_config`.
    pub fn sandboxed(mut self, sandbox_config: SandboxConfig) -> Self {
        self.sandbox = AgentSandbox::new(sandbox_config);
        self
    }
}

/// Builds `codex exec` arguments. Codex has no `--append-system-prompt`, so the system prompt is
/// prepended. `codex exec resume` lacks `--sandbox`, so the sandbox is set with `-c sandbox_mode`.
/// Parents always run read-only in place of Claude Code's `--restricted`.
/// Inside an outer OS sandbox such as nono, Codex's own sandbox collides with it, so
/// `outer_sandbox` sets `sandbox_mode="danger-full-access"`.
pub fn build_args(
    spec: &AgentLaunchSpec,
    schema_path: Option<&Path>,
    outer_sandbox: bool,
) -> Vec<String> {
    let mut args = vec!["exec".to_string()];
    if spec.resume_session_id.is_some() {
        args.push("resume".into());
    }
    args.extend(["--json".into(), "--skip-git-repo-check".into()]);
    if !spec.model.is_empty() {
        args.extend(["-m".into(), spec.model.clone()]);
    }
    if let Some(effort) = &spec.effort {
        let trimmed = effort.trim();
        if !trimmed.is_empty() {
            args.extend(["-c".into(), format!("model_reasoning_effort=\"{trimmed}\"")]);
        }
    }
    let sandbox = if outer_sandbox {
        "danger-full-access"
    } else if spec.one_shot {
        "read-only"
    } else {
        spec.permission_mode.as_str()
    };
    if !sandbox.is_empty() {
        args.extend(["-c".into(), format!("sandbox_mode=\"{sandbox}\"")]);
    }
    if let Some(path) = schema_path {
        args.extend(["--output-schema".into(), path.to_string_lossy().to_string()]);
    }
    if let Some(mcp) = &spec.mcp_config_json {
        for override_arg in mcp_config_overrides(mcp) {
            args.extend(["-c".into(), override_arg]);
        }
    }
    args.push("--".into());
    if let Some(thread_id) = &spec.resume_session_id {
        args.push(thread_id.clone());
    }
    let effective_prompt = match (
        spec.skill.as_deref().and_then(normalize_skill_name),
        &spec.resume_session_id,
    ) {
        (Some(name), None) => format_codex_skill_prompt(&spec.prompt, &name),
        _ => spec.prompt.clone(),
    };
    args.push(match &spec.append_system_prompt {
        Some(sys) => format!("{sys}\n\n{effective_prompt}"),
        None => effective_prompt,
    });
    args
}

/// Turns a Claude Code `--mcp-config` JSON (`{"mcpServers":{name:{command,args}}}`) into
/// Codex `mcp_servers.<name>.*` overrides. JSON strings and string arrays are valid TOML values.
fn mcp_config_overrides(mcp_config_json: &str) -> Vec<String> {
    let Ok(config) = serde_json::from_str::<Value>(mcp_config_json) else {
        return Vec::new();
    };
    let Some(servers) = config.get("mcpServers").and_then(Value::as_object) else {
        return Vec::new();
    };
    let mut overrides = Vec::new();
    for (name, server) in servers {
        let key = if name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            name.clone()
        } else {
            Value::String(name.clone()).to_string()
        };
        for field in ["command", "args"] {
            if let Some(value) = server.get(field) {
                overrides.push(format!("mcp_servers.{key}.{field}={value}"));
            }
        }
        overrides.push(format!("mcp_servers.{key}.enabled=true"));
    }
    overrides
}

/// Codex's structured output requires every object property to be listed in `required`;
/// optional fields must instead be nullable.
pub fn strict_output_schema(schema: &str) -> Result<String> {
    fn require_all(v: &mut Value) {
        match v {
            Value::Object(obj) => {
                if let Some(Value::Object(props)) = obj.get("properties") {
                    let keys: Vec<Value> = props.keys().cloned().map(Value::String).collect();
                    obj.insert("required".into(), Value::Array(keys));
                }
                obj.values_mut().for_each(require_all);
            }
            Value::Array(items) => items.iter_mut().for_each(require_all),
            _ => {}
        }
    }
    let mut value: Value = serde_json::from_str(schema).context("Invalid JSON schema")?;
    require_all(&mut value);
    Ok(value.to_string())
}

/// Accumulates one `codex exec --json` run into the values kura needs at exit.
#[derive(Default)]
pub struct StreamState {
    /// All agent messages joined, so an attention marker in any message is found.
    pub final_text: String,
    last_message: String,
    turn_error: Option<String>,
    stream_error: Option<String>,
    cumulative_tokens: u64,
    cumulative_usage: TokenUsage,
    required_mcp_servers: HashSet<String>,
}

impl StreamState {
    /// `baseline` is the thread's cumulative usage already reported by earlier runs.
    pub fn with_token_baseline(baseline: u64) -> Self {
        Self {
            cumulative_tokens: baseline,
            ..Self::default()
        }
    }

    pub fn with_usage_baseline(baseline_tokens: u64, baseline_usage: TokenUsage) -> Self {
        Self {
            cumulative_tokens: baseline_tokens,
            cumulative_usage: baseline_usage,
            ..Self::default()
        }
    }

    pub fn with_required_mcp_servers(mut self, servers: HashSet<String>) -> Self {
        self.required_mcp_servers = servers;
        self
    }

    pub fn cumulative_tokens(&self) -> u64 {
        self.cumulative_tokens
    }

    pub fn cumulative_usage(&self) -> TokenUsage {
        self.cumulative_usage
    }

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

        match json.get("type").and_then(Value::as_str).unwrap_or("") {
            "thread.started" => {
                if let Some(id) = json.get("thread_id").and_then(Value::as_str) {
                    let _ = tx.send(RunnerEvent::SessionBound {
                        session_id: session_id.clone(),
                        external_session_id: id.to_string(),
                    });
                    log(LogLevel::Info, format!("Codex thread started ({id})"));
                }
            }
            "item.started" => {
                let Some(item) = json.get("item") else { return };
                if item.get("type").and_then(Value::as_str) == Some("command_execution") {
                    let cmd = item.get("command").and_then(Value::as_str).unwrap_or("");
                    log(LogLevel::Tool, format!("Bash: {}", truncate_line(cmd, 90)));
                }
            }
            "item.completed" => {
                let Some(item) = json.get("item") else { return };
                match item.get("type").and_then(Value::as_str).unwrap_or("") {
                    "agent_message" => {
                        let text = item.get("text").and_then(Value::as_str).unwrap_or("");
                        let trimmed = text.trim();
                        if trimmed.is_empty() {
                            return;
                        }
                        if !self.final_text.is_empty() {
                            self.final_text.push('\n');
                        }
                        self.final_text.push_str(trimmed);
                        self.last_message = trimmed.to_string();
                        let first_line = trimmed.lines().next().unwrap_or(trimmed);
                        let summary = truncate_line(first_line, 140);
                        log(LogLevel::Info, summary.clone());
                        if !first_line.starts_with("<<<") && !first_line.starts_with("```") {
                            let _ = tx.send(RunnerEvent::Summary {
                                session_id: session_id.clone(),
                                text: summary,
                            });
                        }
                    }
                    "file_change" => {
                        let changes = item.get("changes").and_then(Value::as_array);
                        for change in changes.into_iter().flatten() {
                            if let Some(path) = change.get("path").and_then(Value::as_str) {
                                log(LogLevel::Tool, format!("Edit {path}"));
                            }
                        }
                    }
                    "mcp_tool_call" => {
                        let server = item.get("server").and_then(Value::as_str).unwrap_or("mcp");
                        let tool = item.get("tool").and_then(Value::as_str).unwrap_or("tool");
                        log(LogLevel::Tool, format!("{server}.{tool}"));
                    }
                    // Codex also reports config and plugin warnings this way on successful runs.
                    "error" => {
                        let msg = item.get("message").and_then(Value::as_str).unwrap_or("");
                        if should_report_codex_error_item(msg, &self.required_mcp_servers) {
                            log(LogLevel::Warn, truncate_line(msg, 160));
                        }
                    }
                    _ => {}
                }
            }
            "turn.completed" => {
                if let Some(usage) = json.get("usage") {
                    let get = |k: &str| usage.get(k).and_then(Value::as_u64).unwrap_or(0);
                    // Usage is cumulative per thread, and `cached_input_tokens` is part of `input_tokens`.
                    let raw_input = get("input_tokens");
                    let output = get("output_tokens");
                    let total = raw_input + output;
                    let added = total.saturating_sub(self.cumulative_tokens);
                    self.cumulative_tokens = self.cumulative_tokens.max(total);
                    if added > 0 {
                        let cache_read = get("cached_input_tokens").min(raw_input);
                        let cache_write = get("cache_write_input_tokens")
                            .min(raw_input.saturating_sub(cache_read));
                        let uncached_input = raw_input.saturating_sub(cache_read + cache_write);
                        let delta_usage = if self.cumulative_usage.total_tokens() == 0
                            && added < total
                        {
                            let out_delta = output.min(added);
                            let in_delta = added.saturating_sub(out_delta);
                            let cr_delta = cache_read.min(in_delta);
                            TokenUsage {
                                input_tokens: in_delta.saturating_sub(cr_delta),
                                output_tokens: out_delta,
                                cache_creation_input_tokens: 0,
                                cache_read_input_tokens: cr_delta,
                                cost_usd: 0.0,
                            }
                        } else {
                            let mut d_in =
                                uncached_input.saturating_sub(self.cumulative_usage.input_tokens);
                            let d_out = output.saturating_sub(self.cumulative_usage.output_tokens);
                            let d_cw = cache_write
                                .saturating_sub(self.cumulative_usage.cache_creation_input_tokens);
                            let d_cr = cache_read
                                .saturating_sub(self.cumulative_usage.cache_read_input_tokens);
                            let sum = d_in + d_out + d_cw + d_cr;
                            if sum < added {
                                d_in += added - sum;
                            }
                            TokenUsage {
                                input_tokens: d_in,
                                output_tokens: d_out,
                                cache_creation_input_tokens: d_cw,
                                cache_read_input_tokens: d_cr,
                                cost_usd: 0.0,
                            }
                        };
                        self.cumulative_usage.input_tokens =
                            self.cumulative_usage.input_tokens.max(uncached_input);
                        self.cumulative_usage.output_tokens =
                            self.cumulative_usage.output_tokens.max(output);
                        self.cumulative_usage.cache_creation_input_tokens = self
                            .cumulative_usage
                            .cache_creation_input_tokens
                            .max(cache_write);
                        self.cumulative_usage.cache_read_input_tokens = self
                            .cumulative_usage
                            .cache_read_input_tokens
                            .max(cache_read);
                        let _ = tx.send(RunnerEvent::Tokens {
                            session_id: session_id.clone(),
                            tokens_used: added,
                            usage: delta_usage,
                        });
                    }
                }
            }
            "turn.failed" => {
                let msg = json
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("Codex turn failed");
                self.turn_error = Some(truncate_line(msg, 240));
            }
            // Also sent for retried stream disconnects, so it explains a failure but never causes one.
            "error" => {
                if let Some(msg) = json.get("message").and_then(Value::as_str) {
                    log(LogLevel::Warn, truncate_line(msg, 160));
                    self.stream_error = Some(truncate_line(msg, 240));
                }
            }
            _ => {}
        }
    }

    /// Returns `(success, structured_output, error reported in the stream)`. One-shot runs read
    /// the last agent message as the `--output-schema` JSON.
    pub fn finish(&self, one_shot: bool, exit_ok: bool) -> (bool, Option<Value>, Option<String>) {
        let success = exit_ok && self.turn_error.is_none();
        let structured = if one_shot && success {
            serde_json::from_str(&self.last_message).ok()
        } else {
            None
        };
        let error = if success {
            None
        } else {
            self.turn_error
                .clone()
                .or_else(|| self.stream_error.clone())
        };
        (success, structured, error)
    }
}

/// Suppress ambient MCP startup warnings from `~/.codex/config.toml` unless they affect
/// an MCP server explicitly configured by kura for this session.
fn should_report_codex_error_item(msg: &str, required_mcp_servers: &HashSet<String>) -> bool {
    let trimmed = msg.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let is_mcp_connection_warning = lower.starts_with("mcp ")
        || lower.contains("mcp client")
        || lower.contains("mcp server")
        || lower.contains("mcp startup");
    if !is_mcp_connection_warning {
        return true;
    }
    required_mcp_servers
        .iter()
        .any(|server| contains_server_token(trimmed, server))
}

fn contains_server_token(haystack: &str, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(token) {
        let abs = start + pos;
        let left_ok = abs == 0 || !is_ident(bytes[abs - 1]);
        let end = abs + token.len();
        let right_ok = end == bytes.len() || !is_ident(bytes[end]);
        if left_ok && right_ok {
            return true;
        }
        start = abs + token.len();
    }
    false
}

struct SchemaFile {
    dir: PathBuf,
    path: PathBuf,
}

fn write_schema_file(spec: &AgentLaunchSpec) -> Result<Option<SchemaFile>> {
    use std::io::Write;
    #[cfg(unix)]
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

    let Some(schema) = spec.json_schema.as_deref().filter(|_| spec.one_shot) else {
        return Ok(None);
    };
    let strict = strict_output_schema(schema)?;
    let dir = std::env::temp_dir().join(format!(
        "kura-codex-schema-{}-{}",
        std::process::id(),
        spec.session_id.0
    ));
    let mut dir_builder = fs::DirBuilder::new();
    #[cfg(unix)]
    dir_builder.mode(0o700);
    dir_builder
        .create(&dir)
        .with_context(|| format!("Failed to create {}", dir.display()))?;

    let path = dir.join("schema.json");
    let write_res = (|| -> Result<()> {
        let mut options = fs::OpenOptions::new();
        // `create_new` refuses an existing file or symlink planted at the path.
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options
            .open(&path)
            .with_context(|| format!("Failed to create {}", path.display()))?;
        file.write_all(strict.as_bytes())
            .with_context(|| format!("Failed to write {}", path.display()))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_dir_all(&dir);
        return Err(err);
    }
    Ok(Some(SchemaFile { dir, path }))
}

impl AgentRunner for CodexRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<RunnerHandle> {
        let schema_file = write_schema_file(spec)?;
        let mut launch_spec = spec.clone();
        if let Some(schema) = &schema_file {
            let dir = schema.dir.to_string_lossy().into_owned();
            if !launch_spec.add_dirs.contains(&dir) {
                launch_spec.add_dirs.push(dir);
            }
        }
        let mut cmd = self.sandbox.command(
            &self.binary,
            build_args(
                &launch_spec,
                schema_file.as_ref().map(|s| s.path.as_path()),
                self.sandbox.is_active(),
            ),
            &launch_spec,
        );

        let mut child = match cmd.spawn() {
            Ok(child) => child,
            Err(e) => {
                if let Some(schema) = &schema_file {
                    let _ = fs::remove_dir_all(&schema.dir);
                }
                return Err(e).with_context(|| {
                    format!(
                        "Failed to spawn `{}` (sandbox: {}) in {}",
                        self.binary,
                        self.sandbox.name(),
                        spec.working_dir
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
        let one_shot = spec.one_shot;
        let required_mcp_servers = spec.configured_mcp_servers();
        let tx = self.tx.clone();
        let children_map = Arc::clone(&self.children);
        let token_totals = Arc::clone(&self.token_totals);
        let (token_baseline, usage_baseline) = token_totals
            .lock()
            .unwrap()
            .get(&spec.session_id)
            .copied()
            .unwrap_or((0, TokenUsage::default()));

        // Drain stderr in background so pipes never block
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
            let mut state = StreamState::with_usage_baseline(token_baseline, usage_baseline)
                .with_required_mcp_servers(required_mcp_servers);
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
            token_totals.lock().unwrap().insert(
                session_id.clone(),
                (state.cumulative_tokens(), state.cumulative_usage()),
            );
            if let Some(handle) = stderr_thread {
                let _ = handle.join();
            }
            if let Some(schema) = schema_file {
                let _ = fs::remove_dir_all(&schema.dir);
            }

            let (success, structured_output, error) = state.finish(one_shot, exit_ok);
            let error = (!success).then(|| {
                error.unwrap_or_else(|| {
                    let stderr_msg = stderr_lines.lock().unwrap().join(" | ");
                    if stderr_msg.is_empty() {
                        "Codex process exited with non-zero status".into()
                    } else {
                        truncate_line(&stderr_msg, 240)
                    }
                })
            });

            let _ = tx.send(RunnerEvent::Finished {
                session_id,
                success,
                final_text: state.final_text,
                structured_output,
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
    use crate::claude_runner::{PARENT_DECISION_SCHEMA, extract_attention_payload};
    use crate::model::{IssueId, LogLevel, RepoId, SessionRole};

    fn spec(one_shot: bool, resume: Option<&str>) -> AgentLaunchSpec {
        AgentLaunchSpec {
            session_id: SessionId("s-1".into()),
            issue_id: IssueId("i-1".into()),
            repo_id: RepoId("r-1".into()),
            role: if one_shot {
                SessionRole::ParentOrchestrator
            } else {
                SessionRole::SubWorker
            },
            working_dir: "/tmp/wt".into(),
            repo_dir: "/tmp/wt".into(),
            prompt: "Implement SIX-1".into(),
            append_system_prompt: Some("You are a worker.".into()),
            model: String::new(),
            permission_mode: "workspace-write".into(),
            one_shot,
            json_schema: one_shot.then(|| PARENT_DECISION_SCHEMA.to_string()),
            resume_session_id: resume.map(str::to_string),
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

    fn run(lines: &[&str]) -> (StreamState, Vec<RunnerEvent>) {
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
    fn worker_args_use_sandbox_and_prepend_system_prompt() {
        let args = build_args(&spec(false, None), None, false);
        assert_eq!(
            args,
            vec![
                "exec",
                "--json",
                "--skip-git-repo-check",
                "-c",
                "sandbox_mode=\"workspace-write\"",
                "--",
                "You are a worker.\n\nImplement SIX-1",
            ]
        );
    }

    #[test]
    fn parent_args_are_read_only_with_output_schema_and_model() {
        let mut s = spec(true, None);
        s.model = "gpt-5.5".into();
        s.permission_mode = "danger-full-access".into();
        let args = build_args(&s, Some(Path::new("/tmp/schema.json")), false);
        assert_eq!(&args[..3], ["exec", "--json", "--skip-git-repo-check"]);
        assert!(args.windows(2).any(|w| w == ["-m", "gpt-5.5"]));
        assert!(
            args.windows(2)
                .any(|w| w == ["-c", "sandbox_mode=\"read-only\""])
        );
        assert!(!args.iter().any(|a| a.contains("danger-full-access")));
        assert!(
            args.windows(2)
                .any(|w| w == ["--output-schema", "/tmp/schema.json"])
        );
    }

    #[test]
    fn outer_sandbox_disables_codex_inner_sandbox_for_worker_and_one_shot() {
        let worker = spec(false, None);
        let worker_args = build_args(&worker, None, true);
        assert!(
            worker_args
                .windows(2)
                .any(|w| w == ["-c", "sandbox_mode=\"danger-full-access\""]),
            "{worker_args:?}"
        );
        assert!(
            !worker_args.iter().any(|a| a.contains("workspace-write")),
            "{worker_args:?}"
        );

        let mut worker_empty_perm = spec(false, None);
        worker_empty_perm.permission_mode.clear();
        let worker_empty_args = build_args(&worker_empty_perm, None, true);
        assert!(
            worker_empty_args
                .windows(2)
                .any(|w| w == ["-c", "sandbox_mode=\"danger-full-access\""]),
            "{worker_empty_args:?}"
        );

        let parent = spec(true, None);
        let parent_args = build_args(&parent, Some(Path::new("/tmp/schema.json")), true);
        assert!(
            parent_args
                .windows(2)
                .any(|w| w == ["-c", "sandbox_mode=\"danger-full-access\""]),
            "{parent_args:?}"
        );
        assert!(
            !parent_args.iter().any(|a| a.contains("read-only")),
            "{parent_args:?}"
        );
    }

    #[test]
    fn effort_sets_model_reasoning_effort_config_override() {
        let mut s = spec(false, None);
        s.effort = Some("high".into());
        let args = build_args(&s, None, false);
        assert!(
            args.windows(2)
                .any(|w| w == ["-c", "model_reasoning_effort=\"high\""])
        );
    }

    #[test]
    fn parent_mcp_servers_become_codex_config_overrides() {
        let mut s = spec(true, None);
        s.mcp_config_json = Some(
            r#"{"mcpServers":{"kura":{"command":"/usr/bin/kura","args":["mcp","--parent-issue","lin-1"]}}}"#
                .into(),
        );
        let args = build_args(&s, None, false);
        assert!(
            args.windows(2)
                .any(|w| w == ["-c", r#"mcp_servers.kura.command="/usr/bin/kura""#])
        );
        assert!(args.windows(2).any(|w| w
            == [
                "-c",
                r#"mcp_servers.kura.args=["mcp","--parent-issue","lin-1"]"#
            ]));
        assert!(
            args.windows(2)
                .any(|w| w == ["-c", "mcp_servers.kura.enabled=true"])
        );
    }

    #[test]
    fn resume_args_put_thread_id_before_prompt() {
        let args = build_args(&spec(false, Some("thread-1")), None, false);
        assert_eq!(&args[..2], ["exec", "resume"]);
        let n = args.len();
        assert_eq!(&args[n - 3..n - 1], ["--", "thread-1"]);
    }

    #[test]
    fn strict_schema_requires_every_property() {
        // Codex rejects schemas whose `required` omits a property (observed with `attention_request`).
        let strict: Value =
            serde_json::from_str(&strict_output_schema(PARENT_DECISION_SCHEMA).unwrap()).unwrap();
        let required: Vec<&str> = strict["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        assert!(required.contains(&"attention_request"));
        assert_eq!(
            required.len(),
            strict["properties"].as_object().unwrap().len()
        );
    }

    #[test]
    fn parses_worker_run_with_attention_marker() {
        let (state, events) = run(&[
            r#"{"type":"thread.started","thread_id":"01a20732-ddc4"}"#,
            r#"{"type":"item.completed","item":{"id":"item_0","type":"error","message":"`[features].multi_agent` is deprecated."}}"#,
            r#"{"type":"turn.started"}"#,
            r#"{"type":"item.completed","item":{"id":"item_5","type":"agent_message","text":"Need choice\n<<<KURA_ATTENTION_JSON>>>{\"severity\":\"decision\",\"title\":\"API\",\"question\":\"REST or gRPC?\",\"context\":\"Both work\",\"options\":[\"REST\",\"gRPC\"]}<<<END_KURA_ATTENTION_JSON>>>"}}"#,
            r#"{"type":"item.started","item":{"id":"item_6","type":"command_execution","command":"/usr/bin/zsh -lc 'echo hi'","aggregated_output":"","exit_code":null,"status":"in_progress"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_6","type":"command_execution","command":"/usr/bin/zsh -lc 'echo hi'","aggregated_output":"hi\n","exit_code":0,"status":"completed"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_7","type":"file_change","changes":[{"path":"src/main.rs","kind":"update"}],"status":"completed"}}"#,
            r#"{"type":"item.completed","item":{"id":"item_8","type":"agent_message","text":"done"}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":47195,"cached_input_tokens":23424,"cache_write_input_tokens":0,"output_tokens":74,"reasoning_output_tokens":13}}"#,
        ]);

        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::SessionBound { external_session_id, .. } if external_session_id == "01a20732-ddc4"
        )));
        // `cached_input_tokens` is a subset of `input_tokens`.
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::Tokens {
                tokens_used: 47_269,
                ..
            }
        )));
        let tool_logs: Vec<&str> = events
            .iter()
            .filter_map(|e| match e {
                RunnerEvent::Log {
                    level: LogLevel::Tool,
                    message,
                    ..
                } => Some(message.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            tool_logs,
            vec!["Bash: /usr/bin/zsh -lc 'echo hi'", "Edit src/main.rs"]
        );
        // The marker sits in an earlier agent message than the last one.
        let att = extract_attention_payload(&state.final_text).unwrap();
        assert_eq!(att.options, vec!["REST", "gRPC"]);

        let (success, structured, error) = state.finish(false, true);
        assert!(success);
        assert!(structured.is_none());
        assert!(error.is_none());
    }

    #[test]
    fn parent_run_yields_structured_output_from_last_message() {
        let (state, _) = run(&[
            r#"{"type":"thread.started","thread_id":"01a20735-4267"}"#,
            r#"{"type":"item.completed","item":{"id":"item_5","type":"agent_message","text":"{\"summary\":\"Dispatch SIX-1\",\"plan\":[],\"decisions_to_record\":[],\"dispatch_sub_keys\":[\"SIX-1\"],\"all_done\":false,\"attention_request\":null}"}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":23934,"cached_input_tokens":0,"output_tokens":428}}"#,
        ]);
        let (success, structured, error) = state.finish(true, true);
        assert!(success);
        assert!(error.is_none());
        assert_eq!(structured.unwrap()["dispatch_sub_keys"][0], "SIX-1");
    }

    #[test]
    fn resumed_thread_reports_only_new_tokens() {
        // Codex reports usage cumulatively per thread (observed output_tokens 5 → 10 → 15 over resumes).
        let (tx, rx) = mpsc::channel();
        let sid = SessionId("s-1".into());
        let mut state = StreamState::with_token_baseline(23_785);
        let json: Value = serde_json::from_str(
            r#"{"type":"turn.completed","usage":{"input_tokens":53835,"cached_input_tokens":36352,"output_tokens":10}}"#,
        )
        .unwrap();
        state.handle_line(&sid, &json, &tx);
        assert!(rx.try_iter().any(|e| matches!(
            e,
            RunnerEvent::Tokens {
                tokens_used: 30_060,
                ..
            }
        )));
        assert_eq!(state.cumulative_tokens(), 53_845);
    }

    #[test]
    fn top_level_error_alone_does_not_fail_the_run() {
        let (state, _) = run(&[
            r#"{"type":"error","message":"Reconnecting... 1/5"}"#,
            r#"{"type":"item.completed","item":{"id":"item_1","type":"agent_message","text":"done"}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":10,"output_tokens":1}}"#,
        ]);
        let (success, _, error) = state.finish(false, true);
        assert!(success);
        assert!(error.is_none());
    }

    #[test]
    fn turn_failed_reports_its_message() {
        let (state, _) = run(&[
            r#"{"type":"thread.started","thread_id":"01a20735-0cb3"}"#,
            r#"{"type":"item.completed","item":{"id":"item_5","type":"error","message":"Model metadata for `no-such-model-xyz` not found."}}"#,
            r#"{"type":"turn.started"}"#,
            r#"{"type":"error","message":"The 'no-such-model-xyz' model is not supported when using Codex with a ChatGPT account."}"#,
            r#"{"type":"turn.failed","error":{"message":"The 'no-such-model-xyz' model is not supported when using Codex with a ChatGPT account."}}"#,
        ]);
        let (success, _, error) = state.finish(false, false);
        assert!(!success);
        assert_eq!(
            error.unwrap(),
            "The 'no-such-model-xyz' model is not supported when using Codex with a ChatGPT account."
        );
    }

    #[test]
    fn codex_suppresses_ambient_mcp_error_items_but_keeps_required_and_non_mcp() {
        let lines = [
            r#"{"type":"item.completed","item":{"id":"i1","type":"error","message":"MCP client for `bytebase-prod` failed to start: timeout"}}"#,
            r#"{"type":"item.completed","item":{"id":"i2","type":"error","message":"MCP client for `sakura` failed to start: EOF"}}"#,
            r#"{"type":"item.completed","item":{"id":"i3","type":"error","message":"MCP client for `kura` failed to start: connection refused"}}"#,
            r#"{"type":"item.completed","item":{"id":"i4","type":"error","message":"Model metadata for `o9` not found."}}"#,
        ];

        // Worker (no required MCP servers): only non-MCP warning is emitted.
        let (_, worker_events) = run(&lines);
        let worker_warns: Vec<_> = worker_events
            .into_iter()
            .filter_map(|e| match e {
                RunnerEvent::Log {
                    level: LogLevel::Warn,
                    message,
                    ..
                } => Some(message),
                _ => None,
            })
            .collect();
        assert_eq!(worker_warns, vec!["Model metadata for `o9` not found."]);

        // Parent (`kura` required): `kura` MCP warning + non-MCP warning, NOT `bytebase-prod` or `sakura`.
        let (tx, rx) = mpsc::channel();
        let sid = SessionId("s-parent".into());
        let mut state =
            StreamState::default().with_required_mcp_servers(HashSet::from(["kura".to_string()]));
        for line in lines {
            let json: Value = serde_json::from_str(line).unwrap();
            state.handle_line(&sid, &json, &tx);
        }
        let parent_warns: Vec<_> = rx
            .try_iter()
            .filter_map(|e| match e {
                RunnerEvent::Log {
                    level: LogLevel::Warn,
                    message,
                    ..
                } => Some(message),
                _ => None,
            })
            .collect();
        assert_eq!(
            parent_warns,
            vec![
                "MCP client for `kura` failed to start: connection refused",
                "Model metadata for `o9` not found.",
            ]
        );
    }

    /// Runs the installed `codex` CLI: `cargo test -p kura-core -- --ignored codex_cli`.
    #[test]
    #[ignore = "calls the real Codex CLI and model"]
    fn codex_cli_parent_then_resumed_worker() {
        fn wait_finished(runner: &CodexRunner) -> (Vec<RunnerEvent>, RunnerEvent) {
            let mut seen = Vec::new();
            loop {
                for ev in runner.drain_events() {
                    if matches!(ev, RunnerEvent::Finished { .. }) {
                        return (seen, ev);
                    }
                    seen.push(ev);
                }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        }

        let dir = std::env::temp_dir().join(format!("kura-codex-it-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let runner = CodexRunner::new("codex");

        let mut parent = spec(true, None);
        parent.working_dir = dir.to_string_lossy().to_string();
        parent.prompt = "Sub-issues: SIX-1 (Ready). Dispatch the ready ones.".into();
        runner.launch(&parent).unwrap();
        let (_, finished) = wait_finished(&runner);
        let RunnerEvent::Finished {
            success,
            structured_output,
            error,
            ..
        } = finished
        else {
            unreachable!()
        };
        assert!(success, "{error:?}");
        let decision: crate::claude_runner::ParentDecisionOutput =
            serde_json::from_value(structured_output.unwrap()).unwrap();
        assert_eq!(decision.dispatch_sub_keys, vec!["SIX-1"]);

        let mut worker = spec(false, None);
        worker.working_dir = dir.to_string_lossy().to_string();
        worker.prompt = "Create hello.txt containing hi, then reply done.".into();
        runner.launch(&worker).unwrap();
        let (events, finished) = wait_finished(&runner);
        assert!(matches!(
            finished,
            RunnerEvent::Finished { success: true, .. }
        ));
        let thread_id = events
            .iter()
            .find_map(|e| match e {
                RunnerEvent::SessionBound {
                    external_session_id,
                    ..
                } => Some(external_session_id.clone()),
                _ => None,
            })
            .unwrap();
        assert!(dir.join("hello.txt").exists());

        let mut resumed = spec(false, Some(&thread_id));
        resumed.working_dir = dir.to_string_lossy().to_string();
        resumed.append_system_prompt = None;
        resumed.prompt = "Reply with only the name of the file you created.".into();
        runner.launch(&resumed).unwrap();
        let (_, finished) = wait_finished(&runner);
        let RunnerEvent::Finished {
            success,
            final_text,
            ..
        } = finished
        else {
            unreachable!()
        };
        assert!(success);
        assert!(final_text.contains("hello.txt"), "{final_text}");
        let _ = fs::remove_dir_all(&dir);
    }

    /// nono supervises the agent as a child, so stop() must kill the whole process group.
    #[test]
    fn launch_runs_inside_sandbox_and_stop_kills_its_tree() {
        use crate::config::{SandboxBackendKind, SandboxConfig};
        use crate::sandbox::test_support::{exits, fake_sandbox, wait_for_launch};

        let dir = std::env::temp_dir().join(format!("kura-codex-sandbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let runner = CodexRunner::new("codex").sandboxed(SandboxConfig {
            backend: SandboxBackendKind::Nono,
            binary: Some(fake_sandbox(&dir).to_string_lossy().into_owned()),
            profile: Some("codex".into()),
            ..SandboxConfig::default()
        });
        let mut s = spec(false, None);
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
            args[..sep].windows(2).any(|w| w == ["--profile", "codex"]),
            "{args:?}"
        );
        assert_eq!(args[sep + 1], "codex");
        assert!(stopped, "grandchild {grandchild} survived stop()");
    }

    #[test]
    fn one_shot_in_outer_sandbox_grants_schema_dir_read_and_cleans_up() {
        use crate::config::{SandboxBackendKind, SandboxConfig};
        use std::os::unix::fs::PermissionsExt;
        use std::time::{Duration, Instant};

        let dir =
            std::env::temp_dir().join(format!("kura-codex-oneshot-sandbox-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let fake_nono = dir.join("fake-nono");
        fs::write(
            &fake_nono,
            "#!/bin/sh\n\
             printf '%s\\n' \"$@\" > args\n\
             prev=\"\"\n\
             schema=\"\"\n\
             for arg in \"$@\"; do\n\
               if [ \"$prev\" = \"--output-schema\" ]; then\n\
                 schema=\"$arg\"\n\
               fi\n\
               prev=\"$arg\"\n\
             done\n\
             if [ -n \"$schema\" ] && [ -r \"$schema\" ]; then\n\
               cp \"$schema\" observed-schema.json\n\
             fi\n",
        )
        .unwrap();
        fs::set_permissions(&fake_nono, fs::Permissions::from_mode(0o755)).unwrap();

        let runner = CodexRunner::new("codex").sandboxed(SandboxConfig {
            backend: SandboxBackendKind::Nono,
            binary: Some(fake_nono.to_string_lossy().into_owned()),
            profile: Some("codex".into()),
            ..SandboxConfig::default()
        });
        let mut s = spec(true, None);
        s.session_id = SessionId("s-oneshot-sandbox".into());
        s.working_dir = dir.to_string_lossy().into_owned();
        s.repo_dir = s.working_dir.clone();
        runner.launch(&s).unwrap();

        let deadline = Instant::now() + Duration::from_secs(5);
        let mut finished = false;
        while Instant::now() < deadline {
            if runner
                .drain_events()
                .iter()
                .any(|e| matches!(e, RunnerEvent::Finished { .. }))
            {
                finished = true;
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(finished, "one-shot runner did not emit Finished");

        let args: Vec<String> = fs::read_to_string(dir.join("args"))
            .unwrap()
            .lines()
            .map(str::to_string)
            .collect();
        let sep = args
            .iter()
            .position(|a| a == "--")
            .expect("no `--` in sandbox args");
        let outer_args = &args[..sep];
        let inner_args = &args[sep + 1..];

        let schema_path_str = inner_args
            .windows(2)
            .find_map(|w| (w[0] == "--output-schema").then(|| w[1].clone()))
            .expect("missing --output-schema in inner args");
        let schema_path = PathBuf::from(&schema_path_str);
        let schema_dir = schema_path
            .parent()
            .expect("schema path has no parent dir")
            .to_path_buf();
        assert_ne!(
            schema_dir,
            std::env::temp_dir(),
            "schema file must live in a dedicated temp directory"
        );
        let schema_dir_str = schema_dir.to_string_lossy().into_owned();

        assert!(
            outer_args
                .windows(2)
                .any(|w| w == ["--read", schema_dir_str.as_str()]),
            "expected `--read {schema_dir_str}` in {outer_args:?}"
        );
        assert!(
            inner_args
                .windows(2)
                .any(|w| w == ["-c", "sandbox_mode=\"danger-full-access\""]),
            "expected danger-full-access in {inner_args:?}"
        );

        let observed = fs::read_to_string(dir.join("observed-schema.json"))
            .expect("schema file was not readable during child execution");
        let parsed: Value = serde_json::from_str(&observed).unwrap();
        assert!(parsed.get("properties").is_some());
        assert!(
            !schema_dir.exists(),
            "schema temp dir was not cleaned up: {}",
            schema_dir.display()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_shot_spawn_failure_cleans_up_schema_dir() {
        use crate::config::{SandboxBackendKind, SandboxConfig};

        let dir = std::env::temp_dir().join(format!(
            "kura-codex-oneshot-spawn-fail-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let runner = CodexRunner::new("codex").sandboxed(SandboxConfig {
            backend: SandboxBackendKind::Nono,
            binary: Some(dir.join("no-such-nono").to_string_lossy().into_owned()),
            ..SandboxConfig::default()
        });
        let mut s = spec(true, None);
        s.session_id = SessionId("s-oneshot-spawn-fail".into());
        s.working_dir = dir.to_string_lossy().into_owned();
        s.repo_dir = s.working_dir.clone();

        let expected_schema_dir = std::env::temp_dir().join(format!(
            "kura-codex-schema-{}-{}",
            std::process::id(),
            s.session_id.0
        ));
        let _ = fs::remove_dir_all(&expected_schema_dir);

        let err = runner.launch(&s);
        assert!(err.is_err(), "expected spawn failure");
        assert!(
            !expected_schema_dir.exists(),
            "schema temp dir leaked on spawn failure: {}",
            expected_schema_dir.display()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_args_prefixes_dollar_skill_only_on_fresh_runs() {
        let mut fresh = spec(false, None);
        fresh.skill = Some("/repo-dev".into());
        let fresh_args = build_args(&fresh, None, false);
        let fresh_prompt = fresh_args.last().unwrap();
        assert!(fresh_prompt.contains("Use the $repo-dev skill to handle this task."));

        let mut resumed = spec(false, Some("thread-1"));
        resumed.skill = Some("/repo-dev".into());
        let resumed_args = build_args(&resumed, None, false);
        let resumed_prompt = resumed_args.last().unwrap();
        assert!(!resumed_prompt.contains("$repo-dev"));
    }
}
