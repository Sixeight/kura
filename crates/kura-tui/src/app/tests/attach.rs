use super::*;

#[test]
fn attach_to_running_worker_pauses_then_resumes_session_in_worktree() {
    let sess = worker(SessionStatus::Running, Some("ext-123"), existing_dir());
    let plan = plan_attach(&sess, "ENG-2", &custom_binaries()).unwrap();
    assert!(plan.pause_first);
    assert_eq!(plan.launch.resume_session_on_exit, Some(sess.id));
    assert_eq!(plan.launch.exit_note, None);
    assert_eq!(plan.launch.program, "/opt/bin/claude");
    assert_eq!(plan.launch.args, vec!["--resume", "ext-123"]);
    assert_eq!(plan.launch.label, "Claude Code session (ENG-2)");
    assert_eq!(Some(plan.launch.working_dir), existing_dir());
    assert!(plan.launch.interactive);
    assert!(plan.launch.prefer_rex_floating_pane);
}

#[test]
fn attach_uses_backend_specific_binary_and_resume_args() {
    let bins = custom_binaries();

    let codex = worker_with_backend(
        AgentBackend::Codex,
        SessionStatus::Running,
        Some("019c-thread"),
        existing_dir(),
    );
    let plan = plan_attach(&codex, "ENG-3", &bins).unwrap();
    assert!(plan.pause_first);
    assert_eq!(plan.launch.program, "/opt/bin/codex");
    assert_eq!(plan.launch.args, vec!["resume", "019c-thread"]);
    assert_eq!(plan.launch.label, "Codex session (ENG-3)");

    let agy = worker_with_backend(
        AgentBackend::Antigravity,
        SessionStatus::Paused,
        Some("conv-456"),
        existing_dir(),
    );
    let plan = plan_attach(&agy, "ENG-4", &bins).unwrap();
    assert!(!plan.pause_first);
    assert_eq!(plan.launch.program, "/opt/bin/antigravity");
    assert_eq!(plan.launch.args, vec!["--conversation", "conv-456"]);
    assert_eq!(plan.launch.label, "Antigravity session (ENG-4)");

    let grok = worker_with_backend(
        AgentBackend::GrokBuild,
        SessionStatus::Completed,
        Some("grok-789"),
        existing_dir(),
    );
    let plan = plan_attach(&grok, "ENG-5", &bins).unwrap();
    assert!(!plan.pause_first);
    assert_eq!(plan.launch.program, "/opt/bin/grok");
    assert_eq!(plan.launch.args, vec!["--resume", "grok-789"]);
    assert_eq!(plan.launch.label, "Grok Build session (ENG-5)");

    let sim = worker_with_backend(
        AgentBackend::Simulated,
        SessionStatus::Running,
        Some("sim-1"),
        existing_dir(),
    );
    assert!(plan_attach(&sim, "ENG-6", &bins).is_err());
}

#[test]
fn attach_to_stopped_worker_does_not_pause() {
    let bins = AgentBinaries::default();
    for status in [
        SessionStatus::Paused,
        SessionStatus::WaitingHuman,
        SessionStatus::Completed,
        SessionStatus::Failed,
    ] {
        let sess = worker(status, Some("ext-123"), existing_dir());
        let plan = plan_attach(&sess, "ENG-2", &bins).unwrap();
        assert!(!plan.pause_first, "{status:?}");
        assert_eq!(plan.launch.resume_session_on_exit, None, "{status:?}");
        assert_eq!(
            plan.launch.exit_note.is_some(),
            status == SessionStatus::Paused,
            "{status:?}"
        );
    }
}

#[test]
fn on_tick_resumes_paused_worker_when_attach_exit_arrives_and_ignores_running() {
    let mut app = App::new(kura_core::KuraEngine::with_demo_data());
    let session_id = app
        .state()
        .sessions
        .iter()
        .find(|s| s.role == SessionRole::SubWorker && s.status == SessionStatus::Running)
        .expect("demo data has a running worker")
        .id
        .clone();

    // Pause the worker as attach_selected_worker would.
    app.backend
        .dispatch(Command::TogglePauseSession {
            session_id: session_id.clone(),
        })
        .unwrap();
    assert_eq!(
        app.state()
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .unwrap()
            .status,
        SessionStatus::Paused
    );

    let tx = app.attach_resume_sender();
    tx.send((session_id.clone(), "Codex session (CORE-103)".into()))
        .unwrap();
    app.on_tick();

    assert_eq!(
        app.state()
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .unwrap()
            .status,
        SessionStatus::Running
    );
    let (toast, _) = app.toast.clone().unwrap();
    assert!(toast.contains("resumed worker"), "{toast}");

    // A second exit notification when already Running must not toggle it back to Paused.
    tx.send((session_id.clone(), "Codex session (CORE-103)".into()))
        .unwrap();
    app.on_tick();
    assert_eq!(
        app.state()
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .unwrap()
            .status,
        SessionStatus::Running
    );
}

#[test]
fn attach_refuses_without_session_id_or_worktree() {
    let bins = AgentBinaries::default();
    let no_ext = worker(SessionStatus::Running, None, existing_dir());
    assert!(plan_attach(&no_ext, "ENG-2", &bins).is_err());

    let no_wt = worker(SessionStatus::Running, Some("ext-123"), None);
    assert!(plan_attach(&no_wt, "ENG-2", &bins).is_err());

    let missing_wt = worker(
        SessionStatus::Running,
        Some("ext-123"),
        Some("/nonexistent/kura/worktree".into()),
    );
    assert!(plan_attach(&missing_wt, "ENG-2", &bins).is_err());
}
