use super::*;

#[test]
fn usage_view_sorts_and_filters_archived_issues() {
    let backend = TestBackend::new(130, 38);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());

    app.set_view(ViewMode::Usage);
    let initial_rows = app.usage_rows();
    assert!(!initial_rows.is_empty());
    // Sorted by total_tokens descending by default
    assert!(
        initial_rows
            .windows(2)
            .all(|w| w[0].total_tokens >= w[1].total_tokens)
    );

    app.cycle_usage_sort();
    let cost_rows = app.usage_rows();
    assert!(cost_rows.windows(2).all(|w| w[0].cost_usd >= w[1].cost_usd));
    terminal.draw(|f| render(f, &app)).unwrap();

    app.toggle_usage_archived();
    assert!(!app.usage_include_archived);
    terminal.draw(|f| render(f, &app)).unwrap();
}

#[test]
fn contextual_actions_hide_unavailable_keys_and_block_approve_on_conflict() {
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());

    // 1) Container parent (CORE-100) has no review actions in footer
    app.set_view(ViewMode::Tree);
    app.tree_idx = 0;
    let parent_actions = app.available_actions();
    assert!(!parent_actions.approve);
    assert!(!parent_actions.create_pr);
    assert!(!parent_actions.request_changes);
    assert!(!parent_actions.resolve_conflicts);
    assert!(parent_actions.fold_parent);

    let footer_line = |s: &str| {
        s.lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("")
            .to_string()
    };

    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text(&terminal);
    let footer = footer_line(&screen);
    assert!(!footer.contains("approve"), "footer: {footer}");
    assert!(!footer.contains("changes"), "footer: {footer}");
    assert!(footer.contains("fold"), "footer: {footer}");

    // 2) Ready childless parent (CLI-50) shows `s start` and no review actions
    let cli50 = issue_id_by_key(&app, "CLI-50");
    app.tree_idx = app
        .tree_rows()
        .iter()
        .position(|r| r.issue_id() == &cli50)
        .unwrap();
    let ready_actions = app.available_actions();
    assert!(ready_actions.start_parent);
    assert!(!ready_actions.approve);
    assert!(!ready_actions.create_pr);
    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text(&terminal);
    let footer = footer_line(&screen);
    assert!(footer.contains("s start"), "footer: {footer}");
    assert!(!footer.contains("approve"), "footer: {footer}");

    // 2b) Ready sub-issue under an already-started parent also shows `s start` and starts it
    if let Some(ready_sub_id) = app
        .state()
        .issues
        .iter()
        .find(|i| !i.is_parent() && i.status == IssueStatus::Ready)
        .map(|i| i.id.clone())
    {
        app.tree_idx = app
            .tree_rows()
            .iter()
            .position(|r| r.issue_id() == &ready_sub_id)
            .unwrap();
        let sub_actions = app.available_actions();
        assert!(sub_actions.start_parent);
        terminal.draw(|f| render(f, &app)).unwrap();
        let screen = screen_text(&terminal);
        let footer = footer_line(&screen);
        assert!(footer.contains("s start"), "footer: {footer}");
        assert!(screen.contains("Press s to start Sub Issue"));

        app.start_selected_parent();
        assert_eq!(
            app.state().issue_by_id(&ready_sub_id).unwrap().status,
            IssueStatus::InProgress
        );
    }

    // 3) CORE-101 (InReview, PR exists, no conflicts) -> Approve available, Create PR & Conflicts hidden
    let core101 = issue_id_by_key(&app, "CORE-101");
    app.tree_idx = app
        .tree_rows()
        .iter()
        .position(|r| r.issue_id() == &core101)
        .unwrap();
    app.detail_tab = DetailTab::Overview;
    let clean_actions = app.available_actions();
    assert!(clean_actions.approve);
    assert!(!clean_actions.create_pr);
    assert!(!clean_actions.resolve_conflicts);
    terminal.draw(|f| render(f, &app)).unwrap();
    let clean_screen = screen_text(&terminal);
    assert!(clean_screen.contains("r a Approve & merge"));
    assert!(!clean_screen.contains("r m Resolve conflicts"));
    assert!(!clean_screen.contains("r p Create PR"));

    // 4) Simulate merge conflict on CORE-101 -> Approve is blocked and hidden everywhere; r m is shown
    app.detail_tab = DetailTab::Diff;
    app.ensure_diff_loaded();
    app.cached_diff
        .as_mut()
        .unwrap()
        .conflict_files
        .push("src/auth/mod.rs".into());

    let conflict_actions = app.available_actions();
    assert!(!conflict_actions.approve);
    assert!(conflict_actions.resolve_conflicts);

    // Pressing r a refuses to open Approve modal and explains why
    app.open_approve_modal();
    assert!(app.review_modal.is_none());
    let toast_msg = app.toast.as_ref().map(|(m, _)| m.as_str()).unwrap_or("");
    assert!(
        toast_msg.contains("Cannot approve") && toast_msg.contains("src/auth/mod.rs"),
        "unexpected toast: {toast_msg}"
    );

    // Diff tab and Footer hide Approve and highlight Resolve conflicts
    app.toast = None;
    terminal.draw(|f| render(f, &app)).unwrap();
    let diff_screen = screen_text(&terminal);
    assert!(diff_screen.contains("r m resolve conflicts"));
    assert!(diff_screen.contains("Approve is disabled until conflicts are resolved"));
    assert!(!diff_screen.contains("r a approve"));
    let diff_footer = footer_line(&diff_screen);
    assert!(
        diff_footer.contains("r m conflicts"),
        "footer: {diff_footer}"
    );
    assert!(
        !diff_footer.contains("r a approve"),
        "footer: {diff_footer}"
    );

    // Overview tab also hides Approve and shows r m Resolve conflicts
    app.detail_tab = DetailTab::Overview;
    terminal.draw(|f| render(f, &app)).unwrap();
    let overview_screen = screen_text(&terminal);
    assert!(overview_screen.contains("! MERGE CONFLICT"));
    assert!(overview_screen.contains("r m Resolve conflicts"));
    assert!(!overview_screen.contains("r a Approve"));
}

#[test]
fn board_shows_parent_without_sub_issues_and_starts_it() {
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    let childless = issue_id_by_key(&app, "CLI-50");
    app.set_view(ViewMode::Board);

    let cols = app.board_columns();
    for key in ["CORE-100", "CORE-120", "CLI-42"] {
        let id = issue_id_by_key(&app, key);
        assert!(
            cols.iter().flatten().all(|c| c != &id),
            "{key} has sub-issues"
        );
    }
    app.board_col = 1;
    app.board_row = cols[1]
        .iter()
        .position(|id| id == &childless)
        .expect("Ready parent without sub-issues is Queued");
    terminal.draw(|f| render(f, &app)).unwrap();
    assert!(screen_text(&terminal).contains("CLI-50"));

    app.open_attention_for_selection();
    assert_eq!(
        app.state().issue_by_id(&childless).unwrap().status,
        kura_core::IssueStatus::InProgress
    );
    terminal.draw(|f| render(f, &app)).unwrap();
    let starting_spinner = spinner_char(app.state().tick_count);
    assert!(
        screen_text(&terminal)
            .lines()
            .any(|l| l.contains("CLI-50") && l.contains(starting_spinner)),
        "Board card should show spinner while parent orchestrator is awake"
    );
    wait_for_worker(&mut app, &childless);
    assert!(app.board_columns()[2].contains(&childless));
}
