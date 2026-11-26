use crate::command::Command;
use crate::config::KuraConfig;
use crate::engine::{
    IssueDiffJob, KuraEngine, LinearStatesJob, PreparedIssueDiff, PreparedLinearStates,
};
use crate::ipc::{IPC_PROTOCOL_VERSION, IpcClient, IpcRequest, IpcResponse};
use anyhow::{Context, Result, bail};
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command as ProcessCommand, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

enum DaemonReply {
    Response(IpcResponse),
    CollectDiff(Box<IssueDiffJob>),
    FetchLinearStates(Box<LinearStatesJob>),
}

struct IncomingMessage {
    req: IpcRequest,
    reply_tx: mpsc::Sender<DaemonReply>,
}

/// Run the resident `kura` daemon in the current process, listening on `socket_path`.
/// Keeps Linear sync, stateless parent wakes, and Claude Code worker processes running
/// independently of any attached TUI/Web client.
pub fn run_daemon(config: KuraConfig, socket_path: &Path) -> Result<()> {
    let engine = KuraEngine::live(config)?;
    run_daemon_with_engine(engine, socket_path)
}

/// Run the resident `kura` daemon backed by `config_path` so edits to `config.toml`
/// are automatically hot-reloaded without restarting the daemon.
pub fn run_daemon_from_config_path(config_path: &Path, socket_path: &Path) -> Result<()> {
    let engine = KuraEngine::live_from_path(config_path)?;
    run_daemon_with_engine(engine, socket_path)
}

pub fn run_daemon_with_engine(mut engine: KuraEngine, socket_path: &Path) -> Result<()> {
    if let Some(parent) = socket_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    if socket_path.exists() {
        if IpcClient::new(socket_path).ping() {
            bail!(
                "kura daemon is already running at {}",
                socket_path.display()
            );
        }
        // Stale socket left over from a previous crash
        let _ = fs::remove_file(socket_path);
    }

    let listener = UnixListener::bind(socket_path)
        .with_context(|| format!("Failed to bind Unix socket at {}", socket_path.display()))?;

    let (msg_tx, msg_rx) = mpsc::channel::<IncomingMessage>();

    // Accept incoming IPC connections on a dedicated thread
    let accept_tx = msg_tx.clone();
    thread::spawn(move || {
        for stream_res in listener.incoming() {
            let Ok(stream) = stream_res else {
                continue;
            };
            let tx = accept_tx.clone();
            thread::spawn(move || handle_connection(stream, tx));
        }
    });

    let pid = std::process::id();
    let tick_interval = Duration::from_millis(250);
    let mut last_tick = Instant::now();

    loop {
        let wait = tick_interval
            .saturating_sub(last_tick.elapsed())
            .min(Duration::from_millis(50));

        match msg_rx.recv_timeout(wait) {
            Ok(incoming) => match incoming.req {
                IpcRequest::GetStatus => {
                    let resp = IpcResponse::Status {
                        state: Box::new(engine.state().clone()),
                        is_syncing: engine.is_syncing(),
                        pid,
                        protocol_version: IPC_PROTOCOL_VERSION,
                        config_path: engine
                            .config_path()
                            .map(|p| p.to_string_lossy().to_string()),
                        state_version: engine.state_version(),
                    };
                    let _ = incoming.reply_tx.send(DaemonReply::Response(resp));
                }
                IpcRequest::GetStatusIfChanged { since_version } => {
                    let current_version = engine.state_version();
                    let resp = if since_version != 0 && since_version == current_version {
                        IpcResponse::StatusUnchanged {
                            tick_count: engine.state().tick_count,
                            is_syncing: engine.is_syncing(),
                            pid,
                            protocol_version: IPC_PROTOCOL_VERSION,
                            config_path: engine
                                .config_path()
                                .map(|p| p.to_string_lossy().to_string()),
                            state_version: current_version,
                        }
                    } else {
                        IpcResponse::Status {
                            state: Box::new(engine.state().clone()),
                            is_syncing: engine.is_syncing(),
                            pid,
                            protocol_version: IPC_PROTOCOL_VERSION,
                            config_path: engine
                                .config_path()
                                .map(|p| p.to_string_lossy().to_string()),
                            state_version: current_version,
                        }
                    };
                    let _ = incoming.reply_tx.send(DaemonReply::Response(resp));
                }
                IpcRequest::GetIssueDiff { issue_id } => {
                    let reply = match engine.prepare_issue_diff(&issue_id) {
                        Ok(PreparedIssueDiff::Ready(diff)) => {
                            DaemonReply::Response(IpcResponse::IssueDiff(diff))
                        }
                        Ok(PreparedIssueDiff::Collect(job)) => DaemonReply::CollectDiff(job),
                        Err(e) => DaemonReply::Response(IpcResponse::Error(format!("{e:#}"))),
                    };
                    let _ = incoming.reply_tx.send(reply);
                }
                IpcRequest::GetLinearStates { issue_id } => {
                    let reply = match engine.prepare_linear_states(&issue_id) {
                        Ok(PreparedLinearStates::Ready(states)) => {
                            DaemonReply::Response(IpcResponse::LinearStates(states))
                        }
                        Ok(PreparedLinearStates::Fetch(job)) => DaemonReply::FetchLinearStates(job),
                        Err(e) => DaemonReply::Response(IpcResponse::Error(format!("{e:#}"))),
                    };
                    let _ = incoming.reply_tx.send(reply);
                }
                IpcRequest::Dispatch(cmd) => {
                    let resp = match engine.dispatch(cmd) {
                        Ok(()) => IpcResponse::Ok,
                        Err(e) => IpcResponse::Error(format!("{e:#}")),
                    };
                    let _ = incoming.reply_tx.send(DaemonReply::Response(resp));
                }
                IpcRequest::McpCall {
                    parent_issue_id,
                    tool,
                    arguments,
                } => {
                    let resp = match engine.handle_mcp_call(&parent_issue_id, &tool, arguments) {
                        Ok(val) => IpcResponse::McpResult(val),
                        Err(e) => IpcResponse::Error(format!("{e:#}")),
                    };
                    let _ = incoming.reply_tx.send(DaemonReply::Response(resp));
                }
                IpcRequest::SupervisorMcpCall { tool, arguments } => {
                    let resp = match engine.handle_supervisor_mcp_call(&tool, arguments) {
                        Ok(val) => IpcResponse::McpResult(val),
                        Err(e) => IpcResponse::Error(format!("{e:#}")),
                    };
                    let _ = incoming.reply_tx.send(DaemonReply::Response(resp));
                }
                IpcRequest::Shutdown => {
                    engine.shutdown_all_running();
                    let _ = incoming
                        .reply_tx
                        .send(DaemonReply::Response(IpcResponse::Ok));
                    break;
                }
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }

        if last_tick.elapsed() >= tick_interval {
            let _ = engine.dispatch(Command::Tick);
            last_tick = Instant::now();
        }
    }

    let _ = fs::remove_file(socket_path);
    Ok(())
}

fn handle_connection(mut stream: UnixStream, tx: mpsc::Sender<IncomingMessage>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
        return;
    }

    let resp = match serde_json::from_str::<IpcRequest>(&line) {
        Ok(req) => {
            let reply_timeout = if matches!(
                req,
                IpcRequest::McpCall { .. } | IpcRequest::SupervisorMcpCall { .. }
            ) {
                let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
                Duration::from_secs(30)
            } else if matches!(req, IpcRequest::GetLinearStates { .. }) {
                let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));
                Duration::from_secs(15)
            } else {
                Duration::from_secs(5)
            };
            let (reply_tx, reply_rx) = mpsc::channel();
            if tx.send(IncomingMessage { req, reply_tx }).is_ok() {
                match reply_rx.recv_timeout(reply_timeout) {
                    Ok(DaemonReply::Response(resp)) => resp,
                    Ok(DaemonReply::CollectDiff(job)) => match job.run() {
                        Ok(diff) => IpcResponse::IssueDiff(Box::new(diff)),
                        Err(e) => IpcResponse::Error(format!("{e:#}")),
                    },
                    Ok(DaemonReply::FetchLinearStates(job)) => match job.run() {
                        Ok(states) => IpcResponse::LinearStates(Box::new(states)),
                        Err(e) => IpcResponse::Error(format!("{e:#}")),
                    },
                    Err(_) => IpcResponse::Error("Daemon request timed out".into()),
                }
            } else {
                IpcResponse::Error("Daemon is shutting down".into())
            }
        }
        Err(e) => IpcResponse::Error(format!("Malformed IPC request: {e}")),
    };

    if let Ok(mut encoded) = serde_json::to_string(&resp) {
        encoded.push('\n');
        let _ = stream.write_all(encoded.as_bytes());
        let _ = stream.flush();
    }
}

/// Spawn `kura daemon run` in a detached POSIX session (`setsid`) so closing the TUI
/// or terminal window never interrupts the daemon or its Claude Code worker processes.
pub fn spawn_detached_daemon(
    exe_path: &Path,
    config_path: &Path,
    socket_path: &Path,
    log_path: &Path,
) -> Result<u32> {
    if let Some(parent) = log_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let stdout_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)
        .with_context(|| format!("Failed to open daemon log at {}", log_path.display()))?;
    let stderr_file = stdout_file.try_clone()?;

    let mut cmd = ProcessCommand::new(exe_path);
    cmd.arg("--config")
        .arg(config_path)
        .args(["daemon", "run"])
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout_file))
        .stderr(Stdio::from(stderr_file));

    // Detach into a brand-new POSIX session (no controlling TTY -> immune to SIGHUP / Ctrl+C)
    unsafe {
        cmd.pre_exec(|| {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    cmd.spawn()
        .with_context(|| format!("Failed to spawn detached daemon via {}", exe_path.display()))?;

    // Wait up to 3 seconds for the socket to become ready
    let client = IpcClient::new(socket_path);
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Ok(status) = client.fetch_status() {
            return Ok(status.pid);
        }
        thread::sleep(Duration::from_millis(50));
    }

    bail!(
        "Timed out waiting for kura daemon at {} (check {})",
        socket_path.display(),
        log_path.display()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::*;

    #[test]
    fn daemon_serves_status_dispatch_and_graceful_shutdown() {
        let sock = std::env::temp_dir().join(format!("kura-{}.sock", std::process::id()));
        let _ = fs::remove_file(&sock);

        let sock_bg = sock.clone();
        let handle = thread::spawn(move || {
            let engine = KuraEngine::with_demo_data();
            run_daemon_with_engine(engine, &sock_bg).unwrap();
        });

        let client = IpcClient::new(&sock);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !client.ping() {
            thread::sleep(Duration::from_millis(20));
        }

        let status = client.fetch_status().unwrap();
        assert!(!status.state.issues.is_empty());
        assert_eq!(status.protocol_version, IPC_PROTOCOL_VERSION);

        client
            .dispatch(Command::ResolveAttention {
                attention_id: AttentionId("att-1".into()),
                answer: "承認".into(),
            })
            .unwrap();

        let updated = client.fetch_status().unwrap();
        let att = updated
            .state
            .attentions
            .iter()
            .find(|a| a.id == AttentionId("att-1".into()))
            .unwrap();
        assert!(!att.is_pending());

        let first_parent_id = updated.state.parent_issues(None)[0].id.clone();
        let linear_states = client.fetch_linear_states(&first_parent_id).unwrap();
        assert_eq!(linear_states.issue_id, first_parent_id);
        assert!(!linear_states.states.is_empty());

        let ctx = client
            .mcp_call(&first_parent_id, "kura_get_context", serde_json::json!({}))
            .unwrap();
        assert_eq!(ctx["parent"]["id"], first_parent_id.0);
        assert!(ctx["sub_issues"].as_array().is_some());

        let scope_err = client.mcp_call(
            &first_parent_id,
            "kura_get_worker_logs",
            serde_json::json!({ "issue_key": "NONEXISTENT-999" }),
        );
        assert!(scope_err.is_err());

        let supervisor_err =
            client.supervisor_mcp_call("unknown_supervisor_tool", serde_json::json!({}));
        assert!(supervisor_err.is_err());

        client.shutdown().unwrap();
        handle.join().unwrap();
        assert!(!sock.exists());
    }

    #[test]
    fn daemon_reports_config_path_and_hot_reloads_config_changes() {
        let base = std::env::temp_dir().join(format!(
            "kura-daemon-reload-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();
        let sock = std::env::temp_dir().join(format!("kura-r-{}.sock", std::process::id()));
        let _ = fs::remove_file(&sock);
        let db = base.join("kura.db");
        let cfg_path = base.join("config.toml");

        let initial_toml = format!(
            r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
label = "kura"
sync_interval_secs = 0

[storage]
db_path = "{}"
socket_path = "{}"

[[repos]]
id = "r1"
name = "repo-1"
path = "."
linear_team = "ENG"
"#,
            db.display(),
            sock.display()
        );
        fs::write(&cfg_path, &initial_toml).unwrap();

        let cfg_bg = cfg_path.clone();
        let sock_bg = sock.clone();
        let handle = thread::spawn(move || {
            run_daemon_from_config_path(&cfg_bg, &sock_bg).unwrap();
        });

        let client = IpcClient::new(&sock);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !client.ping() {
            thread::sleep(Duration::from_millis(20));
        }

        let initial = client.fetch_status().unwrap();
        assert_eq!(initial.state.repos.len(), 1);
        assert!(initial.config_path.is_some());

        let updated_toml = format!(
            r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[storage]
db_path = "{}"
socket_path = "{}"

[[repos]]
id = "r1"
name = "repo-1"
path = "."
linear_team = "ENG"

[[repos]]
id = "r2"
name = "repo-2"
path = "."
linear_team = "CORE"
"#,
            db.display(),
            sock.display()
        );
        fs::write(&cfg_path, &updated_toml).unwrap();

        let reload_deadline = Instant::now() + Duration::from_secs(3);
        let mut reloaded_repos = 0;
        while Instant::now() < reload_deadline {
            let status = client.fetch_status().unwrap();
            reloaded_repos = status.state.repos.len();
            if reloaded_repos == 2 {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        assert_eq!(reloaded_repos, 2);

        client.shutdown().unwrap();
        handle.join().unwrap();
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn daemon_status_if_changed_skips_snapshot_when_idle_and_sends_after_mutation() {
        use crate::ipc::DaemonStatusPoll;

        let sock = std::env::temp_dir().join(format!("kura-ver-{}.sock", std::process::id()));
        let _ = fs::remove_file(&sock);

        let sock_bg = sock.clone();
        let handle = thread::spawn(move || {
            let engine = KuraEngine::with_demo_data();
            run_daemon_with_engine(engine, &sock_bg).unwrap();
        });

        let client = IpcClient::new(&sock);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !client.ping() {
            thread::sleep(Duration::from_millis(20));
        }

        let initial = client.fetch_status().unwrap();
        assert!(initial.state_version > 0);

        match client
            .fetch_status_if_changed(initial.state_version)
            .unwrap()
        {
            DaemonStatusPoll::Unchanged { state_version, .. } => {
                assert_eq!(state_version, initial.state_version);
            }
            DaemonStatusPoll::Changed(_) => {
                panic!("expected StatusUnchanged when state_version matches");
            }
        }

        client
            .dispatch(Command::ResolveAttention {
                attention_id: AttentionId("att-1".into()),
                answer: "承認".into(),
            })
            .unwrap();

        match client
            .fetch_status_if_changed(initial.state_version)
            .unwrap()
        {
            DaemonStatusPoll::Changed(updated) => {
                assert!(updated.state_version > initial.state_version);
            }
            DaemonStatusPoll::Unchanged { .. } => {
                panic!("expected Status after state mutation");
            }
        }

        client.shutdown().unwrap();
        handle.join().unwrap();
    }
}
