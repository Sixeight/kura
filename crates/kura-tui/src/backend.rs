use anyhow::Result;
use kura_core::{
    Command, IPC_PROTOCOL_VERSION, IpcClient, IssueDiff, IssueId, KuraEngine, StateSnapshot,
};

/// Abstracts whether `kura-tui` talks to an in-process engine (`--demo` / tests)
/// or to the resident background `kura` daemon over a Unix Domain Socket (live mode).
pub enum KuraBackend {
    Local(Box<KuraEngine>),
    Daemon {
        client: IpcClient,
        cached_state: Box<StateSnapshot>,
        is_syncing: bool,
        daemon_pid: u32,
        protocol_version: u32,
        disconnected: bool,
    },
}

impl KuraBackend {
    pub fn local(engine: KuraEngine) -> Self {
        Self::Local(Box::new(engine))
    }

    pub fn connect_daemon(client: IpcClient) -> Result<Self> {
        let status = client.fetch_status()?;
        Ok(Self::Daemon {
            client,
            cached_state: Box::new(status.state),
            is_syncing: status.is_syncing,
            daemon_pid: status.pid,
            protocol_version: status.protocol_version,
            disconnected: false,
        })
    }

    pub fn state(&self) -> &StateSnapshot {
        match self {
            Self::Local(engine) => engine.state(),
            Self::Daemon { cached_state, .. } => cached_state.as_ref(),
        }
    }

    pub fn is_demo(&self) -> bool {
        match self {
            Self::Local(engine) => engine.is_demo(),
            Self::Daemon { .. } => false,
        }
    }

    pub fn is_syncing(&self) -> bool {
        match self {
            Self::Local(engine) => engine.is_syncing(),
            Self::Daemon { is_syncing, .. } => *is_syncing,
        }
    }

    pub fn daemon_pid(&self) -> Option<u32> {
        match self {
            Self::Local(_) => None,
            Self::Daemon { daemon_pid, .. } => Some(*daemon_pid),
        }
    }

    pub fn is_disconnected(&self) -> bool {
        matches!(
            self,
            Self::Daemon {
                disconnected: true,
                ..
            }
        )
    }

    pub fn is_outdated_daemon(&self) -> bool {
        matches!(
            self,
            Self::Daemon {
                protocol_version,
                disconnected: false,
                ..
            } if *protocol_version != IPC_PROTOCOL_VERSION
        )
    }

    pub fn fetch_issue_diff(&self, issue_id: &IssueId) -> Result<IssueDiff> {
        match self {
            Self::Local(engine) => engine.get_issue_diff(issue_id),
            Self::Daemon { client, .. } => client.fetch_issue_diff(issue_id),
        }
    }

    pub fn dispatch(&mut self, cmd: Command) -> Result<()> {
        match self {
            Self::Local(engine) => engine.dispatch(cmd),
            Self::Daemon {
                client,
                cached_state,
                is_syncing,
                daemon_pid,
                protocol_version,
                disconnected,
            } => {
                client.dispatch(cmd)?;
                if let Ok(status) = client.fetch_status() {
                    **cached_state = status.state;
                    *is_syncing = status.is_syncing;
                    *daemon_pid = status.pid;
                    *protocol_version = status.protocol_version;
                    *disconnected = false;
                }
                Ok(())
            }
        }
    }

    pub fn poll_tick(&mut self) {
        match self {
            Self::Local(engine) => {
                let _ = engine.dispatch(Command::Tick);
            }
            Self::Daemon {
                client,
                cached_state,
                is_syncing,
                daemon_pid,
                protocol_version,
                disconnected,
            } => match client.fetch_status() {
                Ok(status) => {
                    **cached_state = status.state;
                    *is_syncing = status.is_syncing;
                    *daemon_pid = status.pid;
                    *protocol_version = status.protocol_version;
                    *disconnected = false;
                }
                Err(_) => {
                    *disconnected = true;
                }
            },
        }
    }
}
