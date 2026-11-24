use crate::ipc::IpcClient;
use crate::model::IssueId;
use anyhow::Result;
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

const DEFAULT_PROTOCOL_VERSION: &str = "2024-11-05";

/// Tool catalog exposed to the Parent Orchestrator via `kura mcp`.
pub fn mcp_tool_definitions() -> Value {
    json!([
        {
            "name": "kura_get_context",
            "description": "Get the full current state of this Parent Issue: parent metadata, handoff memo (summary, plan, decisions, recent messages), all sub-issues with statuses/branches/PRs, latest worker session statuses, pending attention requests, and configured repositories.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "kura_get_worker_logs",
            "description": "Read recent log entries, session status, token usage, branch, and worktree path for a sub-issue's worker (or the parent itself if it has no sub-issues).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) belonging to this parent."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of most recent log lines to return (default 50, max 200)."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_get_issue_diff",
            "description": "Inspect the git commits, changed file statistics, uncommitted status, and unified diff for a sub-issue's worktree.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) belonging to this parent."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_dispatch_worker",
            "description": "Launch a Sub Worker in an isolated git worktree for a sub-issue (or for this parent itself if it has no sub-issues). When max_concurrent_workers workers are already running, the dispatch is queued (`queued: true`) and kura starts it automatically, first in first out, when a slot frees up.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) to dispatch."
                    },
                    "instructions": {
                        "type": "string",
                        "description": "Optional additional instructions or context to include in the worker prompt."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_message_worker",
            "description": "Send a message or additional instructions to a worker. Automatically wakes/resumes the worker via `claude --resume` if it is paused, completed, failed, or waiting for human input; interrupts and resumes with the new message if currently running; or launches it if not started yet.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) whose worker should receive the message."
                    },
                    "message": {
                        "type": "string",
                        "description": "Message or instructions to deliver to the worker."
                    }
                },
                "required": ["issue_key", "message"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_pause_worker",
            "description": "Pause a currently running worker session for a sub-issue.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) whose running worker should be paused."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_resume_worker",
            "description": "Resume a paused worker session for a sub-issue, optionally with an extra message.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) whose paused worker should be resumed."
                    },
                    "message": {
                        "type": "string",
                        "description": "Optional message/instructions to pass when resuming."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_request_changes",
            "description": "Send review feedback to a sub-issue in review and resume its worker to address the feedback.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) to request changes on."
                    },
                    "feedback": {
                        "type": "string",
                        "description": "Concrete review feedback for the worker."
                    }
                },
                "required": ["issue_key", "feedback"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_discard_worktree",
            "description": "Discard a sub-issue's git worktree and branch and reset its status to Ready. Optionally stops an active worker first.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) whose worktree should be discarded."
                    },
                    "force_stop": {
                        "type": "boolean",
                        "description": "If true, stop any active worker before discarding the worktree (default false)."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_create_pr",
            "description": "Create a GitHub Pull Request (or push latest commits to an existing PR) for a sub-issue.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) to create/update a PR for."
                    },
                    "draft": {
                        "type": "boolean",
                        "description": "Create as a draft PR (default true)."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_approve_issue",
            "description": "Approve and merge a reviewed sub-issue (GitHub PR or local branch) and clean up its worktree.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) to approve and merge."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_linear_get_issue",
            "description": "Fetch live details from Linear for this parent issue or one of its sub-issues, including full description, priority, workflow state, available team workflow states, available labels, assignee, and recent comments.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-100 or CORE-101). Defaults to this parent issue if omitted."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "kura_linear_create_sub_issue",
            "description": "Create a new Linear sub-issue under this parent issue and immediately register it in kura so it can be dispatched right away.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "Title of the new sub-issue."
                    },
                    "description": {
                        "type": "string",
                        "description": "Markdown description with implementation details and acceptance criteria."
                    },
                    "priority": {
                        "type": "integer",
                        "description": "Linear priority: 0 (No priority), 1 (Urgent), 2 (High), 3 (Medium), 4 (Low)."
                    },
                    "state_name": {
                        "type": "string",
                        "description": "Workflow state name (e.g. 'Todo', 'In Progress', 'Backlog') or state type."
                    },
                    "labels": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Linear label names to attach."
                    },
                    "repo_id": {
                        "type": "string",
                        "description": "Optional kura repository ID (from kura_get_context). If that repo defines a linear_label, it is automatically attached for routing."
                    }
                },
                "required": ["title"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_linear_update_issue",
            "description": "Update this parent issue or one of its sub-issues in Linear (title, description, workflow state, priority, labels) and immediately sync the updates into kura.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-100 or CORE-101) to update. Defaults to this parent issue if omitted."
                    },
                    "title": { "type": "string" },
                    "description": { "type": "string" },
                    "priority": {
                        "type": "integer",
                        "description": "Linear priority: 0 (No priority), 1 (Urgent), 2 (High), 3 (Medium), 4 (Low)."
                    },
                    "state_name": {
                        "type": "string",
                        "description": "Workflow state name (e.g. 'Todo', 'In Progress', 'In Review', 'Done', 'Canceled') or state type."
                    },
                    "labels": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Replace all labels with these label names."
                    },
                    "add_labels": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Add these label names without removing existing ones (ignored if `labels` is also set)."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "kura_linear_add_comment",
            "description": "Post a markdown comment on this parent issue or one of its sub-issues in Linear.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-100 or CORE-101). Defaults to this parent issue if omitted."
                    },
                    "body": {
                        "type": "string",
                        "description": "Markdown comment body."
                    }
                },
                "required": ["body"],
                "additionalProperties": false
            }
        }
    ])
}

/// Tool catalog exposed to the top-level Supervisor heartbeat agent via `kura mcp --supervisor`.
pub fn supervisor_mcp_tool_definitions() -> Value {
    json!([
        {
            "name": "kura_supervisor_overview",
            "description": "Get a global overview of the entire kura system across all repositories: all parent issues with state/summary/progress, all workers with status/elapsed time/tokens/queue order, pending attention requests, issues pending review with merge conflict status, worker capacity, recent system events, and previous heartbeat notes.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_get_worker_logs",
            "description": "Read recent log entries, session status, token usage, branch, and worktree path for any issue's worker across all repositories.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) or issue ID across any configured repository."
                    },
                    "limit": {
                        "type": "integer",
                        "description": "Maximum number of most recent log lines to return (default 50, max 200)."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_get_issue_diff",
            "description": "Inspect the git commits, changed file statistics, uncommitted status, merge conflicts, and unified diff for any issue's worktree across all repositories.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) or issue ID across any configured repository."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_wake_parent",
            "description": "Wake a Parent Orchestrator (one-shot) for any parent issue with a concrete reason.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Parent issue key (e.g. CORE-100) or issue ID."
                    },
                    "reason": {
                        "type": "string",
                        "description": "Concrete reason for waking the parent orchestrator."
                    }
                },
                "required": ["issue_key", "reason"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_message_parent",
            "description": "Send a message or instruction to a Parent Orchestrator and wake it (or queue if currently awake).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Parent issue key (e.g. CORE-100) or issue ID."
                    },
                    "message": {
                        "type": "string",
                        "description": "Message or instruction to deliver to the parent orchestrator."
                    }
                },
                "required": ["issue_key", "message"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_pause_worker",
            "description": "Pause a currently running worker session for any issue.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) or issue ID whose running worker should be paused."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_resume_worker",
            "description": "Resume a paused worker session for any issue, optionally with an extra message.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. CORE-101) or issue ID whose paused worker should be resumed."
                    },
                    "message": {
                        "type": "string",
                        "description": "Optional message/instructions to pass when resuming."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_reorder_queue",
            "description": "Reorder queued worker sessions by priority. Unlisted queued workers keep their relative order after the listed ones.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_keys": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Ordered list of issue keys (or IDs) to place at the front of the worker queue."
                    }
                },
                "required": ["issue_keys"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_dismiss_attention",
            "description": "Dismiss a stale or superseded pending attention request by its attention ID.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "attention_id": {
                        "type": "string",
                        "description": "Attention ID (e.g. att-1) to dismiss."
                    }
                },
                "required": ["attention_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_create_parent_issue",
            "description": "Create a new top-level Linear parent issue (no parentId) and immediately register it in kura so it can be tracked or started.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": {
                        "type": "string",
                        "description": "Title of the new parent issue."
                    },
                    "description": {
                        "type": "string",
                        "description": "Markdown description with background, goals, and acceptance criteria."
                    },
                    "repo_id": {
                        "type": "string",
                        "description": "Optional kura repository ID (from kura_supervisor_overview). Resolves the target Linear workspace, default team, and repo linear_label automatically. Defaults to the first configured repository if omitted."
                    },
                    "team_key": {
                        "type": "string",
                        "description": "Optional Linear team key (e.g. 'ENG', 'SIX'). Defaults to the target repository's configured linear_team."
                    },
                    "team_id": {
                        "type": "string",
                        "description": "Optional Linear team UUID. Takes precedence over team_key when provided."
                    },
                    "priority": {
                        "type": "integer",
                        "description": "Linear priority: 0 (No priority), 1 (Urgent), 2 (High), 3 (Medium), 4 (Low)."
                    },
                    "state_name": {
                        "type": "string",
                        "description": "Workflow state name (e.g. 'Backlog', 'Todo', 'In Progress') or state type."
                    },
                    "labels": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Linear label names to attach."
                    }
                },
                "required": ["title"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_update_parent_status",
            "description": "Update a parent issue's workflow state in Linear and immediately sync kura's internal state. Rejects transitions to completed/canceled states (e.g. Done, Canceled) when the parent or any of its sub-issues has an active worker.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Parent issue key (e.g. CORE-100) or issue ID."
                    },
                    "state_name": {
                        "type": "string",
                        "description": "Workflow state name (e.g. 'Backlog', 'Todo', 'In Progress', 'In Review', 'Done', 'Canceled') or state type."
                    }
                },
                "required": ["issue_key", "state_name"],
                "additionalProperties": false
            }
        },
        {
            "name": "kura_supervisor_start_issue",
            "description": "Start a Ready (Todo) parent or sub-issue when `[heartbeat].auto_start_todo` is enabled and a worker slot is available. Enforces engine guardrails (auto_start_todo enabled, available worker slot, non-archived Ready status, and no active or queued worker).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "issue_key": {
                        "type": "string",
                        "description": "Issue key (e.g. SIX-83) or issue ID of a Ready (Todo) parent or sub-issue to start."
                    },
                    "reason": {
                        "type": "string",
                        "description": "Optional reason why this issue was selected to start."
                    }
                },
                "required": ["issue_key"],
                "additionalProperties": false
            }
        }
    ])
}

/// Strip the Linux `/proc/self/exe` `" (deleted)"` suffix appended by the kernel
/// when a running daemon binary is replaced on disk (e.g. by `cargo build` or an upgrade).
pub fn sanitize_exe_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_suffix(" (deleted)") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

/// Resolve the executable path to invoke `kura mcp`, tolerating in-place binary replacement
/// while the daemon is running.
pub fn resolve_current_exe_for_mcp() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let sanitized = sanitize_exe_path(&exe);
        if sanitized.exists() {
            return sanitized;
        }
        if exe.exists() {
            return exe;
        }
        return sanitized;
    }
    if let Some(arg0) = std::env::args_os().next() {
        let p = PathBuf::from(arg0);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from("kura")
}

/// Build the JSON payload passed to `claude --mcp-config`.
pub fn build_parent_mcp_config_json(
    exe_path: &Path,
    parent_issue_id: &IssueId,
    socket_path: &Path,
) -> String {
    let exe = sanitize_exe_path(exe_path);
    json!({
        "mcpServers": {
            "kura": {
                "command": exe.to_string_lossy(),
                "args": [
                    "mcp",
                    "--parent-issue",
                    parent_issue_id.0,
                    "--socket",
                    socket_path.to_string_lossy()
                ]
            }
        }
    })
    .to_string()
}

/// Build the JSON payload passed to `claude --mcp-config` for the global Supervisor heartbeat agent.
pub fn build_supervisor_mcp_config_json(exe_path: &Path, socket_path: &Path) -> String {
    let exe = sanitize_exe_path(exe_path);
    json!({
        "mcpServers": {
            "kura": {
                "command": exe.to_string_lossy(),
                "args": [
                    "mcp",
                    "--supervisor",
                    "--socket",
                    socket_path.to_string_lossy()
                ]
            }
        }
    })
    .to_string()
}

/// Run the stdio JSON-RPC 2.0 MCP server bridging tool calls to the resident kura daemon.
pub fn run_mcp_server(parent_issue_id: IssueId, socket_path: &Path) -> Result<()> {
    let client = IpcClient::new(socket_path);
    run_stdio_mcp_loop(mcp_tool_definitions(), |tool, args| {
        client.mcp_call(&parent_issue_id, tool, args)
    })
}

/// Run the stdio JSON-RPC 2.0 MCP server for the top-level Supervisor heartbeat agent.
pub fn run_supervisor_mcp_server(socket_path: &Path) -> Result<()> {
    let client = IpcClient::new(socket_path);
    run_stdio_mcp_loop(supervisor_mcp_tool_definitions(), |tool, args| {
        client.supervisor_mcp_call(tool, args)
    })
}

fn run_stdio_mcp_loop<F>(tools: Value, mut call_tool: F) -> Result<()>
where
    F: FnMut(&str, Value) -> Result<Value>,
{
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line_res in stdin.lock().lines() {
        let line = match line_res {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {
                        "code": -32700,
                        "message": format!("Parse error: {e}")
                    }
                });
                writeln!(out, "{err_resp}")?;
                out.flush()?;
                continue;
            }
        };

        if let Some(resp) = handle_jsonrpc_message_with_tools(&msg, &tools, &mut call_tool) {
            writeln!(out, "{resp}")?;
            out.flush()?;
        }
    }
    Ok(())
}

/// Pure JSON-RPC 2.0 MCP message handler for Parent Orchestrator (unit-testable without stdio/sockets).
pub fn handle_jsonrpc_message<F>(msg: &Value, call_tool: F) -> Option<Value>
where
    F: FnMut(&str, Value) -> Result<Value>,
{
    let tools = mcp_tool_definitions();
    handle_jsonrpc_message_with_tools(msg, &tools, call_tool)
}

/// Pure JSON-RPC 2.0 MCP message handler for Supervisor heartbeat agent (unit-testable without stdio/sockets).
pub fn handle_supervisor_jsonrpc_message<F>(msg: &Value, call_tool: F) -> Option<Value>
where
    F: FnMut(&str, Value) -> Result<Value>,
{
    let tools = supervisor_mcp_tool_definitions();
    handle_jsonrpc_message_with_tools(msg, &tools, call_tool)
}

fn handle_jsonrpc_message_with_tools<F>(
    msg: &Value,
    tools: &Value,
    mut call_tool: F,
) -> Option<Value>
where
    F: FnMut(&str, Value) -> Result<Value>,
{
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");

    // Notifications (no id) must not produce a response.
    let req_id = id?;

    match method {
        "initialize" => {
            let client_version = msg
                .get("params")
                .and_then(|p| p.get("protocolVersion"))
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_PROTOCOL_VERSION);
            Some(json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": client_version,
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "kura",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }))
        }
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {}
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "tools": tools
            }
        })),
        "tools/call" => {
            let params = msg.get("params");
            let Some(name) = params.and_then(|p| p.get("name")).and_then(Value::as_str) else {
                return Some(json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {
                        "code": -32602,
                        "message": "Missing params.name for tools/call"
                    }
                }));
            };
            let arguments = params
                .and_then(|p| p.get("arguments"))
                .cloned()
                .unwrap_or_else(|| json!({}));

            match call_tool(name, arguments) {
                Ok(result) => {
                    let text = serde_json::to_string_pretty(&result)
                        .unwrap_or_else(|_| result.to_string());
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        }
                    }))
                }
                Err(err) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "content": [{ "type": "text", "text": format!("Error: {err:#}") }],
                        "isError": true
                    }
                })),
            }
        }
        other => Some(json!({
            "jsonrpc": "2.0",
            "id": req_id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {other}")
            }
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;

    #[test]
    fn handles_initialize_list_call_and_notifications() {
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        });
        let init_resp = handle_jsonrpc_message(&init_req, |_, _| Ok(json!({}))).unwrap();
        assert_eq!(init_resp["id"], 1);
        assert_eq!(init_resp["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "kura");

        let notif = json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        });
        assert!(handle_jsonrpc_message(&notif, |_, _| Ok(json!({}))).is_none());

        let list_req = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
        let list_resp = handle_jsonrpc_message(&list_req, |_, _| Ok(json!({}))).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert!(tools.len() >= 15);
        assert!(tools.iter().any(|t| t["name"] == "kura_message_worker"));
        assert!(
            tools
                .iter()
                .any(|t| t["name"] == "kura_linear_create_sub_issue")
        );

        let call_req = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "kura_get_context",
                "arguments": {}
            }
        });
        let call_resp =
            handle_jsonrpc_message(&call_req, |name, _| Ok(json!({ "called": name }))).unwrap();
        assert_eq!(call_resp["result"]["isError"], false);
        assert!(
            call_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("kura_get_context")
        );

        let err_resp = handle_jsonrpc_message(&call_req, |_, _| bail!("scope denied")).unwrap();
        assert_eq!(err_resp["result"]["isError"], true);
        assert!(
            err_resp["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("scope denied")
        );
    }

    #[test]
    fn strips_linux_deleted_suffix_from_mcp_command_path() {
        let deleted = Path::new("/home/user/kura/target/debug/kura (deleted)");
        assert_eq!(
            sanitize_exe_path(deleted),
            PathBuf::from("/home/user/kura/target/debug/kura")
        );

        let cfg = build_parent_mcp_config_json(
            deleted,
            &IssueId("p-1".into()),
            Path::new("/tmp/kura.sock"),
        );
        let parsed: Value = serde_json::from_str(&cfg).unwrap();
        assert_eq!(
            parsed["mcpServers"]["kura"]["command"],
            "/home/user/kura/target/debug/kura"
        );
    }

    #[test]
    fn builds_supervisor_mcp_config_and_lists_supervisor_tools() {
        let cfg = build_supervisor_mcp_config_json(
            Path::new("/usr/local/bin/kura (deleted)"),
            Path::new("/tmp/kura.sock"),
        );
        let parsed: Value = serde_json::from_str(&cfg).unwrap();
        assert_eq!(
            parsed["mcpServers"]["kura"]["command"],
            "/usr/local/bin/kura"
        );
        assert_eq!(
            parsed["mcpServers"]["kura"]["args"],
            json!(["mcp", "--supervisor", "--socket", "/tmp/kura.sock"])
        );

        let list_req = json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/list" });
        let list_resp = handle_supervisor_jsonrpc_message(&list_req, |_, _| Ok(json!({}))).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 12);
        for expected in [
            "kura_supervisor_overview",
            "kura_supervisor_get_worker_logs",
            "kura_supervisor_get_issue_diff",
            "kura_supervisor_wake_parent",
            "kura_supervisor_message_parent",
            "kura_supervisor_pause_worker",
            "kura_supervisor_resume_worker",
            "kura_supervisor_reorder_queue",
            "kura_supervisor_dismiss_attention",
            "kura_supervisor_create_parent_issue",
            "kura_supervisor_update_parent_status",
            "kura_supervisor_start_issue",
        ] {
            assert!(
                tools.iter().any(|t| t["name"] == expected),
                "missing supervisor tool {expected}"
            );
        }
    }
}
