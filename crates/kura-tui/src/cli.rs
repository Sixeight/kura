use crate::backend::KuraBackend;
use crate::ui::format_local_datetime;
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use kura_core::{
    AgentBackend, Command, IPC_PROTOCOL_VERSION, InboxEntry, IpcClient, IssueId, KURA_MANAGED_ENV,
    KnowledgeContext, KnowledgeScope, KnowledgeStore, KuraConfig, Language, ParentState, SessionId,
    SessionRole, SessionStatus, StateSnapshot, binary_in_path, collect_hook_env,
    default_claude_settings_path, inspect_claude_hooks, install_claude_hooks,
    parse_claude_hook_json, resolve_claude_hook_command, run_daemon_from_config_path,
    spawn_detached_daemon, uninstall_claude_hooks, validate_repo_id,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Parser)]
#[command(
    name = "kura",
    about = "Linear-driven multi-agent control center",
    version = concat!(env!("CARGO_PKG_VERSION"), " (built ", env!("KURA_BUILD_TIME"), ")")
)]
pub(crate) struct Cli {
    /// Path to config.toml (defaults to ~/.config/kura/config.toml)
    #[arg(short, long, env = "KURA_CONFIG")]
    pub(crate) config: Option<PathBuf>,

    /// Run with built-in demo dataset instead of live Linear + Claude Code
    #[arg(long)]
    pub(crate) demo: bool,

    /// Override UI display language ("en" or "ja")
    #[arg(long, env = "KURA_LANG")]
    pub(crate) lang: Option<Language>,

    #[command(subcommand)]
    pub(crate) command: Option<CliCommand>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum CliCommand {
    /// Generate a starter ~/.config/kura/config.toml
    Init {
        /// Overwrite existing config file if present
        #[arg(long)]
        force: bool,
    },
    /// Diagnose Linear connectivity, team keys, labels, and matching issues
    Doctor,
    /// Manage the background kura daemon (keeps agents running after closing TUI)
    Daemon {
        #[command(subcommand)]
        action: DaemonAction,
    },
    /// Send a message to a Parent Issue's management agent (via running daemon)
    #[command(alias = "msg")]
    Message {
        /// Linear Parent Issue key (e.g. CORE-100; sub-issue keys resolve to their parent)
        issue_key: String,
        /// Message text to send to the Parent Orchestrator
        #[arg(required = true, num_args = 1..)]
        message: Vec<String>,
    },
    /// Inspect or switch Sub Worker harness, model, and effort at runtime (without editing config.toml)
    Worker {
        #[command(subcommand)]
        action: Option<WorkerAction>,
    },
    /// Inspect or control the global Supervisor heartbeat loop (via running daemon)
    Heartbeat {
        #[command(subcommand)]
        action: Option<HeartbeatAction>,
    },
    /// Inspect, add, or consolidate cross-harness shared knowledge
    Knowledge {
        #[command(subcommand)]
        action: Option<KnowledgeAction>,
    },
    /// Ingest a lifecycle hook event from an external agent (reads hook JSON from stdin)
    Hook {
        #[command(subcommand)]
        harness: HookHarness,
    },
    /// Install, inspect, or remove external agent hooks (e.g. ~/.claude/settings.json)
    Hooks {
        #[command(subcommand)]
        action: Option<HooksAction>,
    },
    /// Run the stdio MCP server for Parent Orchestrator or global Supervisor tool calls (used internally by kura)
    Mcp {
        /// Linear Parent Issue ID this MCP server is scoped to (mutually exclusive with --supervisor)
        #[arg(
            long,
            conflicts_with = "supervisor",
            required_unless_present = "supervisor"
        )]
        parent_issue: Option<String>,
        /// Run the global Supervisor MCP server instead of a parent-scoped server
        #[arg(
            long,
            conflicts_with = "parent_issue",
            required_unless_present = "parent_issue"
        )]
        supervisor: bool,
        /// Path to the kura daemon Unix socket (defaults to config storage.socket_path)
        #[arg(long)]
        socket: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum HeartbeatAction {
    /// Show supervisor heartbeat status, schedule, and latest summary
    Status,
    /// Trigger a supervisor heartbeat run immediately
    Run,
    /// Enable periodic supervisor heartbeats
    Enable,
    /// Disable periodic supervisor heartbeats
    Disable,
}

#[derive(Debug, Subcommand)]
pub(crate) enum KnowledgeAction {
    /// Show knowledge consolidation status, schedule, file sizes, and pending inbox counts
    Status,
    /// Display stored shared knowledge documents or pending inbox entries
    Show {
        /// Show only global knowledge (or global inbox when combined with --inbox)
        #[arg(long, conflicts_with = "repo")]
        global: bool,
        /// Show only knowledge (or inbox) for a specific repository ID
        #[arg(long, conflicts_with = "global")]
        repo: Option<String>,
        /// Show pending inbox entries instead of consolidated knowledge documents
        #[arg(long)]
        inbox: bool,
    },
    /// Manually append a knowledge entry to the inbox (defaults to global scope)
    Add {
        /// Target repository ID (defaults to global when omitted)
        #[arg(long)]
        repo: Option<String>,
        /// Knowledge text to record
        #[arg(required = true, num_args = 1..)]
        text: Vec<String>,
    },
    /// Trigger a knowledge consolidation run immediately (via running daemon)
    #[command(alias = "run")]
    Consolidate,
    /// Enable periodic automatic knowledge consolidation (via running daemon)
    Enable,
    /// Disable periodic automatic knowledge consolidation (via running daemon)
    Disable,
}

#[derive(Debug, Subcommand)]
pub(crate) enum HookHarness {
    /// Handle a Claude Code hook event JSON on stdin and report it to the kura daemon
    Claude,
}

#[derive(Debug, Subcommand)]
pub(crate) enum HooksAction {
    /// Show hook installation status for an external agent (default: claude)
    Status {
        /// Target agent harness (currently: claude)
        #[arg(default_value = "claude")]
        harness: String,
    },
    /// Install kura hooks into the agent's global settings (e.g. ~/.claude/settings.json)
    Install {
        /// Target agent harness (currently: claude)
        #[arg(default_value = "claude")]
        harness: String,
    },
    /// Remove kura hooks from the agent's global settings (keeps all other hooks)
    Uninstall {
        /// Target agent harness (currently: claude)
        #[arg(default_value = "claude")]
        harness: String,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum DaemonAction {
    /// Start the detached background daemon if not already running
    Start,
    /// Gracefully stop the running background daemon and its child workers
    Stop,
    /// Restart the background daemon with the current kura binary
    Restart {
        /// Force restart even while agents are running (interrupted workers are auto-resumed)
        #[arg(short, long)]
        force: bool,
    },
    /// Show daemon status, PID, active workers, and pending attention requests
    Status,
    /// Run the daemon in the foreground (used internally by auto-spawn or systemd)
    Run,
}

#[derive(Debug, Subcommand)]
pub(crate) enum WorkerAction {
    /// Show the effective Sub Worker harness, model, and effort
    Status,
    /// Override Sub Worker harness, model, and/or effort without modifying config.toml
    Set {
        /// Agent harness: claude-code, antigravity, codex, or grok-build
        #[arg(long)]
        harness: Option<String>,
        /// Worker model name (use "" or "default" for the CLI default)
        #[arg(long)]
        model: Option<String>,
        /// Worker effort level (e.g. low, medium, high, xhigh, max; "" or "default" to clear)
        #[arg(long)]
        effort: Option<String>,
    },
    /// Reset Sub Worker overrides back to config.toml defaults
    Reset,
}

pub(crate) fn connect_or_spawn_daemon(config_path: &Path, cfg: &KuraConfig) -> Result<KuraBackend> {
    let socket_path = cfg.socket_path();
    let client = IpcClient::new(&socket_path);
    match client.fetch_status() {
        Ok(status) => {
            let config_mismatch = status.config_path.as_deref().is_some_and(|daemon_cfg| {
                let expected = std::fs::canonicalize(config_path)
                    .unwrap_or_else(|_| config_path.to_path_buf());
                let actual =
                    std::fs::canonicalize(daemon_cfg).unwrap_or_else(|_| PathBuf::from(daemon_cfg));
                expected != actual
            });
            if status.protocol_version != IPC_PROTOCOL_VERSION || config_mismatch {
                let running_sessions = status
                    .state
                    .sessions
                    .iter()
                    .filter(|s| s.status == SessionStatus::Running)
                    .count();
                if running_sessions == 0 {
                    let _ = stop_daemon_and_wait(&client, &socket_path);
                    let exe =
                        std::env::current_exe().context("Failed to determine kura binary path")?;
                    spawn_detached_daemon(&exe, config_path, &socket_path, &cfg.daemon_log_path())?;
                }
            }
        }
        Err(_) => {
            let exe = std::env::current_exe().context("Failed to determine kura binary path")?;
            spawn_detached_daemon(&exe, config_path, &socket_path, &cfg.daemon_log_path())?;
        }
    }
    KuraBackend::connect_daemon(client)
}

pub(crate) fn stop_daemon_and_wait(client: &IpcClient, socket_path: &Path) -> Result<()> {
    client.shutdown()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && (socket_path.exists() || client.ping()) {
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

pub(crate) fn handle_daemon_command(config_path: &Path, action: DaemonAction) -> Result<()> {
    if !config_path.exists() {
        eprintln!(
            "Config file not found at {}. Run `kura init` first.",
            config_path.display()
        );
        return Ok(());
    }
    let cfg = KuraConfig::load(config_path)?;
    let socket_path = cfg.socket_path();
    let client = IpcClient::new(&socket_path);

    match action {
        DaemonAction::Run => run_daemon_from_config_path(config_path, &socket_path),
        DaemonAction::Start => {
            if let Ok(status) = client.fetch_status() {
                println!(
                    "kura daemon is already running (pid {}, socket {}).",
                    status.pid,
                    socket_path.display()
                );
                return Ok(());
            }
            let exe = std::env::current_exe().context("Failed to determine kura binary path")?;
            let pid =
                spawn_detached_daemon(&exe, config_path, &socket_path, &cfg.daemon_log_path())?;
            println!(
                "Started kura daemon (pid {pid}, socket {}).",
                socket_path.display()
            );
            Ok(())
        }
        DaemonAction::Stop => {
            if !client.ping() {
                println!("kura daemon is not running.");
                return Ok(());
            }
            stop_daemon_and_wait(&client, &socket_path)?;
            println!("Stopped kura daemon.");
            Ok(())
        }
        DaemonAction::Restart { force } => {
            let exe = std::env::current_exe().context("Failed to determine kura binary path")?;
            let log_path = cfg.daemon_log_path();
            let report = restart_daemon(&client, &socket_path, force, || {
                spawn_detached_daemon(&exe, config_path, &socket_path, &log_path)
            })?;
            if report.stopped_previous {
                println!("Stopped previous kura daemon.");
            }
            println!(
                "Started kura daemon (pid {}, socket {}).",
                report.new_pid,
                socket_path.display()
            );
            for key in &report.resumed_workers {
                println!("  Resumed worker: {key}");
            }
            for key in &report.rewoke_parents {
                println!("  Re-woke parent: {key}");
            }
            for err in &report.resume_errors {
                eprintln!("  [WARN] {err}");
            }
            Ok(())
        }
        DaemonAction::Status => {
            match client.fetch_status() {
                Ok(status) => {
                    let workers = status
                        .state
                        .sessions
                        .iter()
                        .filter(|s| s.status == SessionStatus::Running)
                        .count();
                    let pending = status.state.pending_attentions(None).len();
                    let reviews = status.state.pending_reviews(None).len();
                    println!("kura daemon: running (pid {})", status.pid);
                    println!("  socket:          {}", socket_path.display());
                    if let Some(daemon_cfg) = &status.config_path {
                        println!("  config:          {daemon_cfg}");
                    }
                    println!("  protocol:        v{}", status.protocol_version);
                    if status.protocol_version != IPC_PROTOCOL_VERSION {
                        println!(
                            "  warning:         outdated daemon (current binary expects v{IPC_PROTOCOL_VERSION}; run `kura daemon restart`)"
                        );
                    }
                    let ws = &status.state.worker_settings;
                    println!(
                        "  worker:          {} ({})",
                        ws.compact_label(),
                        if ws.overridden { "override" } else { "config" }
                    );
                    let external_active = status
                        .state
                        .sessions
                        .iter()
                        .filter(|s| {
                            s.role == SessionRole::External
                                && matches!(
                                    s.status,
                                    SessionStatus::Running
                                        | SessionStatus::WaitingHuman
                                        | SessionStatus::Paused
                                )
                        })
                        .count();
                    println!("  issues synced:   {}", status.state.issues.len());
                    println!("  running workers: {workers}");
                    if external_active > 0 {
                        println!("  external agents: {external_active}");
                    }
                    println!("  needs human:     {pending}");
                    println!("  in review:       {reviews}");
                    let hb = &status.state.heartbeat;
                    let hb_last = hb
                        .last_beat_at
                        .map(format_local_datetime)
                        .unwrap_or_else(|| "never".into());
                    println!(
                        "  heartbeat:       {} ({}), beats: {}, last: {}",
                        if hb.enabled { "enabled" } else { "disabled" },
                        hb.state.label(),
                        hb.beat_count,
                        hb_last
                    );
                    let kn = &status.state.knowledge;
                    let kn_last = kn
                        .last_consolidated_at
                        .map(format_local_datetime)
                        .unwrap_or_else(|| "never".into());
                    println!(
                        "  knowledge:       {} ({}), runs: {}, pending: {}, last: {}",
                        if kn.enabled { "enabled" } else { "disabled" },
                        kn.state.label(),
                        kn.consolidation_count,
                        kn.pending_inbox_count,
                        kn_last
                    );
                }
                Err(_) => {
                    println!("kura daemon: stopped");
                    println!("  socket: {}", socket_path.display());
                }
            }
            Ok(())
        }
    }
}

pub(crate) struct ActiveSessions {
    workers: Vec<(SessionId, String)>,
    parents: Vec<(IssueId, String)>,
}

impl ActiveSessions {
    fn from_state(state: &StateSnapshot) -> Self {
        let mut workers = Vec::new();
        let mut parents: Vec<(IssueId, String)> = Vec::new();

        for sess in &state.sessions {
            if sess.status != SessionStatus::Running {
                continue;
            }
            let label = state
                .issue_by_id(&sess.issue_id)
                .map(|i| crate::ui::format_issue_with_title(&i.key, Some(&i.title), 32))
                .unwrap_or_else(|| sess.issue_id.0.clone());
            match sess.role {
                SessionRole::SubWorker | SessionRole::Reviewer => {
                    workers.push((sess.id.clone(), label))
                }
                SessionRole::ParentOrchestrator | SessionRole::Supervisor => {
                    if !parents.iter().any(|(id, _)| id == &sess.issue_id) {
                        parents.push((sess.issue_id.clone(), label));
                    }
                }
                SessionRole::Knowledge | SessionRole::External => {}
            }
        }

        for ctx in &state.parent_contexts {
            if ctx.state == ParentState::Awake && !parents.iter().any(|(id, _)| id == &ctx.issue_id)
            {
                let label = state
                    .issue_by_id(&ctx.issue_id)
                    .map(|i| crate::ui::format_issue_with_title(&i.key, Some(&i.title), 32))
                    .unwrap_or_else(|| ctx.issue_id.0.clone());
                parents.push((ctx.issue_id.clone(), label));
            }
        }

        Self { workers, parents }
    }

    fn is_empty(&self) -> bool {
        self.workers.is_empty() && self.parents.is_empty()
    }

    fn summary_list(&self) -> String {
        let mut items: Vec<String> = self
            .workers
            .iter()
            .map(|(_, key)| format!("{key} (Worker)"))
            .collect();
        items.extend(
            self.parents
                .iter()
                .map(|(_, key)| format!("{key} (Parent)")),
        );
        items.join(", ")
    }
}

pub(crate) struct RestartReport {
    pub(crate) stopped_previous: bool,
    pub(crate) new_pid: u32,
    pub(crate) resumed_workers: Vec<String>,
    pub(crate) rewoke_parents: Vec<String>,
    pub(crate) resume_errors: Vec<String>,
}

pub(crate) fn restart_daemon(
    client: &IpcClient,
    socket_path: &Path,
    force: bool,
    spawn_new: impl FnOnce() -> Result<u32>,
) -> Result<RestartReport> {
    let mut stopped_previous = false;
    let mut active = ActiveSessions {
        workers: Vec::new(),
        parents: Vec::new(),
    };

    if let Ok(status) = client.fetch_status() {
        active = ActiveSessions::from_state(&status.state);
        if !active.is_empty() && !force {
            anyhow::bail!(
                "Refusing to restart while {} active session(s) are running: {}.\n\
                 Wait for them to finish, or run `kura daemon restart --force` \
                 (interrupted workers will be automatically resumed via --resume).",
                active.workers.len() + active.parents.len(),
                active.summary_list()
            );
        }
        stop_daemon_and_wait(client, socket_path)?;
        stopped_previous = true;
    }

    let new_pid = spawn_new()?;

    let mut resumed_workers = Vec::new();
    let mut rewoke_parents = Vec::new();
    let mut resume_errors = Vec::new();

    for (session_id, issue_key) in active.workers {
        match client.dispatch(Command::TogglePauseSession { session_id }) {
            Ok(()) => resumed_workers.push(issue_key),
            Err(e) => resume_errors.push(format!("Failed to resume worker {issue_key}: {e:#}")),
        }
    }

    for (parent_id, issue_key) in active.parents {
        match client.dispatch(Command::WakeParent {
            issue_id: parent_id,
            reason: "Resumed after daemon restart".into(),
        }) {
            Ok(()) => rewoke_parents.push(issue_key),
            Err(e) => resume_errors.push(format!("Failed to re-wake parent {issue_key}: {e:#}")),
        }
    }

    Ok(RestartReport {
        stopped_previous,
        new_pid,
        resumed_workers,
        rewoke_parents,
        resume_errors,
    })
}

pub(crate) fn handle_message_command(
    config_path: &Path,
    issue_key: &str,
    message: &str,
) -> Result<()> {
    if !config_path.exists() {
        eprintln!(
            "Config file not found at {}. Run `kura init` first.",
            config_path.display()
        );
        return Ok(());
    }
    let trimmed = message.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Message cannot be empty");
    }

    let cfg = KuraConfig::load(config_path)?;
    let socket_path = cfg.socket_path();
    let client = IpcClient::new(&socket_path);
    let status = client.fetch_status().with_context(|| {
        format!(
            "kura daemon is not running (socket {}). Start it with `kura` or `kura daemon start`.",
            socket_path.display()
        )
    })?;

    let matched = status
        .state
        .issues
        .iter()
        .find(|i| i.key.eq_ignore_ascii_case(issue_key))
        .ok_or_else(|| anyhow::anyhow!("Issue `{issue_key}` not found in synced Linear issues"))?;

    let parent_issue = if matched.is_parent() {
        matched
    } else if let Some(pid) = matched.parent_id() {
        status
            .state
            .issue_by_id(pid)
            .ok_or_else(|| anyhow::anyhow!("Parent issue for `{issue_key}` not found"))?
    } else {
        anyhow::bail!("Issue `{issue_key}` is not associated with a parent issue");
    };

    let was_awake = status
        .state
        .parent_context(&parent_issue.id)
        .is_some_and(|c| c.state == ParentState::Awake);

    client.dispatch(Command::SendParentMessage {
        issue_id: parent_issue.id.clone(),
        message: trimmed.to_string(),
    })?;

    if !matched.is_parent() {
        println!(
            "Resolved {} -> parent issue {} ({}).",
            matched.key, parent_issue.key, parent_issue.title
        );
    }
    if was_awake {
        println!(
            "Queued message for parent agent {} ({}) (currently awake; will process next).",
            parent_issue.key, parent_issue.title
        );
    } else {
        println!(
            "Sent message to parent agent {} ({}) — parent woken (one-shot).",
            parent_issue.key, parent_issue.title
        );
    }
    Ok(())
}

pub(crate) fn handle_worker_command(config_path: &Path, action: WorkerAction) -> Result<()> {
    if !config_path.exists() {
        eprintln!(
            "Config file not found at {}. Run `kura init` first.",
            config_path.display()
        );
        return Ok(());
    }
    let cfg = KuraConfig::load(config_path)?;
    let socket_path = cfg.socket_path();
    let client = IpcClient::new(&socket_path);
    let status = client.fetch_status().with_context(|| {
        format!(
            "kura daemon is not running (socket {}). Start it with `kura` or `kura daemon start`.",
            socket_path.display()
        )
    })?;

    match action {
        WorkerAction::Status => {
            let ws = &status.state.worker_settings;
            println!("worker harness: {}", ws.harness.label());
            println!("worker model:   {}", ws.display_model());
            println!(
                "worker effort:  {}",
                ws.display_effort().unwrap_or("default")
            );
            println!(
                "source:         {}",
                if ws.overridden {
                    "runtime override (config.toml unchanged)"
                } else {
                    "config.toml"
                }
            );
            Ok(())
        }
        WorkerAction::Reset => {
            client.dispatch(Command::ResetWorkerConfig)?;
            let updated = client.fetch_status()?;
            println!(
                "Reset worker settings to config defaults: {}",
                updated.state.worker_settings.compact_label()
            );
            Ok(())
        }
        WorkerAction::Set {
            harness,
            model,
            effort,
        } => {
            if harness.is_none() && model.is_none() && effort.is_none() {
                anyhow::bail!(
                    "Specify at least one of --harness, --model, or --effort (or run `kura worker reset`)."
                );
            }
            let current = &status.state.worker_settings;
            let target_harness = match harness {
                Some(raw) => AgentBackend::parse_harness_name(&raw).ok_or_else(|| {
                    anyhow::anyhow!(
                        "Unknown harness `{raw}`. Expected one of: claude-code, antigravity, codex, grok-build."
                    )
                })?,
                None => current.harness,
            };
            let harness_changed = target_harness != current.harness;
            let defaults = current.default_for(target_harness);

            let target_model = match model {
                Some(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.eq_ignore_ascii_case("default") {
                        String::new()
                    } else {
                        trimmed.to_string()
                    }
                }
                None if harness_changed => defaults.map(|d| d.model.clone()).unwrap_or_default(),
                None => current.model.clone(),
            };

            let target_effort = match effort {
                Some(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty()
                        || trimmed.eq_ignore_ascii_case("default")
                        || trimmed.eq_ignore_ascii_case("none")
                    {
                        None
                    } else {
                        Some(trimmed.to_string())
                    }
                }
                None if harness_changed => defaults.and_then(|d| d.effort.clone()),
                None => current.effort.clone(),
            };

            client.dispatch(Command::SetWorkerConfig {
                harness: target_harness,
                model: target_model,
                effort: target_effort,
            })?;
            let updated = client.fetch_status()?;
            let ws = &updated.state.worker_settings;
            if ws.overridden {
                println!(
                    "Updated worker settings (runtime override): {}",
                    ws.compact_label()
                );
            } else {
                println!(
                    "Worker settings match config defaults: {}",
                    ws.compact_label()
                );
            }
            Ok(())
        }
    }
}

pub(crate) fn handle_heartbeat_command(config_path: &Path, action: HeartbeatAction) -> Result<()> {
    if !config_path.exists() {
        eprintln!(
            "Config file not found at {}. Run `kura init` first.",
            config_path.display()
        );
        return Ok(());
    }
    let cfg = KuraConfig::load(config_path)?;
    let socket_path = cfg.socket_path();
    let client = IpcClient::new(&socket_path);
    let status = client.fetch_status().with_context(|| {
        format!(
            "kura daemon is not running (socket {}). Start it with `kura` or `kura daemon start`.",
            socket_path.display()
        )
    })?;

    match action {
        HeartbeatAction::Status => {
            let hb = &status.state.heartbeat;
            let last_beat = hb
                .last_beat_at
                .map(format_local_datetime)
                .unwrap_or_else(|| "never".into());
            let next_beat = hb
                .next_beat_at
                .map(format_local_datetime)
                .unwrap_or_else(|| "-".into());
            println!(
                "heartbeat:       {} ({})",
                if hb.enabled { "enabled" } else { "disabled" },
                hb.state.label()
            );
            println!("interval:        {}s", hb.interval_secs);
            println!("beat count:      {}", hb.beat_count);
            println!("total tokens:    {}", hb.total_tokens);
            println!("last beat:       {last_beat}");
            println!("next beat:       {next_beat}");
            if let Some(summary) = hb
                .last_summary
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                println!("last summary:    {summary}");
            }
            if !hb.decisions.is_empty() {
                println!("handoff notes:   {}", hb.decisions.len());
                for note in hb.decisions.iter().rev().take(5) {
                    println!("  - {note}");
                }
            }
            Ok(())
        }
        HeartbeatAction::Run => {
            client.dispatch(Command::TriggerHeartbeat)?;
            println!("Triggered supervisor heartbeat.");
            Ok(())
        }
        HeartbeatAction::Enable => {
            client.dispatch(Command::SetHeartbeatEnabled { enabled: true })?;
            let updated = client.fetch_status()?;
            println!(
                "Enabled supervisor heartbeat (interval: {}s).",
                updated.state.heartbeat.interval_secs
            );
            Ok(())
        }
        HeartbeatAction::Disable => {
            client.dispatch(Command::SetHeartbeatEnabled { enabled: false })?;
            println!("Disabled supervisor heartbeat.");
            Ok(())
        }
    }
}

pub(crate) fn format_knowledge_status(
    cfg: &KuraConfig,
    daemon_knowledge: Option<&KnowledgeContext>,
) -> Result<String> {
    let store = KnowledgeStore::from_config(&cfg.knowledge);
    let mut lines = Vec::new();
    lines.push(format!(
        "knowledge:       {}",
        if cfg.knowledge.enabled {
            "enabled"
        } else {
            "disabled"
        }
    ));
    lines.push(format!("dir:             {}", store.root().display()));

    if let Some(kn) = daemon_knowledge {
        let last_run = kn
            .last_consolidated_at
            .map(format_local_datetime)
            .unwrap_or_else(|| "never".into());
        let next_run = kn
            .next_consolidation_at
            .map(format_local_datetime)
            .unwrap_or_else(|| "-".into());
        lines.push(format!(
            "consolidation:   {} ({})",
            if kn.enabled { "enabled" } else { "disabled" },
            kn.state.label()
        ));
        lines.push(format!(
            "interval:        {}s (min entries: {})",
            kn.interval_secs, kn.min_entries
        ));
        lines.push(format!("runs:            {}", kn.consolidation_count));
        lines.push(format!("total tokens:    {}", kn.total_tokens));
        lines.push(format!("last run:        {last_run}"));
        lines.push(format!("next run:        {next_run}"));
        if let Some(summary) = kn
            .latest_summary
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            lines.push(format!("latest summary:  {summary}"));
        }
        if let Some(err) = kn
            .last_error
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            lines.push(format!("last error:      {err}"));
        }
    } else {
        lines.push(format!(
            "consolidation:   {} (daemon stopped)",
            if cfg.knowledge.consolidate_enabled {
                "enabled"
            } else {
                "disabled"
            }
        ));
        lines.push(format!(
            "interval:        {}s (min entries: {})",
            cfg.knowledge.consolidate_interval_secs, cfg.knowledge.consolidate_min_entries
        ));
    }

    let total_pending = store.count_all_inbox_entries()?;
    lines.push(format!("pending inbox:   {total_pending} entry(ies)"));
    lines.push("scopes:".into());

    let global_bytes = store.read_scope(&KnowledgeScope::Global)?.len();
    let global_pending = store.count_inbox_entries(&KnowledgeScope::Global)?;
    lines.push(format!(
        "  global: {global_bytes} bytes ({global_pending} pending)"
    ));

    for repo_id in store.list_repo_ids()? {
        let scope = KnowledgeScope::Repo(repo_id.clone());
        let bytes = store.read_scope(&scope)?.len();
        let pending = store.count_inbox_entries(&scope)?;
        lines.push(format!("  {repo_id}: {bytes} bytes ({pending} pending)"));
    }

    Ok(lines.join("\n"))
}

pub(crate) fn format_knowledge_show(
    store: &KnowledgeStore,
    global: bool,
    repo: Option<&str>,
    inbox: bool,
) -> Result<String> {
    if inbox {
        if global {
            let content = store.read_inbox(&KnowledgeScope::Global)?;
            return Ok(if content.trim().is_empty() {
                "(no pending global inbox entries)".into()
            } else {
                content.trim_end().to_string()
            });
        }
        if let Some(repo_id) = repo {
            let id = validate_repo_id(repo_id)?;
            let content = store.read_inbox(&KnowledgeScope::Repo(id.to_string()))?;
            return Ok(if content.trim().is_empty() {
                format!("(no pending inbox entries for repo `{id}`)")
            } else {
                content.trim_end().to_string()
            });
        }
        let scopes = store.list_inbox_scopes()?;
        if scopes.is_empty() {
            return Ok("(no pending inbox entries)".into());
        }
        let mut sections = Vec::new();
        for scope in scopes {
            let content = store.read_inbox(&scope)?;
            if !content.trim().is_empty() {
                sections.push(format!(
                    "# inbox/{}.md\n\n{}",
                    scope.label(),
                    content.trim_end()
                ));
            }
        }
        return Ok(if sections.is_empty() {
            "(no pending inbox entries)".into()
        } else {
            sections.join("\n\n")
        });
    }

    if global {
        let content = store.read_scope(&KnowledgeScope::Global)?;
        return Ok(if content.trim().is_empty() {
            "(no global knowledge recorded yet)".into()
        } else {
            content.trim_end().to_string()
        });
    }
    if let Some(repo_id) = repo {
        let id = validate_repo_id(repo_id)?;
        let content = store.read_scope(&KnowledgeScope::Repo(id.to_string()))?;
        return Ok(if content.trim().is_empty() {
            format!("(no knowledge recorded yet for repo `{id}`)")
        } else {
            content.trim_end().to_string()
        });
    }

    let mut sections = Vec::new();
    let global_content = store.read_scope(&KnowledgeScope::Global)?;
    if !global_content.trim().is_empty() {
        sections.push(format!("# global.md\n\n{}", global_content.trim_end()));
    }
    for repo_id in store.list_repo_ids()? {
        let content = store.read_scope(&KnowledgeScope::Repo(repo_id.clone()))?;
        if !content.trim().is_empty() {
            sections.push(format!("# repos/{repo_id}.md\n\n{}", content.trim_end()));
        }
    }
    Ok(if sections.is_empty() {
        "(no knowledge recorded yet)".into()
    } else {
        sections.join("\n\n")
    })
}

pub(crate) fn add_knowledge_entry(
    store: &KnowledgeStore,
    repo: Option<&str>,
    text: &str,
) -> Result<KnowledgeScope> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Knowledge text cannot be empty");
    }
    let scope = match repo {
        Some(repo_id) => KnowledgeScope::Repo(validate_repo_id(repo_id)?.to_string()),
        None => KnowledgeScope::Global,
    };
    store.append_inbox_entry(&scope, &InboxEntry::new(trimmed))?;
    Ok(scope)
}

pub(crate) fn handle_knowledge_command(config_path: &Path, action: KnowledgeAction) -> Result<()> {
    let cfg = if config_path.exists() {
        KuraConfig::load(config_path)?
    } else {
        KuraConfig::default()
    };

    match action {
        KnowledgeAction::Status => {
            let client = IpcClient::new(cfg.socket_path());
            let daemon_status = client.fetch_status().ok();
            let output =
                format_knowledge_status(&cfg, daemon_status.as_ref().map(|s| &s.state.knowledge))?;
            println!("{output}");
            Ok(())
        }
        KnowledgeAction::Show {
            global,
            repo,
            inbox,
        } => {
            let store = KnowledgeStore::from_config(&cfg.knowledge);
            let output = format_knowledge_show(&store, global, repo.as_deref(), inbox)?;
            println!("{output}");
            Ok(())
        }
        KnowledgeAction::Add { repo, text } => {
            let store = KnowledgeStore::from_config(&cfg.knowledge);
            let scope = add_knowledge_entry(&store, repo.as_deref(), &text.join(" "))?;
            println!("Added knowledge entry to inbox/{}.md.", scope.label());
            Ok(())
        }
        KnowledgeAction::Consolidate => {
            let socket_path = cfg.socket_path();
            let client = IpcClient::new(&socket_path);
            let _ = client.fetch_status().with_context(|| {
                format!(
                    "kura daemon is not running (socket {}). Start it with `kura` or `kura daemon start`.",
                    socket_path.display()
                )
            })?;
            client.dispatch(Command::TriggerKnowledgeConsolidation)?;
            println!("Triggered knowledge consolidation.");
            Ok(())
        }
        KnowledgeAction::Enable => {
            let socket_path = cfg.socket_path();
            let client = IpcClient::new(&socket_path);
            let _ = client.fetch_status().with_context(|| {
                format!(
                    "kura daemon is not running (socket {}). Start it with `kura` or `kura daemon start`.",
                    socket_path.display()
                )
            })?;
            client.dispatch(Command::SetKnowledgeConsolidationEnabled { enabled: true })?;
            let updated = client.fetch_status()?;
            println!(
                "Enabled periodic knowledge consolidation (interval: {}s).",
                updated.state.knowledge.interval_secs
            );
            Ok(())
        }
        KnowledgeAction::Disable => {
            let socket_path = cfg.socket_path();
            let client = IpcClient::new(&socket_path);
            let _ = client.fetch_status().with_context(|| {
                format!(
                    "kura daemon is not running (socket {}). Start it with `kura` or `kura daemon start`.",
                    socket_path.display()
                )
            })?;
            client.dispatch(Command::SetKnowledgeConsolidationEnabled { enabled: false })?;
            println!("Disabled periodic knowledge consolidation.");
            Ok(())
        }
    }
}

/// Handles `kura hook claude`: reads Claude Code hook JSON from stdin and forwards it to the
/// resident kura daemon over `kura.sock`. Always exits cleanly (`Ok(())`) when running inside a
/// kura-managed agent or when the kura daemon is stopped, so standalone `claude` is never blocked.
pub(crate) fn handle_hook_command(config_path: &Path, harness: HookHarness) -> Result<()> {
    match harness {
        HookHarness::Claude => {
            if std::env::var_os(KURA_MANAGED_ENV).is_some() {
                return Ok(());
            }

            let mut raw = String::new();
            if std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw).is_err()
                || raw.trim().is_empty()
            {
                return Ok(());
            }

            let socket_path = KuraConfig::load(config_path)
                .map(|c| c.socket_path())
                .unwrap_or_else(|_| KuraConfig::default_socket_path());
            if !socket_path.exists() {
                return Ok(());
            }

            // Peek cwd and event name to decide whether to resolve Rex session metadata.
            let peek: Option<serde_json::Value> = serde_json::from_str(raw.trim()).ok();
            let event_name = peek
                .as_ref()
                .and_then(|v| v.get("hook_event_name"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            let resolve_terminal_session = matches!(
                event_name,
                "SessionStart" | "UserPromptSubmit" | "PermissionRequest" | "Notification"
            );
            let cwd = peek
                .as_ref()
                .and_then(|v| v.get("cwd"))
                .and_then(serde_json::Value::as_str)
                .map(PathBuf::from)
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_else(|| PathBuf::from("."));

            let env = collect_hook_env(&cwd, resolve_terminal_session);
            let Ok(Some(payload)) = parse_claude_hook_json(&raw, &env) else {
                return Ok(());
            };

            let client = IpcClient::new(&socket_path);
            let _ = client.dispatch_with_timeout(
                Command::ReportExternalHook(Box::new(payload)),
                Duration::from_millis(250),
            );
            Ok(())
        }
    }
}

pub(crate) fn handle_hooks_command(action: HooksAction) -> Result<()> {
    let validate_harness = |harness: &str| -> Result<()> {
        match harness.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" => Ok(()),
            other => anyhow::bail!(
                "Unsupported hook harness `{other}`. Currently supported: `claude`."
            ),
        }
    };

    let settings_path = default_claude_settings_path();
    match action {
        HooksAction::Status { harness } => {
            validate_harness(&harness)?;
            let status = inspect_claude_hooks(&settings_path)?;
            println!("Claude Code hooks ({})", status.settings_path.display());
            println!(
                "  status:    {}",
                if status.is_fully_installed() {
                    "installed"
                } else if status.installed_events.is_empty() {
                    "not installed"
                } else {
                    "partially installed"
                }
            );
            if !status.commands.is_empty() {
                println!("  command:   {}", status.commands.join(", "));
            }
            println!(
                "  installed: {} ({})",
                status.installed_events.len(),
                if status.installed_events.is_empty() {
                    "-".into()
                } else {
                    status.installed_events.join(", ")
                }
            );
            if !status.missing_events.is_empty() {
                println!("  missing:   {}", status.missing_events.join(", "));
                println!("\nRun `kura hooks install claude` to enable tracking of external `claude` sessions.");
            }
            Ok(())
        }
        HooksAction::Install { harness } => {
            validate_harness(&harness)?;
            let current_exe = std::env::current_exe().ok();
            let command =
                resolve_claude_hook_command(current_exe.as_deref(), binary_in_path("kura"));
            let res = install_claude_hooks(&settings_path, &command)?;
            println!("Installed kura hooks in {}", res.settings_path.display());
            println!("  command: {}", res.command);
            if !res.added_events.is_empty() {
                println!("  added:   {}", res.added_events.join(", "));
            }
            if !res.updated_events.is_empty() {
                println!("  updated: {}", res.updated_events.join(", "));
            }
            println!(
                "\nStandalone `claude` sessions will now appear in `kura` (Timeline `4`, Inbox `2`, and linked Tree issues) while the kura daemon is running."
            );
            Ok(())
        }
        HooksAction::Uninstall { harness } => {
            validate_harness(&harness)?;
            let removed = uninstall_claude_hooks(&settings_path)?;
            if removed == 0 {
                println!("No kura hooks found in {}", settings_path.display());
            } else {
                println!(
                    "Removed {removed} kura hook entries from {}",
                    settings_path.display()
                );
            }
            Ok(())
        }
    }
}
