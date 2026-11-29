use super::*;

fn app_with_no_change_in_review_issue(owner: ReviewOwner) -> (App, IssueId) {
    let engine = KuraEngine::with_demo_data();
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
            repo.review_owner = owner;
        }
    }
    if let Some(issue) = snap.issues.iter_mut().find(|i| i.id == review.id) {
        issue.pr_url = None;
        issue.review_summary = Some(ReviewSummary {
            base_branch: "origin/main".into(),
            commits_ahead: 0,
            files_changed: 0,
            insertions: 0,
            deletions: 0,
            has_uncommitted_changes: false,
            commit_subjects: vec![],
            conflict_files: vec![],
        });
    }

    let app = App::new(KuraEngine::demo_with_snapshot(snap));
    (app, review.id)
}

#[test]
fn in_review_issue_with_no_changes_never_prompts_for_pr_and_approves_directly() {
    for owner in [ReviewOwner::Team, ReviewOwner::SelfReview] {
        let (mut app, issue_id) = app_with_no_change_in_review_issue(owner);
        app.set_view(app::ViewMode::Tree);
        let row_idx = app
            .tree_rows()
            .iter()
            .position(|row| row.issue_id() == &issue_id)
            .expect("issue should be visible in tree");
        app.set_tree_idx(row_idx);

        let issue = app.state().issue_by_id(&issue_id).unwrap();
        assert!(issue.has_no_changes_for_pr());
        assert!(!app.state().is_awaiting_pr_for_team_review(issue));

        let actions = app.available_actions();
        assert!(
            !actions.create_pr,
            "create_pr should be disabled when there are no code changes (owner={owner:?})"
        );
        assert!(
            !actions.run_review,
            "run_review should be disabled when there are no code changes (owner={owner:?})"
        );
        assert!(
            actions.approve,
            "approve should remain available to finish the issue (owner={owner:?})"
        );

        let menu = app.review_menu_actions_for_issue(&issue_id);
        assert!(!menu.contains(&app::ReviewMenuAction::CreatePr));
        assert!(!menu.contains(&app::ReviewMenuAction::RunReview));
        assert!(menu.contains(&app::ReviewMenuAction::Approve));

        // Direct Create PR invocation refuses cleanly with a toast instead of opening modal
        app.open_create_pr_modal_for_issue(issue_id.clone());
        assert!(app.review_modal.is_none());
        assert!(app.toast.is_some());

        // Approve modal must NOT warn about missing PR or offer "Create Draft PR instead"
        app.open_approve_modal_for_issue(issue_id.clone());
        assert!(matches!(
            app.review_modal,
            Some(app::ReviewModal::Approve {
                warn_no_pr_on_github: false,
                selected_option: 0,
                ..
            })
        ));
    }
}
