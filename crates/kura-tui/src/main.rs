use anyhow::{Context, Result};
use clap::Parser;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyEventKind, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    BeginSynchronizedUpdate, EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen,
    disable_raw_mode, enable_raw_mode,
};
use kura_core::{
    IssueId, KuraConfig, KuraEngine, RepoId, ReviewConfig, ReviewMode, UiConfig, run_mcp_server,
    run_supervisor_mcp_server,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::collections::HashMap;
use std::io::{self, Write};
use std::panic;
use std::path::Path;
use std::process::{Command as ProcessCommand, Stdio};
use std::time::{Duration, Instant};

mod app;
mod backend;
mod cli;
mod doctor;
mod hyperlink;
mod i18n;
mod input;
mod model_picker;
mod mouse;
mod notification;
mod rex_pane;
mod rex_resume;
mod rex_status;
mod settings;
mod ui;

#[cfg(test)]
mod tests;

use app::App;
use backend::KuraBackend;
use cli::{
    Cli, CliCommand, HeartbeatAction, HooksAction, KnowledgeAction, WorkerAction,
    connect_or_spawn_daemon, handle_daemon_command, handle_heartbeat_command, handle_hook_command,
    handle_hooks_command, handle_knowledge_command, handle_message_command, handle_worker_command,
};
use doctor::run_doctor;
use input::handle_key;
use rex_resume::RexResume;
use rex_status::RexStatus;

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
            CliCommand::Heartbeat { action } => {
                return handle_heartbeat_command(
                    &config_path,
                    action.unwrap_or(HeartbeatAction::Status),
                );
            }
            CliCommand::Knowledge { action } => {
                return handle_knowledge_command(
                    &config_path,
                    action.unwrap_or(KnowledgeAction::Status),
                );
            }
            CliCommand::Hook { harness } => {
                return handle_hook_command(&config_path, harness);
            }
            CliCommand::Hooks { action } => {
                return handle_hooks_command(action.unwrap_or(HooksAction::Status {
                    harness: "claude".into(),
                }));
            }
            CliCommand::Mcp {
                parent_issue,
                supervisor,
                socket,
            } => {
                let socket_path = match socket {
                    Some(p) => p,
                    None => KuraConfig::load(&config_path)
                        .map(|c| c.socket_path())
                        .unwrap_or_else(|_| KuraConfig::default_socket_path()),
                };
                if supervisor {
                    return run_supervisor_mcp_server(&socket_path);
                }
                let parent_issue = parent_issue.ok_or_else(|| {
                    anyhow::anyhow!("Either --parent-issue or --supervisor is required")
                })?;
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

    let rex_resume = RexResume::from_env(
        cli.demo,
        rex_resume::build_current_argv(active_config_path.as_deref(), cli.lang),
    );

    let mut app =
        App::with_backend_and_config(backend, review_config, repo_review_modes, ui_config);
    app.agent_binaries = agent_binaries;
    app.set_config_context(active_config_path, loaded_config);
    if app.backend.is_outdated_daemon() {
        app.set_toast(app.t().toast_outdated_daemon());
    }

    let run_result = run_loop(&mut terminal, &mut app, rex_resume.as_ref());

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

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    app: &mut App,
    rex_resume: Option<&RexResume>,
) -> Result<()> {
    let tick_rate = Duration::from_millis(250);
    let mut last_tick = Instant::now();
    // Demo data must not reach the terminal's status records (and Rex notifications).
    let mut rex_status = (!app.backend.is_demo()).then(RexStatus::default);
    let mut hyperlinks = hyperlink::HyperlinkWriter::default();
    // Mouse capture reports every pointer move; those alone do not warrant a redraw.
    let mut needs_draw = true;

    if let Some(resume) = rex_resume {
        write_terminal_reports(terminal, &[resume.register()]);
    }

    loop {
        if app.drain_async_updates() || ui::take_markdown_dirty() {
            needs_draw = true;
            if let Some(rex) = rex_status.as_mut() {
                write_terminal_reports(terminal, &rex.update(app.state()));
            }
        }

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
                if let Some(resume) = rex_resume {
                    write_terminal_reports(terminal, &[resume.register()]);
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
            if let Some(resume) = rex_resume {
                write_terminal_reports(terminal, &[resume.register()]);
            }
            needs_draw = true;
            continue;
        }

        let until_tick = tick_rate.saturating_sub(last_tick.elapsed());
        let timeout = if app.has_async_work_in_flight() || ui::has_pending_markdown() {
            until_tick.min(Duration::from_millis(25))
        } else {
            until_tick
        };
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
                            if let Some(resume) = rex_resume {
                                write_terminal_reports(terminal, &[resume.clear()]);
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
            if app.on_tick() {
                needs_draw = true;
            }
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
        && let Ok(block_id) =
            rex_pane::open_floating_pane(&rex_session_id, &launch, app.is_compact())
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
