use crate::config::{SandboxConfig, format_claude_skill_prompt, normalize_skill_name};
use crate::grok_runner::grok_build_command;
use crate::model::{AgentBackend, LogLevel, SessionId, TokenUsage};
use crate::runner::{AgentLaunchSpec, AgentRunner, RunnerEvent, RunnerHandle};
use crate::sandbox::{AgentSandbox, kill_process_group};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

pub const ATTENTION_START_MARKER: &str = "<<<KURA_ATTENTION_JSON>>>";
pub const ATTENTION_END_MARKER: &str = "<<<END_KURA_ATTENTION_JSON>>>";

/// JSON Schema enforced on one-shot Parent Orchestrator runs (`--json-schema`).
pub const PARENT_DECISION_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["summary", "plan", "decisions_to_record", "dispatch_sub_keys", "all_done"],
  "properties": {
    "summary": { "type": "string" },
    "plan": { "type": "array", "items": { "type": "string" } },
    "decisions_to_record": { "type": "array", "items": { "type": "string" } },
    "dispatch_sub_keys": { "type": "array", "items": { "type": "string" } },
    "sub_issues_to_create": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["title", "description", "dispatch_now"],
        "properties": {
          "title": { "type": "string" },
          "description": { "type": "string" },
          "repo_id": { "type": ["string", "null"] },
          "priority": { "type": ["integer", "null"] },
          "labels": { "type": "array", "items": { "type": "string" } },
          "dispatch_now": { "type": "boolean" }
        }
      }
    },
    "all_done": { "type": "boolean" },
    "reply": { "type": ["string", "null"] },
    "attention_request": {
      "type": ["object", "null"],
      "additionalProperties": false,
      "required": ["severity", "title", "question", "context", "options"],
      "properties": {
        "severity": { "type": "string", "enum": ["blocker", "approval", "decision"] },
        "title": { "type": "string" },
        "question": { "type": "string" },
        "context": { "type": "string" },
        "options": { "type": "array", "items": { "type": "string" } }
      }
    }
  }
}"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubIssueDraft {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub repo_id: Option<String>,
    #[serde(default)]
    pub priority: Option<i32>,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub dispatch_now: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParentDecisionOutput {
    pub summary: String,
    pub plan: Vec<String>,
    pub decisions_to_record: Vec<String>,
    pub dispatch_sub_keys: Vec<String>,
    #[serde(default)]
    pub sub_issues_to_create: Vec<SubIssueDraft>,
    pub all_done: bool,
    #[serde(default)]
    pub reply: Option<String>,
    #[serde(default)]
    pub attention_request: Option<AttentionPayload>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttentionPayload {
    pub severity: String,
    pub title: String,
    pub question: String,
    pub context: String,
    pub options: Vec<String>,
}

/// JSON Schema enforced on one-shot Parent Agent PR drafting runs (`--json-schema`).
pub const PR_DRAFT_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["title", "body"],
  "properties": {
    "title": { "type": "string" },
    "body": { "type": "string" }
  }
}"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrDraftOutput {
    pub title: String,
    pub body: String,
}

/// JSON Schema enforced on one-shot Review Agent runs (`--json-schema`).
pub const REVIEW_DECISION_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["verdict", "summary", "findings", "feedback_for_worker"],
  "properties": {
    "verdict": { "type": "string", "enum": ["approve", "request_changes"] },
    "summary": { "type": "string" },
    "findings": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["severity", "file", "message"],
        "properties": {
          "severity": { "type": "string", "enum": ["critical", "warning", "suggestion"] },
          "file": { "type": ["string", "null"] },
          "message": { "type": "string" }
        }
      }
    },
    "feedback_for_worker": { "type": ["string", "null"] }
  }
}"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewDecisionOutput {
    pub verdict: String,
    pub summary: String,
    #[serde(default)]
    pub findings: Vec<crate::model::ReviewFinding>,
    #[serde(default)]
    pub feedback_for_worker: Option<String>,
}

/// JSON Schema enforced on one-shot Supervisor heartbeat runs (`--json-schema`).
pub const HEARTBEAT_DECISION_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["summary", "notes_to_record", "inbox_priorities", "actions_taken"],
  "properties": {
    "summary": { "type": "string" },
    "notes_to_record": { "type": "array", "items": { "type": "string" } },
    "inbox_priorities": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["target_type", "target_id", "level", "reason"],
        "properties": {
          "target_type": { "type": "string", "enum": ["attention", "review"] },
          "target_id": { "type": "string" },
          "level": { "type": "string", "enum": ["critical", "high", "medium", "low"] },
          "reason": { "type": "string" }
        }
      }
    },
    "actions_taken": { "type": "array", "items": { "type": "string" } },
    "wake_parents": { "type": "array", "items": { "type": "string" } },
    "pause_workers": { "type": "array", "items": { "type": "string" } },
    "resume_workers": { "type": "array", "items": { "type": "string" } },
    "reorder_queue": { "type": "array", "items": { "type": "string" } },
    "start_issues": { "type": "array", "items": { "type": "string" } },
    "attention_request": {
      "type": ["object", "null"],
      "additionalProperties": false,
      "required": ["severity", "title", "question", "context", "options"],
      "properties": {
        "severity": { "type": "string", "enum": ["blocker", "approval", "decision"] },
        "title": { "type": "string" },
        "question": { "type": "string" },
        "context": { "type": "string" },
        "options": { "type": "array", "items": { "type": "string" } }
      }
    }
  }
}"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxPriorityDraft {
    pub target_type: String,
    pub target_id: String,
    pub level: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeartbeatDecisionOutput {
    pub summary: String,
    #[serde(default)]
    pub notes_to_record: Vec<String>,
    #[serde(default)]
    pub inbox_priorities: Vec<InboxPriorityDraft>,
    #[serde(default)]
    pub actions_taken: Vec<String>,
    #[serde(default)]
    pub wake_parents: Vec<String>,
    #[serde(default)]
    pub pause_workers: Vec<String>,
    #[serde(default)]
    pub resume_workers: Vec<String>,
    #[serde(default)]
    pub reorder_queue: Vec<String>,
    #[serde(default)]
    pub start_issues: Vec<String>,
    #[serde(default)]
    pub attention_request: Option<AttentionPayload>,
}

/// Runs a CLI whose stdout is Claude Code `stream-json`: Claude Code itself, or Grok Build.
/// Manages spawned child processes and streams structured events back via mpsc.
pub struct ClaudeCodeRunner {
    backend: AgentBackend,
    binary: String,
    sandbox: AgentSandbox,
    tx: mpsc::Sender<RunnerEvent>,
    rx: Mutex<mpsc::Receiver<RunnerEvent>>,
    children: Arc<Mutex<HashMap<SessionId, Arc<Mutex<Child>>>>>,
}

impl ClaudeCodeRunner {
    pub fn new(binary: impl Into<String>) -> Self {
        Self::with_backend(AgentBackend::ClaudeCode, binary)
    }

    /// Grok Build's `streaming-messages-json` output has the same shape as `stream-json`.
    pub fn grok_build(binary: impl Into<String>) -> Self {
        Self::with_backend(AgentBackend::GrokBuild, binary)
    }

    /// Wrap every launch with the sandbox tool selected in `sandbox_config`.
    pub fn sandboxed(mut self, sandbox_config: SandboxConfig) -> Self {
        self.sandbox = AgentSandbox::new(sandbox_config);
        self
    }

    fn with_backend(backend: AgentBackend, binary: impl Into<String>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            backend,
            binary: binary.into(),
            sandbox: AgentSandbox::default(),
            tx,
            rx: Mutex::new(rx),
            children: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

/// Builds the CLI invocation for `backend`.
pub fn build_command(backend: AgentBackend, binary: &str, spec: &AgentLaunchSpec) -> Command {
    match backend {
        AgentBackend::GrokBuild => grok_build_command(binary, spec),
        // Antigravity and Codex have their own runners and never reach this runner.
        AgentBackend::ClaudeCode
        | AgentBackend::Antigravity
        | AgentBackend::Codex
        | AgentBackend::Simulated => claude_code_command(binary, spec),
    }
}

fn claude_code_command(binary: &str, spec: &AgentLaunchSpec) -> Command {
    let skill = spec.skill.as_deref().and_then(normalize_skill_name);
    let effective_prompt = match (skill.as_deref(), &spec.resume_session_id) {
        (Some(name), None) => format_claude_skill_prompt(&spec.prompt, name),
        _ => spec.prompt.clone(),
    };

    let mut cmd = Command::new(binary);
    cmd.current_dir(&spec.working_dir)
        .arg("-p")
        .arg(&effective_prompt)
        .arg("--output-format")
        .arg("stream-json")
        .arg("--verbose")
        .arg("--model")
        .arg(&spec.model);

    if spec.one_shot {
        cmd.arg("--restricted");
        if let Some(schema) = &spec.json_schema {
            cmd.arg("--json-schema").arg(schema);
        }
    } else {
        cmd.arg("--permission-mode").arg(&spec.permission_mode);
    }

    if let Some(tools) = &spec.builtin_tools {
        if skill.is_some() && !tools.split(',').any(|t| t.trim() == "Skill") {
            let expanded = if tools.trim().is_empty() {
                "Skill".to_string()
            } else {
                format!("{tools},Skill")
            };
            cmd.arg("--tools").arg(expanded);
        } else {
            cmd.arg("--tools").arg(tools);
        }
    }

    if let Some(mcp_json) = &spec.mcp_config_json {
        cmd.arg("--mcp-config")
            .arg(mcp_json)
            .arg("--strict-mcp-config");
    }

    let mut allowed_tools = spec.allowed_tools.clone();
    if skill.is_some() && !allowed_tools.iter().any(|t| t == "Skill") {
        allowed_tools.push("Skill".into());
    }
    if !allowed_tools.is_empty() {
        cmd.arg("--allowedTools").arg(allowed_tools.join(","));
    }

    if let Some(prompts) = &spec.permission_prompts {
        cmd.arg("--permission-prompts").arg(prompts);
    }

    for dir in &spec.add_dirs {
        cmd.arg("--add-dir").arg(dir);
    }

    if let Some(sys) = &spec.append_system_prompt {
        cmd.arg("--append-system-prompt").arg(sys);
    }

    if let Some(resume_id) = &spec.resume_session_id {
        cmd.arg("--resume").arg(resume_id);
    }

    if let Some(effort) = &spec.effort {
        let trimmed = effort.trim();
        if !trimmed.is_empty() {
            cmd.arg("--effort").arg(trimmed);
        }
    }

    if let Some(budget) = spec.max_budget_usd
        && budget.is_finite()
        && budget > 0.0
    {
        cmd.arg("--max-budget-usd").arg(format!("{budget:.2}"));
    }

    cmd
}

impl AgentRunner for ClaudeCodeRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<RunnerHandle> {
        let inner = build_command(self.backend, &self.binary, spec);
        let program = inner.get_program().to_string_lossy().into_owned();
        let args = inner
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let mut cmd = self.sandbox.command(&program, args, spec);

        let mut child = cmd.spawn().with_context(|| {
            format!(
                "Failed to spawn `{}` (sandbox: {}) in {}",
                program,
                self.sandbox.name(),
                spec.working_dir
            )
        })?;

        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let child_arc = Arc::new(Mutex::new(child));
        {
            let mut map = self.children.lock().unwrap();
            map.insert(spec.session_id.clone(), Arc::clone(&child_arc));
        }

        let session_id = spec.session_id.clone();
        let backend_label = self.backend.label();
        let required_mcp_servers = if self.backend == AgentBackend::GrokBuild {
            HashSet::new()
        } else {
            spec.configured_mcp_servers()
        };
        let tx = self.tx.clone();
        let children_map = Arc::clone(&self.children);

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

        // Stream stdout JSON lines & emit RunnerEvents
        thread::spawn(move || {
            let mut final_text = String::new();
            let mut structured_output: Option<Value> = None;
            let mut emitted_usage = TokenUsage::default();

            if let Some(out_stream) = stdout {
                let reader = BufReader::new(out_stream);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(json) = serde_json::from_str::<Value>(trimmed) {
                        handle_stream_json_line_with_mcp(
                            &session_id,
                            &json,
                            &tx,
                            &mut final_text,
                            &mut structured_output,
                            &mut emitted_usage,
                            &required_mcp_servers,
                        );
                    } else {
                        let _ = tx.send(RunnerEvent::Log {
                            session_id: session_id.clone(),
                            level: LogLevel::Info,
                            message: truncate_line(trimmed, 160),
                        });
                    }
                }
            }

            let exit_ok = {
                let mut guard = child_arc.lock().unwrap();
                guard.wait().is_ok_and(|s| s.success())
            };

            {
                let mut map = children_map.lock().unwrap();
                map.remove(&session_id);
            }

            if let Some(handle) = stderr_thread {
                let _ = handle.join();
            }

            let error = if exit_ok {
                None
            } else {
                let err_msg = stderr_lines.lock().unwrap().join(" | ");
                Some(if err_msg.is_empty() {
                    format!("{backend_label} process exited with non-zero status")
                } else {
                    truncate_line(&err_msg, 240)
                })
            };

            let _ = tx.send(RunnerEvent::Finished {
                session_id,
                success: exit_ok,
                final_text,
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
        let child = {
            let mut map = self.children.lock().unwrap();
            map.remove(session_id)
        };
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

pub fn handle_stream_json_line(
    session_id: &SessionId,
    json: &Value,
    tx: &mpsc::Sender<RunnerEvent>,
    final_text: &mut String,
    structured_output: &mut Option<Value>,
) {
    let mut emitted_usage = TokenUsage::default();
    handle_stream_json_line_with_usage(
        session_id,
        json,
        tx,
        final_text,
        structured_output,
        &mut emitted_usage,
    );
}

pub fn handle_stream_json_line_with_usage(
    session_id: &SessionId,
    json: &Value,
    tx: &mpsc::Sender<RunnerEvent>,
    final_text: &mut String,
    structured_output: &mut Option<Value>,
    emitted_usage: &mut TokenUsage,
) {
    let required_mcp_servers = HashSet::new();
    handle_stream_json_line_with_mcp(
        session_id,
        json,
        tx,
        final_text,
        structured_output,
        emitted_usage,
        &required_mcp_servers,
    );
}

pub fn handle_stream_json_line_with_mcp(
    session_id: &SessionId,
    json: &Value,
    tx: &mpsc::Sender<RunnerEvent>,
    final_text: &mut String,
    structured_output: &mut Option<Value>,
    emitted_usage: &mut TokenUsage,
    required_mcp_servers: &HashSet<String>,
) {
    if let Some(ext_id) = json.get("session_id").and_then(Value::as_str) {
        let _ = tx.send(RunnerEvent::SessionBound {
            session_id: session_id.clone(),
            external_session_id: ext_id.to_string(),
        });
    }

    let msg_type = json.get("type").and_then(Value::as_str).unwrap_or("");
    match msg_type {
        "system" => {
            if json.get("subtype").and_then(Value::as_str) == Some("init") {
                let model = json
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("claude");
                let _ = tx.send(RunnerEvent::Log {
                    session_id: session_id.clone(),
                    level: LogLevel::Info,
                    message: format!("Agent session initialized ({model})"),
                });
                if let Some(servers) = json.get("mcp_servers").and_then(Value::as_array) {
                    for srv in servers {
                        let name = srv.get("name").and_then(Value::as_str).unwrap_or("mcp");
                        if !required_mcp_servers.contains(name) {
                            continue;
                        }
                        let status = srv
                            .get("status")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown");
                        if status != "connected" {
                            let _ = tx.send(RunnerEvent::Log {
                                session_id: session_id.clone(),
                                level: LogLevel::Warn,
                                message: format!(
                                    "MCP server `{name}` failed to connect ({status})"
                                ),
                            });
                        }
                    }
                }
            }
        }
        "assistant" => {
            if let Some(usage_json) = json.get("message").and_then(|m| m.get("usage")) {
                let usage = parse_usage_object(usage_json, 0.0);
                let total = usage.total_tokens();
                if total > 0 {
                    emitted_usage.add_assign(&usage);
                    let _ = tx.send(RunnerEvent::Tokens {
                        session_id: session_id.clone(),
                        tokens_used: total,
                        usage,
                    });
                }
            }
            if let Some(contents) = json
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array)
            {
                for item in contents {
                    let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                    if kind == "tool_use" {
                        let name = item.get("name").and_then(Value::as_str).unwrap_or("Tool");
                        let input = item.get("input");
                        let summary = summarize_tool_input(name, input);
                        let _ = tx.send(RunnerEvent::Log {
                            session_id: session_id.clone(),
                            level: LogLevel::Tool,
                            message: summary,
                        });
                        if let Some(todos) = extract_todo_items(name, input) {
                            let _ = tx.send(RunnerEvent::TodoUpdated {
                                session_id: session_id.clone(),
                                todos,
                            });
                        }
                        if let Some(pct) = extract_todo_progress_pct(name, input) {
                            let _ = tx.send(RunnerEvent::Progress {
                                session_id: session_id.clone(),
                                progress_pct: pct,
                            });
                        }
                    } else if kind == "text"
                        && let Some(text) = item.get("text").and_then(Value::as_str)
                    {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            if !final_text.is_empty() {
                                final_text.push('\n');
                            }
                            final_text.push_str(trimmed);
                            let first_line = trimmed.lines().next().unwrap_or(trimmed);
                            let summary = truncate_line(first_line, 140);
                            let _ = tx.send(RunnerEvent::Log {
                                session_id: session_id.clone(),
                                level: LogLevel::Info,
                                message: summary.clone(),
                            });
                            if !first_line.starts_with("<<<") && !first_line.starts_with("```") {
                                let _ = tx.send(RunnerEvent::Summary {
                                    session_id: session_id.clone(),
                                    text: summary,
                                });
                            }
                        }
                    }
                }
            }
        }
        "result" => {
            if let Some(res_text) = json.get("result").and_then(Value::as_str)
                && !res_text.trim().is_empty()
            {
                *final_text = res_text.to_string();
            }
            if let Some(so) = json.get("structured_output")
                && !so.is_null()
            {
                *structured_output = Some(so.clone());
            }
            if let Some(usage_json) = json.get("usage") {
                let cost_usd = json
                    .get("total_cost_usd")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let total_usage = parse_usage_object(usage_json, cost_usd);
                let delta = TokenUsage {
                    input_tokens: total_usage
                        .input_tokens
                        .saturating_sub(emitted_usage.input_tokens),
                    output_tokens: total_usage
                        .output_tokens
                        .saturating_sub(emitted_usage.output_tokens),
                    cache_creation_input_tokens: total_usage
                        .cache_creation_input_tokens
                        .saturating_sub(emitted_usage.cache_creation_input_tokens),
                    cache_read_input_tokens: total_usage
                        .cache_read_input_tokens
                        .saturating_sub(emitted_usage.cache_read_input_tokens),
                    cost_usd: (total_usage.cost_usd - emitted_usage.cost_usd).max(0.0),
                };
                emitted_usage.add_assign(&delta);
                let total = delta.total_tokens();
                if total > 0 || delta.cost_usd > 0.0 {
                    let _ = tx.send(RunnerEvent::Tokens {
                        session_id: session_id.clone(),
                        tokens_used: total,
                        usage: delta,
                    });
                }
            }
        }
        _ => {}
    }
}

fn parse_usage_object(usage_json: &Value, cost_usd: f64) -> TokenUsage {
    TokenUsage {
        input_tokens: usage_json
            .get("input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        output_tokens: usage_json
            .get("output_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_creation_input_tokens: usage_json
            .get("cache_creation_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cache_read_input_tokens: usage_json
            .get("cache_read_input_tokens")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        cost_usd,
    }
}

fn extract_todo_items(name: &str, input: Option<&Value>) -> Option<Vec<crate::model::TodoItem>> {
    if name != "TodoWrite" {
        return None;
    }
    let todos = input?.get("todos")?.as_array()?;
    let items: Vec<crate::model::TodoItem> = todos
        .iter()
        .filter_map(|t| {
            let content = t.get("content")?.as_str()?.trim();
            if content.is_empty() {
                return None;
            }
            let status = match t.get("status").and_then(Value::as_str) {
                Some("completed") => crate::model::TodoStatus::Completed,
                Some("in_progress") => crate::model::TodoStatus::InProgress,
                _ => crate::model::TodoStatus::Pending,
            };
            let active_form = t
                .get("activeForm")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            Some(crate::model::TodoItem {
                content: content.to_string(),
                status,
                active_form,
            })
        })
        .collect();
    if items.is_empty() { None } else { Some(items) }
}

fn extract_todo_progress_pct(name: &str, input: Option<&Value>) -> Option<u8> {
    if name != "TodoWrite" {
        return None;
    }
    let todos = input?.get("todos")?.as_array()?;
    let total = todos.len();
    if total == 0 {
        return None;
    }
    let completed = todos
        .iter()
        .filter(|t| t.get("status").and_then(Value::as_str) == Some("completed"))
        .count();
    let in_progress = todos
        .iter()
        .filter(|t| t.get("status").and_then(Value::as_str) == Some("in_progress"))
        .count();
    // Give half credit for in-progress items so progress visibly moves as work starts.
    let weighted = completed * 2 + in_progress;
    let pct = ((weighted * 95) / (total * 2)).clamp(5, 95) as u8;
    Some(pct)
}

/// Extract a worker-emitted human attention block from its final output text.
pub fn extract_attention_payload(text: &str) -> Option<AttentionPayload> {
    let start = text.find(ATTENTION_START_MARKER)? + ATTENTION_START_MARKER.len();
    let rest = &text[start..];
    let end = rest.find(ATTENTION_END_MARKER)?;
    let raw_json = rest[..end].trim();
    serde_json::from_str(raw_json).ok()
}

fn summarize_tool_input(name: &str, input: Option<&Value>) -> String {
    let display_name = name.strip_prefix("mcp__kura__").unwrap_or(name);
    let Some(obj) = input.and_then(Value::as_object) else {
        return display_name.to_string();
    };
    if display_name == "TodoWrite"
        && let Some(todos) = obj.get("todos").and_then(Value::as_array)
        && !todos.is_empty()
    {
        let completed = todos
            .iter()
            .filter(|t| t.get("status").and_then(Value::as_str) == Some("completed"))
            .count();
        let active = todos
            .iter()
            .find(|t| t.get("status").and_then(Value::as_str) == Some("in_progress"))
            .and_then(|t| {
                t.get("activeForm")
                    .or_else(|| t.get("content"))
                    .and_then(Value::as_str)
            })
            .or_else(|| {
                todos
                    .iter()
                    .find(|t| t.get("status").and_then(Value::as_str) == Some("pending"))
                    .and_then(|t| t.get("content").and_then(Value::as_str))
            });
        return match active {
            Some(label) => format!(
                "Todo ({completed}/{}): {}",
                todos.len(),
                truncate_line(label, 70)
            ),
            None => format!("Todo ({completed}/{})", todos.len()),
        };
    }
    if let Some(issue_key) = obj.get("issue_key").and_then(Value::as_str) {
        return format!("{display_name} ({issue_key})");
    }
    if let Some(title) = obj.get("title").and_then(Value::as_str) {
        return format!("{display_name}: {}", truncate_line(title, 70));
    }
    if display_name == "Bash"
        && let Some(desc) = obj
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return format!("{display_name}: {}", truncate_line(desc, 80));
    }
    if matches!(display_name, "Agent" | "Task")
        && let Some(desc) = obj
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return format!("{display_name}: {}", truncate_line(desc, 80));
    }
    if let Some(pattern) = obj.get("pattern").and_then(Value::as_str) {
        if let Some(path) = obj.get("path").and_then(Value::as_str) {
            return format!("{display_name} `{pattern}` in {path}");
        }
        return format!("{display_name} `{pattern}`");
    }
    // Grok Build names the path argument `path`
    if let Some(path) = obj
        .get("file_path")
        .or_else(|| obj.get("path"))
        .and_then(Value::as_str)
    {
        return format!("{display_name} {path}");
    }
    if let Some(cmd) = obj.get("command").and_then(Value::as_str) {
        return format!("{display_name}: {}", truncate_line(cmd, 90));
    }
    if let Some(query) = obj.get("query").and_then(Value::as_str) {
        return format!("{display_name}: {}", truncate_line(query, 80));
    }
    if let Some(url) = obj.get("url").and_then(Value::as_str) {
        return format!("{display_name} {}", truncate_line(url, 80));
    }
    display_name.to_string()
}

pub(crate) fn truncate_line(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_stream_json_and_attention_marker() {
        let (tx, rx) = mpsc::channel();
        let sid = SessionId("s-1".into());
        let mut final_text = String::new();
        let mut structured = None;

        let init_json: Value = serde_json::from_str(
            r#"{"type":"system","subtype":"init","session_id":"ext-abc","model":"claude-opus-4-6"}"#,
        )
        .unwrap();
        handle_stream_json_line(&sid, &init_json, &tx, &mut final_text, &mut structured);

        let assistant_json: Value = serde_json::from_str(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","input":{"file_path":"src/main.rs"}}]}}"#,
        )
        .unwrap();
        handle_stream_json_line(&sid, &assistant_json, &tx, &mut final_text, &mut structured);

        let result_json: Value = serde_json::from_str(
            r#"{"type":"result","result":"Need choice\n<<<KURA_ATTENTION_JSON>>>{\"severity\":\"decision\",\"title\":\"API\",\"question\":\"REST or gRPC?\",\"context\":\"Both work\",\"options\":[\"REST\",\"gRPC\"]}<<<END_KURA_ATTENTION_JSON>>>","total_cost_usd":0.1234,"usage":{"input_tokens":1200,"output_tokens":300,"cache_creation_input_tokens":4000,"cache_read_input_tokens":10000}}"#,
        )
        .unwrap();
        handle_stream_json_line(&sid, &result_json, &tx, &mut final_text, &mut structured);

        let events: Vec<_> = rx.try_iter().collect();
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::SessionBound { external_session_id, .. } if external_session_id == "ext-abc"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::Tokens {
                tokens_used: 15_500,
                usage,
                ..
            } if usage.input_tokens == 1200
                && usage.output_tokens == 300
                && usage.cache_creation_input_tokens == 4000
                && usage.cache_read_input_tokens == 10000
                && (usage.cost_usd - 0.1234).abs() < 1e-6
        )));

        let att = extract_attention_payload(&final_text).unwrap();
        assert_eq!(att.severity, "decision");
        assert_eq!(att.options, vec!["REST", "gRPC"]);
    }

    /// A sandbox tool such as nono supervises the agent as a child process, so killing only the
    /// spawned pid would leave the agent running.
    #[test]
    fn stop_kills_the_whole_process_tree() {
        use crate::model::{IssueId, RepoId, SessionRole};
        use std::os::unix::fs::PermissionsExt;
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!("kura-runner-stop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("fake-claude");
        std::fs::write(
            &fake,
            "#!/bin/sh\nsleep 300 &\necho $! > grandchild.pid\nwait\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let runner = ClaudeCodeRunner::new(fake.to_string_lossy());
        let sid = SessionId("s-stop".into());
        runner
            .launch(&AgentLaunchSpec {
                session_id: sid.clone(),
                issue_id: IssueId("i".into()),
                repo_id: RepoId("r".into()),
                role: SessionRole::SubWorker,
                working_dir: dir.to_string_lossy().into_owned(),
                repo_dir: dir.to_string_lossy().into_owned(),
                prompt: "p".into(),
                append_system_prompt: None,
                model: "m".into(),
                permission_mode: "acceptEdits".into(),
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
            })
            .unwrap();

        let pid_file = dir.join("grandchild.pid");
        let deadline = Instant::now() + Duration::from_secs(5);
        let grandchild: i32 = loop {
            if let Ok(raw) = std::fs::read_to_string(&pid_file)
                && let Ok(pid) = raw.trim().parse()
            {
                break pid;
            }
            assert!(Instant::now() < deadline, "fake agent did not start");
            thread::sleep(Duration::from_millis(20));
        };

        runner.stop(&sid).unwrap();

        let alive = |pid: i32| unsafe { libc::kill(pid, 0) } == 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive(grandchild) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        let survived = alive(grandchild);
        if survived {
            unsafe { libc::kill(grandchild, libc::SIGKILL) };
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!survived, "grandchild {grandchild} survived stop()");
    }

    #[test]
    fn builds_command_for_selected_backend() {
        use crate::model::{AgentBackend, IssueId, RepoId, SessionRole};
        let spec = AgentLaunchSpec {
            session_id: SessionId("s-1".into()),
            issue_id: IssueId("i-1".into()),
            repo_id: RepoId("r-1".into()),
            role: SessionRole::SubWorker,
            working_dir: "/tmp".into(),
            repo_dir: "/tmp".into(),
            prompt: "hi".into(),
            append_system_prompt: None,
            model: "m".into(),
            permission_mode: "acceptEdits".into(),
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
        };
        let output_format = |backend| {
            let cmd = build_command(backend, "bin", &spec);
            let args: Vec<_> = cmd
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            let i = args.iter().position(|a| a == "--output-format").unwrap();
            args[i + 1].clone()
        };
        assert_eq!(output_format(AgentBackend::ClaudeCode), "stream-json");
        assert_eq!(
            output_format(AgentBackend::GrokBuild),
            "streaming-messages-json"
        );
    }

    #[test]
    fn parses_grok_build_streaming_messages_json() {
        let (tx, rx) = mpsc::channel();
        let sid = SessionId("s-1".into());
        let mut final_text = String::new();
        let mut structured = None;

        for line in [
            r#"{"type":"system","subtype":"init","session_id":"grok-abc","apiKeySource":"oauth","model":"grok-4.7","cwd":"/repo","permissionMode":"default","tools":["read_file"]}"#,
            r#"{"type":"assistant","message":{"id":"msg_0","type":"message","role":"assistant","model":"grok-4.7","content":[{"type":"text","text":"Let me read the file."},{"type":"tool_use","id":"call_1","name":"read_file","input":{"path":"src/main.rs"}}],"stop_reason":"tool_use"},"parent_tool_use_id":null,"session_id":"grok-abc"}"#,
            r#"{"type":"result","subtype":"success","is_error":false,"num_turns":2,"result":"Done","stop_reason":"end_turn","structured_output":{"all_done":true},"usage":{"input_tokens":812,"output_tokens":210,"cache_read_input_tokens":100,"cache_creation_input_tokens":0},"session_id":"grok-abc"}"#,
        ] {
            let json: Value = serde_json::from_str(line).unwrap();
            handle_stream_json_line(&sid, &json, &tx, &mut final_text, &mut structured);
        }

        let events: Vec<_> = rx.try_iter().collect();
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::SessionBound { external_session_id, .. } if external_session_id == "grok-abc"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::Log { level: LogLevel::Tool, message, .. } if message == "read_file src/main.rs"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::Tokens {
                tokens_used: 1122,
                ..
            }
        )));
        assert_eq!(final_text, "Done");
        assert_eq!(structured, Some(serde_json::json!({"all_done": true})));
    }

    #[test]
    fn todo_write_emits_progress_and_readable_summary() {
        let (tx, rx) = mpsc::channel();
        let sid = SessionId("s-todo".into());
        let mut final_text = String::new();
        let mut structured = None;
        let mut emitted = TokenUsage::default();

        let json: Value = serde_json::from_str(
            r#"{
                "type": "assistant",
                "message": {
                    "content": [{
                        "type": "tool_use",
                        "name": "TodoWrite",
                        "input": {
                            "todos": [
                                {"content": "Inspect code", "status": "completed"},
                                {"content": "Add live tail", "status": "in_progress", "activeForm": "Adding live tail"},
                                {"content": "Run tests", "status": "pending"}
                            ]
                        }
                    }]
                }
            }"#,
        )
        .unwrap();
        handle_stream_json_line_with_usage(
            &sid,
            &json,
            &tx,
            &mut final_text,
            &mut structured,
            &mut emitted,
        );

        let events: Vec<_> = rx.try_iter().collect();
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::Log { level: LogLevel::Tool, message, .. }
                if message == "Todo (1/3): Adding live tail"
        )));
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::Progress { progress_pct, .. } if *progress_pct == 47
        )));
    }

    #[test]
    fn assistant_usage_streams_live_without_double_counting_result() {
        let (tx, rx) = mpsc::channel();
        let sid = SessionId("s-tok".into());
        let mut final_text = String::new();
        let mut structured = None;
        let mut emitted = TokenUsage::default();

        let turn1: Value = serde_json::from_str(
            r#"{
                "type": "assistant",
                "message": {
                    "usage": {"input_tokens": 100, "output_tokens": 50, "cache_read_input_tokens": 200},
                    "content": [{"type": "tool_use", "name": "Bash", "input": {"command": "cargo test", "description": "Run workspace tests"}}]
                }
            }"#,
        )
        .unwrap();
        let result: Value = serde_json::from_str(
            r#"{
                "type": "result",
                "result": "Done",
                "total_cost_usd": 0.12,
                "usage": {"input_tokens": 120, "output_tokens": 80, "cache_read_input_tokens": 200}
            }"#,
        )
        .unwrap();

        handle_stream_json_line_with_usage(
            &sid,
            &turn1,
            &tx,
            &mut final_text,
            &mut structured,
            &mut emitted,
        );
        handle_stream_json_line_with_usage(
            &sid,
            &result,
            &tx,
            &mut final_text,
            &mut structured,
            &mut emitted,
        );

        let events: Vec<_> = rx.try_iter().collect();
        assert!(events.iter().any(|e| matches!(
            e,
            RunnerEvent::Log { level: LogLevel::Tool, message, .. } if message == "Bash: Run workspace tests"
        )));
        let total_tokens: u64 = events
            .iter()
            .filter_map(|e| match e {
                RunnerEvent::Tokens { tokens_used, .. } => Some(*tokens_used),
                _ => None,
            })
            .sum();
        assert_eq!(total_tokens, 400);
        assert!((emitted.cost_usd - 0.12).abs() < 1e-9);
    }

    #[test]
    fn launch_captures_stderr_on_immediate_nonzero_exit() {
        use crate::model::{IssueId, RepoId, SessionRole};
        use std::os::unix::fs::PermissionsExt;
        use std::time::{Duration, Instant};

        let dir = std::env::temp_dir().join(format!(
            "kura-claude-stderr-join-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("fake-claude-fail");
        std::fs::write(
            &fake,
            "#!/bin/sh\necho 'nono: profile \"missing\" not found' >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

        let runner = ClaudeCodeRunner::new(fake.to_string_lossy());
        for i in 0..5 {
            let sid = SessionId(format!("s-stderr-{i}"));
            runner
                .launch(&AgentLaunchSpec {
                    session_id: sid.clone(),
                    issue_id: IssueId("i".into()),
                    repo_id: RepoId("r".into()),
                    role: SessionRole::SubWorker,
                    working_dir: dir.to_string_lossy().into_owned(),
                    repo_dir: dir.to_string_lossy().into_owned(),
                    prompt: "p".into(),
                    append_system_prompt: None,
                    model: "m".into(),
                    permission_mode: "acceptEdits".into(),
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
                })
                .unwrap();

            let deadline = Instant::now() + Duration::from_secs(5);
            let finished = loop {
                if let Some(ev) = runner.drain_events().into_iter().find(
                    |e| matches!(e, RunnerEvent::Finished { session_id, .. } if session_id == &sid),
                ) {
                    break ev;
                }
                assert!(Instant::now() < deadline, "fake claude did not finish");
                thread::sleep(Duration::from_millis(10));
            };

            match finished {
                RunnerEvent::Finished { success, error, .. } => {
                    assert!(!success);
                    let err = error.expect("expected stderr error message");
                    assert!(
                        err.contains("profile \"missing\" not found"),
                        "iteration {i}: expected stderr content in error, got: {err}"
                    );
                }
                other => panic!("unexpected event: {other:?}"),
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn claude_command_invokes_skill_and_enables_skill_tool() {
        use crate::model::{AgentBackend, IssueId, RepoId, SessionRole};

        let make_spec =
            |one_shot: bool, resume: Option<&str>, skill: Option<&str>| AgentLaunchSpec {
                session_id: SessionId("s-skill".into()),
                issue_id: IssueId("i-1".into()),
                repo_id: RepoId("r-1".into()),
                role: if one_shot {
                    SessionRole::Reviewer
                } else {
                    SessionRole::SubWorker
                },
                working_dir: "/tmp".into(),
                repo_dir: "/tmp".into(),
                prompt: "Implement ENG-1".into(),
                append_system_prompt: None,
                model: "opus".into(),
                permission_mode: "acceptEdits".into(),
                one_shot,
                json_schema: None,
                resume_session_id: resume.map(str::to_string),
                mcp_config_json: None,
                builtin_tools: one_shot.then(|| "Read,Grep,Glob".into()),
                allowed_tools: if one_shot {
                    vec!["Read".into(), "Grep".into(), "Glob".into()]
                } else {
                    vec![]
                },
                add_dirs: vec![],
                permission_prompts: None,
                effort: None,
                max_budget_usd: None,
                skill: skill.map(str::to_string),
            };

        let args_of = |spec: &AgentLaunchSpec| -> Vec<String> {
            build_command(AgentBackend::ClaudeCode, "claude", spec)
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };

        // Fresh worker: slash-command prefix + Skill auto-allowed
        let worker_args = args_of(&make_spec(false, None, Some("/repo-dev")));
        let p_idx = worker_args.iter().position(|a| a == "-p").unwrap();
        assert_eq!(worker_args[p_idx + 1], "/repo-dev Implement ENG-1");
        let allow_idx = worker_args
            .iter()
            .position(|a| a == "--allowedTools")
            .unwrap();
        assert_eq!(worker_args[allow_idx + 1], "Skill");

        // Resumed worker: does NOT re-prefix slash command
        let resumed_args = args_of(&make_spec(false, Some("ext-1"), Some("repo-dev")));
        let p_idx = resumed_args.iter().position(|a| a == "-p").unwrap();
        assert_eq!(resumed_args[p_idx + 1], "Implement ENG-1");

        // Restricted one-shot review: appends Skill to --tools and --allowedTools
        let review_args = args_of(&make_spec(true, None, Some("repo-review")));
        let p_idx = review_args.iter().position(|a| a == "-p").unwrap();
        assert_eq!(review_args[p_idx + 1], "/repo-review Implement ENG-1");
        let tools_idx = review_args.iter().position(|a| a == "--tools").unwrap();
        assert_eq!(review_args[tools_idx + 1], "Read,Grep,Glob,Skill");
        let allow_idx = review_args
            .iter()
            .position(|a| a == "--allowedTools")
            .unwrap();
        assert_eq!(review_args[allow_idx + 1], "Read,Grep,Glob,Skill");
    }

    #[test]
    fn init_only_warns_for_required_mcp_servers() {
        let init_json: Value = serde_json::from_str(
            r#"{
                "type": "system",
                "subtype": "init",
                "session_id": "ext-mcp",
                "model": "claude-opus-4-6",
                "mcp_servers": [
                    {"name": "bytebase-prod", "status": "failed"},
                    {"name": "slack", "status": "needs-auth"},
                    {"name": "kura", "status": "failed"}
                ]
            }"#,
        )
        .unwrap();

        // Worker/reviewer with no kura-configured MCP servers: no MCP warnings at all.
        let (tx, rx) = mpsc::channel();
        let sid = SessionId("s-worker-mcp".into());
        let mut final_text = String::new();
        let mut structured = None;
        let mut emitted = TokenUsage::default();
        handle_stream_json_line_with_mcp(
            &sid,
            &init_json,
            &tx,
            &mut final_text,
            &mut structured,
            &mut emitted,
            &HashSet::new(),
        );
        let worker_warns: Vec<_> = rx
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
        assert!(
            worker_warns.is_empty(),
            "ambient MCP failures should not warn on workers: {worker_warns:?}"
        );

        // Parent/Supervisor with `kura` configured: warn ONLY for `kura`, not ambient servers.
        let (tx, rx) = mpsc::channel();
        let required = HashSet::from(["kura".to_string()]);
        handle_stream_json_line_with_mcp(
            &sid,
            &init_json,
            &tx,
            &mut final_text,
            &mut structured,
            &mut emitted,
            &required,
        );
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
            vec!["MCP server `kura` failed to connect (failed)"]
        );

        // When required `kura` IS connected and ambient server fails: no warning.
        let connected_json: Value = serde_json::from_str(
            r#"{
                "type": "system",
                "subtype": "init",
                "model": "claude-opus-4-6",
                "mcp_servers": [
                    {"name": "bytebase-prod", "status": "failed"},
                    {"name": "kura", "status": "connected"}
                ]
            }"#,
        )
        .unwrap();
        let (tx, rx) = mpsc::channel();
        handle_stream_json_line_with_mcp(
            &sid,
            &connected_json,
            &tx,
            &mut final_text,
            &mut structured,
            &mut emitted,
            &required,
        );
        assert!(!rx.try_iter().any(|e| matches!(
            e,
            RunnerEvent::Log {
                level: LogLevel::Warn,
                ..
            }
        )));
    }

    #[test]
    fn configured_mcp_servers_reads_mcp_config_and_allowed_tools() {
        use crate::model::{IssueId, RepoId, SessionRole};

        let spec = AgentLaunchSpec {
            session_id: SessionId("s-cfg".into()),
            issue_id: IssueId("i-1".into()),
            repo_id: RepoId("r-1".into()),
            role: SessionRole::ParentOrchestrator,
            working_dir: "/tmp".into(),
            repo_dir: "/tmp".into(),
            prompt: "p".into(),
            append_system_prompt: None,
            model: "opus".into(),
            permission_mode: "acceptEdits".into(),
            one_shot: true,
            json_schema: None,
            resume_session_id: None,
            mcp_config_json: Some(
                r#"{"mcpServers":{"kura":{"command":"/usr/bin/kura","args":["mcp"]}}}"#.into(),
            ),
            builtin_tools: None,
            allowed_tools: vec![
                "Read".into(),
                "mcp__kura__*".into(),
                "mcp__linear__list_issues".into(),
            ],
            add_dirs: vec![],
            permission_prompts: None,
            effort: None,
            max_budget_usd: None,
            skill: None,
        };

        assert_eq!(
            spec.configured_mcp_servers(),
            HashSet::from(["kura".to_string(), "linear".to_string()])
        );
    }
}
