use crate::command::Command;
use crate::model::{IssueDiff, IssueId, StateSnapshot};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Bumped whenever `Command` / `IpcRequest` / `IpcResponse` gains breaking or new variants
/// so a newly built CLI/TUI can detect an older resident daemon.
pub const IPC_PROTOCOL_VERSION: u32 = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    GetStatus,
    GetIssueDiff {
        issue_id: IssueId,
    },
    Dispatch(Command),
    McpCall {
        parent_issue_id: IssueId,
        tool: String,
        #[serde(default)]
        arguments: serde_json::Value,
    },
    SupervisorMcpCall {
        tool: String,
        #[serde(default)]
        arguments: serde_json::Value,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcResponse {
    Status {
        state: Box<StateSnapshot>,
        is_syncing: bool,
        pid: u32,
        #[serde(default)]
        protocol_version: u32,
        #[serde(default)]
        config_path: Option<String>,
    },
    IssueDiff(Box<IssueDiff>),
    McpResult(serde_json::Value),
    Ok,
    Error(String),
}

#[derive(Debug, Clone)]
pub struct DaemonStatus {
    pub state: StateSnapshot,
    pub is_syncing: bool,
    pub pid: u32,
    pub protocol_version: u32,
    pub config_path: Option<String>,
}

/// Thin IPC client connecting UI layers (TUI, CLI, future Web UI) to the resident `kura` daemon.
#[derive(Debug, Clone)]
pub struct IpcClient {
    socket_path: PathBuf,
}

impl IpcClient {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn ping(&self) -> bool {
        self.fetch_status().is_ok()
    }

    pub fn fetch_status(&self) -> Result<DaemonStatus> {
        match self.send(&IpcRequest::GetStatus)? {
            IpcResponse::Status {
                state,
                is_syncing,
                pid,
                protocol_version,
                config_path,
            } => Ok(DaemonStatus {
                state: *state,
                is_syncing,
                pid,
                protocol_version,
                config_path,
            }),
            IpcResponse::Error(msg) => bail!("Daemon error: {msg}"),
            other => bail!("Unexpected daemon response: {other:?}"),
        }
    }

    pub fn fetch_issue_diff(&self, issue_id: &IssueId) -> Result<IssueDiff> {
        match self.send(&IpcRequest::GetIssueDiff {
            issue_id: issue_id.clone(),
        })? {
            IpcResponse::IssueDiff(diff) => Ok(*diff),
            IpcResponse::Error(msg) => bail!("{msg}"),
            other => bail!("Unexpected daemon response: {other:?}"),
        }
    }

    pub fn dispatch(&self, cmd: Command) -> Result<()> {
        match self.send(&IpcRequest::Dispatch(cmd))? {
            IpcResponse::Ok => Ok(()),
            IpcResponse::Error(msg) => {
                if msg.contains("unknown variant") {
                    bail!(
                        "Running kura daemon is outdated and does not support this command. Run `kura daemon restart` (or `--force` if workers are active) to upgrade."
                    );
                }
                bail!("{msg}")
            }
            other => bail!("Unexpected daemon response: {other:?}"),
        }
    }

    pub fn mcp_call(
        &self,
        parent_issue_id: &IssueId,
        tool: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value> {
        match self.send_with_timeout(
            &IpcRequest::McpCall {
                parent_issue_id: parent_issue_id.clone(),
                tool: tool.to_string(),
                arguments,
            },
            Duration::from_secs(30),
        )? {
            IpcResponse::McpResult(val) => Ok(val),
            IpcResponse::Error(msg) => bail!("{msg}"),
            other => bail!("Unexpected daemon response: {other:?}"),
        }
    }

    pub fn supervisor_mcp_call(
        &self,
        tool: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value> {
        match self.send_with_timeout(
            &IpcRequest::SupervisorMcpCall {
                tool: tool.to_string(),
                arguments,
            },
            Duration::from_secs(30),
        )? {
            IpcResponse::McpResult(val) => Ok(val),
            IpcResponse::Error(msg) => bail!("{msg}"),
            other => bail!("Unexpected daemon response: {other:?}"),
        }
    }

    pub fn shutdown(&self) -> Result<()> {
        match self.send(&IpcRequest::Shutdown)? {
            IpcResponse::Ok => Ok(()),
            IpcResponse::Error(msg) => bail!("{msg}"),
            other => bail!("Unexpected daemon response: {other:?}"),
        }
    }

    fn send(&self, req: &IpcRequest) -> Result<IpcResponse> {
        self.send_with_timeout(req, Duration::from_secs(5))
    }

    fn send_with_timeout(&self, req: &IpcRequest, timeout: Duration) -> Result<IpcResponse> {
        let mut stream = UnixStream::connect(&self.socket_path).with_context(|| {
            format!(
                "Failed to connect to kura daemon socket at {}",
                self.socket_path.display()
            )
        })?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;

        let mut encoded = serde_json::to_string(req)?;
        encoded.push('\n');
        stream.write_all(encoded.as_bytes())?;
        stream.flush()?;

        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        if line.trim().is_empty() {
            bail!("Empty response from kura daemon");
        }
        let resp: IpcResponse =
            serde_json::from_str(&line).context("Invalid JSON response from kura daemon")?;
        Ok(resp)
    }
}
