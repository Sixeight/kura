use crate::command::Command;
use crate::linear_status::LinearIssueStates;
use crate::model::{IssueDiff, IssueId, StateSnapshot};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Bumped whenever `Command` / `IpcRequest` / `IpcResponse` gains breaking or new variants
/// so a newly built CLI/TUI can detect an older resident daemon.
pub const IPC_PROTOCOL_VERSION: u32 = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    GetStatus,
    GetStatusIfChanged {
        since_version: u64,
    },
    GetIssueDiff {
        issue_id: IssueId,
    },
    GetLinearStates {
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
        #[serde(default)]
        state_version: u64,
    },
    StatusUnchanged {
        tick_count: u64,
        is_syncing: bool,
        pid: u32,
        #[serde(default)]
        protocol_version: u32,
        #[serde(default)]
        config_path: Option<String>,
        #[serde(default)]
        state_version: u64,
    },
    IssueDiff(Box<IssueDiff>),
    LinearStates(Box<LinearIssueStates>),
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
    pub state_version: u64,
}

#[derive(Debug, Clone)]
pub enum DaemonStatusPoll {
    Changed(Box<DaemonStatus>),
    Unchanged {
        tick_count: u64,
        is_syncing: bool,
        pid: u32,
        protocol_version: u32,
        config_path: Option<String>,
        state_version: u64,
    },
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
                state_version,
            } => Ok(DaemonStatus {
                state: *state,
                is_syncing,
                pid,
                protocol_version,
                config_path,
                state_version,
            }),
            IpcResponse::Error(msg) => bail!("Daemon error: {msg}"),
            other => bail!("Unexpected daemon response: {other:?}"),
        }
    }

    /// Poll daemon status, skipping full `StateSnapshot` transfer when `state_version` matches
    /// `since_version`. Falls back to `fetch_status()` when talking to an older daemon.
    pub fn fetch_status_if_changed(&self, since_version: u64) -> Result<DaemonStatusPoll> {
        if since_version == 0 {
            return Ok(DaemonStatusPoll::Changed(Box::new(self.fetch_status()?)));
        }
        match self.send(&IpcRequest::GetStatusIfChanged { since_version })? {
            IpcResponse::Status {
                state,
                is_syncing,
                pid,
                protocol_version,
                config_path,
                state_version,
            } => Ok(DaemonStatusPoll::Changed(Box::new(DaemonStatus {
                state: *state,
                is_syncing,
                pid,
                protocol_version,
                config_path,
                state_version,
            }))),
            IpcResponse::StatusUnchanged {
                tick_count,
                is_syncing,
                pid,
                protocol_version,
                config_path,
                state_version,
            } => Ok(DaemonStatusPoll::Unchanged {
                tick_count,
                is_syncing,
                pid,
                protocol_version,
                config_path,
                state_version,
            }),
            IpcResponse::Error(msg) if msg.contains("Malformed IPC request") => {
                Ok(DaemonStatusPoll::Changed(Box::new(self.fetch_status()?)))
            }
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

    pub fn fetch_linear_states(&self, issue_id: &IssueId) -> Result<LinearIssueStates> {
        match self.send_with_timeout(
            &IpcRequest::GetLinearStates {
                issue_id: issue_id.clone(),
            },
            Duration::from_secs(15),
        )? {
            IpcResponse::LinearStates(states) => Ok(*states),
            IpcResponse::Error(msg) => {
                if msg.contains("unknown variant") || msg.contains("Malformed IPC request") {
                    bail!(
                        "Running kura daemon is outdated and does not support Linear status fetching. Run `kura daemon restart` (or `--force` if workers are active) to upgrade."
                    );
                }
                bail!("{msg}")
            }
            other => bail!("Unexpected daemon response: {other:?}"),
        }
    }

    pub fn dispatch(&self, cmd: Command) -> Result<()> {
        self.dispatch_with_timeout(cmd, Duration::from_secs(5))
    }

    pub fn dispatch_with_timeout(&self, cmd: Command, timeout: Duration) -> Result<()> {
        match self.send_with_timeout(&IpcRequest::Dispatch(cmd), timeout)? {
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
