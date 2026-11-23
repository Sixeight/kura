use crate::model::{LogLevel, SessionId, TokenUsage};
use crate::runner::{AgentLaunchSpec, AgentRunner, RunnerEvent, RunnerHandle};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParentDecisionOutput {
    pub summary: String,
    pub plan: Vec<String>,
    pub decisions_to_record: Vec<String>,
    pub dispatch_sub_keys: Vec<String>,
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

/// Real Claude Code CLI runner (`claude -p ... --output-format stream-json --verbose`).
/// Manages spawned child processes and streams structured events back via mpsc.
pub struct ClaudeCodeRunner {
    binary: String,
    tx: mpsc::Sender<RunnerEvent>,
    rx: Mutex<mpsc::Receiver<RunnerEvent>>,
    children: Arc<Mutex<HashMap<SessionId, Arc<Mutex<Child>>>>>,
}

impl ClaudeCodeRunner {
    pub fn new(binary: impl Into<String>) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            binary: binary.into(),
            tx,
            rx: Mutex::new(rx),
            children: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl AgentRunner for ClaudeCodeRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<RunnerHandle> {
        let mut cmd = Command::new(&self.binary);
        cmd.current_dir(&spec.working_dir)
            .arg("-p")
            .arg(&spec.prompt)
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
            cmd.arg("--tools").arg(tools);
        }

        if let Some(mcp_json) = &spec.mcp_config_json {
            cmd.arg("--mcp-config")
                .arg(mcp_json)
                .arg("--strict-mcp-config");
        }

        if !spec.allowed_tools.is_empty() {
            cmd.arg("--allowedTools").arg(spec.allowed_tools.join(","));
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

        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let mut child = cmd.spawn().with_context(|| {
            format!("Failed to spawn `{}` in {}", self.binary, spec.working_dir)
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
        let tx = self.tx.clone();
        let children_map = Arc::clone(&self.children);

        // Drain stderr in background so pipes never block
        let stderr_lines = Arc::new(Mutex::new(Vec::<String>::new()));
        if let Some(err_stream) = stderr {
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
            });
        }

        // Stream stdout JSON lines & emit RunnerEvents
        thread::spawn(move || {
            let mut final_text = String::new();
            let mut structured_output: Option<Value> = None;

            if let Some(out_stream) = stdout {
                let reader = BufReader::new(out_stream);
                for line in reader.lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if let Ok(json) = serde_json::from_str::<Value>(trimmed) {
                        handle_stream_json_line(
                            &session_id,
                            &json,
                            &tx,
                            &mut final_text,
                            &mut structured_output,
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

            let error = if exit_ok {
                None
            } else {
                let err_msg = stderr_lines.lock().unwrap().join(" | ");
                Some(if err_msg.is_empty() {
                    "Claude Code process exited with non-zero status".into()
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
            let mut guard = child_arc.lock().unwrap();
            let _ = guard.kill();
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
                    message: format!("Claude Code session initialized ({model})"),
                });
            }
        }
        "assistant" => {
            if let Some(contents) = json
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array)
            {
                for item in contents {
                    let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                    if kind == "tool_use" {
                        let name = item.get("name").and_then(Value::as_str).unwrap_or("Tool");
                        let summary = summarize_tool_input(name, item.get("input"));
                        let _ = tx.send(RunnerEvent::Log {
                            session_id: session_id.clone(),
                            level: LogLevel::Tool,
                            message: summary,
                        });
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
                            let _ = tx.send(RunnerEvent::Log {
                                session_id: session_id.clone(),
                                level: LogLevel::Info,
                                message: truncate_line(first_line, 140),
                            });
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
                let input = usage_json
                    .get("input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let output = usage_json
                    .get("output_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let cache_creation = usage_json
                    .get("cache_creation_input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let cache_read = usage_json
                    .get("cache_read_input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let cost_usd = json
                    .get("total_cost_usd")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let usage = TokenUsage {
                    input_tokens: input,
                    output_tokens: output,
                    cache_creation_input_tokens: cache_creation,
                    cache_read_input_tokens: cache_read,
                    cost_usd,
                };
                let total = usage.total_tokens();
                if total > 0 || cost_usd > 0.0 {
                    let _ = tx.send(RunnerEvent::Tokens {
                        session_id: session_id.clone(),
                        tokens_used: total,
                        usage,
                    });
                }
            }
        }
        _ => {}
    }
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
    if let Some(issue_key) = obj.get("issue_key").and_then(Value::as_str) {
        return format!("{display_name} ({issue_key})");
    }
    if let Some(title) = obj.get("title").and_then(Value::as_str) {
        return format!("{display_name}: {}", truncate_line(title, 70));
    }
    if let Some(path) = obj.get("file_path").and_then(Value::as_str) {
        return format!("{display_name} {path}");
    }
    if let Some(cmd) = obj.get("command").and_then(Value::as_str) {
        return format!("{display_name}: {}", truncate_line(cmd, 90));
    }
    if let Some(pattern) = obj.get("pattern").and_then(Value::as_str) {
        return format!("{display_name} `{pattern}`");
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
}
