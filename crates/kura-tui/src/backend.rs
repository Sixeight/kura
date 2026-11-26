use anyhow::Result;
use kura_core::{
    Command, DaemonStatusPoll, IPC_PROTOCOL_VERSION, IpcClient, IssueDiff, IssueId, KuraEngine,
    LinearIssueStates, StateSnapshot,
};
use std::sync::mpsc;
use std::thread;

pub struct DaemonPoller {
    req_tx: mpsc::Sender<(u64, u64)>,
    res_rx: mpsc::Receiver<(u64, Result<DaemonStatusPoll, ()>)>,
    in_flight: bool,
}

impl DaemonPoller {
    fn spawn(client: IpcClient) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<(u64, u64)>();
        let (res_tx, res_rx) = mpsc::channel::<(u64, Result<DaemonStatusPoll, ()>)>();
        thread::spawn(move || {
            while let Ok((mut since_version, mut epoch)) = req_rx.recv() {
                // Coalesce any back-to-back poll triggers to the latest version and epoch.
                while let Ok((newer_since, newer_epoch)) = req_rx.try_recv() {
                    since_version = newer_since;
                    epoch = newer_epoch;
                }
                let result = client
                    .fetch_status_if_changed(since_version)
                    .map_err(|_| ());
                if res_tx.send((epoch, result)).is_err() {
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
        /// Monotonic epoch bumped on synchronous `dispatch()` so pre-dispatch in-flight polls
        /// cannot overwrite newer state.
        poll_epoch: u64,
        cached_state: Box<StateSnapshot>,
        state_version: u64,
        is_syncing: bool,
        daemon_pid: u32,
        protocol_version: u32,
        disconnected: bool,
    },
}

#[cfg(test)]
pub type TestPollSender = mpsc::Sender<(u64, Result<DaemonStatusPoll, ()>)>;

impl KuraBackend {
    pub fn local(engine: KuraEngine) -> Self {
        Self::Local(Box::new(engine))
    }

    #[cfg(test)]
    pub fn test_daemon(snapshot: StateSnapshot) -> (Self, TestPollSender) {
        let (req_tx, _req_rx) = mpsc::channel();
        let (res_tx, res_rx) = mpsc::channel();
        let backend = Self::Daemon {
            client: IpcClient::new(std::path::PathBuf::from("/tmp/kura-test-unused.sock")),
            poller: DaemonPoller {
                req_tx,
                res_rx,
                in_flight: true,
            },
            poll_epoch: 1,
            cached_state: Box::new(snapshot),
            state_version: 1,
            is_syncing: false,
            daemon_pid: 1,
            protocol_version: IPC_PROTOCOL_VERSION,
            disconnected: false,
        };
        (backend, res_tx)
    }

    pub fn connect_daemon(client: IpcClient) -> Result<Self> {
        let status = client.fetch_status()?;
        let poller = DaemonPoller::spawn(client.clone());
        Ok(Self::Daemon {
            client,
            poller,
            poll_epoch: 0,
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

    pub fn fetch_linear_states(&self, issue_id: &IssueId) -> Result<LinearIssueStates> {
        match self {
            Self::Local(engine) => engine.get_linear_states(issue_id),
            Self::Daemon { client, .. } => client.fetch_linear_states(issue_id),
        }
    }

    pub fn dispatch(&mut self, cmd: Command) -> Result<()> {
        match self {
            Self::Local(engine) => engine.dispatch(cmd),
            Self::Daemon {
                client,
                poll_epoch,
                cached_state,
                state_version,
                is_syncing,
                daemon_pid,
                protocol_version,
                disconnected,
                ..
            } => {
                client.dispatch(cmd)?;
                *poll_epoch = poll_epoch.wrapping_add(1);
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
            poll_epoch,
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
        while let Ok((epoch, res)) = poller.res_rx.try_recv() {
            poller.in_flight = false;
            if epoch != *poll_epoch {
                continue;
            }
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
                    poll_epoch,
                    state_version,
                    disconnected,
                    ..
                } = self
                    && !poller.in_flight
                {
                    let since = if *disconnected { 0 } else { *state_version };
                    if poller.req_tx.send((since, *poll_epoch)).is_ok() {
                        poller.in_flight = true;
                    }
                }
                changed
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kura_core::DaemonStatus;

    #[test]
    fn stale_poll_results_from_older_epoch_are_discarded() {
        let (req_tx, _req_rx) = mpsc::channel();
        let (res_tx, res_rx) = mpsc::channel();
        let mut backend = KuraBackend::Daemon {
            client: IpcClient::new("/nonexistent-kura-test.sock"),
            poller: DaemonPoller {
                req_tx,
                res_rx,
                in_flight: true,
            },
            poll_epoch: 2,
            cached_state: Box::new(StateSnapshot {
                tick_count: 50,
                ..Default::default()
            }),
            state_version: 10,
            is_syncing: true,
            daemon_pid: 1234,
            protocol_version: IPC_PROTOCOL_VERSION,
            disconnected: false,
        };

        // Pre-dispatch Changed response from epoch 1 must be ignored.
        res_tx
            .send((
                1,
                Ok(DaemonStatusPoll::Changed(Box::new(DaemonStatus {
                    state: StateSnapshot {
                        tick_count: 12,
                        ..Default::default()
                    },
                    is_syncing: false,
                    pid: 1234,
                    protocol_version: IPC_PROTOCOL_VERSION,
                    config_path: None,
                    state_version: 4,
                }))),
            ))
            .unwrap();
        // Pre-dispatch Unchanged response from epoch 1 must also be ignored.
        res_tx
            .send((
                1,
                Ok(DaemonStatusPoll::Unchanged {
                    tick_count: 13,
                    is_syncing: false,
                    pid: 1234,
                    protocol_version: IPC_PROTOCOL_VERSION,
                    config_path: None,
                    state_version: 4,
                }),
            ))
            .unwrap();

        assert!(!backend.drain_poll_results());
        assert!(!backend.has_poll_in_flight());
        assert_eq!(backend.state().tick_count, 50);
        assert!(backend.is_syncing());

        // Fresh response matching poll_epoch 2 (including after a daemon restart with new PID) is applied.
        res_tx
            .send((
                2,
                Ok(DaemonStatusPoll::Changed(Box::new(DaemonStatus {
                    state: StateSnapshot {
                        tick_count: 1,
                        ..Default::default()
                    },
                    is_syncing: false,
                    pid: 5678,
                    protocol_version: IPC_PROTOCOL_VERSION,
                    config_path: None,
                    state_version: 2,
                }))),
            ))
            .unwrap();

        assert!(backend.drain_poll_results());
        assert_eq!(backend.state().tick_count, 1);
        assert!(!backend.is_syncing());
        assert_eq!(backend.daemon_pid(), Some(5678));
    }
}
