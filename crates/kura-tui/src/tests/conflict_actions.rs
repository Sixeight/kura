use super::*;
use crate::app::{DetailTab, InboxItem, ReviewMenuAction, ReviewModal, ViewMode};
use crate::ui::render;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::text::Span;
use std::fs;
use std::process::Command as ProcessCommand;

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

fn screen_text(terminal: &Terminal<TestBackend>) -> String {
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

fn footer_line(terminal: &Terminal<TestBackend>) -> String {
    screen_text(terminal)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .to_string()
}

fn demo_app_with_conflict_on_core101() -> (App, IssueId) {
    let mut snapshot = kura_core::seed::demo_snapshot();
    let core101 = snapshot
        .issues
        .iter_mut()
        .find(|i| i.key == "CORE-101")
        .unwrap();
    core101.pr_url = None;
    if let Some(summary) = &mut core101.review_summary {
        summary.conflict_files = vec!["src/auth/oidc_jwks.rs".into()];
    }
    let core101_id = core101.id.clone();

    let cfg = KuraConfig {
        linear: kura_core::config::LinearConfig {
            api_key: None,
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        repos: snapshot
            .repos
            .iter()
            .map(|r| kura_core::config::RepoConfig {
                id: r.id.0.clone(),
                name: r.name.clone(),
                path: r.local_path.clone(),
                default_branch: r.default_branch.clone(),
                linear_team: r.linear_team.clone(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    let engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(kura_core::InMemoryStore::new(snapshot)),
        Box::new(kura_core::ClaudeCodeRunner::new("claude")),
    )
    .unwrap();
    let mut app = App::new(engine);
    app.review_config.mode = ReviewMode::GithubPr;
    (app, core101_id)
}

#[test]
fn conflict_hides_approve_create_pr_and_run_review_across_views_and_review_menu() {
    let mut terminal = Terminal::new(TestBackend::new(160, 48)).unwrap();
    let (mut app, core101) = demo_app_with_conflict_on_core101();

    // 1) Tree view
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");
    let tree_actions = app.available_actions();
    assert!(!tree_actions.approve);
    assert!(!tree_actions.create_pr);
    assert!(!tree_actions.run_review);
    assert!(tree_actions.view_diff);
    assert!(tree_actions.resolve_conflicts);
    assert!(tree_actions.request_changes);

    terminal.draw(|f| render(f, &app)).unwrap();
    let tree_footer = footer_line(&terminal);
    assert!(!tree_footer.contains("r a approve"), "{tree_footer}");
    assert!(!tree_footer.contains("r p PR"), "{tree_footer}");
    assert!(tree_footer.contains("r m conflicts"), "{tree_footer}");
    assert!(tree_footer.contains("r review"), "{tree_footer}");
    assert!(tree_footer.contains("d diff"), "{tree_footer}");

    // 2) Board view
    app.set_view(ViewMode::Board);
    select_board_key(&mut app, "CORE-101");
    let board_actions = app.available_actions();
    assert!(!board_actions.approve);
    assert!(!board_actions.create_pr);
    assert!(!board_actions.run_review);
    assert!(board_actions.resolve_conflicts);
    assert!(board_actions.request_changes);

    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let board_footer = footer_line(&terminal);
    assert!(!board_footer.contains("r a approve"), "{board_footer}");
    assert!(!board_footer.contains("r p PR"), "{board_footer}");
    assert!(board_footer.contains("r m conflicts"), "{board_footer}");
    assert!(board_footer.contains("r review"), "{board_footer}");

    // 3) Inbox view
    app.set_view(ViewMode::Inbox);
    app.inbox_idx = app
        .inbox_items()
        .iter()
        .position(|item| item == &InboxItem::Review(core101.clone()))
        .expect("CORE-101 in Inbox");
    let inbox_actions = app.available_actions();
    assert!(!inbox_actions.approve);
    assert!(!inbox_actions.create_pr);
    assert!(!inbox_actions.run_review);
    assert!(inbox_actions.view_diff);
    assert!(inbox_actions.resolve_conflicts);
    assert!(inbox_actions.request_changes);

    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let inbox_footer = footer_line(&terminal);
    assert!(!inbox_footer.contains("r a approve"), "{inbox_footer}");
    assert!(!inbox_footer.contains("r p PR"), "{inbox_footer}");
    assert!(inbox_footer.contains("r m conflicts"), "{inbox_footer}");
    assert!(inbox_footer.contains("r review"), "{inbox_footer}");
    assert!(inbox_footer.contains("d diff"), "{inbox_footer}");

    // 4) Review Menu
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");
    let menu_actions = app.review_menu_actions_for_issue(&core101);
    assert!(!menu_actions.contains(&ReviewMenuAction::Approve));
    assert!(!menu_actions.contains(&ReviewMenuAction::CreatePr));
    assert!(!menu_actions.contains(&ReviewMenuAction::RunReview));
    assert!(menu_actions.contains(&ReviewMenuAction::ViewDiff));
    assert!(menu_actions.contains(&ReviewMenuAction::ResolveConflicts));
    assert!(menu_actions.contains(&ReviewMenuAction::RequestChanges));
}

#[test]
fn direct_keys_a_p_v_block_with_conflict_toast_while_view_and_resolve_keys_work() {
    let (mut app, core101) = demo_app_with_conflict_on_core101();
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "CORE-101");

    // English toasts for r a, r p, r r
    app.language = Language::En;
    for key_char in ['a', 'p', 'r'] {
        app.toast = None;
        handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Char(key_char), KeyModifiers::NONE));
        assert!(
            app.review_modal.is_none(),
            "key r {key_char} must not open modal during conflict"
        );
        assert!(
            !app.state().has_running_review(&core101),
            "key r {key_char} must not start AI review during conflict"
        );
        let toast = app
            .toast
            .as_ref()
            .map(|(m, _)| m.as_str())
            .expect("conflict toast");
        assert!(
            toast.contains("src/auth/oidc_jwks.rs") && toast.contains("[r m]"),
            "key r {key_char} EN toast: {toast}"
        );
    }

    // Japanese toasts for r a, r p, r r
    app.language = Language::Ja;
    for key_char in ['a', 'p', 'r'] {
        app.toast = None;
        handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
        handle_key(&mut app, press(KeyCode::Char(key_char), KeyModifiers::NONE));
        assert!(app.review_modal.is_none());
        let toast = app
            .toast
            .as_ref()
            .map(|(m, _)| m.as_str())
            .expect("conflict toast");
        assert!(
            toast.contains("マージコンフリクト") && toast.contains("[r m]"),
            "key r {key_char} JA toast: {toast}"
        );
    }

    // r m (Resolve Conflicts), r c (Request Changes), and d (Diff) remain executable
    handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('m'), KeyModifiers::NONE));
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::ResolveConflicts { .. })
    ));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));

    handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('c'), KeyModifiers::NONE));
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::RequestChanges { .. })
    ));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));

    app.detail_tab = DetailTab::Overview;
    handle_key(&mut app, press(KeyCode::Char('d'), KeyModifiers::NONE));
    assert_eq!(app.detail_tab, DetailTab::Diff);
}

#[test]
fn review_menu_reflects_origin_conflict_on_open_and_on_background_worker_completion() {
    let base = std::env::temp_dir().join(format!(
        "kura-tui-origin-conflict-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let bare = base.join("origin.git");
    let repo = base.join("repo");
    let other = base.join("other");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(&repo).unwrap();

    let run_git = |dir: &Path, args: &[&str]| {
        let out = ProcessCommand::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} in {} failed: {}",
            args,
            dir.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    };

    run_git(&bare, &["init", "--bare", "-b", "main"]);
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "test@kura.dev"]);
    run_git(&repo, &["config", "user.name", "Kura Test"]);
    fs::write(repo.join("README.md"), "base\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "Init"]);
    run_git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    run_git(&repo, &["push", "-u", "origin", "main"]);

    let (wt, branch) = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-88").unwrap();
    fs::write(wt.join("README.md"), "branch\n").unwrap();
    kura_core::review::ensure_worktree_committed(&wt, "SIX-88", "Branch change").unwrap();

    // Advance origin/main via another clone so local main stays stale
    run_git(
        &base,
        &["clone", bare.to_str().unwrap(), other.to_str().unwrap()],
    );
    run_git(&other, &["config", "user.email", "other@kura.dev"]);
    run_git(&other, &["config", "user.name", "Other"]);
    fs::write(other.join("README.md"), "origin\n").unwrap();
    run_git(&other, &["add", "README.md"]);
    run_git(&other, &["commit", "-m", "Origin change"]);
    run_git(&other, &["push", "origin", "main"]);
    run_git(&repo, &["fetch", "origin"]);

    let cfg = KuraConfig {
        linear: kura_core::config::LinearConfig {
            api_key: None,
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        storage: kura_core::config::StorageConfig {
            worktree_root: wt_root.to_string_lossy().to_string(),
            ..Default::default()
        },
        repos: vec![kura_core::config::RepoConfig {
            id: "repo-1".into(),
            name: "kura".into(),
            path: repo.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "SIX".into(),
            ..Default::default()
        }],
        ..Default::default()
    };

    let issue_id = IssueId("six-88".into());
    let now = chrono::Utc::now();
    let snapshot = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![Issue {
            id: issue_id.clone(),
            key: "SIX-88".into(),
            title: "Conflict menu refresh".into(),
            description: String::new(),
            repo_id: RepoId("repo-1".into()),
            kind: IssueKind::Parent,
            status: IssueStatus::InReview,
            linear_url: "https://linear.app/sixeight/issue/SIX-88".into(),
            branch_name: Some(branch),
            pr_url: None,
            review_summary: Some(ReviewSummary {
                base_branch: "main".into(),
                commits_ahead: 1,
                files_changed: 1,
                insertions: 1,
                deletions: 1,
                has_uncommitted_changes: false,
                commit_subjects: vec!["SIX-88: Branch change".into()],
                conflict_files: vec![], // Stale empty summary before probe
            }),
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        }],
        sessions: vec![AgentSession {
            id: SessionId("sess-88".into()),
            issue_id: issue_id.clone(),
            repo_id: RepoId("repo-1".into()),
            role: SessionRole::SubWorker,
            status: SessionStatus::Completed,
            backend: AgentBackend::ClaudeCode,
            model: "sonnet".into(),
            effort: None,
            external_session_id: None,
            worktree_path: Some(wt.to_string_lossy().to_string()),
            progress_pct: 100,
            tokens_used: 0,
            token_usage: TokenUsage::default(),
            started_at: now,
            updated_at: now,
            logs: vec![],
            final_report: None,
            progress: SessionProgress::default(),
        }],
        ..Default::default()
    };

    let engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(kura_core::InMemoryStore::new(snapshot)),
        Box::new(kura_core::ClaudeCodeRunner::new("claude")),
    )
    .unwrap();
    let mut app = App::new(engine);
    app.review_config.mode = ReviewMode::GithubPr;
    app.set_view(ViewMode::Tree);
    select_tree_key(&mut app, "SIX-88");

    // 1) Opening Review Menu immediately probes & reflects origin/main conflict
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    match &app.review_modal {
        Some(ReviewModal::Menu { actions, .. }) => {
            assert!(actions.contains(&ReviewMenuAction::ResolveConflicts));
            assert!(actions.contains(&ReviewMenuAction::ViewDiff));
            assert!(actions.contains(&ReviewMenuAction::OpenViewer));
            assert!(actions.contains(&ReviewMenuAction::RequestChanges));
            assert!(!actions.contains(&ReviewMenuAction::Approve));
            assert!(!actions.contains(&ReviewMenuAction::CreatePr));
            assert!(!actions.contains(&ReviewMenuAction::RunReview));
        }
        other => panic!("expected ReviewModal::Menu, got {other:?}"),
    }

    // 2) While Review Menu is open with stale non-conflict actions and cursor at last item,
    //    ConflictWorker completion recalculates actions and clamps selected_option.
    app.invalidate_diff_cache();
    app.review_modal = Some(ReviewModal::Menu {
        issue_id: issue_id.clone(),
        actions: vec![
            ReviewMenuAction::ViewDiff,
            ReviewMenuAction::OpenViewer,
            ReviewMenuAction::CreatePr,
            ReviewMenuAction::RunReview,
            ReviewMenuAction::RequestChanges,
            ReviewMenuAction::Approve,
        ],
        selected_option: 5,
    });
    app.ensure_selected_conflicts_checked();

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && app.has_async_work_in_flight() {
        app.drain_async_updates();
        std::thread::sleep(Duration::from_millis(10));
    }
    app.drain_async_updates();

    match &app.review_modal {
        Some(ReviewModal::Menu {
            actions,
            selected_option,
            ..
        }) => {
            assert!(actions.contains(&ReviewMenuAction::ResolveConflicts));
            assert!(!actions.contains(&ReviewMenuAction::Approve));
            assert!(!actions.contains(&ReviewMenuAction::CreatePr));
            assert!(!actions.contains(&ReviewMenuAction::RunReview));
            assert_eq!(*selected_option, actions.len() - 1);
        }
        other => panic!("expected refreshed ReviewModal::Menu, got {other:?}"),
    }

    let _ = fs::remove_dir_all(&base);
}
