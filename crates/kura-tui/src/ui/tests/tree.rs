use super::*;

#[test]
fn issue_header_shows_linear_state_priority_assignee_and_labels() {
    let backend = TestBackend::new(140, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);

    // CORE-100 has no Linear fields yet (e.g. before the first sync)
    terminal.draw(|f| render(f, &app)).unwrap();
    assert!(!buffer_rows(&terminal).iter().any(|r| r.contains("Linear:")));

    // CORE-101 carries Linear fields in the demo data
    let core101 = issue_id_by_key(&app, "CORE-101");
    app.select_issue_in_tree(&core101);
    terminal.draw(|f| render(f, &app)).unwrap();
    let rows = buffer_rows(&terminal);
    let row = rows
        .iter()
        .find(|r| r.contains("Linear: In Review"))
        .expect("Linear fields line is drawn");
    assert!(row.contains("High"), "{row}");
    assert!(row.contains("Alice"), "{row}");
    assert!(row.contains("backend, auth"), "{row}");
}

#[test]
fn tree_rows_show_linear_state_name_for_parents_and_sub_issues() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    // Parent with sub-issues (CORE-100)
    snapshot
        .issues
        .iter_mut()
        .find(|i| i.key == "CORE-100")
        .unwrap()
        .linear_fields = Some(kura_core::LinearFields {
        state_name: "In Progress".into(),
        priority: 0,
        assignee: None,
        labels: vec![],
    });
    // Standalone parent without sub-issues (CLI-50)
    snapshot
        .issues
        .iter_mut()
        .find(|i| i.key == "CLI-50")
        .unwrap()
        .linear_fields = Some(kura_core::LinearFields {
        state_name: "Todo".into(),
        priority: 0,
        assignee: None,
        labels: vec![],
    });
    // Sub-issue with blank state_name should not render empty brackets
    snapshot
        .issues
        .iter_mut()
        .find(|i| i.key == "CORE-102")
        .unwrap()
        .linear_fields = Some(kura_core::LinearFields {
        state_name: "   ".into(),
        priority: 0,
        assignee: None,
        labels: vec![],
    });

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
    app.set_view(ViewMode::Tree);
    // Collapse CORE-120 and CLI-42 so CLI-50 fits inside the viewport.
    app.collapsed_parents
        .insert(kura_core::IssueId("issue-core-120".into()));
    app.collapsed_parents
        .insert(kura_core::IssueId("issue-cli-42".into()));

    let backend = TestBackend::new(160, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let left_rows: Vec<String> = buffer_rows(&terminal)
        .into_iter()
        .map(|r| r.chars().take(72).collect())
        .collect();
    let left_pane = left_rows.join("\n");

    let find_row = |key: &str| {
        left_rows
            .iter()
            .find(|r| r.contains(key))
            .unwrap_or_else(|| panic!("{key} should be visible in left tree pane:\n{left_pane}"))
    };

    assert!(
        find_row("CORE-100").contains("[In Progress]"),
        "parent with sub-issues should show Linear state:\n{left_pane}"
    );
    assert!(
        find_row("CORE-101").contains("[In Review]"),
        "sub-issue should show Linear state:\n{left_pane}"
    );
    assert!(
        find_row("CLI-50").contains("[Todo]"),
        "standalone parent should show Linear state:\n{left_pane}"
    );
    assert!(
        !find_row("CORE-102").contains("[]"),
        "blank Linear state_name should not render empty brackets:\n{left_pane}"
    );
    assert!(
        !find_row("CORE-103").contains('['),
        "issue without Linear fields should not render state brackets:\n{left_pane}"
    );
}

#[test]
fn overview_shows_completed_worker_report() {
    let backend = TestBackend::new(140, 50);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);
    let core101 = issue_id_by_key(&app, "CORE-101");
    app.tree_idx = app
        .tree_rows()
        .iter()
        .position(|r| r.issue_id() == &core101)
        .unwrap();
    app.detail_tab = DetailTab::Overview;

    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text(&terminal);
    assert!(screen.contains("Worker Report"), "{screen}");
    assert!(
        screen.contains("cargo test auth::oidc: 14 passed"),
        "{screen}"
    );
}

#[test]
fn header_shows_hidden_backlog_and_footer_offers_agent_prefix_on_backlog_issue() {
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.tree_idx = app
        .tree_rows()
        .iter()
        .position(|r| app.state().issue_by_id(r.issue_id()).unwrap().key == "CORE-123")
        .unwrap();
    assert!(app.available_actions().move_to_todo);
    terminal.draw(|f| render(f, &app)).unwrap();
    let rows = buffer_rows(&terminal);
    assert!(rows[38].contains("a agent"), "{}", rows[38]);
    assert!(!screen_text(&terminal).contains("backlog hidden"));

    // Opening the `a` prefix shows `Move Backlog to Todo` enabled
    app.pending_prefix = Some(crate::app::KeyPrefix::Agent);
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    assert!(screen_text(&terminal).contains("Move Backlog to Todo"));
    app.pending_prefix = None;

    app.toggle_backlog_visible();
    app.toast = None;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    assert!(screen_text(&terminal).contains("backlog hidden"));
}

#[test]
fn tree_detail_of_parent_without_sub_issues_shows_its_worker() {
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    let childless = issue_id_by_key(&app, "CLI-50");
    app.set_view(ViewMode::Tree);
    app.tree_idx = app
        .tree_rows()
        .iter()
        .position(|r| r.issue_id() == &childless)
        .unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let before_start = screen_text(&terminal);
    assert!(!before_start.contains("(0/0)"));
    assert!(!before_start.contains("Queued — waiting"));
    let childless_row = before_start
        .lines()
        .find(|l| l.contains("▎") && l.contains("CLI-50"))
        .unwrap();
    assert!(!childless_row.contains("▾"));
    assert!(!childless_row.contains("(Ready)"));
    assert!(childless_row.contains(IssueStatus::Ready.icon()));

    app.start_selected_parent();
    wait_for_worker(&mut app, &childless);
    assert_eq!(
        app.state().parent_context(&childless).unwrap().state,
        ParentState::Sleeping
    );
    terminal.draw(|f| render(f, &app)).unwrap();
    let running_screen = screen_text(&terminal);
    assert!(running_screen.contains("Recent Logs"));
    let expected_spinner = spinner_char(app.state().tick_count);
    let worker_pct = app
        .state()
        .latest_worker_session_for_issue(&childless)
        .unwrap()
        .progress_pct;
    let running_row = running_screen
        .lines()
        .find(|l| l.contains("▎") && l.contains("CLI-50"))
        .expect("childless parent row should be rendered");
    assert!(
        running_row.contains(expected_spinner)
            && running_row.contains(&format!("{worker_pct}%"))
            && !running_row.contains("(Running)"),
        "childless parent row should render like a Sub Issue while worker is active: {running_row}"
    );

    app.toggle_pause_selected_session();
    terminal.draw(|f| render(f, &app)).unwrap();
    let paused_row = screen_text(&terminal)
        .lines()
        .find(|l| l.contains("▎") && l.contains("CLI-50"))
        .unwrap()
        .to_string();
    assert!(
        paused_row.contains(IssueStatus::InProgress.icon()) && paused_row.contains("paused"),
        "paused childless parent row should show status icon and paused badge: {paused_row}"
    );
    app.toggle_pause_selected_session();

    app.detail_tab = DetailTab::Logs;
    terminal.draw(|f| render(f, &app)).unwrap();
    let logs = screen_text(&terminal);
    assert!(!logs.contains("Sub-Issue Event Stream"));
    assert!(logs.contains("git worktree add"));

    app.detail_tab = DetailTab::Diff;
    app.ensure_diff_loaded();
    terminal.draw(|f| render(f, &app)).unwrap();
    assert!(!screen_text(&terminal).contains("Select a Sub Issue"));
}

#[test]
fn archived_issues_are_hidden_from_tree_board_and_inbox() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    // Archive parent CORE-120 (which has sub-issues CORE-121 with pending attention & CORE-122 running)
    // and archive sub-issue CORE-101 under active parent CORE-100.
    for issue in &mut snapshot.issues {
        if issue.key == "CORE-120" || issue.key == "CORE-101" {
            issue.status = IssueStatus::Archived;
        }
    }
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

    // Tree rows must hide archived parent CORE-120, its sub-issues CORE-121/122, and archived sub CORE-101
    let tree_keys: Vec<String> = app
        .tree_rows()
        .iter()
        .map(|r| app.state().issue_by_id(r.issue_id()).unwrap().key.clone())
        .collect();
    assert!(tree_keys.iter().any(|k| k == "CORE-100"));
    assert!(tree_keys.iter().any(|k| k == "CORE-102"));
    assert!(!tree_keys.iter().any(|k| k == "CORE-101"));
    assert!(!tree_keys.iter().any(|k| k == "CORE-120"));
    assert!(!tree_keys.iter().any(|k| k == "CORE-121"));
    assert!(!tree_keys.iter().any(|k| k == "CORE-122"));

    // Archived sub-issue CORE-101 still counts toward parent CORE-100's progress
    let p1_id = issue_id_by_key(&app, "CORE-100");
    assert_eq!(app.state().parent_progress(&p1_id), (1, 4));

    // Board columns must hide archived issues and children of archived parents
    let board_keys: Vec<String> = app
        .board_columns()
        .into_iter()
        .flatten()
        .map(|id| app.state().issue_by_id(&id).unwrap().key.clone())
        .collect();
    assert!(!board_keys.iter().any(|k| k == "CORE-101"));
    assert!(!board_keys.iter().any(|k| k == "CORE-120"));
    assert!(!board_keys.iter().any(|k| k == "CORE-121"));
    assert!(!board_keys.iter().any(|k| k == "CORE-122"));

    // Inbox pending attentions must hide attentions belonging to archived parent's sub-issues
    let pending_keys: Vec<String> = app
        .state()
        .pending_attentions(None)
        .iter()
        .map(|a| app.state().issue_by_id(&a.issue_id).unwrap().key.clone())
        .collect();
    assert!(pending_keys.iter().any(|k| k == "CORE-102"));
    assert!(!pending_keys.iter().any(|k| k == "CORE-121"));

    // Render all views to ensure no panic; Tree and Board must not render archived keys at all.
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    for view in [ViewMode::Tree, ViewMode::Board] {
        app.set_view(view);
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = screen_text(&terminal);
        assert!(
            !text.contains("CORE-120"),
            "view={view:?} should not render archived parent CORE-120"
        );
        assert!(
            !text.contains("CORE-121"),
            "view={view:?} should not render sub-issue CORE-121 of archived parent"
        );
        assert!(
            !text.contains("CORE-122"),
            "view={view:?} should not render sub-issue CORE-122 of archived parent"
        );
    }

    // Inbox renders without panic and hides archived issues from Attention Inbox & Sessions table
    app.set_view(ViewMode::Inbox);
    terminal.draw(|f| render(f, &app)).unwrap();
    let inbox_text = screen_text(&terminal);
    assert!(
        !inbox_text.contains("Attention Inbox (2)"),
        "archived parent's pending attention must not be counted in Inbox"
    );
    assert!(inbox_text.contains("Attention Inbox (1)"));
    assert!(
        !inbox_text.contains("CORE-122  api-server"),
        "archived parent's worker session must not appear in Inbox Sessions table"
    );
    assert!(
        !inbox_text.contains("CORE-101  api-server"),
        "archived sub-issue's worker session must not appear in Inbox Sessions table"
    );
    assert!(inbox_text.contains("CORE-102  api-server"));
}

#[test]
fn tree_adds_blank_line_between_parents_but_not_sub_issues() {
    let backend = TestBackend::new(140, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);

    // Collapse CLI-42 so it sits directly above standalone parent CLI-50,
    // while keeping CORE-100, CORE-120, and CLI-60 expanded.
    app.collapsed_parents
        .insert(kura_core::IssueId("issue-cli-42".into()));

    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text(&terminal);
    let lines: Vec<&str> = screen.lines().collect();
    let line_of = |key: &str| {
        lines
            .iter()
            .position(|l| {
                // Inspect only the left Tasks pane so Detail pane text never matches.
                let left_pane: String = l.chars().take(60).collect();
                left_pane.contains(key)
            })
            .unwrap_or_else(|| panic!("{key} should be visible in tree pane:\n{screen}"))
    };

    // Parent -> Sub and Sub -> Sub stay compact without blank lines.
    // Under CORE-100, WaitingHuman (CORE-102) sorts before InReview (CORE-101).
    let core_100 = line_of("CORE-100");
    let core_102 = line_of("CORE-102");
    assert_eq!(
        core_102,
        core_100 + 1,
        "no blank line expected between parent and sub:\n{screen}"
    );
    assert_eq!(
        line_of("CORE-101"),
        core_102 + 1,
        "no blank line expected between sub rows:\n{screen}"
    );

    // Every Parent row after the first is preceded by a blank line.
    assert_eq!(
        line_of("CORE-120"),
        line_of("CORE-104") + 2,
        "blank line expected before CORE-120:\n{screen}"
    );
    assert_eq!(
        line_of("CLI-42"),
        line_of("CORE-123") + 2,
        "blank line expected before CLI-42:\n{screen}"
    );
    assert_eq!(
        line_of("CLI-50"),
        line_of("CLI-42") + 2,
        "blank line expected before CLI-50:\n{screen}"
    );
    assert_eq!(
        line_of("CLI-60"),
        line_of("CLI-50") + 2,
        "blank line expected before CLI-60:\n{screen}"
    );
}

#[test]
fn overview_latest_message_and_parent_memo_render_markdown_with_line_breaks() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    let parent_id = snapshot.issues[0].id.clone();
    let ctx = snapshot
        .parent_contexts
        .iter_mut()
        .find(|c| c.issue_id == parent_id)
        .expect("parent context exists");
    ctx.summary = "## 進捗\n- **SIX-40** (`O` キー) 完了\n- `SIX-41` 確認中".into();
    ctx.plan = vec![
        "[x] **Step 1**: `main.rs` 更新".into(),
        "[!] `tree_view.rs` の確認".into(),
    ];
    ctx.decisions = vec!["**Markdown** を `ratatui` の `Line` に変換する".into()];
    ctx.messages.push(kura_core::ParentMessage {
        sender: kura_core::ParentMessageSender::Parent,
        content: "ソースコードを確認したところ、`main` に入っている。\n- **SIX-40 (`O` で Linear を開く)**: `30848e3b`\n1. **バイナリ未再ビルド**: 再起動が必要".into(),
        timestamp: chrono::Utc::now(),
        delivered: true,
    });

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
    app.set_view(ViewMode::Tree);
    app.detail_tab = DetailTab::Overview;

    let backend = TestBackend::new(160, 46);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let overview_rows = buffer_rows(&terminal);
    let overview_text = overview_rows.join("\n");
    assert!(
        !overview_text.contains("**SIX-40"),
        "bold markers should be stripped in Overview:\n{overview_text}"
    );
    assert!(
        !overview_text.contains("`main`"),
        "inline code backticks should be stripped in Overview:\n{overview_text}"
    );
    let bullet_row = overview_rows
        .iter()
        .position(|r| r.contains("• SIX-40 (") && r.contains("30848e3b"))
        .unwrap_or_else(|| panic!("bullet list line should render separately:\n{overview_text}"));
    let numbered_row = overview_rows
        .iter()
        .position(|r| r.contains("1. ") && r.contains("再 起 動"))
        .unwrap_or_else(|| panic!("numbered list line should render separately:\n{overview_text}"));
    assert!(
        numbered_row > bullet_row,
        "numbered list must appear on a later line than bullet list:\n{overview_text}"
    );

    // Switch to Parent Memo tab and verify Summary, Plan, Decisions, and Messages
    app.detail_tab = DetailTab::ParentMemo;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let memo_rows = buffer_rows(&terminal);
    let memo_text = memo_rows.join("\n");
    assert!(
        !memo_text.contains("**"),
        "bold markers should be stripped in Parent Memo:\n{memo_text}"
    );
    assert!(
        !memo_text.contains('`'),
        "backticks should be stripped in Parent Memo:\n{memo_text}"
    );
    assert!(
        memo_text.contains("進 捗") && !memo_text.contains("## "),
        "heading prefix should be stripped in Parent Memo summary:\n{memo_text}"
    );
    assert!(
        memo_text.contains("✓ Step 1: main.rs"),
        "completed plan step should render formatted:\n{memo_text}"
    );
    assert!(
        memo_text.contains("· Markdown ") && memo_text.contains("ratatui"),
        "decision should render formatted:\n{memo_text}"
    );
    let memo_bullet_row = memo_rows
        .iter()
        .position(|r| r.contains("• SIX-40 (") && r.contains("30848e3b"))
        .unwrap_or_else(|| panic!("message bullet list missing in Parent Memo:\n{memo_text}"));
    let memo_numbered_row = memo_rows
        .iter()
        .position(|r| r.contains("1. ") && r.contains("再 起 動"))
        .unwrap_or_else(|| panic!("message numbered list missing in Parent Memo:\n{memo_text}"));
    assert!(
        memo_numbered_row > memo_bullet_row,
        "message lines must keep line breaks in Parent Memo:\n{memo_text}"
    );
}

#[test]
fn overview_shows_phase_stepper_intent_checklist_and_milestones_without_live_log_strip() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);
    let running_id = app
        .state()
        .sessions
        .iter()
        .find(|s| s.status == SessionStatus::Running)
        .map(|s| s.issue_id.clone())
        .expect("demo has a running worker");
    let running_key = app.state().issue_by_id(&running_id).unwrap().key.clone();
    app.select_issue_in_tree(&running_id);

    let mut terminal = Terminal::new(TestBackend::new(150, 44)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let text = screen_text(&terminal);

    assert!(
        !text.contains("Live ("),
        "Raw-log Live strip should no longer appear in Tree view:\n{text}"
    );
    assert!(
        text.contains("Explore") && text.contains("Implement") && text.contains("Verify"),
        "Overview should render 4-stage phase stepper:\n{text}"
    );
    assert!(
        text.contains("Focus     ▸"),
        "Overview should highlight human-readable focus summary:\n{text}"
    );
    assert!(
        text.contains("Checklist ("),
        "Overview should render structured Todo checklist:\n{text}"
    );
    assert!(
        text.contains("Milestones"),
        "Overview should render milestone trail:\n{text}"
    );
    let worker_pos = text.find("Worker Session").expect("Worker Session heading");
    let desc_pos = text.find("Description").expect("Description heading");
    assert!(
        worker_pos < desc_pos,
        "Active Worker Session should appear above Description"
    );
    assert!(text.contains(&running_key));
}

#[test]
fn monitor_view_renders_parallel_workers_dashboard_and_jumps_to_tree() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Monitor);

    let mut terminal = Terminal::new(TestBackend::new(150, 38)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let text = screen_text(&terminal);

    assert!(
        text.contains("Parallel Workers ("),
        "Monitor view should render Parallel Workers header:\n{text}"
    );
    assert!(
        text.contains("Milestones"),
        "Monitor view should render Milestones timeline:\n{text}"
    );
    assert!(
        text.contains("Explore") && text.contains("Implement"),
        "Monitor cards should show phase stepper:\n{text}"
    );
    assert!(
        text.contains("CORE-103") && text.contains("CORE-122"),
        "Monitor cards should show running parallel workers:\n{text}"
    );

    let expected_issue = app.monitor_sessions()[0].issue_id.clone();
    app.open_selected_monitor_issue();
    assert_eq!(app.view, ViewMode::Tree);
    assert_eq!(app.selected_issue_id(), Some(expected_issue));
}

#[test]
fn logs_tab_auto_tails_and_scrolls_up_from_bottom() {
    let mut demo_app = App::new(KuraEngine::with_demo_data());
    demo_app.set_view(ViewMode::Tree);
    let running_id = demo_app
        .state()
        .sessions
        .iter()
        .find(|s| s.status == SessionStatus::Running)
        .map(|s| s.issue_id.clone())
        .expect("demo has a running worker");
    demo_app.select_issue_in_tree(&running_id);
    demo_app.detail_tab = crate::app::DetailTab::Logs;
    let mut terminal = Terminal::new(TestBackend::new(140, 26)).unwrap();
    terminal.draw(|f| render(f, &demo_app)).unwrap();
    let demo_logs = screen_text(&terminal);
    assert!(
        demo_logs.contains("LIVE"),
        "Running logs tab should show LIVE indicator:\n{demo_logs}"
    );

    let mut snapshot = kura_core::seed::demo_snapshot();
    let sess = snapshot
        .sessions
        .iter_mut()
        .find(|s| s.status == SessionStatus::Running)
        .expect("running session");
    let issue_id = sess.issue_id.clone();
    sess.logs = (0..50)
        .map(|i| kura_core::LogEntry {
            timestamp: chrono::Utc::now(),
            level: kura_core::LogLevel::Tool,
            message: format!("Step #{i:02} executing"),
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
        ..Default::default()
    };
    let store = kura_core::InMemoryStore::new(snapshot);
    let runner = kura_core::ClaudeCodeRunner::new("claude");
    let engine = KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
    let mut app = App::new(engine);
    app.set_view(ViewMode::Tree);
    app.select_issue_in_tree(&issue_id);
    app.detail_tab = crate::app::DetailTab::Logs;

    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let at_bottom = screen_text(&terminal);
    assert!(
        at_bottom.contains("Step #49 executing"),
        "Logs tab should auto-tail to the newest entry:\n{at_bottom}"
    );
    assert!(
        !at_bottom.contains("Step #00 executing"),
        "Oldest entry should be scrolled off-screen at the bottom"
    );

    for _ in 0..15 {
        app.scroll_diff_up();
    }
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let scrolled_up = screen_text(&terminal);
    assert!(
        scrolled_up.contains("↑ +"),
        "Scrolled logs tab should show scroll-up indicator:\n{scrolled_up}"
    );
    assert!(
        scrolled_up.contains("Step #00 executing"),
        "Scrolling up should reveal earliest log entries:\n{scrolled_up}"
    );
}

fn build_tree_test_app(snapshot: kura_core::StateSnapshot) -> App {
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
    app.set_view(ViewMode::Tree);
    app
}

fn find_tree_row_y(terminal: &Terminal<TestBackend>, key: &str) -> u16 {
    buffer_rows(terminal)
        .iter()
        .position(|r| r.chars().take(72).collect::<String>().contains(key))
        .unwrap_or_else(|| {
            panic!(
                "{key} should be visible in tree pane:\n{}",
                screen_text(terminal)
            )
        }) as u16
}

fn find_cell_in_row(
    terminal: &Terminal<TestBackend>,
    y: u16,
    needle: &str,
) -> Option<(u16, ratatui::style::Style)> {
    let buf = terminal.backend().buffer();
    let width = buf.area.width.min(72);
    let mut cells: Vec<(u16, &str)> = Vec::new();
    let mut x = 0u16;
    while x < width {
        let sym = buf[(x, y)].symbol();
        cells.push((x, sym));
        let step = Span::raw(sym).width().max(1) as u16;
        x = x.saturating_add(step);
    }
    let row_str: String = cells.iter().map(|(_, s)| *s).collect();
    let byte_idx = row_str.find(needle)?;
    let mut acc = 0usize;
    for (cx, sym) in cells {
        if acc == byte_idx {
            return Some((cx, buf[(cx, y)].style()));
        }
        acc += sym.len();
    }
    None
}

fn make_agent_review(verdict: kura_core::ReviewVerdict) -> kura_core::AgentReview {
    kura_core::AgentReview {
        verdict,
        summary: "review summary".into(),
        findings: vec![],
        round: 1,
        reviewed_at: chrono::Utc::now(),
        auto_fix_dispatched: false,
        auto_fix_limit_reached: false,
    }
}

#[test]
fn tree_in_review_sub_issue_shows_human_badge_and_yellow_selection() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    // CORE-101 is InReview in demo_snapshot; clear agent_review for the plain InReview case.
    snapshot
        .issues
        .iter_mut()
        .find(|i| i.key == "CORE-101")
        .unwrap()
        .agent_review = None;

    let mut app = build_tree_test_app(snapshot);
    let core101 = issue_id_by_key(&app, "CORE-101");
    app.select_issue_in_tree(&core101);

    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let y = find_tree_row_y(&terminal, "CORE-101");
    let (_, human_style) = find_cell_in_row(&terminal, y, "human")
        .expect("InReview sub-issue should show human badge");
    assert_eq!(human_style.fg, Some(Color::Yellow));
    assert!(human_style.add_modifier.contains(Modifier::BOLD));

    let (_, pointer_style) =
        find_cell_in_row(&terminal, y, "▎").expect("selected row should have pointer");
    assert_eq!(pointer_style.fg, Some(Color::Yellow));
    assert_eq!(pointer_style.bg, Some(Color::Rgb(56, 48, 34)));

    // Japanese locale shows 要確認
    app.language = kura_core::Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let y_ja = find_tree_row_y(&terminal, "CORE-101");
    let (_, ja_style) =
        find_cell_in_row(&terminal, y_ja, "要確認").expect("Japanese locale should show 要確認");
    assert_eq!(ja_style.fg, Some(Color::Yellow));
    assert!(ja_style.add_modifier.contains(Modifier::BOLD));
}

#[test]
fn tree_in_review_sub_issue_shows_human_and_ai_verdict_badges_together() {
    for (verdict, expected_badge, expected_color) in [
        (kura_core::ReviewVerdict::Approved, "AI ✓", Color::Green),
        (
            kura_core::ReviewVerdict::ChangesRequested,
            "AI !",
            Color::Yellow,
        ),
    ] {
        let mut snapshot = kura_core::seed::demo_snapshot();
        snapshot
            .issues
            .iter_mut()
            .find(|i| i.key == "CORE-101")
            .unwrap()
            .agent_review = Some(make_agent_review(verdict));

        let mut app = build_tree_test_app(snapshot);
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();

        let y = find_tree_row_y(&terminal, "CORE-101");
        let (human_x, human_style) = find_cell_in_row(&terminal, y, "human")
            .expect("InReview sub-issue with agent_review should still show human badge");
        assert_eq!(human_style.fg, Some(Color::Yellow));
        assert!(human_style.add_modifier.contains(Modifier::BOLD));

        let (ai_x, ai_style) = find_cell_in_row(&terminal, y, expected_badge)
            .expect("InReview sub-issue should also show AI review verdict badge");
        assert_eq!(ai_style.fg, Some(expected_color));
        assert!(ai_style.add_modifier.contains(Modifier::BOLD));
        assert!(
            human_x < ai_x,
            "human badge should precede AI verdict badge"
        );

        app.language = kura_core::Language::Ja;
        terminal.clear().unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let y_ja = find_tree_row_y(&terminal, "CORE-101");
        assert!(
            find_cell_in_row(&terminal, y_ja, "要確認").is_some(),
            "Japanese locale should show 要確認 alongside {expected_badge}"
        );
        assert!(
            find_cell_in_row(&terminal, y_ja, expected_badge).is_some(),
            "Japanese locale should show {expected_badge}"
        );
    }
}

#[test]
fn tree_childless_parent_matches_sub_issue_review_badges_and_selection() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    {
        let childless = snapshot
            .issues
            .iter_mut()
            .find(|i| i.key == "CLI-50")
            .unwrap();
        childless.status = IssueStatus::InReview;
        childless.agent_review = Some(make_agent_review(kura_core::ReviewVerdict::Approved));
    }

    let mut app = build_tree_test_app(snapshot);
    let cli50 = issue_id_by_key(&app, "CLI-50");
    app.collapsed_parents
        .insert(kura_core::IssueId("issue-core-120".into()));
    app.collapsed_parents
        .insert(kura_core::IssueId("issue-cli-42".into()));
    app.select_issue_in_tree(&cli50);

    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let y = find_tree_row_y(&terminal, "CLI-50");
    let (_, human_style) = find_cell_in_row(&terminal, y, "human")
        .expect("InReview childless parent should show human badge");
    assert_eq!(human_style.fg, Some(Color::Yellow));
    assert!(human_style.add_modifier.contains(Modifier::BOLD));

    let (_, ai_style) = find_cell_in_row(&terminal, y, "AI ✓")
        .expect("InReview childless parent should show AI ✓ badge");
    assert_eq!(ai_style.fg, Some(Color::Green));
    assert!(ai_style.add_modifier.contains(Modifier::BOLD));

    let (_, pointer_style) =
        find_cell_in_row(&terminal, y, "▎").expect("selected childless parent should have pointer");
    assert_eq!(pointer_style.fg, Some(Color::Yellow));
    assert_eq!(pointer_style.bg, Some(Color::Rgb(56, 48, 34)));

    app.language = kura_core::Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let y_ja = find_tree_row_y(&terminal, "CLI-50");
    let (_, ja_style) = find_cell_in_row(&terminal, y_ja, "要確認")
        .expect("Japanese locale should show 要確認 for childless parent");
    assert_eq!(ja_style.fg, Some(Color::Yellow));
    assert!(ja_style.add_modifier.contains(Modifier::BOLD));
    assert!(
        find_cell_in_row(&terminal, y_ja, "AI ✓").is_some(),
        "Japanese locale should keep AI ✓ alongside 要確認 for childless parent"
    );
}

#[test]
fn tree_running_ai_review_shows_reviewing_without_human_badge_or_yellow_highlight() {
    for target_key in ["CORE-101", "CLI-50"] {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(ViewMode::Tree);
        app.collapsed_parents
            .insert(kura_core::IssueId("issue-core-120".into()));
        app.collapsed_parents
            .insert(kura_core::IssueId("issue-cli-42".into()));

        let issue_id = issue_id_by_key(&app, target_key);
        app.select_issue_in_tree(&issue_id);

        if target_key == "CLI-50" {
            app.start_selected_parent();
            for _ in 0..200 {
                if app.state().issue_by_id(&issue_id).unwrap().status == IssueStatus::InReview {
                    break;
                }
                app.on_tick();
            }
            assert_eq!(
                app.state().issue_by_id(&issue_id).unwrap().status,
                IssueStatus::InReview,
                "CLI-50 should reach InReview in demo mode"
            );
        }

        app.run_review_for_selection();
        assert!(
            app.state().has_running_review(&issue_id),
            "{target_key} should have a running AI review session"
        );

        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();

        let y = find_tree_row_y(&terminal, target_key);
        let (_, rev_style) = find_cell_in_row(&terminal, y, "reviewing")
            .unwrap_or_else(|| panic!("{target_key} should show reviewing badge during AI review"));
        assert_eq!(rev_style.fg, Some(Color::Magenta));
        assert!(rev_style.add_modifier.contains(Modifier::BOLD));

        assert!(
            find_cell_in_row(&terminal, y, "human").is_none(),
            "{target_key} should not show human badge while AI review is running"
        );

        let (_, pointer_style) =
            find_cell_in_row(&terminal, y, "▎").expect("selected row should have pointer");
        assert_eq!(
            pointer_style.fg,
            Some(Color::Cyan),
            "{target_key} pointer should stay cyan while AI review is running"
        );
        assert_eq!(
            pointer_style.bg,
            Some(Color::Rgb(44, 48, 62)),
            "{target_key} selection bg should stay default while AI review is running"
        );
    }
}

#[test]
fn tree_parent_with_sub_issues_in_review_keeps_default_selection_without_attention() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    snapshot
        .issues
        .iter_mut()
        .find(|i| i.key == "CORE-100")
        .unwrap()
        .status = IssueStatus::InReview;

    let mut app = build_tree_test_app(snapshot);
    let core100 = issue_id_by_key(&app, "CORE-100");
    app.select_issue_in_tree(&core100);

    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let y = find_tree_row_y(&terminal, "CORE-100");
    assert!(
        find_cell_in_row(&terminal, y, "human").is_none(),
        "parent with sub-issues should not show human badge for InReview alone"
    );
    let (_, pointer_style) =
        find_cell_in_row(&terminal, y, "▎").expect("selected parent should have pointer");
    assert_eq!(pointer_style.fg, Some(Color::Cyan));
    assert_eq!(pointer_style.bg, Some(Color::Rgb(44, 48, 62)));
}
