use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen,
    disable_raw_mode, enable_raw_mode,
};
use kura_core::{
    AgentBackend, Command, IPC_PROTOCOL_VERSION, IpcClient, IssueId, KuraConfig, KuraEngine,
    Language, ParentState, RepoId, ReviewConfig, ReviewMode, SessionId, SessionRole, SessionStatus,
    StateSnapshot, UiConfig, diagnose_repo_review, run_daemon_from_config_path, run_mcp_server,
    spawn_detached_daemon,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::collections::HashMap;
use std::io::{self, Write};
use std::panic;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};
use std::time::{Duration, Instant};

mod app;
mod backend;
mod hyperlink;
mod i18n;
mod mouse;
mod notification;
mod rex_pane;
mod rex_status;
mod settings;
mod ui;

use app::App;
use backend::KuraBackend;
use rex_status::RexStatus;

#[derive(Debug, Parser)]
#[command(name = "kura", about = "Linear-driven multi-agent control center")]
struct Cli {
    /// Path to config.toml (defaults to ~/.config/kura/config.toml)
    #[arg(short, long, env = "KURA_CONFIG")]
    config: Option<PathBuf>,

    /// Run with built-in demo dataset instead of live Linear + Claude Code
    #[arg(long)]
    demo: bool,

    /// Override UI display language ("en" or "ja")
    #[arg(long, env = "KURA_LANG")]
    lang: Option<Language>,

    #[command(subcommand)]
    command: Option<CliCommand>,
}

#[derive(Debug, Subcommand)]
enum CliCommand {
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
    /// Run the stdio MCP server for Parent Orchestrator tool calls (used internally by kura)
    Mcp {
        /// Linear Parent Issue ID this MCP server is scoped to
        #[arg(long)]
        parent_issue: String,
        /// Path to the kura daemon Unix socket (defaults to config storage.socket_path)
        #[arg(long)]
        socket: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
enum DaemonAction {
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
enum WorkerAction {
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

fn main() -> Result<()> {
    let cli = Cli::parse();
    let config_path = cli.config.unwrap_or_else(KuraConfig::default_config_path);

    if let Some(cmd) = cli.command {
        match cmd {
            CliCommand::Init { force } => {
                if config_path.exists() && !force {
                    eprintln!(
                        "Config already exists at {}\nUse `kura init --force` to overwrite.",
                        config_path.display()
                    );
                    return Ok(());
                }
                let cwd =
                    std::env::current_dir().context("Failed to determine current directory")?;
                KuraConfig::write_starter_config(&config_path, &cwd)?;
                println!("Created starter config at {}", config_path.display());
                println!("\nNext steps:");
                println!(
                    "  1. Edit {} to configure your repositories and Linear team",
                    config_path.display()
                );
                println!("  2. Export LINEAR_API_KEY=\"lin_api_...\"");
                println!("  3. Run `kura` (or `kura --demo` to try the UI with dummy data)");
                return Ok(());
            }
            CliCommand::Doctor => return run_doctor(&config_path),
            CliCommand::Daemon { action } => return handle_daemon_command(&config_path, action),
            CliCommand::Message { issue_key, message } => {
                return handle_message_command(&config_path, &issue_key, &message.join(" "));
            }
            CliCommand::Worker { action } => {
                return handle_worker_command(&config_path, action.unwrap_or(WorkerAction::Status));
            }
            CliCommand::Mcp {
                parent_issue,
                socket,
            } => {
                let socket_path = match socket {
                    Some(p) => p,
                    None => KuraConfig::load(&config_path)
                        .map(|c| c.socket_path())
                        .unwrap_or_else(|_| KuraConfig::default_socket_path()),
                };
                return run_mcp_server(IssueId(parent_issue), &socket_path);
            }
        }
    }

    let (
        backend,
        review_config,
        repo_review_modes,
        mut ui_config,
        agent_binaries,
        active_config_path,
        loaded_config,
    ) = if cli.demo {
        (
            KuraBackend::local(KuraEngine::with_demo_data()),
            ReviewConfig::default(),
            HashMap::new(),
            UiConfig::default(),
            app::AgentBinaries::default(),
            None,
            KuraConfig::default(),
        )
    } else if config_path.exists() {
        let cfg = KuraConfig::load(&config_path)?;
        let review_cfg = cfg.review.clone();
        let ui_cfg = cfg.ui.clone();
        let agent_binaries = app::AgentBinaries::from_config(&cfg);
        let repo_modes: HashMap<RepoId, ReviewMode> = cfg
            .repos
            .iter()
            .filter_map(|r| r.review_mode.map(|m| (RepoId(r.id.clone()), m)))
            .collect();
        (
            connect_or_spawn_daemon(&config_path, &cfg)?,
            review_cfg,
            repo_modes,
            ui_cfg,
            agent_binaries,
            Some(config_path.clone()),
            cfg,
        )
    } else {
        eprintln!(
            "No config file found at {}.\n\
             Run `kura init` to create one, or `kura --demo` to preview with dummy data.",
            config_path.display()
        );
        return Ok(());
    };
    if let Some(lang) = cli.lang {
        ui_config.language = lang.code().to_string();
    }

    let attached_pid = backend.daemon_pid();

    let original_hook = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let _ = restore_terminal();
        original_hook(info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture
    )?;
    let term_backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(term_backend)?;

    let mut app =
        App::with_backend_and_config(backend, review_config, repo_review_modes, ui_config);
    app.agent_binaries = agent_binaries;
    app.set_config_context(active_config_path, loaded_config);
    if app.backend.is_outdated_daemon() {
        app.set_toast(app.t().toast_outdated_daemon());
    }

    let run_result = run_loop(&mut terminal, &mut app);

    restore_terminal()?;
    terminal.show_cursor()?;

    if let Some(pid) = attached_pid {
        println!(
            "Detached from kura daemon (pid {pid}). Agents continue running in the background."
        );
        println!("Run `kura` to reattach, or `kura daemon stop` to stop the daemon.");
    }

    run_result
}

fn connect_or_spawn_daemon(config_path: &Path, cfg: &KuraConfig) -> Result<KuraBackend> {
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

fn stop_daemon_and_wait(client: &IpcClient, socket_path: &Path) -> Result<()> {
    client.shutdown()?;
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && (socket_path.exists() || client.ping()) {
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

fn handle_daemon_command(config_path: &Path, action: DaemonAction) -> Result<()> {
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
                    println!("  issues synced:   {}", status.state.issues.len());
                    println!("  running workers: {workers}");
                    println!("  needs human:     {pending}");
                    println!("  in review:       {reviews}");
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

struct ActiveSessions {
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
            let key = state
                .issue_by_id(&sess.issue_id)
                .map(|i| i.key.clone())
                .unwrap_or_else(|| sess.issue_id.0.clone());
            match sess.role {
                SessionRole::SubWorker => workers.push((sess.id.clone(), key)),
                SessionRole::ParentOrchestrator => {
                    if !parents.iter().any(|(id, _)| id == &sess.issue_id) {
                        parents.push((sess.issue_id.clone(), key));
                    }
                }
            }
        }

        for ctx in &state.parent_contexts {
            if ctx.state == ParentState::Awake && !parents.iter().any(|(id, _)| id == &ctx.issue_id)
            {
                let key = state
                    .issue_by_id(&ctx.issue_id)
                    .map(|i| i.key.clone())
                    .unwrap_or_else(|| ctx.issue_id.0.clone());
                parents.push((ctx.issue_id.clone(), key));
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

struct RestartReport {
    stopped_previous: bool,
    new_pid: u32,
    resumed_workers: Vec<String>,
    rewoke_parents: Vec<String>,
    resume_errors: Vec<String>,
}

fn restart_daemon(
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

fn handle_message_command(config_path: &Path, issue_key: &str, message: &str) -> Result<()> {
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
            "Queued message for parent agent {} (currently awake; will process next).",
            parent_issue.key
        );
    } else {
        println!(
            "Sent message to parent agent {} — parent woken (one-shot).",
            parent_issue.key
        );
    }
    Ok(())
}

fn handle_worker_command(config_path: &Path, action: WorkerAction) -> Result<()> {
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

fn restore_terminal() -> Result<()> {
    disable_raw_mode()?;
    execute!(
        io::stdout(),
        DisableMouseCapture,
        DisableBracketedPaste,
        LeaveAlternateScreen
    )?;
    Ok(())
}

fn diagnose_linear_workspace(
    ws: &kura_core::config::ResolvedLinearWorkspace,
    ws_repos: &[kura_core::config::RepoConfig],
    show_header: bool,
) -> Result<Vec<kura_core::Issue>> {
    let ws_teams: Vec<&str> = ws_repos.iter().map(|r| r.linear_team.as_str()).collect();
    if show_header {
        println!("\nLinear Workspace: {}", ws.display_name());
        println!("  Configured teams: {:?}", ws_teams);
        println!(
            "  Parent label filter: {}",
            ws.normalized_label()
                .unwrap_or("(none — all parent issues)")
        );
        println!(
            "  Parent assignee filter: {}",
            ws.assignee_filter_display()
                .as_deref()
                .unwrap_or("(none — all assignees)")
        );
    }

    if ws.undefined {
        println!("  [ERR] {}", ws.api_key_hint());
        return Ok(Vec::new());
    }

    let Some(api_key) = ws.api_key.clone() else {
        println!("  [ERR] Linear API key missing ({})", ws.api_key_hint());
        return Ok(Vec::new());
    };
    println!("  Linear API key: OK (loaded)");

    let client = kura_core::LinearClient::new(api_key)?;
    let diag = match client.diagnose() {
        Ok(d) => d,
        Err(err) => {
            println!("  [ERR] Linear diagnose failed: {err:#}");
            return Ok(Vec::new());
        }
    };
    println!("\nLinear Viewer: {}", diag.viewer);
    println!("Available Teams:");
    for (key, name) in &diag.teams {
        let marker = if ws_teams.iter().any(|t| t.eq_ignore_ascii_case(key)) {
            "<- configured"
        } else {
            ""
        };
        println!("  - {:<8} {} {}", key, name, marker);
    }

    println!("\nRecent 10 Issues in Workspace:");
    for i in &diag.recent_issues {
        let kind = match &i.parent_key {
            Some(p) => format!("sub of {p}"),
            None => "parent".into(),
        };
        let labels = if i.labels.is_empty() {
            "(no labels)".into()
        } else {
            i.labels.join(", ")
        };
        let assignee = i.assignee.as_deref().unwrap_or("(unassigned)");
        println!(
            "  - {:<10} [team:{} | {} | {} | assignee:{}] labels=[{}] {}",
            i.identifier, i.team_key, kind, i.state_name, assignee, labels, i.title
        );
    }

    if ws_repos.is_empty() {
        return Ok(Vec::new());
    }

    let assignees = ws.normalized_assignees();
    let matched =
        match client.fetch_issues_for_workspace(ws_repos, ws.normalized_label(), &assignees) {
            Ok(m) => m,
            Err(err) => {
                println!("  [ERR] Failed to fetch matching issues: {err:#}");
                return Ok(Vec::new());
            }
        };
    println!(
        "\nCurrent config matches {} issue(s) (parents + subs):",
        matched.len()
    );
    for issue in &matched {
        let repo_name = ws_repos
            .iter()
            .find(|r| r.id == issue.repo_id.0)
            .map(|r| r.name.as_str())
            .unwrap_or(issue.repo_id.0.as_str());
        let prefix = if issue.is_parent() {
            "  -"
        } else {
            "    └─"
        };
        println!(
            "{prefix} {:<10} [{} | {}] {}",
            issue.key,
            issue.status.label(),
            repo_name,
            issue.title
        );
    }

    Ok(matched)
}

fn run_doctor(config_path: &Path) -> Result<()> {
    println!("Config: {}", config_path.display());
    if !config_path.exists() {
        println!("  [ERR] Config file not found. Run `kura init` first.");
        return Ok(());
    }
    let cfg = KuraConfig::load(config_path)?;
    let teams: Vec<&str> = cfg.repos.iter().map(|r| r.linear_team.as_str()).collect();
    println!("  Configured teams: {:?}", teams);
    println!(
        "  Configured parent label filter: {}",
        cfg.linear
            .label
            .as_deref()
            .unwrap_or("(none — all parent issues)")
    );
    println!(
        "  Configured parent assignee filter: {}",
        cfg.linear
            .assignee_filter_display()
            .as_deref()
            .unwrap_or("(none — all assignees)")
    );

    println!("\nRepositories & Review Modes:");
    println!(
        "  Review defaults: mode={}, pr_creation={:?}, local_merge={}, viewer={}, pr_viewer={}",
        cfg.review.mode.label(),
        cfg.review.pr_creation,
        cfg.review.local_merge_strategy.label(),
        cfg.review
            .viewer_command
            .as_deref()
            .unwrap_or("(default: git diff | $PAGER)"),
        cfg.review
            .pr_viewer_command
            .as_deref()
            .unwrap_or("(default: gh pr view --web)")
    );
    for (repo, repo_cfg) in cfg.repositories().iter().zip(cfg.repos.iter()) {
        let path = Path::new(&repo.local_path);
        let configured_mode = repo_cfg.effective_review_mode(cfg.review.mode);
        let ws_tag = match repo_cfg.normalized_linear_workspace() {
            Some(ws) => format!(" | linear_workspace={ws}"),
            None => String::new(),
        };
        if !path.exists() {
            println!(
                "  [ERR] {} -> path does not exist: {}{}",
                repo.name, repo.local_path, ws_tag
            );
        } else {
            let diag = diagnose_repo_review(path, configured_mode);
            let review_info = match &diag.github_remote {
                Some(url) => format!(
                    "review={} (github remote ok, gh_auth={}, remote={url})",
                    diag.effective.label(),
                    diag.gh_authenticated
                ),
                None => format!(
                    "review={} (no GitHub remote -> local diff/merge)",
                    diag.effective.label()
                ),
            };
            if kura_core::git_commit_exists(path, &repo.default_branch) {
                println!(
                    "  [OK]  {} -> {} (branch: {}) | {}{}",
                    repo.name, repo.local_path, repo.default_branch, review_info, ws_tag
                );
            } else if kura_core::git_commit_exists(path, "HEAD") {
                println!(
                    "  [OK]  {} -> {} (default_branch '{}' not found, will fall back to HEAD) | {}{}",
                    repo.name, repo.local_path, repo.default_branch, review_info, ws_tag
                );
            } else {
                println!(
                    "  [ERR] {} -> {} has no git commits yet (HEAD is unborn; run `git add -A && git commit -m \"Initial commit\"` so kura can create worktrees){}",
                    repo.name, repo.local_path, ws_tag
                );
            }
        }
    }

    let workspace_groups = cfg.linear_workspace_groups();
    let multi_workspace = workspace_groups.len() > 1
        || workspace_groups
            .first()
            .is_some_and(|(ws, _)| ws.name.is_some());

    let mut matched = Vec::new();
    if workspace_groups.is_empty() {
        let ws = cfg.linear.resolve_workspace(None);
        matched.extend(diagnose_linear_workspace(&ws, &[], false)?);
    } else {
        for (ws, ws_repos) in &workspace_groups {
            matched.extend(diagnose_linear_workspace(ws, ws_repos, multi_workspace)?);
        }
    }

    let socket_path = cfg.socket_path();
    let ipc = IpcClient::new(&socket_path);
    if let Ok(status) = ipc.fetch_status() {
        println!(
            "\nRunning Daemon: pid {} (protocol v{}, synced {} issue(s))",
            status.pid,
            status.protocol_version,
            status.state.issues.len()
        );
        if let Some(daemon_cfg) = &status.config_path {
            println!("  daemon config:   {daemon_cfg}");
            let expected =
                std::fs::canonicalize(config_path).unwrap_or_else(|_| config_path.to_path_buf());
            let actual =
                std::fs::canonicalize(daemon_cfg).unwrap_or_else(|_| PathBuf::from(daemon_cfg));
            if expected != actual {
                println!(
                    "  [WARN] Daemon is watching {} instead of {}.",
                    actual.display(),
                    expected.display()
                );
            }
        }
        if status.protocol_version != IPC_PROTOCOL_VERSION {
            println!(
                "  [WARN] Outdated daemon (v{}, current binary expects v{IPC_PROTOCOL_VERSION}). Run `kura daemon restart` (or `--force` if workers are active) so config changes reload automatically.",
                status.protocol_version
            );
        } else {
            let daemon_keys: std::collections::HashSet<&str> =
                status.state.issues.iter().map(|i| i.key.as_str()).collect();
            let missing: Vec<&str> = matched
                .iter()
                .map(|i| i.key.as_str())
                .filter(|k| !daemon_keys.contains(k))
                .collect();
            if !missing.is_empty() {
                println!(
                    "  [WARN] {} matched issue(s) not yet in daemon state: {}",
                    missing.len(),
                    missing.join(", ")
                );
                println!("         Press [R] in TUI to sync now, or run `kura daemon restart`.");
            }
        }
    }
    Ok(())
}

fn run_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App) -> Result<()> {
    let tick_rate = Duration::from_millis(250);
    let mut last_tick = Instant::now();
    // Demo data must not reach the terminal's status records (and Rex notifications).
    let mut rex_status = (!app.backend.is_demo()).then(RexStatus::default);
    let mut hyperlinks = hyperlink::HyperlinkWriter::default();
    // Mouse capture reports every pointer move; those alone do not warrant a redraw.
    let mut needs_draw = true;

    loop {
        if needs_draw {
            app.ensure_diff_loaded();
            app.ensure_selected_conflicts_checked();
            // Wrap draw + OSC 8 overlay + hardware cursor placement in synchronized output
            // (DEC mode 2026) so background spinner redraws never flicker or shift the IME
            // preedit anchor.
            let _ = execute!(terminal.backend_mut(), BeginSynchronizedUpdate);
            let draw_res = terminal
                .draw(|frame| ui::render(frame, app))
                .map(|completed| {
                    let spans = app.link_map.spans();
                    if spans.is_empty() && !hyperlinks.has_prev_spans() {
                        None
                    } else {
                        Some((completed.buffer.clone(), spans))
                    }
                });
            if let Ok(Some((buffer, spans))) = &draw_res {
                let _ = hyperlinks.apply(terminal.backend_mut(), buffer, spans);
            }
            let _ = execute!(terminal.backend_mut(), EndSynchronizedUpdate);
            draw_res?;
            needs_draw = false;
        }

        if let Some(launch) = app.pending_viewer.take() {
            let took_terminal = run_external_viewer(terminal, app, launch)?;
            // An interactive viewer (e.g. claude) had the terminal and may have replaced the root record.
            if took_terminal {
                hyperlinks.reset();
                if let Some(rex) = rex_status.as_mut() {
                    rex.invalidate();
                }
            }
            needs_draw = true;
            continue;
        }

        if let Some(cfg_path) = app.pending_config_editor.take() {
            run_config_editor(terminal, app, &cfg_path)?;
            hyperlinks.reset();
            if let Some(rex) = rex_status.as_mut() {
                rex.invalidate();
            }
            needs_draw = true;
            continue;
        }

        let timeout = tick_rate.saturating_sub(last_tick.elapsed());
        if event::poll(timeout)? {
            // Drain all immediately-queued events (e.g. multi-character IME commits)
            // before redrawing so committed text renders cleanly in a single frame.
            loop {
                let ev = event::read()?;
                if !matches!(
                    &ev,
                    Event::Mouse(m)
                        if matches!(m.kind, MouseEventKind::Moved | MouseEventKind::Drag(_))
                ) {
                    needs_draw = true;
                }
                match ev {
                    Event::Key(key)
                        if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) =>
                    {
                        handle_key(app, key);
                        if app.should_quit {
                            if let Some(rex) = rex_status.as_mut() {
                                write_terminal_reports(terminal, &rex.shutdown());
                            }
                            return Ok(());
                        }
                    }
                    Event::Paste(text) => {
                        app.handle_paste(&text);
                    }
                    Event::Mouse(mouse) => app.handle_mouse(mouse),
                    _ => {}
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }

        if last_tick.elapsed() >= tick_rate {
            needs_draw = true;
            app.on_tick();
            if let Some(rex) = rex_status.as_mut() {
                write_terminal_reports(terminal, &rex.update(app.state()));
            }
            last_tick = Instant::now();
        }
    }
}

/// Best-effort: terminals ignore sequences they do not know, and a failed write only loses status.
fn write_terminal_reports(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    reports: &[String],
) {
    if reports.is_empty() {
        return;
    }
    let out = terminal.backend_mut();
    for report in reports {
        let _ = out.write_all(report.as_bytes());
    }
    let _ = out.flush();
}

/// Returns `true` when the viewer took over `kura`'s terminal (so OSC status must be re-sent).
fn run_external_viewer(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    launch: app::ExternalViewerLaunch,
) -> Result<bool> {
    if !launch.interactive {
        let spawn_res = ProcessCommand::new(&launch.program)
            .args(&launch.args)
            .current_dir(&launch.working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let t = app.t();
        match spawn_res {
            Ok(_) => app.set_toast(t.toast_opened(&launch.label)),
            Err(e) => app.set_toast(t.toast_failed_to_open(&launch.label, e)),
        }
        return Ok(false);
    }

    if launch.prefer_rex_floating_pane
        && let Some(rex_session_id) = rex_pane::current_session_id()
        && let Ok(block_id) = rex_pane::open_floating_pane(&rex_session_id, &launch)
    {
        let t = app.t();
        let msg = t.toast_opened_in_rex(&launch.label);
        if let Some(worker_session_id) = launch.resume_session_on_exit {
            if let Some(block_id) = block_id {
                let tx = app.attach_resume_sender();
                let label = launch.label.clone();
                rex_pane::spawn_wait_for_block(rex_session_id, block_id, move || {
                    let _ = tx.send((worker_session_id, label));
                });
                app.set_toast(format!("{msg} — {}", t.attach_rex_auto_resume_note()));
            } else {
                app.set_toast(format!("{msg} — {}", t.attach_exit_note_paused()));
            }
        } else {
            match launch.exit_note {
                Some(note) => app.set_toast(format!("{msg} — {note}")),
                None => app.set_toast(msg),
            }
        }
        return Ok(false);
    }

    restore_terminal()?;
    terminal.show_cursor()?;

    let status = ProcessCommand::new(&launch.program)
        .args(&launch.args)
        .current_dir(&launch.working_dir)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();

    enable_raw_mode()?;
    execute!(
        io::stdout(),
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture
    )?;
    terminal.clear()?;
    app.invalidate_diff_cache();

    let t = app.t();
    let msg = match status {
        Ok(s) if s.success() => t.toast_closed(&launch.label),
        Ok(s) => {
            let code = s
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".into());
            t.toast_exited_with_status(&launch.label, &code)
        }
        Err(e) => t.toast_failed_to_launch(&launch.label, e),
    };
    let note = if let Some(worker_session_id) = launch.resume_session_on_exit {
        match app.resume_session_if_paused(&worker_session_id) {
            Ok(true) => Some("resumed worker".to_string()),
            Ok(false) => None,
            Err(e) => Some(format!("failed to resume worker: {e}")),
        }
    } else {
        launch.exit_note
    };
    match note {
        Some(note) => app.set_toast(format!("{msg} — {note}")),
        None => app.set_toast(msg),
    }
    Ok(true)
}

fn run_config_editor(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    config_path: &Path,
) -> Result<()> {
    let editor_raw = std::env::var("VISUAL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::env::var("EDITOR")
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
        .unwrap_or_else(|| "vi".into());
    let mut parts = editor_raw.split_whitespace();
    let program = parts.next().unwrap_or("vi").to_string();
    let mut args: Vec<String> = parts.map(str::to_string).collect();
    args.push(config_path.to_string_lossy().to_string());

    restore_terminal()?;
    terminal.show_cursor()?;

    let status = ProcessCommand::new(&program)
        .args(&args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .status();

    enable_raw_mode()?;
    execute!(
        io::stdout(),
        EnterAlternateScreen,
        EnableBracketedPaste,
        EnableMouseCapture
    )?;
    terminal.clear()?;

    match status {
        Ok(s) if s.success() => {
            app.reload_config_from_disk();
        }
        Ok(s) => {
            app.set_toast(format!(
                "{program} exited with status {}",
                s.code()
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "signal".into())
            ));
        }
        Err(e) => {
            app.set_toast(format!("Failed to launch {program}: {e}"));
        }
    }
    Ok(())
}

fn handle_key(app: &mut App, key: KeyEvent) {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.should_quit = true;
        return;
    }

    if key.code == KeyCode::Char('Q')
        && !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        && !app.is_text_input_active()
    {
        app.should_quit = true;
        return;
    }

    if app.show_help {
        match key.code {
            KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => app.show_help = false,
            _ => {}
        }
        return;
    }

    if app.modal.is_some() {
        app.pending_g_ttl = 0;
        app.handle_modal_key(key);
        return;
    }

    if app.review_modal.is_some() {
        app.pending_g_ttl = 0;
        app.handle_review_modal_key(key);
        return;
    }

    if app.search_editing {
        app.pending_g_ttl = 0;
        app.handle_search_key(key);
        return;
    }

    if app.settings.is_editing() {
        app.pending_g_ttl = 0;
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
            app.save_settings();
        } else {
            app.handle_settings_edit_key(key);
        }
        return;
    }

    // Vim `gg` chord (jump to top)
    if key.code == KeyCode::Char('g') && !key.modifiers.contains(KeyModifiers::CONTROL) {
        if app.pending_g_ttl > 0 {
            app.pending_g_ttl = 0;
            app.move_top();
        } else {
            app.pending_g_ttl = 4;
        }
        return;
    }
    app.pending_g_ttl = 0;

    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('d') => {
                app.move_half_page_down();
                return;
            }
            KeyCode::Char('u') => {
                app.move_half_page_up();
                return;
            }
            KeyCode::Char('s') if app.view == app::ViewMode::Settings => {
                app.save_settings();
                return;
            }
            _ => {}
        }
    }

    match key.code {
        KeyCode::Char('?') => app.show_help = true,
        KeyCode::Char('/') if matches!(app.view, app::ViewMode::Tree | app::ViewMode::Board) => {
            app.start_search()
        }
        KeyCode::Esc if app.is_searching() => app.clear_search(),
        KeyCode::Char('1') => app.set_view(app::ViewMode::Tree),
        KeyCode::Char('2') => app.set_view(app::ViewMode::Inbox),
        KeyCode::Char('3') => app.set_view(app::ViewMode::Board),
        KeyCode::Char('4') => app.set_view(app::ViewMode::Usage),
        KeyCode::Char('5') | KeyCode::Char(',') => app.set_view(app::ViewMode::Settings),
        KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => app.cycle_view_prev(),
        KeyCode::BackTab => app.cycle_view_prev(),
        KeyCode::Tab => app.cycle_view(),
        KeyCode::Char('r') if app.view != app::ViewMode::Settings => app.cycle_repo_filter(),
        KeyCode::Char('R') => app.sync_linear(),
        KeyCode::Char('b') if app.view != app::ViewMode::Settings => app.toggle_backlog_visible(),
        KeyCode::Char('T') if app.view != app::ViewMode::Settings => {
            app.move_selected_issue_to_todo()
        }
        KeyCode::Char(' ') => {
            if app.view == app::ViewMode::Settings {
                app.settings.activate_selected();
            } else {
                app.toggle_fold_selected_parent();
            }
        }
        KeyCode::Char('j') | KeyCode::Down => app.move_down(),
        KeyCode::Char('k') | KeyCode::Up => app.move_up(),
        KeyCode::Char('G') => app.move_bottom(),
        KeyCode::Char('}') => app.move_next_parent(),
        KeyCode::Char('{') => app.move_prev_parent(),
        KeyCode::Char('h') | KeyCode::Left => app.move_left(),
        KeyCode::Char('l') | KeyCode::Right => app.move_right(),
        KeyCode::Char('S') if app.view == app::ViewMode::Settings => app.save_settings(),
        KeyCode::Char('u') if app.view == app::ViewMode::Settings => app.discard_settings(),
        KeyCode::Char('e') if app.view == app::ViewMode::Settings => app.open_config_in_editor(),
        KeyCode::Char('n') if app.view == app::ViewMode::Settings => app.add_settings_repo(),
        KeyCode::Char('D') if app.view == app::ViewMode::Settings => {
            app.delete_selected_settings_repo()
        }
        KeyCode::Char('o') if app.view != app::ViewMode::Settings => {
            app.diff_scroll = 0;
            app.detail_tab = app::DetailTab::Overview;
        }
        KeyCode::Char('L') if app.view != app::ViewMode::Settings => {
            app.diff_scroll = 0;
            app.detail_tab = app::DetailTab::Logs;
        }
        KeyCode::Char('m') if app.view != app::ViewMode::Settings => {
            app.diff_scroll = 0;
            app.detail_tab = app::DetailTab::ParentMemo;
        }
        KeyCode::Char('d') if app.view != app::ViewMode::Settings => app.open_diff_for_selection(),
        KeyCode::Char('J') if app.view != app::ViewMode::Settings => app.scroll_diff_down(),
        KeyCode::Char('K') if app.view != app::ViewMode::Settings => app.scroll_diff_up(),
        KeyCode::Char('v') if app.view != app::ViewMode::Settings => app.open_external_viewer(),
        KeyCode::Char('O') if app.view != app::ViewMode::Settings => app.open_selected_in_linear(),
        KeyCode::Char('P') if app.view != app::ViewMode::Settings => app.open_create_pr_modal(),
        KeyCode::Char('A') if app.view != app::ViewMode::Settings => app.open_approve_modal(),
        KeyCode::Char('C') if app.view != app::ViewMode::Settings => {
            app.open_request_changes_modal()
        }
        KeyCode::Char('M') if app.view != app::ViewMode::Settings => {
            app.open_resolve_conflicts_modal()
        }
        KeyCode::Char('s') if app.view != app::ViewMode::Settings => {
            if app.view == app::ViewMode::Usage {
                app.cycle_usage_sort();
            } else {
                app.start_selected_parent();
            }
        }
        KeyCode::Char('S')
            if !matches!(app.view, app::ViewMode::Usage | app::ViewMode::Settings) =>
        {
            app.decompose_selected_parent();
        }
        KeyCode::Char('f')
            if !matches!(app.view, app::ViewMode::Usage | app::ViewMode::Settings) =>
        {
            app.refine_selected_parent();
        }
        KeyCode::Char('w') if app.view != app::ViewMode::Settings => app.wake_selected_parent(),
        KeyCode::Char('W') if app.view != app::ViewMode::Settings => app.open_worker_config_modal(),
        KeyCode::Char('c') if app.view != app::ViewMode::Settings => {
            app.open_parent_message_modal()
        }
        KeyCode::Char('p') if app.view != app::ViewMode::Settings => {
            app.toggle_pause_selected_session()
        }
        KeyCode::Char('t') if app.view != app::ViewMode::Settings => app.attach_selected_worker(),
        KeyCode::Char('a') if app.view != app::ViewMode::Settings => {
            if app.view == app::ViewMode::Usage {
                app.toggle_usage_archived();
            } else {
                app.open_attention_for_selection();
            }
        }
        KeyCode::Char('x') if app.view != app::ViewMode::Settings => {
            app.dismiss_attention_for_selection()
        }
        KeyCode::Enter => {
            if app.view == app::ViewMode::Settings {
                app.settings.activate_selected();
            } else {
                app.open_attention_for_selection();
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    fn press_shift_q(app: &mut App) {
        handle_key(app, press(KeyCode::Char('Q'), KeyModifiers::SHIFT));
    }

    fn press_q(app: &mut App) {
        handle_key(app, press(KeyCode::Char('q'), KeyModifiers::NONE));
    }

    /// One app per screen where letter keys act as shortcuts: each view, help, and the selection modals.
    fn shortcut_screens() -> Vec<(&'static str, App)> {
        let mut screens = Vec::new();
        for (name, view) in [
            ("tree", app::ViewMode::Tree),
            ("inbox", app::ViewMode::Inbox),
            ("board", app::ViewMode::Board),
            ("usage", app::ViewMode::Usage),
            ("settings", app::ViewMode::Settings),
        ] {
            let mut app = App::new(KuraEngine::with_demo_data());
            app.set_view(view);
            screens.push((name, app));
        }

        let mut app = App::new(KuraEngine::with_demo_data());
        app.show_help = true;
        screens.push(("help", app));

        let mut app = App::new(KuraEngine::with_demo_data());
        let issue_id = app.selected_issue_id().unwrap();
        app.review_modal = Some(app::ReviewModal::CreatePr {
            issue_id: issue_id.clone(),
            selected_option: 0,
        });
        screens.push(("create pr modal", app));

        let mut app = App::new(KuraEngine::with_demo_data());
        app.review_modal = Some(app::ReviewModal::Approve {
            issue_id,
            selected_option: 0,
            warn_no_pr_on_github: true,
        });
        screens.push(("approve modal", app));

        let mut app = App::new(KuraEngine::with_demo_data());
        app.modal = Some(app::ActiveModal::Attention(app::AttentionModal {
            attention_id: kura_core::AttentionId("att".into()),
            selected_option: 0,
            custom_mode: false,
            custom_input: app::TextInput::new(),
        }));
        screens.push(("decision modal", app));

        screens
    }

    #[test]
    fn shift_q_quits_from_every_screen() {
        for (name, mut app) in shortcut_screens() {
            press_shift_q(&mut app);
            assert!(app.should_quit, "Q should quit from {name}");
        }

        // Some terminals report Shift+q as an uppercase char without the SHIFT modifier.
        let mut app = App::new(KuraEngine::with_demo_data());
        handle_key(&mut app, press(KeyCode::Char('Q'), KeyModifiers::NONE));
        assert!(app.should_quit);
    }

    #[test]
    fn settings_view_edits_and_saves_config_and_protects_text_input() {
        let dir = std::env::temp_dir().join(format!(
            "kura-tui-settings-e2e-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        KuraConfig::write_starter_config(&cfg_path, Path::new("/tmp/demo-repo")).unwrap();
        let initial = KuraConfig::load(&cfg_path).unwrap();

        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_config_context(Some(cfg_path.clone()), initial);

        // Comma key opens Settings view
        handle_key(&mut app, press(KeyCode::Char(','), KeyModifiers::NONE));
        assert_eq!(app.view, app::ViewMode::Settings);

        // Move to Linear section -> edit `label` with text containing uppercase 'Q'
        handle_key(&mut app, press(KeyCode::Char('h'), KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE)); // Linear
        handle_key(&mut app, press(KeyCode::Char('l'), KeyModifiers::NONE)); // Fields
        handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE)); // label
        handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.settings.is_editing());

        handle_key(&mut app, press(KeyCode::Char('Q'), KeyModifiers::SHIFT));
        handle_key(&mut app, press(KeyCode::Char('A'), KeyModifiers::SHIFT));
        assert!(!app.should_quit, "Q while editing must not quit");
        handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.settings.is_editing());
        assert_eq!(app.settings.draft.linear.label.as_deref(), Some("QA"));

        // Opening $EDITOR while dirty is blocked
        handle_key(&mut app, press(KeyCode::Char('e'), KeyModifiers::NONE));
        assert!(app.pending_config_editor.is_none());

        // Save with Shift+S
        handle_key(&mut app, press(KeyCode::Char('S'), KeyModifiers::SHIFT));
        assert!(!app.settings.is_dirty());
        let persisted = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(persisted.linear.label.as_deref(), Some("QA"));

        // Now `e` queues external editor launch
        handle_key(&mut app, press(KeyCode::Char('e'), KeyModifiers::NONE));
        assert_eq!(
            app.pending_config_editor.as_deref(),
            Some(cfg_path.as_path())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lowercase_q_does_not_quit() {
        for (name, mut app) in shortcut_screens() {
            press_q(&mut app);
            assert!(!app.should_quit, "q should not quit from {name}");
        }
    }

    #[test]
    fn lowercase_q_closes_help() {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.show_help = true;
        press_q(&mut app);
        assert!(!app.show_help);
    }

    #[test]
    fn shift_q_is_typed_into_text_inputs() {
        let mut app = App::new(KuraEngine::with_demo_data());
        let issue_id = app.selected_issue_id().unwrap();
        app.review_modal = Some(app::ReviewModal::RequestChanges {
            issue_id,
            feedback: String::new(),
        });
        press_shift_q(&mut app);
        assert!(!app.should_quit);
        assert!(matches!(
            &app.review_modal,
            Some(app::ReviewModal::RequestChanges { feedback, .. }) if feedback == "Q"
        ));

        let mut app = App::new(KuraEngine::with_demo_data());
        app.open_parent_message_modal();
        press_shift_q(&mut app);
        assert!(!app.should_quit);
        assert!(matches!(
            &app.modal,
            Some(app::ActiveModal::ParentMessage(m)) if m.input.value == "Q"
        ));

        let mut app = App::new(KuraEngine::with_demo_data());
        app.modal = Some(app::ActiveModal::Attention(app::AttentionModal {
            attention_id: kura_core::AttentionId("att".into()),
            selected_option: 0,
            custom_mode: true,
            custom_input: app::TextInput::new(),
        }));
        press_shift_q(&mut app);
        assert!(!app.should_quit);
        assert!(matches!(
            &app.modal,
            Some(app::ActiveModal::Attention(m)) if m.custom_input.value == "Q"
        ));
    }

    #[test]
    fn vim_motions_work_in_tree() {
        let mut app = App::new(KuraEngine::with_demo_data());
        let total = app.tree_rows().len();
        assert!(total > 5);

        handle_key(&mut app, press(KeyCode::Char('G'), KeyModifiers::SHIFT));
        assert_eq!(app.tree_idx, total - 1);

        handle_key(&mut app, press(KeyCode::Char('g'), KeyModifiers::NONE));
        assert_eq!(app.tree_idx, total - 1);
        handle_key(&mut app, press(KeyCode::Char('g'), KeyModifiers::NONE));
        assert_eq!(app.tree_idx, 0);

        handle_key(&mut app, press(KeyCode::Char('}'), KeyModifiers::SHIFT));
        assert!(app.tree_idx > 0);
        assert!(matches!(
            app.tree_rows()[app.tree_idx],
            app::TreeRow::Parent(_)
        ));

        handle_key(&mut app, press(KeyCode::Char('{'), KeyModifiers::SHIFT));
        assert_eq!(app.tree_idx, 0);

        handle_key(&mut app, press(KeyCode::Char('d'), KeyModifiers::CONTROL));
        assert_eq!(app.tree_idx, 5);
        handle_key(&mut app, press(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert_eq!(app.tree_idx, 0);

        handle_key(&mut app, press(KeyCode::Char(' '), KeyModifiers::NONE));
        assert!(app.tree_rows().len() < total);
        handle_key(&mut app, press(KeyCode::Char(' '), KeyModifiers::NONE));
        assert_eq!(app.tree_rows().len(), total);
    }

    fn type_text(app: &mut App, text: &str) {
        for ch in text.chars() {
            handle_key(app, press(KeyCode::Char(ch), KeyModifiers::NONE));
        }
    }

    fn tree_keys(app: &App) -> Vec<String> {
        app.tree_rows()
            .iter()
            .map(|r| app.state().issue_by_id(r.issue_id()).unwrap().key.clone())
            .collect()
    }

    fn board_keys(app: &App) -> Vec<String> {
        app.board_columns()
            .iter()
            .flatten()
            .map(|id| app.state().issue_by_id(id).unwrap().key.clone())
            .collect()
    }

    fn select_tree_key(app: &mut App, key: &str) {
        app.tree_idx = tree_keys(app).iter().position(|k| k == key).unwrap();
    }

    fn issue_status(app: &App, key: &str) -> kura_core::IssueStatus {
        app.state()
            .issues
            .iter()
            .find(|i| i.key == key)
            .unwrap()
            .status
    }

    #[test]
    fn b_toggles_backlog_issues_in_tree_and_board() {
        let mut app = App::new(KuraEngine::with_demo_data());
        assert!(tree_keys(&app).contains(&"CORE-123".to_string()));
        app.set_view(app::ViewMode::Board);
        assert!(board_keys(&app).contains(&"CORE-123".to_string()));

        handle_key(&mut app, press(KeyCode::Char('b'), KeyModifiers::NONE));
        assert!(!board_keys(&app).contains(&"CORE-123".to_string()));
        app.set_view(app::ViewMode::Tree);
        let keys = tree_keys(&app);
        assert!(!keys.contains(&"CORE-123".to_string()));
        assert!(keys.contains(&"CORE-122".to_string()));

        handle_key(&mut app, press(KeyCode::Char('b'), KeyModifiers::NONE));
        assert!(tree_keys(&app).contains(&"CORE-123".to_string()));
    }

    #[test]
    fn hidden_backlog_parent_stays_while_it_has_a_non_backlog_sub_issue() {
        let mut app = App::new(KuraEngine::with_demo_data());
        handle_key(&mut app, press(KeyCode::Char('b'), KeyModifiers::NONE));

        let keys = tree_keys(&app);
        assert!(keys.contains(&"CLI-60".to_string()));
        assert!(keys.contains(&"CLI-61".to_string()));
        app.set_view(app::ViewMode::Board);
        assert!(board_keys(&app).contains(&"CLI-61".to_string()));
    }

    #[test]
    fn shift_t_moves_selected_backlog_issue_to_todo() {
        let mut app = App::new(KuraEngine::with_demo_data());
        select_tree_key(&mut app, "CLI-60");
        assert!(app.available_actions().move_to_todo);

        handle_key(&mut app, press(KeyCode::Char('T'), KeyModifiers::SHIFT));

        assert_eq!(issue_status(&app, "CLI-60"), kura_core::IssueStatus::Ready);
        assert!(!app.available_actions().move_to_todo);
    }

    #[test]
    fn shift_t_ignores_non_backlog_issue() {
        let mut app = App::new(KuraEngine::with_demo_data());
        select_tree_key(&mut app, "CLI-50");
        assert!(!app.available_actions().move_to_todo);

        handle_key(&mut app, press(KeyCode::Char('T'), KeyModifiers::SHIFT));

        assert_eq!(issue_status(&app, "CLI-50"), kura_core::IssueStatus::Ready);
    }

    #[test]
    fn slash_search_filters_tree_by_title_live() {
        let mut app = App::new(KuraEngine::with_demo_data());
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        type_text(&mut app, "jwks");
        assert_eq!(tree_keys(&app), vec!["CORE-100", "CORE-101"]);
        assert_eq!(app.tree_idx, 0);
    }

    #[test]
    fn search_matches_issue_key_case_insensitively_and_shows_children_of_matching_parent() {
        let mut app = App::new(KuraEngine::with_demo_data());
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        type_text(&mut app, "core-120");
        assert_eq!(
            tree_keys(&app),
            vec!["CORE-120", "CORE-121", "CORE-122", "CORE-123"]
        );
    }

    #[test]
    fn search_requires_every_word_to_match() {
        let mut app = App::new(KuraEngine::with_demo_data());
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        type_text(&mut app, "SSO api");
        assert_eq!(tree_keys(&app), vec!["CORE-100", "CORE-102"]);
    }

    #[test]
    fn search_filters_board_cards_by_own_or_parent_match() {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(app::ViewMode::Board);
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        type_text(&mut app, "kura.toml");
        let mut keys = board_keys(&app);
        keys.sort();
        assert_eq!(keys, vec!["CLI-43", "CLI-44", "CLI-50"]);
    }

    #[test]
    fn search_shows_matching_sub_issues_of_folded_parent() {
        let mut app = App::new(KuraEngine::with_demo_data());
        handle_key(&mut app, press(KeyCode::Char(' '), KeyModifiers::NONE));
        assert_eq!(
            tree_keys(&app)[..2],
            ["CORE-100".to_string(), "CORE-120".into()]
        );
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        type_text(&mut app, "jwks");
        assert_eq!(tree_keys(&app), vec!["CORE-100", "CORE-101"]);
    }

    #[test]
    fn search_input_takes_shortcut_keys_as_text() {
        let mut app = App::new(KuraEngine::with_demo_data());
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Char('Q'), KeyModifiers::SHIFT));
        type_text(&mut app, "jsa");
        assert!(!app.should_quit);
        assert!(app.modal.is_none());
        assert_eq!(app.search.value, "Qjsa");
        assert_eq!(app.view, app::ViewMode::Tree);
    }

    #[test]
    fn enter_keeps_search_and_returns_to_navigation_and_esc_clears_it() {
        let mut app = App::new(KuraEngine::with_demo_data());
        let total = app.tree_rows().len();
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        type_text(&mut app, "kura.toml");
        handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
        assert!(!app.search_editing);
        assert_eq!(
            tree_keys(&app),
            vec!["CLI-42", "CLI-43", "CLI-44", "CLI-50"]
        );

        handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE));
        assert_eq!(app.tree_idx, 1);
        assert_eq!(app.search.value, "kura.toml");

        // `/` reopens the current query for editing.
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        assert!(app.search_editing);
        assert_eq!(app.search.value, "kura.toml");
        handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));

        handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.search.value.is_empty());
        assert_eq!(app.tree_rows().len(), total);
    }

    #[test]
    fn esc_while_typing_cancels_search() {
        let mut app = App::new(KuraEngine::with_demo_data());
        let total = app.tree_rows().len();
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        type_text(&mut app, "jwks");
        handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!app.search_editing);
        assert!(app.search.value.is_empty());
        assert_eq!(app.tree_rows().len(), total);
    }

    #[test]
    fn pasting_into_search_input_filters() {
        let mut app = App::new(KuraEngine::with_demo_data());
        handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
        app.handle_paste("JWKS");
        assert_eq!(tree_keys(&app), vec!["CORE-100", "CORE-101"]);
    }

    #[test]
    fn parent_message_modal_sends_utf8_message_and_receives_reply() {
        let mut app = App::new(KuraEngine::with_demo_data());
        let parent_id = app.selected_parent_id().unwrap();
        let before = app
            .state()
            .parent_context(&parent_id)
            .unwrap()
            .messages
            .len();

        handle_key(&mut app, press(KeyCode::Char('c'), KeyModifiers::NONE));
        assert!(matches!(
            app.modal,
            Some(app::ActiveModal::ParentMessage(_))
        ));

        for ch in "進捗教えて！".chars() {
            handle_key(&mut app, press(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        // Test cursor movement & backspace/delete with multi-byte UTF-8 characters:
        // "進捗教えて！" -> Backspace -> "進捗教えて"
        // -> Home, Right x2 -> "進捗|教えて" -> insert 'を' -> "進捗を教えて"
        // -> insert 'X', Left, Delete -> "進捗を教えて"
        handle_key(&mut app, press(KeyCode::Backspace, KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Home, KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Right, KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Right, KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Char('を'), KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Char('X'), KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Left, KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Delete, KeyModifiers::NONE));

        handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));

        // Modal stays open so operator can watch live reply, input cleared
        match &app.modal {
            Some(app::ActiveModal::ParentMessage(m)) => {
                assert!(m.input.value.is_empty());
                assert_eq!(m.input.cursor, 0);
            }
            _ => panic!("Expected ParentMessage modal to stay open"),
        }

        // Verify bracketed paste / multi-char IME paste inserts cleanly with newlines normalized
        app.handle_paste("日本語\nペースト");
        match &app.modal {
            Some(app::ActiveModal::ParentMessage(m)) => {
                assert_eq!(m.input.value, "日本語 ペースト");
                assert_eq!(m.input.cursor, 8);
            }
            _ => panic!("Expected ParentMessage modal"),
        }

        let ctx = app.state().parent_context(&parent_id).unwrap();
        assert_eq!(ctx.messages.len(), before + 1);
        assert_eq!(ctx.messages.last().unwrap().content, "進捗を教えて");

        for _ in 0..6 {
            app.on_tick();
        }
        let ctx = app.state().parent_context(&parent_id).unwrap();
        assert_eq!(ctx.messages.len(), before + 2);
        assert_eq!(
            ctx.messages.last().unwrap().sender,
            kura_core::ParentMessageSender::Parent
        );

        handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.modal.is_none());
    }

    #[test]
    fn t_key_on_running_worker_in_demo_only_explains_attach() {
        let mut app = App::new(KuraEngine::with_demo_data());
        let idx = app
            .tree_rows()
            .iter()
            .position(|row| match row {
                app::TreeRow::Sub(id) => app
                    .state()
                    .latest_worker_session_for_issue(id)
                    .is_some_and(|s| s.status == SessionStatus::Running),
                _ => false,
            })
            .expect("demo data has a running worker");
        app.tree_idx = idx;

        handle_key(&mut app, press(KeyCode::Char('t'), KeyModifiers::NONE));

        assert!(app.pending_viewer.is_none());
        let (toast, _) = app.toast.clone().unwrap();
        assert!(toast.contains("--resume"), "{toast}");
    }

    #[test]
    fn shift_o_opens_selected_issue_in_linear() {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.tree_idx = 0;
        let issue_id = app.selected_issue_id().unwrap();
        let url = app
            .state()
            .issue_by_id(&issue_id)
            .unwrap()
            .linear_url
            .clone();
        assert!(!url.is_empty());

        handle_key(&mut app, press(KeyCode::Char('O'), KeyModifiers::SHIFT));

        assert!(app.pending_viewer.is_none());
        let (toast, _) = app.toast.clone().unwrap();
        assert!(toast.contains(&url), "{toast}");
    }

    #[test]
    fn daemon_restart_guards_running_workers_and_force_auto_resumes() {
        use std::sync::{Arc, Mutex};
        use std::thread;

        let sock = std::env::temp_dir().join(format!("kr-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&sock);

        // Start first daemon with demo data (has Running workers CORE-103 and CORE-122)
        let sock1 = sock.clone();
        let h1 = thread::spawn(move || {
            let engine = KuraEngine::with_demo_data();
            kura_core::daemon::run_daemon_with_engine(engine, &sock1).unwrap();
        });

        let client = IpcClient::new(&sock);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline && !client.ping() {
            thread::sleep(Duration::from_millis(20));
        }

        // Snapshot running worker IDs before force-restart
        let initial_status = client.fetch_status().unwrap();
        let running_worker_ids: Vec<SessionId> = initial_status
            .state
            .sessions
            .iter()
            .filter(|s| s.role == SessionRole::SubWorker && s.status == SessionStatus::Running)
            .map(|s| s.id.clone())
            .collect();
        assert!(!running_worker_ids.is_empty());

        // 1) Without --force: refuses to restart and leaves daemon untouched
        let refused = restart_daemon(&client, &sock, false, || Ok(99999));
        let err_msg = refused.err().expect("expected refusal").to_string();
        assert!(err_msg.contains("Refusing to restart"));
        assert!(err_msg.contains("--force"));
        assert!(
            client.ping(),
            "daemon should still be running after refusal"
        );

        // 2) With --force: stops old daemon, spawns new daemon, and auto-resumes interrupted workers
        let h2_slot: Arc<Mutex<Option<thread::JoinHandle<()>>>> = Arc::new(Mutex::new(None));
        let h2_ref = Arc::clone(&h2_slot);
        let sock2 = sock.clone();

        let report = restart_daemon(&client, &sock, true, move || {
            // Simulate new daemon loading previously-running sessions as Paused from SQLite
            let mut engine2 = KuraEngine::with_demo_data();
            engine2.shutdown_all_running();

            let s = sock2.clone();
            let handle = thread::spawn(move || {
                kura_core::daemon::run_daemon_with_engine(engine2, &s).unwrap();
            });
            let c = IpcClient::new(&sock2);
            let dl = Instant::now() + Duration::from_secs(2);
            while Instant::now() < dl && !c.ping() {
                thread::sleep(Duration::from_millis(20));
            }
            *h2_ref.lock().unwrap() = Some(handle);
            Ok(c.fetch_status()?.pid)
        })
        .unwrap();

        h1.join().unwrap();

        assert!(report.stopped_previous);
        assert_eq!(report.resumed_workers.len(), running_worker_ids.len());
        assert!(report.resume_errors.is_empty());

        let after_status = client.fetch_status().unwrap();
        for sid in &running_worker_ids {
            let sess = after_status
                .state
                .sessions
                .iter()
                .find(|s| &s.id == sid)
                .unwrap();
            assert_eq!(sess.status, SessionStatus::Running);
        }

        client.shutdown().unwrap();
        if let Some(h2) = h2_slot.lock().unwrap().take() {
            h2.join().unwrap();
        }
        let _ = std::fs::remove_file(&sock);
    }

    #[test]
    fn cli_lang_flag_parses_en_and_ja() {
        let ja = Cli::try_parse_from(["kura", "--demo", "--lang", "ja"]).unwrap();
        assert!(ja.demo);
        assert_eq!(ja.lang, Some(Language::Ja));

        let en = Cli::try_parse_from(["kura", "--lang", "en"]).unwrap();
        assert_eq!(en.lang, Some(Language::En));

        assert!(Cli::try_parse_from(["kura", "--lang", "fr"]).is_err());
    }

    #[test]
    fn x_dismisses_pending_attention_in_inbox_and_in_attention_modal() {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(app::ViewMode::Inbox);
        let initial_att_count = app.state().pending_attentions(None).len();
        assert!(initial_att_count >= 2);

        // Pressing `x` directly in Inbox dismisses the selected pending attention
        handle_key(&mut app, press(KeyCode::Char('x'), KeyModifiers::NONE));
        assert_eq!(
            app.state().pending_attentions(None).len(),
            initial_att_count - 1
        );

        // Opening AttentionModal and pressing `x` dismisses it and closes the modal
        handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(app.modal, Some(app::ActiveModal::Attention(_))));
        handle_key(&mut app, press(KeyCode::Char('x'), KeyModifiers::NONE));
        assert!(app.modal.is_none());
        assert_eq!(
            app.state().pending_attentions(None).len(),
            initial_att_count - 2
        );
    }

    #[test]
    fn shift_s_decomposes_selected_parent_issue() {
        let mut app = App::new(KuraEngine::with_demo_data());
        let parent_id = app
            .selected_parent_id()
            .expect("demo selects a parent or sub under a parent");
        let subs_before = app.state().sub_issues(&parent_id, None).len();

        handle_key(&mut app, press(KeyCode::Char('S'), KeyModifiers::SHIFT));

        let subs_after = app.state().sub_issues(&parent_id, None).len();
        assert_eq!(subs_after, subs_before + 2);
    }

    #[test]
    fn f_key_refines_selected_backlog_or_ready_parent_without_starting_worker() {
        let mut app = App::new(KuraEngine::with_demo_data());
        // Select a Backlog or Ready parent in the tree.
        let target_idx = app
            .tree_rows()
            .iter()
            .position(|row| {
                app.state().issue_by_id(row.issue_id()).is_some_and(|i| {
                    i.is_parent()
                        && matches!(
                            i.status,
                            kura_core::IssueStatus::Backlog | kura_core::IssueStatus::Ready
                        )
                })
            })
            .expect("demo has a Backlog or Ready parent row");
        app.tree_idx = target_idx;
        let parent_id = app.selected_issue_id().unwrap();
        let initial_status = app.state().issue_by_id(&parent_id).unwrap().status;

        assert!(app.available_actions().refine_parent);

        handle_key(&mut app, press(KeyCode::Char('f'), KeyModifiers::NONE));

        assert_eq!(
            app.state().issue_by_id(&parent_id).unwrap().status,
            initial_status
        );
        assert!(
            app.state()
                .latest_worker_session_for_issue(&parent_id)
                .is_none()
        );
        assert!(
            app.state()
                .pending_attention_for_issue(&parent_id)
                .is_some()
        );
        assert!(app.toast.is_some());
    }

    #[test]
    fn help_bindings_include_refine_key_in_english_and_japanese() {
        let en = i18n::Text::new(kura_core::Language::En).help_bindings();
        let ja = i18n::Text::new(kura_core::Language::Ja).help_bindings();
        assert!(en.iter().any(|(k, d)| *k == "f" && d.contains("Refine")));
        assert!(ja.iter().any(|(k, d)| *k == "f" && d.contains("仕様検討")));
    }
}
