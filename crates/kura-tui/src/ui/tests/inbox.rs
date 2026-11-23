use super::*;

#[test]
fn inbox_sessions_table_shows_harness_model_and_effort() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    snapshot.sessions[0].backend = kura_core::AgentBackend::ClaudeCode;
    snapshot.sessions[0].model = "sonnet".into();
    snapshot.sessions[0].effort = Some("low".into());
    snapshot.sessions[1].backend = kura_core::AgentBackend::Codex;
    snapshot.sessions[1].model = String::new();
    snapshot.sessions[1].effort = None;

    let repos = snapshot
        .repos
        .iter()
        .map(|r| kura_core::config::RepoConfig {
            id: r.id.0.clone(),
            name: r.name.clone(),
            path: r.local_path.clone(),
            default_branch: r.default_branch.clone(),
            linear_workspace: None,
            linear_team: r.linear_team.clone(),
            linear_label: None,
            review_mode: None,
        })
        .collect();
    let cfg = kura_core::KuraConfig {
        linear: kura_core::config::LinearConfig {
            api_key: None,
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            label: None,
            assignee: vec![],
            sync_interval_secs: 0,
            workspaces: Default::default(),
            ..Default::default()
        },
        harness: Default::default(),
        max_concurrent_workers: None,
        repos,
        ..Default::default()
    };
    let store = kura_core::InMemoryStore::new(snapshot);
    let runner = kura_core::ClaudeCodeRunner::new("claude");
    let engine = KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    let mut app = App::new(engine);
    app.set_view(ViewMode::Inbox);
    let backend = TestBackend::new(160, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let text = screen_text(&terminal);
    assert!(text.contains("Harness"), "missing Harness header:\n{text}");
    assert!(text.contains("Model"), "missing Model header:\n{text}");
    assert!(text.contains("Effort"), "missing Effort header:\n{text}");
    assert!(
        text.contains("claude-code") && text.contains("sonnet") && text.contains("low"),
        "expected claude-code / sonnet / low in Sessions table:\n{text}"
    );
    assert!(
        text.contains("codex") && text.contains("default"),
        "expected codex / default in Sessions table:\n{text}"
    );
}

#[test]
fn inbox_includes_review_requests_with_details_and_actions() {
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Inbox);

    // Demo data has 2 pending attentions (CORE-121, CORE-102) + 1 InReview issue (CORE-101)
    assert_eq!(app.inbox_items().len(), 3);

    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text(&terminal);
    assert!(
        screen.contains("Attention Inbox (3)"),
        "Inbox count should include review requests:\n{screen}"
    );
    assert!(
        screen.contains("REVIEW") && screen.contains("CORE-101"),
        "Review card for CORE-101 should appear in Inbox:\n{screen}"
    );
    assert!(
        screen.contains("1 review"),
        "Header should show pending review count:\n{screen}"
    );

    // Select the review item (index 2: CORE-101)
    app.inbox_idx = 2;
    let actions = app.available_actions();
    assert!(!actions.resolve_attention);
    assert!(actions.view_diff);
    assert!(actions.approve);
    assert!(actions.request_changes);
    assert!(actions.open_viewer);
    assert!(actions.message_parent);

    terminal.draw(|f| render(f, &app)).unwrap();
    let review_screen = screen_text(&terminal);
    assert!(
        review_screen.contains("Review Details"),
        "Right pane should show Review Details:\n{review_screen}"
    );
    assert!(
        review_screen.contains("READY FOR REVIEW"),
        "Review Details should show READY FOR REVIEW:\n{review_screen}"
    );
    assert!(
        review_screen.contains("A approve"),
        "Footer should advertise approve action for review item:\n{review_screen}"
    );

    // Pressing Enter on a review item in Inbox jumps to Tree Diff view for that issue,
    // even if its parent was collapsed.
    let core100 = issue_id_by_key(&app, "CORE-100");
    app.collapsed_parents.insert(core100.clone());
    app.open_attention_for_selection();
    assert_eq!(app.view, ViewMode::Tree);
    assert_eq!(app.detail_tab, DetailTab::Diff);
    assert!(!app.collapsed_parents.contains(&core100));
    assert_eq!(
        app.selected_issue_id(),
        Some(issue_id_by_key(&app, "CORE-101"))
    );

    // Pressing `d` on a review item in Inbox also jumps to Tree Diff view
    app.set_view(ViewMode::Inbox);
    app.inbox_idx = 2;
    app.detail_tab = DetailTab::Overview;
    app.open_diff_for_selection();
    assert_eq!(app.view, ViewMode::Tree);
    assert_eq!(app.detail_tab, DetailTab::Diff);
    assert_eq!(
        app.selected_issue_id(),
        Some(issue_id_by_key(&app, "CORE-101"))
    );

    // Approving a review item directly from Inbox removes it from the Inbox
    app.set_view(ViewMode::Inbox);
    app.inbox_idx = 2;
    app.open_approve_modal();
    assert!(matches!(
        app.review_modal,
        Some(crate::app::ReviewModal::Approve { .. })
    ));
    app.handle_review_modal_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert!(app.review_modal.is_none());
    assert_eq!(app.inbox_items().len(), 2);
    assert_eq!(app.inbox_idx, 1);
}
