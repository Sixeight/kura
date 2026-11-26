use super::*;

#[test]
fn set_review_muted_toggles_and_updates_pending_reviews() {
    let mut engine = KuraEngine::with_demo_data();
    let review_id = engine
        .state()
        .pending_reviews(None)
        .first()
        .expect("demo data should have a pending review")
        .id
        .clone();

    engine
        .dispatch(Command::SetReviewMuted {
            issue_id: review_id.clone(),
            muted: true,
        })
        .unwrap();

    assert!(engine.state().issue_by_id(&review_id).unwrap().review_muted);
    assert!(
        !engine
            .state()
            .pending_reviews(None)
            .iter()
            .any(|i| i.id == review_id)
    );

    engine
        .dispatch(Command::SetReviewMuted {
            issue_id: review_id.clone(),
            muted: false,
        })
        .unwrap();

    assert!(!engine.state().issue_by_id(&review_id).unwrap().review_muted);
    assert!(
        engine
            .state()
            .pending_reviews(None)
            .iter()
            .any(|i| i.id == review_id)
    );
}

#[test]
fn set_review_muted_rejects_non_in_review_and_container_parent_issues() {
    let mut engine = KuraEngine::with_demo_data();
    let ready_id = engine
        .state()
        .issues
        .iter()
        .find(|i| i.status == IssueStatus::Ready && !engine.state().has_sub_issues(&i.id))
        .expect("demo data should have a ready leaf issue")
        .id
        .clone();
    let container_id = engine
        .state()
        .issues
        .iter()
        .find(|i| engine.state().has_sub_issues(&i.id))
        .expect("demo data should have a container parent")
        .id
        .clone();

    assert!(
        engine
            .dispatch(Command::SetReviewMuted {
                issue_id: ready_id,
                muted: true,
            })
            .is_err()
    );
    assert!(
        engine
            .dispatch(Command::SetReviewMuted {
                issue_id: container_id,
                muted: true,
            })
            .is_err()
    );
}

#[test]
fn review_muted_auto_clears_when_issue_leaves_in_review_via_request_changes() {
    let mut engine = KuraEngine::with_demo_data();
    let review_id = engine
        .state()
        .pending_reviews(None)
        .first()
        .expect("demo data should have a pending review")
        .id
        .clone();

    engine
        .dispatch(Command::SetReviewMuted {
            issue_id: review_id.clone(),
            muted: true,
        })
        .unwrap();
    assert!(engine.state().issue_by_id(&review_id).unwrap().review_muted);

    engine
        .dispatch(Command::RequestChanges {
            issue_id: review_id.clone(),
            feedback: "Please refine error handling".into(),
        })
        .unwrap();

    let issue = engine.state().issue_by_id(&review_id).unwrap();
    assert_eq!(issue.status, IssueStatus::InProgress);
    assert!(
        !issue.review_muted,
        "review_muted must auto-clear when leaving InReview"
    );

    // Re-entering InReview should show up in pending_reviews again automatically.
    engine
        .state
        .issues
        .iter_mut()
        .find(|i| i.id == review_id)
        .unwrap()
        .status = IssueStatus::InReview;
    assert!(
        engine
            .state()
            .pending_reviews(None)
            .iter()
            .any(|i| i.id == review_id)
    );
}

#[test]
fn review_muted_auto_clears_when_approved() {
    let mut engine = KuraEngine::with_demo_data();
    let review_id = engine
        .state()
        .pending_reviews(None)
        .first()
        .expect("demo data should have a pending review")
        .id
        .clone();

    engine
        .dispatch(Command::SetReviewMuted {
            issue_id: review_id.clone(),
            muted: true,
        })
        .unwrap();
    assert!(engine.state().issue_by_id(&review_id).unwrap().review_muted);

    engine
        .dispatch(Command::ApproveIssue {
            issue_id: review_id.clone(),
        })
        .unwrap();

    let issue = engine.state().issue_by_id(&review_id).unwrap();
    assert_eq!(issue.status, IssueStatus::Done);
    assert!(!issue.review_muted);
}

#[test]
fn review_muted_persists_across_in_review_linear_sync_and_clears_when_archived() {
    let (mut engine, _rx) = linear_push_test_engine();
    let mut issue = linear_test_issue("iss-1", IssueStatus::InReview);
    issue.review_muted = true;
    engine.state.issues.push(issue);

    // Sync keeping the issue in InReview preserves review_muted.
    engine.merge_synced_issues(vec![linear_test_issue("iss-1", IssueStatus::InReview)]);
    assert!(
        engine
            .state()
            .issue_by_id(&IssueId("iss-1".into()))
            .unwrap()
            .review_muted
    );

    // Sync moving the issue to Archived clears review_muted.
    engine.merge_synced_issues(vec![linear_test_issue("iss-1", IssueStatus::Archived)]);
    let updated = engine
        .state()
        .issue_by_id(&IssueId("iss-1".into()))
        .unwrap();
    assert_eq!(updated.status, IssueStatus::Archived);
    assert!(!updated.review_muted);
}
