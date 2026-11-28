use super::*;
use crate::notification::NotificationTracker;
use crate::rex_status::RexStatus;
use kura_core::{AgentBackend, Command, ExternalHookEventKind, ExternalHookPayload, TokenUsage};

fn report_external_claude(
    app: &mut App,
    ext_id: &str,
    event: ExternalHookEventKind,
    cwd: &str,
    branch: Option<&str>,
    prompt: Option<&str>,
    tool_summary: Option<&str>,
) {
    let payload = ExternalHookPayload {
        backend: AgentBackend::ClaudeCode,
        external_session_id: ext_id.into(),
        event,
        cwd: cwd.into(),
        branch: branch.map(ToOwned::to_owned),
        git_common_dir: None,
        transcript_path: None,
        model: Some("claude-opus-4-6".into()),
        prompt: prompt.map(ToOwned::to_owned),
        tool_name: tool_summary.map(|_| "Bash".into()),
        tool_summary: tool_summary.map(ToOwned::to_owned),
        message: None,
        notification_type: None,
        pid: Some(std::process::id()),
        rex_block_id: Some("block:ext-ui".into()),
        rex_session_id: Some("session:ext-ui".into()),
        tmux_pane: None,
        token_usage: Some(TokenUsage {
            input_tokens: 500,
            output_tokens: 250,
            cache_creation_input_tokens: 0,
            cache_read_input_tokens: 1_000,
            cost_usd: 0.0,
        }),
    };
    app.backend
        .dispatch(Command::ReportExternalHook(Box::new(payload)))
        .unwrap();
}

#[test]
fn monitor_inbox_tree_and_usage_render_external_sessions() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let first_issue = app.state().issues[0].clone();
    let repo_path = app
        .state()
        .repo_by_id(&first_issue.repo_id)
        .unwrap()
        .local_path
        .clone();

    // Linked external session in WaitingHuman state
    report_external_claude(
        &mut app,
        "ext-linked",
        ExternalHookEventKind::PermissionRequest,
        &repo_path,
        Some(&format!("feat/{}", first_issue.key)),
        None,
        Some("Bash: cargo test"),
    );

    // Unlinked external session in Running state
    report_external_claude(
        &mut app,
        "ext-standalone",
        ExternalHookEventKind::UserPromptSubmit,
        "/tmp/my-side-project",
        Some("main"),
        Some("Investigate memory spike"),
        None,
    );

    // 1. Timeline view shows [EXT] badge, branch, and blocker/prompt summary
    app.set_view(ViewMode::Timeline);
    let backend = TestBackend::new(140, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let tl_screen = screen_text(&terminal);
    assert!(tl_screen.contains("[EXT]"), "timeline screen:\n{tl_screen}");
    assert!(
        tl_screen.contains("EXT:my-side-project"),
        "timeline screen:\n{tl_screen}"
    );
    assert!(
        tl_screen.contains("Bash: cargo test"),
        "timeline screen:\n{tl_screen}"
    );

    // 2. Tree view shows ext! badge on the linked issue
    app.set_view(ViewMode::Tree);
    terminal.draw(|f| render(f, &app)).unwrap();
    let tree_screen = screen_text(&terminal);
    assert!(tree_screen.contains("ext!"), "tree screen:\n{tree_screen}");

    // 3. Inbox sessions table shows EXT:my-side-project & External role
    app.set_view(ViewMode::Inbox);
    terminal.draw(|f| render(f, &app)).unwrap();
    let inbox_screen = screen_text(&terminal);
    assert!(
        inbox_screen.contains("External"),
        "inbox screen:\n{inbox_screen}"
    );

    // 4. Usage view includes unlinked external session row
    let usage_rows = app.usage_rows();
    assert!(
        usage_rows
            .iter()
            .any(|r| r.issue_key == "EXT:my-side-project" && r.total_tokens == 1_750)
    );

    // 5. Dismissing the selected external session in Timeline removes it
    app.set_view(ViewMode::Timeline);
    let standalone_idx = app
        .timeline_sessions()
        .iter()
        .position(|s| s.external_session_id.as_deref() == Some("ext-standalone"))
        .expect("standalone session listed in timeline");
    app.timeline_idx = standalone_idx;
    app.dismiss_or_toggle_mute_for_selection();
    assert!(
        app.state()
            .sessions
            .iter()
            .all(|s| s.external_session_id.as_deref() != Some("ext-standalone"))
    );
}

#[test]
fn notification_tracker_and_rex_status_surface_external_waiting_sessions() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let mut tracker = NotificationTracker::default();
    assert!(tracker.observe(app.state()).is_empty());

    let mut rex = RexStatus::default();
    let _ = rex.update(app.state());

    report_external_claude(
        &mut app,
        "ext-notif-1",
        ExternalHookEventKind::PermissionRequest,
        "/tmp/ad-hoc-repo",
        Some("main"),
        None,
        Some("Bash: rm -rf build"),
    );

    let notifs = tracker.observe(app.state());
    assert!(
        notifs.iter().any(|n| n.level == NotificationLevel::Attention
            && n.issue_key == "EXT:ad-hoc-repo"
            && n.message.contains("Bash: rm -rf build")),
        "expected external attention notification, got: {notifs:?}"
    );

    let oscs = rex.update(app.state());
    assert!(
        oscs.iter()
            .any(|s| s.contains("state=blocked") && s.contains("kind=permission")),
        "expected blocked permission OSC 7501 record, got: {oscs:?}"
    );
}
