use super::*;

#[test]
fn demo_set_linear_status_updates_status_linear_fields_and_clears_review_mute() {
    let mut engine = KuraEngine::with_demo_data();
    let issue_id = IssueId("issue-core-101".into());
    engine
        .dispatch(Command::SetReviewMuted {
            issue_id: issue_id.clone(),
            muted: true,
        })
        .unwrap();
    assert!(engine.state().issue_by_id(&issue_id).unwrap().review_muted);

    let states = engine.get_linear_states(&issue_id).unwrap();
    assert_eq!(states.current_state_name, "In Review");
    assert!(states.states.iter().any(|s| s.name == "Todo"));

    let todo = states.states.iter().find(|s| s.name == "Todo").unwrap();
    engine
        .dispatch(Command::SetLinearStatus {
            issue_id: issue_id.clone(),
            state_name: todo.name.clone(),
            state_id: Some(todo.id.clone()),
            state_type: Some(todo.state_type.clone()),
        })
        .unwrap();

    let updated = engine.state().issue_by_id(&issue_id).unwrap();
    assert_eq!(updated.status, IssueStatus::Ready);
    assert_eq!(
        updated
            .linear_fields
            .as_ref()
            .map(|f| f.state_name.as_str()),
        Some("Todo")
    );
    assert!(!updated.review_muted);
}

#[test]
fn demo_set_linear_status_to_completed_archives_and_resolves_attentions_and_reopens() {
    let mut engine = KuraEngine::with_demo_data();
    let parent_id = IssueId("issue-cli-42".into());

    engine
        .dispatch(Command::SetLinearStatus {
            issue_id: parent_id.clone(),
            state_name: "Done".into(),
            state_id: Some("demo-done".into()),
            state_type: Some("completed".into()),
        })
        .unwrap();

    let archived = engine.state().issue_by_id(&parent_id).unwrap();
    assert_eq!(archived.status, IssueStatus::Archived);
    assert_eq!(
        archived
            .linear_fields
            .as_ref()
            .map(|f| f.state_name.as_str()),
        Some("Done")
    );
    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::Completed
    );

    // Reopening restores parent to Ready / Idle
    engine
        .dispatch(Command::SetLinearStatus {
            issue_id: parent_id.clone(),
            state_name: "Todo".into(),
            state_id: Some("demo-todo".into()),
            state_type: Some("unstarted".into()),
        })
        .unwrap();
    assert_eq!(
        engine.state().issue_by_id(&parent_id).unwrap().status,
        IssueStatus::Ready
    );
    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::Idle
    );
}

#[test]
fn set_linear_status_blocks_archiving_while_worker_is_active() {
    let mut engine = KuraEngine::with_demo_data();
    // CORE-103 has a Running worker in demo data; CORE-100 is its parent.
    let sub_id = IssueId("issue-core-103".into());
    let parent_id = IssueId("issue-core-100".into());

    let err_sub = engine
        .dispatch(Command::SetLinearStatus {
            issue_id: sub_id.clone(),
            state_name: "Canceled".into(),
            state_id: Some("demo-canceled".into()),
            state_type: Some("canceled".into()),
        })
        .unwrap_err();
    assert!(err_sub.to_string().contains("active worker"), "{err_sub}");
    assert_eq!(
        engine.state().issue_by_id(&sub_id).unwrap().status,
        IssueStatus::InProgress
    );

    let err_parent = engine
        .dispatch(Command::SetLinearStatus {
            issue_id: parent_id.clone(),
            state_name: "Done".into(),
            state_id: Some("demo-done".into()),
            state_type: Some("completed".into()),
        })
        .unwrap_err();
    assert!(err_parent.to_string().contains("CORE-103"), "{err_parent}");
}

#[test]
fn live_set_linear_status_enqueues_single_explicit_job_without_double_push_and_rolls_back_on_error()
{
    let (mut engine, job_rx) = linear_push_test_engine();
    let (result_tx, result_rx) = mpsc::channel();
    engine.linear_status.pusher.as_mut().unwrap().results = result_rx;

    let id = IssueId("eng-1".into());
    let mut issue = linear_test_issue("eng-1", IssueStatus::Ready);
    issue.linear_fields = Some(LinearFields {
        state_name: "Todo".into(),
        ..Default::default()
    });
    engine.state.issues.push(issue);
    engine.dispatch(Command::Tick).unwrap();
    assert!(job_rx.try_recv().is_err());

    engine
        .dispatch(Command::SetLinearStatus {
            issue_id: id.clone(),
            state_name: "QA Review".into(),
            state_id: Some("st-qa".into()),
            state_type: Some("started".into()),
        })
        .unwrap();

    // Optimistically updated locally
    let after = engine.state().issue_by_id(&id).unwrap();
    assert_eq!(after.status, IssueStatus::InReview);
    assert_eq!(
        after.linear_fields.as_ref().map(|f| f.state_name.as_str()),
        Some("QA Review")
    );

    // Exactly ONE explicit push job (no duplicate mapped push from baseline diff)
    let jobs: Vec<StatusPushJob> = job_rx.try_iter().collect();
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0];
    assert_eq!(job.issue_id, "eng-1");
    let exp = job.explicit.as_ref().expect("explicit push job");
    assert_eq!(exp.state_id.as_deref(), Some("st-qa"));
    assert_eq!(exp.state_name, "QA Review");
    assert!(job.rollback.is_some());

    // Simulate Linear API failure -> rolls back status and state_name cleanly without re-pushing
    result_tx
        .send(StatusPushResult {
            issue_id: "eng-1".into(),
            issue_key: "ENG-1".into(),
            desired: job.desired,
            explicit_state_name: Some("QA Review".into()),
            resolved_state_type: None,
            rollback: job.rollback.clone(),
            outcome: Err("network error".into()),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let reverted = engine.state().issue_by_id(&id).unwrap();
    assert_eq!(reverted.status, IssueStatus::Ready);
    assert_eq!(
        reverted
            .linear_fields
            .as_ref()
            .map(|f| f.state_name.as_str()),
        Some("Todo")
    );
    assert!(
        job_rx.try_recv().is_err(),
        "rollback must not trigger another push"
    );
    assert!(engine.state().events.iter().any(|e| {
        e.message
            .contains("Failed to update Linear status of ENG-1 to QA Review")
    }));
}
