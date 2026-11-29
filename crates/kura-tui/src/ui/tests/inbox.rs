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
            ..Default::default()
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
        review_screen.contains("r review"),
        "Footer should advertise review prefix for review item:\n{review_screen}"
    );

    // Pressing Enter on a review item in Inbox opens the Review Action Menu modal;
    // selecting ViewDiff from the menu jumps to Tree Diff view even if its parent was collapsed.
    let core100 = issue_id_by_key(&app, "CORE-100");
    app.collapsed_parents.insert(core100.clone());
    app.open_attention_for_selection();
    assert!(matches!(
        &app.review_modal,
        Some(crate::app::ReviewModal::Menu { actions, .. })
            if actions.first() == Some(&crate::app::ReviewMenuAction::ViewDiff)
    ));
    app.handle_review_modal_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert!(app.review_modal.is_none());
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

fn app_from_snapshot(snapshot: kura_core::StateSnapshot) -> App {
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
            ..Default::default()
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
        repos,
        ..Default::default()
    };
    let store = kura_core::InMemoryStore::new(snapshot);
    let runner = kura_core::ClaudeCodeRunner::new("claude");
    let engine = KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
    let mut app = App::new(engine);
    app.set_view(ViewMode::Inbox);
    app
}

fn clear_inbox_items(snapshot: &mut kura_core::StateSnapshot) {
    snapshot.attentions.clear();
    for issue in &mut snapshot.issues {
        if issue.status == IssueStatus::InReview {
            issue.status = IssueStatus::Done;
        }
    }
}

fn screen_text_wide_aware(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let area = buf.area;
    (0..area.height)
        .map(|y| {
            let mut row = String::new();
            let mut x = 0u16;
            while x < area.width {
                let sym = buf[(x, y)].symbol();
                row.push_str(sym);
                let step = Span::raw(sym).width().max(1) as u16;
                x = x.saturating_add(step);
            }
            row
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn find_row_y(terminal: &Terminal<TestBackend>, needle: &str) -> usize {
    buffer_rows(terminal)
        .iter()
        .position(|row| row.contains(needle))
        .unwrap_or_else(|| {
            panic!(
                "row containing `{needle}` not found:\n{}",
                screen_text(terminal)
            )
        })
}

#[test]
fn inbox_empty_layout_is_compact_and_expands_sessions_pane() {
    let mut non_empty_app = App::new(KuraEngine::with_demo_data());
    non_empty_app.set_view(ViewMode::Inbox);
    assert!(!non_empty_app.inbox_items().is_empty());

    let mut non_empty_term = Terminal::new(TestBackend::new(160, 40)).unwrap();
    non_empty_term.draw(|f| render(f, &non_empty_app)).unwrap();
    let non_empty_sessions_y = find_row_y(&non_empty_term, "Sessions");

    let mut empty_snapshot = kura_core::seed::demo_snapshot();
    clear_inbox_items(&mut empty_snapshot);
    let empty_app = app_from_snapshot(empty_snapshot);
    assert!(empty_app.inbox_items().is_empty());

    let mut empty_term = Terminal::new(TestBackend::new(160, 40)).unwrap();
    empty_term.draw(|f| render(f, &empty_app)).unwrap();
    let empty_inbox_y = find_row_y(&empty_term, "Attention Inbox (0)");
    let empty_sessions_y = find_row_y(&empty_term, "Sessions");

    // Empty top pane is compact (7 lines + 1 spacing = 8 rows before Sessions).
    assert_eq!(
        empty_sessions_y - empty_inbox_y,
        8,
        "expected compact 7-line empty inbox pane + 1 spacing:\n{}",
        screen_text(&empty_term)
    );
    // Non-empty top pane keeps the 56:44 split, pushing Sessions significantly further down.
    assert!(
        non_empty_sessions_y > empty_sessions_y + 8,
        "expected non-empty Sessions row ({non_empty_sessions_y}) to be much lower than empty ({empty_sessions_y})"
    );
}

#[test]
fn inbox_empty_shows_filtered_hidden_items_in_en_and_ja() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    // Add an empty repository with no pending items while demo items remain in other repos.
    let empty_repo_id = kura_core::RepoId("repo-empty".into());
    snapshot.repos.push(kura_core::Repository {
        id: empty_repo_id.clone(),
        name: "empty-repo".into(),
        local_path: "/tmp/empty-repo".into(),
        default_branch: "main".into(),
        linear_team: "EMP".into(),
        review_owner: Default::default(),
    });

    let mut app = app_from_snapshot(snapshot);
    app.repo_filter = Some(empty_repo_id);
    assert!(app.inbox_items().is_empty());

    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let en = screen_text_wide_aware(&terminal);
    assert!(
        en.contains("empty-repo") && en.contains("3 items are waiting in other repositories"),
        "EN should mention filtered repo name and 3 hidden items:\n{en}"
    );
    assert!(
        en.contains("r switch/clear repo filter") && en.contains("1 Tree view"),
        "EN should show r and 1 next-action hints:\n{en}"
    );

    app.language = kura_core::Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let ja = screen_text_wide_aware(&terminal);
    assert!(
        ja.contains("empty-repo に確認待ちはありません")
            && ja.contains("他のリポジトリに 3 件の確認待ちがあります"),
        "JA should mention filtered repo name and 3 hidden items:\n{ja}"
    );
    assert!(
        ja.contains("r リポジトリフィルタ切替・解除") && ja.contains("1 ツリー画面"),
        "JA should show r and 1 next-action hints:\n{ja}"
    );
}

#[test]
fn inbox_empty_shows_running_agents_for_sessions_and_awake_parents() {
    // Case 1: running sessions present (demo engine keeps seeded Running sessions active)
    let mut engine = KuraEngine::with_demo_data();
    let att_ids: Vec<_> = engine
        .state()
        .pending_attentions(None)
        .into_iter()
        .map(|a| a.id.clone())
        .collect();
    for attention_id in att_ids {
        engine
            .dispatch(kura_core::Command::DismissAttention { attention_id })
            .unwrap();
    }
    let review_ids: Vec<_> = engine
        .state()
        .pending_reviews(None)
        .into_iter()
        .map(|i| i.id.clone())
        .collect();
    for issue_id in review_ids {
        engine
            .dispatch(kura_core::Command::ApproveIssue { issue_id })
            .unwrap();
    }
    assert!(
        engine
            .state()
            .sessions
            .iter()
            .any(|s| s.status == SessionStatus::Running),
        "demo engine should retain running sessions"
    );

    let mut app = App::new(engine);
    app.set_view(ViewMode::Inbox);
    assert!(app.inbox_items().is_empty());

    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let en = screen_text_wide_aware(&terminal);
    assert!(
        en.contains("agents are running")
            && en.contains("sessions are currently running")
            && en.contains("1 Tree view")
            && en.contains("5 Timeline progress"),
        "EN running state should show running message and 1/5 hints:\n{en}"
    );

    app.language = kura_core::Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let ja = screen_text_wide_aware(&terminal);
    assert!(
        ja.contains("エージェント稼働中")
            && ja.contains("件のセッションが稼働中です")
            && ja.contains("1 ツリー画面")
            && ja.contains("5 タイムラインで進捗確認"),
        "JA running state should show running message and 1/5 hints:\n{ja}"
    );

    // Case 2: no running sessions, but an awake parent context exists
    let mut awake_engine = KuraEngine::with_demo_data();
    let att_ids: Vec<_> = awake_engine
        .state()
        .pending_attentions(None)
        .into_iter()
        .map(|a| a.id.clone())
        .collect();
    for attention_id in att_ids {
        awake_engine
            .dispatch(kura_core::Command::DismissAttention { attention_id })
            .unwrap();
    }
    let review_ids: Vec<_> = awake_engine
        .state()
        .pending_reviews(None)
        .into_iter()
        .map(|i| i.id.clone())
        .collect();
    for issue_id in review_ids {
        awake_engine
            .dispatch(kura_core::Command::ApproveIssue { issue_id })
            .unwrap();
    }
    let running_ids: Vec<_> = awake_engine
        .state()
        .sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .map(|s| s.id.clone())
        .collect();
    for session_id in running_ids {
        awake_engine
            .dispatch(kura_core::Command::TogglePauseSession { session_id })
            .unwrap();
    }
    let parent_issue_id = awake_engine.state().parent_contexts[0].issue_id.clone();
    awake_engine
        .dispatch(kura_core::Command::WakeParent {
            issue_id: parent_issue_id,
            reason: "test wake".into(),
        })
        .unwrap();

    let mut awake_app = App::new(awake_engine);
    awake_app.set_view(ViewMode::Inbox);
    assert!(awake_app.inbox_items().is_empty());

    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &awake_app)).unwrap();
    let en_awake = screen_text_wide_aware(&terminal);
    assert!(
        en_awake.contains("1 parent agent is currently awake")
            && en_awake.contains("5 Timeline progress"),
        "EN awake parent state should show awake parent message and 5 hint:\n{en_awake}"
    );

    awake_app.language = kura_core::Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &awake_app)).unwrap();
    let ja_awake = screen_text_wide_aware(&terminal);
    assert!(
        ja_awake.contains("1 件の親エージェントが稼働中です")
            && ja_awake.contains("5 タイムラインで進捗確認"),
        "JA awake parent state should show awake parent message and 5 hint:\n{ja_awake}"
    );
}

#[test]
fn inbox_empty_shows_idle_state_without_misleading_running_message() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    clear_inbox_items(&mut snapshot);
    for s in &mut snapshot.sessions {
        s.status = SessionStatus::Completed;
    }
    for ctx in &mut snapshot.parent_contexts {
        ctx.state = ParentState::Sleeping;
    }

    let mut app = app_from_snapshot(snapshot);
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let en = screen_text_wide_aware(&terminal);
    assert!(
        !en.contains("Agents are running autonomously"),
        "EN idle state must not claim agents are running:\n{en}"
    );
    assert!(
        en.contains("Inbox clear — no active agents")
            && en.contains("1 start an issue in Tree")
            && en.contains("R sync Linear"),
        "EN idle state should describe idle state and show 1/R hints:\n{en}"
    );

    app.language = kura_core::Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let ja = screen_text_wide_aware(&terminal);
    assert!(
        !ja.contains("自律的に稼働中"),
        "JA idle state must not claim agents are running:\n{ja}"
    );
    assert!(
        ja.contains("確認待ちはありません — 稼働中のエージェントはありません")
            && ja.contains("1 ツリー画面からイシューを開始")
            && ja.contains("R Linear 同期"),
        "JA idle state should describe idle state and show 1/R hints:\n{ja}"
    );
}
