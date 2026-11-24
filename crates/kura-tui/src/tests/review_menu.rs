use super::*;
use crate::app::{DetailTab, InboxItem, ReviewMenuAction, ReviewModal, ViewMode};
use crate::ui::render;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::text::Span;

fn issue_id_by_key(app: &App, key: &str) -> IssueId {
    app.state()
        .issues
        .iter()
        .find(|i| i.key == key)
        .unwrap_or_else(|| panic!("issue {key} not found"))
        .id
        .clone()
}

fn select_board_key(app: &mut App, key: &str) {
    let target = issue_id_by_key(app, key);
    let cols = app.board_columns();
    for (col_idx, col) in cols.iter().enumerate() {
        if let Some(row_idx) = col.iter().position(|id| id == &target) {
            app.board_col = col_idx;
            app.board_row = row_idx;
            return;
        }
    }
    panic!("issue {key} not found in board columns");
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

fn app_from_snapshot(snapshot: StateSnapshot) -> App {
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
    let cfg = KuraConfig {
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
    App::new(engine)
}

#[test]
fn enter_opens_review_menu_in_tree_board_and_inbox() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let core101 = issue_id_by_key(&app, "CORE-101");

    // 1) Tree view
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");
    assert!(app.available_actions().open_review_menu);
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    match &app.review_modal {
        Some(ReviewModal::Menu {
            issue_id,
            actions,
            selected_option,
        }) => {
            assert_eq!(issue_id, &core101);
            assert_eq!(*selected_option, 0);
            assert_eq!(
                actions,
                &vec![
                    ReviewMenuAction::ViewDiff,
                    ReviewMenuAction::OpenViewer,
                    ReviewMenuAction::RunReview,
                    ReviewMenuAction::RequestChanges,
                    ReviewMenuAction::Approve,
                ]
            );
        }
        other => panic!("expected ReviewModal::Menu in Tree, got {other:?}"),
    }
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.review_modal.is_none());

    // 2) Board view
    app.set_view(ViewMode::Board);
    select_board_key(&mut app, "CORE-101");
    assert!(app.available_actions().open_review_menu);
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Menu { issue_id, actions, .. })
            if issue_id == &core101 && actions.first() == Some(&ReviewMenuAction::ViewDiff)
    ));
    // Selecting ViewDiff from Board jumps to Tree Diff tab for CORE-101
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.review_modal.is_none());
    assert_eq!(app.view, ViewMode::Tree);
    assert_eq!(app.detail_tab, DetailTab::Diff);
    assert_eq!(app.selected_issue_id(), Some(core101.clone()));

    // 3) Inbox view
    app.set_view(ViewMode::Inbox);
    app.inbox_idx = app
        .inbox_items()
        .iter()
        .position(|item| item == &InboxItem::Review(core101.clone()))
        .expect("CORE-101 review item in Inbox");
    assert!(app.available_actions().open_review_menu);
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Menu { issue_id, .. }) if issue_id == &core101
    ));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));

    // `d` in Inbox still jumps directly to Tree Diff tab
    app.detail_tab = DetailTab::Overview;
    handle_key(&mut app, press(KeyCode::Char('d'), KeyModifiers::NONE));
    assert!(app.review_modal.is_none());
    assert_eq!(app.view, ViewMode::Tree);
    assert_eq!(app.detail_tab, DetailTab::Diff);
    assert_eq!(app.selected_issue_id(), Some(core101));
}

#[test]
fn pending_attention_takes_priority_over_in_review_menu() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    let core101 = snapshot
        .issues
        .iter()
        .find(|i| i.key == "CORE-101")
        .unwrap()
        .clone();
    assert_eq!(core101.status, IssueStatus::InReview);

    let att_id = AttentionId("att-in-review-priority".into());
    snapshot.attentions.push(AttentionRequest {
        id: att_id.clone(),
        issue_id: core101.id.clone(),
        repo_id: core101.repo_id.clone(),
        session_id: SessionId("sess-att".into()),
        role: SessionRole::SubWorker,
        severity: AttentionSeverity::Decision,
        title: "Need decision during review".into(),
        question: "Proceed with option A?".into(),
        context: "In Review issue also has a pending attention.".into(),
        options: vec!["Option A".into(), "Option B".into()],
        status: AttentionStatus::Pending,
        created_at: chrono::Utc::now(),
    });

    let mut app = app_from_snapshot(snapshot);

    // Tree: AttentionModal takes priority over ReviewModal::Menu
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");
    let tree_actions = app.available_actions();
    assert!(tree_actions.resolve_attention);
    assert!(!tree_actions.open_review_menu);
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(
        &app.modal,
        Some(app::ActiveModal::Attention(m)) if m.attention_id == att_id
    ));
    assert!(app.review_modal.is_none());
    app.modal = None;

    // Board: AttentionModal takes priority
    app.set_view(ViewMode::Board);
    select_board_key(&mut app, "CORE-101");
    let board_actions = app.available_actions();
    assert!(board_actions.resolve_attention);
    assert!(!board_actions.open_review_menu);
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(
        &app.modal,
        Some(app::ActiveModal::Attention(m)) if m.attention_id == att_id
    ));
    assert!(app.review_modal.is_none());
    app.modal = None;

    // Inbox: even if Review item for CORE-101 is selected, AttentionModal takes priority
    app.set_view(ViewMode::Inbox);
    if let Some(pos) = app
        .inbox_items()
        .iter()
        .position(|item| item == &InboxItem::Review(core101.id.clone()))
    {
        app.inbox_idx = pos;
        let inbox_actions = app.available_actions();
        assert!(inbox_actions.resolve_attention);
        assert!(!inbox_actions.open_review_menu);
        handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
        assert!(matches!(
            &app.modal,
            Some(app::ActiveModal::Attention(m)) if m.attention_id == att_id
        ));
        assert!(app.review_modal.is_none());
    }
}

#[test]
fn review_menu_dynamically_filters_items_by_issue_state() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");
    let core101 = issue_id_by_key(&app, "CORE-101");

    // 1) Already on Diff tab -> ViewDiff is omitted
    app.detail_tab = DetailTab::Diff;
    let on_diff_actions = app.review_menu_actions_for_issue(&core101);
    assert!(!on_diff_actions.contains(&ReviewMenuAction::ViewDiff));
    assert!(on_diff_actions.contains(&ReviewMenuAction::Approve));

    // 2) Conflict detected -> ResolveConflicts shown, Approve hidden
    app.ensure_diff_loaded();
    app.cached_diff
        .as_mut()
        .unwrap()
        .conflict_files
        .push("src/lib.rs".into());
    let conflict_actions = app.review_menu_actions_for_issue(&core101);
    assert!(conflict_actions.contains(&ReviewMenuAction::ResolveConflicts));
    assert!(!conflict_actions.contains(&ReviewMenuAction::Approve));

    // Clear conflicts
    app.cached_diff.as_mut().unwrap().conflict_files.clear();

    // 3) AI review running -> RunReview hidden
    handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
    assert!(app.state().has_running_review(&core101));
    let reviewing_actions = app.review_menu_actions_for_issue(&core101);
    assert!(!reviewing_actions.contains(&ReviewMenuAction::RunReview));

    // 4) InReview issue without PR (with github_pr mode) -> CreatePr shown
    let mut snapshot = kura_core::seed::demo_snapshot();
    let target_issue = snapshot
        .issues
        .iter_mut()
        .find(|i| i.key == "CORE-101")
        .unwrap();
    target_issue.pr_url = None;
    let target_id = target_issue.id.clone();
    let mut no_pr_app = app_from_snapshot(snapshot);
    no_pr_app.review_config.mode = ReviewMode::GithubPr;
    no_pr_app.set_view(ViewMode::Tree);
    select_tree_key(&mut no_pr_app, "CORE-101");
    let no_pr_actions = no_pr_app.review_menu_actions_for_issue(&target_id);
    assert!(no_pr_actions.contains(&ReviewMenuAction::CreatePr));
    assert!(no_pr_actions.contains(&ReviewMenuAction::Approve));

    // 5) Container parent does not open ReviewModal::Menu
    let mut app2 = App::new(KuraEngine::with_demo_data());
    app2.set_view(ViewMode::Tree);
    select_tree_key(&mut app2, "CORE-100");
    assert!(!app2.available_actions().open_review_menu);
    handle_key(&mut app2, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app2.review_modal.is_none());
}

#[test]
fn review_menu_navigation_and_action_dispatch() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");

    // Open menu: [ViewDiff(1), OpenViewer(2), RunReview(3), RequestChanges(4), Approve(5)]
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Menu {
            selected_option: 0,
            ..
        })
    ));

    // j / Down / k / Up movement + clamping
    handle_key(&mut app, press(KeyCode::Char('k'), KeyModifiers::NONE));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Menu {
            selected_option: 0,
            ..
        })
    ));
    handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Down, KeyModifiers::NONE));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Menu {
            selected_option: 2,
            ..
        })
    ));
    handle_key(&mut app, press(KeyCode::Up, KeyModifiers::NONE));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Menu {
            selected_option: 1,
            ..
        })
    ));

    // Numeric key '5' -> Approve transitions to ReviewModal::Approve
    handle_key(&mut app, press(KeyCode::Char('5'), KeyModifiers::NONE));
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::Approve { .. })
    ));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.review_modal.is_none());

    // Numeric key '4' -> RequestChanges transitions to ReviewModal::RequestChanges
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('4'), KeyModifiers::NONE));
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::RequestChanges { .. })
    ));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));

    // Numeric key '2' -> OpenViewer triggers demo viewer toast
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('2'), KeyModifiers::NONE));
    assert!(app.review_modal.is_none());
    assert!(app.toast.is_some());

    // Numeric key '3' -> RunReview starts AI review
    let core101 = issue_id_by_key(&app, "CORE-101");
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('3'), KeyModifiers::NONE));
    assert!(app.review_modal.is_none());
    assert!(app.state().has_running_review(&core101));

    // With conflict: selecting ResolveConflicts opens ReviewModal::ResolveConflicts
    app.detail_tab = DetailTab::Diff;
    app.ensure_diff_loaded();
    app.cached_diff
        .as_mut()
        .unwrap()
        .conflict_files
        .push("src/conflict.rs".into());
    app.detail_tab = DetailTab::Overview;
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    let resolve_idx = match &app.review_modal {
        Some(ReviewModal::Menu { actions, .. }) => actions
            .iter()
            .position(|a| *a == ReviewMenuAction::ResolveConflicts)
            .expect("ResolveConflicts in menu"),
        other => panic!("expected ReviewModal::Menu, got {other:?}"),
    };
    let digit = char::from_digit((resolve_idx + 1) as u32, 10).unwrap();
    handle_key(&mut app, press(KeyCode::Char(digit), KeyModifiers::NONE));
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::ResolveConflicts { .. })
    ));
}

#[test]
fn review_menu_and_hints_render_in_english_and_japanese() {
    let mut terminal = Terminal::new(TestBackend::new(160, 54)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    let core101 = issue_id_by_key(&app, "CORE-101");

    // 1) Footer & Inbox details in EN
    app.set_view(ViewMode::Inbox);
    app.inbox_idx = app
        .inbox_items()
        .iter()
        .position(|item| item == &InboxItem::Review(core101.clone()))
        .unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let inbox_en = screen_text_wide_aware(&terminal);
    assert!(inbox_en.contains("⏎ review menu"), "{inbox_en}");
    assert!(inbox_en.contains("⏎ Review menu"), "{inbox_en}");
    assert!(inbox_en.contains("d Diff"), "{inbox_en}");
    assert!(!inbox_en.contains("⏎/d"), "{inbox_en}");

    // Open ReviewModal::Menu and render in EN
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    terminal.draw(|f| render(f, &app)).unwrap();
    let modal_en = screen_text_wide_aware(&terminal);
    assert!(modal_en.contains("Review Actions"), "{modal_en}");
    assert!(modal_en.contains("CORE-101"), "{modal_en}");
    assert!(modal_en.contains("View diff"), "{modal_en}");
    assert!(modal_en.contains("Open PR"), "{modal_en}");
    assert!(modal_en.contains("Run AI review"), "{modal_en}");
    assert!(modal_en.contains("Request changes"), "{modal_en}");
    assert!(modal_en.contains("Approve & merge"), "{modal_en}");

    // Render same modal in JA
    app.language = Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let modal_ja = screen_text_wide_aware(&terminal);
    assert!(modal_ja.contains("レビュー操作"), "{modal_ja}");
    assert!(modal_ja.contains("Diff を表示"), "{modal_ja}");
    assert!(modal_ja.contains("PR を開く"), "{modal_ja}");
    assert!(modal_ja.contains("AI レビューを実行"), "{modal_ja}");
    assert!(modal_ja.contains("修正を依頼"), "{modal_ja}");
    assert!(modal_ja.contains("承認してマージ"), "{modal_ja}");

    // Close modal & check JA footer in Tree and Board
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let tree_ja = screen_text_wide_aware(&terminal);
    assert!(tree_ja.contains("⏎ レビュー操作"), "{tree_ja}");

    app.set_view(ViewMode::Board);
    select_board_key(&mut app, "CORE-101");
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let board_ja = screen_text_wide_aware(&terminal);
    assert!(board_ja.contains("⏎ レビュー操作"), "{board_ja}");

    // Help bindings reflect review menu in EN and JA
    let en = crate::i18n::Text::new(Language::En).help_bindings();
    let ja = crate::i18n::Text::new(Language::Ja).help_bindings();
    assert!(
        en.iter()
            .any(|(k, d)| *k == "Enter" && d.contains("review menu"))
    );
    assert!(
        ja.iter()
            .any(|(k, d)| *k == "Enter" && d.contains("レビューメニュー"))
    );
}

#[test]
fn review_menu_action_targets_modal_issue_even_if_selection_shifted() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");
    let core101 = issue_id_by_key(&app, "CORE-101");

    // Open ReviewModal::Menu on CORE-101
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Menu { issue_id, .. }) if issue_id == &core101
    ));

    // Simulate selection shifting to another issue (e.g., parent CORE-100) while modal is open
    select_tree_key(&mut app, "CORE-100");
    assert_ne!(app.selected_issue_id(), Some(core101.clone()));

    // Triggering Approve ('5') must still target CORE-101, not the shifted selection
    handle_key(&mut app, press(KeyCode::Char('5'), KeyModifiers::NONE));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Approve { issue_id, .. }) if issue_id == &core101
    ));
    app.review_modal = None;

    // Re-open directly with CORE-101 while selection stays on CORE-100 and trigger RunReview
    app.review_modal = Some(ReviewModal::Menu {
        issue_id: core101.clone(),
        actions: vec![ReviewMenuAction::RunReview],
        selected_option: 0,
    });
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.review_modal.is_none());
    assert!(app.state().has_running_review(&core101));
}

#[test]
fn inbox_in_review_issue_with_pending_attention_resolves_or_dismisses_then_enters_review_menu() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    let core101 = snapshot
        .issues
        .iter()
        .find(|i| i.key == "CORE-101")
        .unwrap()
        .clone();
    let att_id = AttentionId("att-inbox-review-dismiss".into());
    snapshot.attentions.push(AttentionRequest {
        id: att_id.clone(),
        issue_id: core101.id.clone(),
        repo_id: core101.repo_id.clone(),
        session_id: SessionId("sess-att".into()),
        role: SessionRole::SubWorker,
        severity: AttentionSeverity::Decision,
        title: "Confirm before merge".into(),
        question: "Proceed?".into(),
        context: "Pending attention on In Review issue.".into(),
        options: vec!["Yes".into(), "No".into()],
        status: AttentionStatus::Pending,
        created_at: chrono::Utc::now(),
    });

    let mut app = app_from_snapshot(snapshot);
    app.set_view(ViewMode::Inbox);
    app.inbox_idx = app
        .inbox_items()
        .iter()
        .position(|item| item == &InboxItem::Attention(att_id.clone()))
        .expect("CORE-101 pending attention in Inbox");

    // While Attention is pending, Enter opens AttentionModal and `x` dismisses it
    let actions = app.available_actions();
    assert!(actions.resolve_attention);
    assert!(!actions.open_review_menu);

    handle_key(&mut app, press(KeyCode::Char('x'), KeyModifiers::NONE));
    assert!(
        app.state()
            .pending_attention_for_issue(&core101.id)
            .is_none()
    );

    // Once Attention is dismissed, CORE-101 appears as InboxItem::Review and Enter opens ReviewModal::Menu
    app.inbox_idx = app
        .inbox_items()
        .iter()
        .position(|item| item == &InboxItem::Review(core101.id.clone()))
        .expect("CORE-101 review item appears in Inbox after attention dismissal");
    assert!(app.available_actions().open_review_menu);
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Menu { issue_id, .. }) if issue_id == &core101.id
    ));
}

#[test]
fn review_menu_accepts_action_shortcut_keys() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");
    let core101 = issue_id_by_key(&app, "CORE-101");

    // 'A' (with SHIFT) triggers Approve directly from ReviewModal::Menu
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('A'), KeyModifiers::SHIFT));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::Approve { issue_id, .. }) if issue_id == &core101
    ));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));

    // 'C' triggers RequestChanges
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('C'), KeyModifiers::SHIFT));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::RequestChanges { issue_id, .. }) if issue_id == &core101
    ));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));

    // 'd' triggers ViewDiff
    app.detail_tab = DetailTab::Overview;
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('d'), KeyModifiers::NONE));
    assert!(app.review_modal.is_none());
    assert_eq!(app.detail_tab, DetailTab::Diff);

    // When already on Diff tab, ViewDiff is absent so 'd' is a no-op and keeps menu open
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('d'), KeyModifiers::NONE));
    assert!(matches!(app.review_modal, Some(ReviewModal::Menu { .. })));

    // Ctrl+A / Alt+A must not trigger Approve
    handle_key(&mut app, press(KeyCode::Char('A'), KeyModifiers::CONTROL));
    assert!(matches!(app.review_modal, Some(ReviewModal::Menu { .. })));
    handle_key(&mut app, press(KeyCode::Char('A'), KeyModifiers::ALT));
    assert!(matches!(app.review_modal, Some(ReviewModal::Menu { .. })));

    // 'v' triggers OpenViewer (distinct from 'V' RunReview)
    app.toast = None;
    handle_key(&mut app, press(KeyCode::Char('v'), KeyModifiers::NONE));
    assert!(app.review_modal.is_none());
    assert!(app.toast.is_some());
    assert!(!app.state().has_running_review(&core101));

    // 'V' triggers RunReview
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('V'), KeyModifiers::SHIFT));
    assert!(app.review_modal.is_none());
    assert!(app.state().has_running_review(&core101));

    // With conflict: 'A' is ignored because Approve is hidden; 'M' opens ResolveConflicts
    app.detail_tab = DetailTab::Diff;
    app.ensure_diff_loaded();
    app.cached_diff
        .as_mut()
        .unwrap()
        .conflict_files
        .push("src/conflict.rs".into());
    app.detail_tab = DetailTab::Overview;
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('A'), KeyModifiers::SHIFT));
    assert!(matches!(app.review_modal, Some(ReviewModal::Menu { .. })));
    handle_key(&mut app, press(KeyCode::Char('M'), KeyModifiers::SHIFT));
    assert!(matches!(
        &app.review_modal,
        Some(ReviewModal::ResolveConflicts { issue_id, .. }) if issue_id == &core101
    ));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));

    // Without PR: 'P' opens CreatePr
    let mut snapshot = kura_core::seed::demo_snapshot();
    if let Some(issue) = snapshot.issues.iter_mut().find(|i| i.key == "CORE-101") {
        issue.pr_url = None;
    }
    let mut no_pr_app = app_from_snapshot(snapshot);
    no_pr_app.review_config.mode = ReviewMode::GithubPr;
    no_pr_app.set_view(ViewMode::Tree);
    select_tree_key(&mut no_pr_app, "CORE-101");
    handle_key(&mut no_pr_app, press(KeyCode::Enter, KeyModifiers::NONE));
    handle_key(
        &mut no_pr_app,
        press(KeyCode::Char('P'), KeyModifiers::SHIFT),
    );
    assert!(matches!(
        &no_pr_app.review_modal,
        Some(ReviewModal::CreatePr { issue_id, .. }) if issue_id == &core101
    ));
}
