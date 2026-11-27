use super::*;
use crate::notification::NotificationTracker;
use crate::settings::{SettingsFieldId, SettingsSection, SettingsState};
use crate::ui::render;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::text::Span;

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

fn demo_app_with_team_repo() -> (App, IssueId) {
    let engine = KuraEngine::with_demo_data();
    // Pick the first pending review in demo data and switch its repository to `ReviewOwner::Team`.
    let review = (*engine
        .state()
        .pending_reviews(None)
        .first()
        .expect("demo data should have a pending review"))
    .clone();
    let repo_id = review.repo_id.clone();

    let mut snap = engine.state().clone();
    for repo in &mut snap.repos {
        if repo.id == repo_id {
            repo.review_owner = ReviewOwner::Team;
        }
    }
    // Ensure the selected review starts without a PR so we can test both before-PR and after-PR states.
    if let Some(issue) = snap.issues.iter_mut().find(|i| i.id == review.id) {
        issue.pr_url = None;
    }

    let app = App::new(KuraEngine::demo_with_snapshot(snap));
    (app, review.id.clone())
}

#[test]
fn team_review_inbox_shows_open_pr_before_pr_and_hides_after_pr() {
    let (mut app, review_id) = demo_app_with_team_repo();
    app.set_view(app::ViewMode::Inbox);

    // Before PR exists, the issue stays in Inbox as "OPEN PR" so operator remembers to open it.
    let pos = app
        .inbox_items()
        .iter()
        .position(|item| matches!(item, app::InboxItem::Review(id) if id == &review_id))
        .expect("team-review issue without PR should appear in Inbox");
    app.inbox_idx = pos;

    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let en = screen_text(&terminal);
    assert!(
        en.contains("OPEN PR") && en.contains("OPEN PR FOR TEAM REVIEW"),
        "EN Inbox should show OPEN PR card & banner:\n{en}"
    );

    app.language = Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let ja = screen_text(&terminal);
    assert!(
        ja.contains("PR作成") && ja.contains("PR 作成待ち（チームレビュー）"),
        "JA Inbox should show PR作成 card & banner:\n{ja}"
    );

    // Creating a PR (demo mode) moves it to awaiting team review -> disappears from Inbox!
    app.backend
        .dispatch(Command::CreatePullRequest {
            issue_id: review_id.clone(),
            draft: false,
        })
        .unwrap();
    app.clamp_selections();

    assert!(
        !app.inbox_items()
            .iter()
            .any(|item| matches!(item, app::InboxItem::Review(id) if id == &review_id)),
        "once PR exists, team-review issue should leave Inbox"
    );
}

#[test]
fn team_review_tree_sorting_and_badges_in_en_and_ja() {
    let (mut app, review_id) = demo_app_with_team_repo();
    app.set_view(app::ViewMode::Tree);

    // Open PR so the issue enters team-review waiting state
    app.backend
        .dispatch(Command::CreatePullRequest {
            issue_id: review_id.clone(),
            draft: false,
        })
        .unwrap();

    let parent_id = app
        .state()
        .issue_by_id(&review_id)
        .unwrap()
        .parent_id()
        .cloned()
        .unwrap();

    let sub_ids: Vec<IssueId> = app
        .tree_rows()
        .into_iter()
        .filter_map(|row| match row {
            app::TreeRow::Sub(id)
                if app.state().issue_by_id(&id).and_then(|i| i.parent_id()) == Some(&parent_id) =>
            {
                Some(id)
            }
            _ => None,
        })
        .collect();
    let team_pos = sub_ids.iter().position(|id| id == &review_id).unwrap();
    // Should drop below InProgress/Ready siblings just like muted reviews
    assert!(
        team_pos > 0,
        "team-review PR issue should not stay at top priority rank: {sub_ids:?}"
    );

    let row_idx = app
        .tree_rows()
        .iter()
        .position(|row| row.issue_id() == &review_id)
        .unwrap();
    app.tree_idx = row_idx;

    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let en = screen_text(&terminal);
    assert!(
        en.contains("team review") && en.contains("AWAITING TEAM REVIEW"),
        "EN Tree view should show team review status & banner:\n{en}"
    );

    app.language = Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let ja = screen_text(&terminal);
    assert!(
        ja.contains("チームレビュー待ち") && ja.contains("◈ チームレビュー待ち"),
        "JA Tree view should show Japanese team review status & banner:\n{ja}"
    );

    // Manual actions (Diff, Open PR, Request changes, Approve) remain available
    let actions = app.available_actions();
    assert!(actions.view_diff);
    assert!(actions.open_viewer);
    assert!(actions.request_changes);
    assert!(actions.approve);
    assert!(!actions.toggle_mute_review);
}

#[test]
fn team_review_menu_prioritizes_create_pr_and_approve_modal_shows_team_note() {
    let (mut app, review_id) = demo_app_with_team_repo();
    app.set_view(app::ViewMode::Tree);

    // Before PR: Review menu puts CreatePr first
    let menu = app.review_menu_actions_for_issue(&review_id);
    assert_eq!(menu.first(), Some(&app::ReviewMenuAction::CreatePr));

    // Open Approve modal -> shows team review confirmation note in EN and JA
    app.open_approve_modal_for_issue(review_id.clone());
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let en = screen_text(&terminal);
    assert!(
        en.contains("confirm teammate approval on GitHub"),
        "EN Approve modal should show team review note:\n{en}"
    );

    app.language = Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let ja = screen_text(&terminal);
    assert!(
        ja.contains("チームメンバーの承認を確認"),
        "JA Approve modal should show Japanese team review note:\n{ja}"
    );
}

#[test]
fn team_review_notifications_notify_ready_for_pr_and_skip_pr_backed_in_review() {
    let mut snap = StateSnapshot {
        repos: vec![Repository {
            id: RepoId("r-team".into()),
            name: "team-app".into(),
            local_path: "/tmp/team-app".into(),
            default_branch: "main".into(),
            linear_team: "TEAM".into(),
            review_owner: ReviewOwner::Team,
        }],
        issues: vec![
            Issue {
                id: IssueId("i-no-pr".into()),
                key: "TEAM-1".into(),
                title: "Add feature".into(),
                description: String::new(),
                repo_id: RepoId("r-team".into()),
                kind: IssueKind::Parent,
                status: IssueStatus::InProgress,
                linear_url: String::new(),
                branch_name: Some("kura/team-1".into()),
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            },
            Issue {
                id: IssueId("i-with-pr".into()),
                key: "TEAM-2".into(),
                title: "Fix feedback".into(),
                description: String::new(),
                repo_id: RepoId("r-team".into()),
                kind: IssueKind::Parent,
                status: IssueStatus::InProgress,
                linear_url: String::new(),
                branch_name: Some("kura/team-2".into()),
                pr_url: Some("https://github.com/acme/team-app/pull/2".into()),
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            },
        ],
        ..Default::default()
    };

    let mut tracker = NotificationTracker::default();
    assert!(tracker.observe(&snap).is_empty());

    // Both transition to InReview: TEAM-1 (no PR) notifies "Ready for PR", TEAM-2 (has PR) stays quiet
    snap.issues[0].status = IssueStatus::InReview;
    snap.issues[1].status = IssueStatus::InReview;
    let notifs = tracker.observe(&snap);
    assert_eq!(notifs.len(), 1);
    assert_eq!(notifs[0].issue_key, "TEAM-1");
    assert!(notifs[0].message.contains("Ready for PR"));
}

#[test]
fn settings_cycles_and_persists_global_and_repo_review_owner() {
    let dir = std::env::temp_dir().join(format!(
        "kura-tui-settings-team-review-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.toml");
    std::fs::write(
        &cfg_path,
        r#"
[review]
mode = "auto"

[[repos]]
id = "r1"
name = "team-app"
path = "/tmp/team-app"
linear_team = "TEAM"
"#,
    )
    .unwrap();

    let cfg = KuraConfig::load(&cfg_path).unwrap();
    let mut settings = SettingsState::new(Some(cfg_path.clone()), cfg);

    // Cycle [review].owner -> team
    settings.section_idx = SettingsSection::ALL
        .iter()
        .position(|s| *s == SettingsSection::Review)
        .unwrap();
    let owner_idx = settings
        .current_fields()
        .iter()
        .position(|f| f.id == SettingsFieldId::ReviewOwner)
        .unwrap();
    settings.field_idx = owner_idx;
    settings.activate_selected();
    assert_eq!(settings.draft.review.owner, ReviewOwner::Team);

    // Cycle [[repos]].review_owner -> self (None -> Some(SelfReview))
    settings.section_idx = SettingsSection::ALL
        .iter()
        .position(|s| *s == SettingsSection::Repositories)
        .unwrap();
    let repo_owner_idx = settings
        .current_fields()
        .iter()
        .position(|f| f.id == SettingsFieldId::RepoReviewOwner(0))
        .unwrap();
    settings.field_idx = repo_owner_idx;
    settings.activate_selected();
    assert_eq!(
        settings.draft.repos[0].review_owner,
        Some(ReviewOwner::SelfReview)
    );

    settings.save_to_disk().unwrap();
    let reloaded = KuraConfig::load(&cfg_path).unwrap();
    assert_eq!(reloaded.review.owner, ReviewOwner::Team);
    assert_eq!(
        reloaded.repos[0].review_owner,
        Some(ReviewOwner::SelfReview)
    );

    let _ = std::fs::remove_dir_all(&dir);
}
