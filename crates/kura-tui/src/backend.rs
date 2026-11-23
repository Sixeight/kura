use anyhow::Result;
use kura_core::{
    Command, DaemonStatusPoll, IPC_PROTOCOL_VERSION, IpcClient, IssueDiff, IssueId, KuraEngine,
    StateSnapshot,
};
use std::sync::mpsc;
use std::thread;

pub struct DaemonPoller {
    req_tx: mpsc::Sender<u64>,
    res_rx: mpsc::Receiver<Result<DaemonStatusPoll, ()>>,
    in_flight: bool,
}

impl DaemonPoller {
    fn spawn(client: IpcClient) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<u64>();
        let (res_tx, res_rx) = mpsc::channel::<Result<DaemonStatusPoll, ()>>();
        thread::spawn(move || {
            while let Ok(mut since_version) = req_rx.recv() {
                // Coalesce any back-to-back poll triggers to the latest version.
                while let Ok(newer) = req_rx.try_recv() {
                    since_version = newer;
                }
                let result = client
                    .fetch_status_if_changed(since_version)
                    .map_err(|_| ());
                if res_tx.send(result).is_err() {
                    break;
                }
            }
        });
        Self {
            req_tx,
            res_rx,
            in_flight: false,
        }
    }
}

/// Abstracts whether `kura-tui` talks to an in-process engine (`--demo` / tests)
/// or to the resident background `kura` daemon over a Unix Domain Socket (live mode).
pub enum KuraBackend {
    Local(Box<KuraEngine>),
    Daemon {
        client: IpcClient,
        poller: DaemonPoller,
        cached_state: Box<StateSnapshot>,
        state_version: u64,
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
        let poller = DaemonPoller::spawn(client.clone());
        Ok(Self::Daemon {
            client,
            poller,
            cached_state: Box::new(status.state),
            state_version: status.state_version,
            is_syncing: status.is_syncing,
            daemon_pid: status.pid,
            protocol_version: status.protocol_version,
            disconnected: false,
        })
    }

    pub fn ipc_client(&self) -> Option<IpcClient> {
        match self {
            Self::Local(_) => None,
            Self::Daemon { client, .. } => Some(client.clone()),
        }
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

    pub fn has_poll_in_flight(&self) -> bool {
        match self {
            Self::Local(_) => false,
            Self::Daemon { poller, .. } => poller.in_flight,
        }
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
                state_version,
                is_syncing,
                daemon_pid,
                protocol_version,
                disconnected,
                ..
            } => {
                client.dispatch(cmd)?;
                if let Ok(status) = client.fetch_status() {
                    **cached_state = status.state;
                    *state_version = status.state_version;
                    *is_syncing = status.is_syncing;
                    *daemon_pid = status.pid;
                    *protocol_version = status.protocol_version;
                    *disconnected = false;
                }
                Ok(())
            }
        }
    }

    /// Apply any completed background status polls without blocking the UI thread.
    /// Returns `true` if the visible state, syncing status, or connection state changed.
    pub fn drain_poll_results(&mut self) -> bool {
        let Self::Daemon {
            poller,
            cached_state,
            state_version,
            is_syncing,
            daemon_pid,
            protocol_version,
            disconnected,
            ..
        } = self
        else {
            return false;
        };

        let mut changed = false;
        while let Ok(res) = poller.res_rx.try_recv() {
            poller.in_flight = false;
            match res {
                Ok(DaemonStatusPoll::Changed(status)) => {
                    **cached_state = status.state;
                    *state_version = status.state_version;
                    *is_syncing = status.is_syncing;
                    *daemon_pid = status.pid;
                    *protocol_version = status.protocol_version;
                    *disconnected = false;
                    changed = true;
                }
                Ok(DaemonStatusPoll::Unchanged {
                    tick_count,
                    is_syncing: syncing,
                    pid,
                    protocol_version: proto,
                    state_version: ver,
                    ..
                }) => {
                    cached_state.tick_count = tick_count;
                    if *is_syncing != syncing || *disconnected || *daemon_pid != pid {
                        changed = true;
                    }
                    *state_version = ver;
                    *is_syncing = syncing;
                    *daemon_pid = pid;
                    *protocol_version = proto;
                    *disconnected = false;
                }
                Err(()) => {
                    if !*disconnected {
                        changed = true;
                    }
                    *disconnected = true;
                }
            }
        }
        changed
    }

    /// Trigger a non-blocking status poll (or advance local engine tick).
    /// Returns `true` if state changed synchronously.
    pub fn poll_tick(&mut self) -> bool {
        match self {
            Self::Local(engine) => {
                let before = engine.state_version();
                let _ = engine.dispatch(Command::Tick);
                engine.state_version() != before
            }
            Self::Daemon { .. } => {
                let changed = self.drain_poll_results();
                if let Self::Daemon {
                    poller,
                    state_version,
                    disconnected,
                    ..
                } = self
                    && !poller.in_flight
                {
                    let since = if *disconnected { 0 } else { *state_version };
                    if poller.req_tx.send(since).is_ok() {
                        poller.in_flight = true;
                    }
                }
                changed
            }
        }
    }
}
