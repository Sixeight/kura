use super::*;

#[test]
fn heartbeat_modal_keybindings_open_toggle_trigger_and_close() {
    let mut app = App::new(KuraEngine::with_demo_data());
    assert!(!app.state().heartbeat.enabled);
    assert_eq!(app.state().heartbeat.beat_count, 0);

    // `o h` opens HeartbeatModal.
    handle_key(&mut app, press(KeyCode::Char('o'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('h'), KeyModifiers::NONE));
    assert!(matches!(app.modal, Some(app::ActiveModal::Heartbeat(_))));

    // `e` toggles heartbeat enabled on.
    handle_key(&mut app, press(KeyCode::Char('e'), KeyModifiers::NONE));
    assert!(app.state().heartbeat.enabled);

    // `r` triggers a manual heartbeat run (demo engine executes synchronously).
    handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
    assert_eq!(app.state().heartbeat.beat_count, 1);
    assert!(!app.state().inbox_priorities.is_empty());

    // `Space` toggles heartbeat enabled back off.
    handle_key(&mut app, press(KeyCode::Char(' '), KeyModifiers::NONE));
    assert!(!app.state().heartbeat.enabled);

    // `Esc` closes HeartbeatModal.
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.modal.is_none());

    // Re-open with `o h` and close with `q`.
    handle_key(&mut app, press(KeyCode::Char('o'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('h'), KeyModifiers::NONE));
    assert!(matches!(app.modal, Some(app::ActiveModal::Heartbeat(_))));
    handle_key(&mut app, press(KeyCode::Char('q'), KeyModifiers::NONE));
    assert!(app.modal.is_none());
}

#[test]
fn cli_parses_supervisor_mcp_and_heartbeat_subcommands() {
    // `kura mcp --supervisor` works without `--parent-issue`.
    let sup = Cli::try_parse_from(["kura", "mcp", "--supervisor"]).unwrap();
    assert!(matches!(
        sup.command,
        Some(CliCommand::Mcp {
            parent_issue: None,
            supervisor: true,
            socket: None,
        })
    ));

    // `kura mcp --parent-issue p1` works without `--supervisor`.
    let parent = Cli::try_parse_from(["kura", "mcp", "--parent-issue", "p1"]).unwrap();
    assert!(matches!(
        parent.command,
        Some(CliCommand::Mcp {
            parent_issue: Some(ref id),
            supervisor: false,
            socket: None,
        }) if id == "p1"
    ));

    // `--supervisor` and `--parent-issue` are mutually exclusive.
    assert!(Cli::try_parse_from(["kura", "mcp", "--supervisor", "--parent-issue", "p1"]).is_err());
    // At least one of `--supervisor` or `--parent-issue` is required.
    assert!(Cli::try_parse_from(["kura", "mcp"]).is_err());

    // `kura heartbeat [status|run|enable|disable]`
    let hb_default = Cli::try_parse_from(["kura", "heartbeat"]).unwrap();
    assert!(matches!(
        hb_default.command,
        Some(CliCommand::Heartbeat { action: None })
    ));

    let hb_status = Cli::try_parse_from(["kura", "heartbeat", "status"]).unwrap();
    assert!(matches!(
        hb_status.command,
        Some(CliCommand::Heartbeat {
            action: Some(HeartbeatAction::Status)
        })
    ));

    let hb_run = Cli::try_parse_from(["kura", "heartbeat", "run"]).unwrap();
    assert!(matches!(
        hb_run.command,
        Some(CliCommand::Heartbeat {
            action: Some(HeartbeatAction::Run)
        })
    ));

    let hb_enable = Cli::try_parse_from(["kura", "heartbeat", "enable"]).unwrap();
    assert!(matches!(
        hb_enable.command,
        Some(CliCommand::Heartbeat {
            action: Some(HeartbeatAction::Enable)
        })
    ));

    let hb_disable = Cli::try_parse_from(["kura", "heartbeat", "disable"]).unwrap();
    assert!(matches!(
        hb_disable.command,
        Some(CliCommand::Heartbeat {
            action: Some(HeartbeatAction::Disable)
        })
    ));
}
