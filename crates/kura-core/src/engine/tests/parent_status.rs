use super::*;
use std::sync::{Arc, Mutex};

struct RecordingRunner {
    launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
}

impl RecordingRunner {
    fn new() -> (Self, Arc<Mutex<Vec<AgentLaunchSpec>>>) {
        let launched = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                launched: Arc::clone(&launched),
            },
            launched,
        )
    }
}

impl AgentRunner for RecordingRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
        self.launched.lock().unwrap().push(spec.clone());
        Ok(crate::runner::RunnerHandle {
            session_id: spec.session_id.clone(),
            external_session_id: None,
            pid: None,
        })
    }

    fn stop(&self, _session_id: &SessionId) -> Result<()> {
        Ok(())
    }

    fn drain_events(&self) -> Vec<RunnerEvent> {
        vec![]
    }
}

fn make_worker_session(id: &str, issue_id: &str, status: SessionStatus) -> AgentSession {
    let now = Utc::now();
    AgentSession {
        id: SessionId(id.into()),
        issue_id: IssueId(issue_id.into()),
        repo_id: RepoId("repo-1".into()),
        role: SessionRole::SubWorker,
        status,
        backend: AgentBackend::ClaudeCode,
        model: "claude-opus-4-6".into(),
        effort: None,
        external_session_id: None,
        worktree_path: None,
        progress_pct: 20,
        tokens_used: 100,
        token_usage: TokenUsage::default(),
        started_at: now,
        updated_at: now,
        logs: vec![],
        final_report: None,
        progress: SessionProgress::default(),
    }
}

fn make_updated_issue(
    id: &str,
    key: &str,
    state_name: &str,
    status: IssueStatus,
    priority: i32,
    labels: Vec<&str>,
) -> LinearUpdatedIssue {
    LinearUpdatedIssue {
        id: id.into(),
        key: key.into(),
        title: format!("{key} updated title"),
        description: "Updated desc".into(),
        url: format!("https://linear.app/sixeight/issue/{key}"),
        priority,
        state_name: state_name.into(),
        status,
        labels: labels.into_iter().map(str::to_string).collect(),
        repo_id: RepoId("repo-1".into()),
        branch_name: None,
    }
}

#[test]
fn supervisor_prompt_advertises_update_parent_status_tool() {
    let store = SqliteStore::open_in_memory().unwrap();
    let (runner, launched) = RecordingRunner::new();
    let mut engine =
        KuraEngine::live_with_backends(KuraConfig::default(), Box::new(store), Box::new(runner))
            .unwrap();

    engine.dispatch(Command::TriggerHeartbeat).unwrap();
    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 1);
    let spec = &specs[0];
    assert!(
        spec.append_system_prompt
            .as_deref()
            .unwrap_or("")
            .contains("kura_supervisor_update_parent_status")
    );
    assert!(spec.prompt.contains("kura_supervisor_update_parent_status"));
}

#[test]
fn supervisor_update_parent_status_rejects_non_parent_missing_args_and_demo_mode() {
    let mut demo = KuraEngine::with_demo_data();
    let parent_key = demo
        .state()
        .parent_issues(None)
        .into_iter()
        .find(|p| !p.is_archived())
        .unwrap()
        .key
        .clone();
    let sub_key = demo
        .state()
        .issues
        .iter()
        .find(|i| !i.is_parent())
        .unwrap()
        .key
        .clone();

    // Non-parent issue is rejected
    let non_parent_err = demo
        .handle_supervisor_mcp_call(
            "kura_supervisor_update_parent_status",
            serde_json::json!({ "issue_key": sub_key, "state_name": "In Progress" }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        non_parent_err.contains("not a parent issue"),
        "unexpected error: {non_parent_err}"
    );

    // Blank state_name is rejected
    let blank_state_err = demo
        .handle_supervisor_mcp_call(
            "kura_supervisor_update_parent_status",
            serde_json::json!({ "issue_key": parent_key, "state_name": "   " }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        blank_state_err.contains("state_name"),
        "unexpected error: {blank_state_err}"
    );

    // Non-terminal update in demo mode fails consistently with other Linear MCP tools
    let demo_err = demo
        .handle_supervisor_mcp_call(
            "kura_supervisor_update_parent_status",
            serde_json::json!({ "issue_key": parent_key, "state_name": "In Progress" }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        demo_err.contains("demo mode"),
        "unexpected error: {demo_err}"
    );
}

#[test]
fn active_worker_guard_blocks_done_and_canceled_for_supervisor_and_parent() {
    let active_statuses = [
        SessionStatus::Queued,
        SessionStatus::Running,
        SessionStatus::Paused,
        SessionStatus::WaitingHuman,
    ];

    // 1. Active worker on a sub-issue blocks archiving its parent from both Supervisor and Parent MCP
    for status in active_statuses {
        let (mut engine, _rx) = linear_push_test_engine();
        let parent = linear_test_issue("p-1", IssueStatus::InProgress);
        let mut sub = linear_test_issue("s-1", IssueStatus::InProgress);
        sub.kind = IssueKind::Sub {
            parent_id: IssueId("p-1".into()),
        };
        engine.state.issues = vec![parent.clone(), sub];
        engine
            .state
            .sessions
            .push(make_worker_session("w-1", "s-1", status));

        for state_name in ["Done", "Canceled", "completed", "canceled"] {
            let sup_err = engine
                .handle_supervisor_mcp_call(
                    "kura_supervisor_update_parent_status",
                    serde_json::json!({ "issue_key": "P-1", "state_name": state_name }),
                )
                .unwrap_err()
                .to_string();
            assert!(
                sup_err.contains("active worker") && sup_err.contains("S-1"),
                "Supervisor should reject {state_name} when sub worker is {status:?}: {sup_err}"
            );

            let parent_err = engine
                .handle_mcp_call(
                    &IssueId("p-1".into()),
                    "kura_linear_update_issue",
                    serde_json::json!({ "issue_key": "P-1", "state_name": state_name }),
                )
                .unwrap_err()
                .to_string();
            assert!(
                parent_err.contains("active worker") && parent_err.contains("S-1"),
                "Parent should reject {state_name} when sub worker is {status:?}: {parent_err}"
            );
        }

        // Custom/non-known state name returns an archive guard message for post-detail validation
        let guard_msg = engine
            .check_archive_guard_for_state_name(&parent, Some("Released"))
            .unwrap();
        assert!(
            guard_msg
                .as_deref()
                .is_some_and(|m| m.contains("active worker") && m.contains("S-1"))
        );
    }

    // 2. Active worker on the parent issue itself (no sub-issues) also blocks archiving
    for status in active_statuses {
        let (mut engine, _rx) = linear_push_test_engine();
        let parent = linear_test_issue("p-solo", IssueStatus::InProgress);
        engine.state.issues = vec![parent];
        engine
            .state
            .sessions
            .push(make_worker_session("w-solo", "p-solo", status));

        let sup_err = engine
            .handle_supervisor_mcp_call(
                "kura_supervisor_update_parent_status",
                serde_json::json!({ "issue_key": "P-SOLO", "state_name": "Done" }),
            )
            .unwrap_err()
            .to_string();
        assert!(
            sup_err.contains("active worker") && sup_err.contains("P-SOLO"),
            "Supervisor should reject Done when parent worker is {status:?}: {sup_err}"
        );

        let parent_err = engine
            .handle_mcp_call(
                &IssueId("p-solo".into()),
                "kura_linear_update_issue",
                serde_json::json!({ "state_name": "Canceled" }),
            )
            .unwrap_err()
            .to_string();
        assert!(
            parent_err.contains("active worker") && parent_err.contains("P-SOLO"),
            "Parent should reject Canceled when parent worker is {status:?}: {parent_err}"
        );
    }

    // 3. Completed / Failed worker sessions do NOT block archiving
    let (mut engine, _rx) = linear_push_test_engine();
    let parent = linear_test_issue("p-done", IssueStatus::InProgress);
    let mut sub = linear_test_issue("s-done", IssueStatus::Done);
    sub.kind = IssueKind::Sub {
        parent_id: IssueId("p-done".into()),
    };
    engine.state.issues = vec![parent.clone(), sub];
    engine.state.sessions.push(make_worker_session(
        "w-ok",
        "s-done",
        SessionStatus::Completed,
    ));
    engine.state.sessions.push(make_worker_session(
        "w-fail",
        "p-done",
        SessionStatus::Failed,
    ));
    assert!(
        engine
            .check_archive_guard_for_state_name(&parent, Some("Done"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn parent_status_update_syncs_fields_baseline_context_and_attentions_without_echo_push() {
    let (mut engine, rx) = linear_push_test_engine();
    let now = Utc::now();

    let mut parent = linear_test_issue("p-1", IssueStatus::InProgress);
    parent.linear_fields = Some(LinearFields {
        state_name: "In Progress".into(),
        priority: 2,
        assignee: Some("Tomohiro".into()),
        labels: vec!["kura".into()],
    });
    let parent_no_ctx = linear_test_issue("p-2", IssueStatus::Archived);

    engine.state.issues = vec![parent, parent_no_ctx];
    engine
        .linear_status
        .baseline
        .insert(IssueId("p-1".into()), IssueStatus::InProgress);
    engine
        .linear_status
        .baseline
        .insert(IssueId("p-2".into()), IssueStatus::Archived);
    engine.state.parent_contexts.push(ParentContext {
        issue_id: IssueId("p-1".into()),
        state: ParentState::Sleeping,
        summary: "Working".into(),
        plan: vec![],
        decisions: vec![],
        messages: vec![],
        wake_count: 1,
        total_tokens: 100,
        last_woke_reason: None,
        last_woke_at: None,
        awake_ticks_remaining: 0,
    });
    engine.state.attentions.push(AttentionRequest {
        id: AttentionId("att-p1".into()),
        issue_id: IssueId("p-1".into()),
        session_id: SessionId("sess-p1".into()),
        repo_id: RepoId("repo-1".into()),
        role: SessionRole::ParentOrchestrator,
        severity: AttentionSeverity::Decision,
        title: "Need input".into(),
        question: "Proceed?".into(),
        context: "".into(),
        options: vec!["Yes".into()],
        created_at: now,
        status: AttentionStatus::Pending,
    });

    // 1. Archive p-1 via Supervisor helper -> Archived, linear_fields synced, ParentContext Completed,
    // pending attention resolved, baseline updated (no echo push)
    let archived_update = make_updated_issue(
        "p-1",
        "P-1",
        "Done",
        IssueStatus::Archived,
        1,
        vec!["kura", "shipped"],
    );
    let sup_resp =
        engine.apply_supervisor_parent_status_update(&IssueId("p-1".into()), &archived_update);
    assert_eq!(sup_resp["ok"], true);
    assert_eq!(sup_resp["key"], "P-1");
    assert_eq!(sup_resp["status"], "Archived");
    assert_eq!(sup_resp["state_name"], "Done");

    let p1 = engine.state().issue_by_id(&IssueId("p-1".into())).unwrap();
    assert_eq!(p1.status, IssueStatus::Archived);
    assert_eq!(
        p1.linear_fields,
        Some(LinearFields {
            state_name: "Done".into(),
            priority: 1,
            assignee: Some("Tomohiro".into()),
            labels: vec!["kura".into(), "shipped".into()],
        })
    );
    assert_eq!(
        engine
            .state()
            .parent_context(&IssueId("p-1".into()))
            .unwrap()
            .state,
        ParentState::Completed
    );
    assert!(
        !engine
            .state()
            .attentions
            .iter()
            .find(|a| a.id == AttentionId("att-p1".into()))
            .unwrap()
            .is_pending()
    );
    engine.push_status_changes_to_linear();
    assert!(
        rx.try_recv().is_err(),
        "must not echo-push status change after Linear update"
    );

    // 2. Reopen p-1 from Archived -> In Progress via common apply_linear_issue_update (Parent MCP path)
    // ParentContext returns Completed -> Idle, baseline updated so InProgress is NOT echo-pushed
    let reopened_update = make_updated_issue(
        "p-1",
        "P-1",
        "In Progress",
        IssueStatus::InProgress,
        2,
        vec!["kura"],
    );
    engine.apply_linear_issue_update(
        &IssueId("p-1".into()),
        &reopened_update,
        true,
        "Issue archived by Parent P-1",
    );
    let p1 = engine.state().issue_by_id(&IssueId("p-1".into())).unwrap();
    assert_eq!(p1.status, IssueStatus::InProgress);
    assert_eq!(p1.linear_fields.as_ref().unwrap().state_name, "In Progress");
    assert_eq!(
        engine
            .state()
            .parent_context(&IssueId("p-1".into()))
            .unwrap()
            .state,
        ParentState::Idle
    );
    engine.push_status_changes_to_linear();
    assert!(
        rx.try_recv().is_err(),
        "reopening to In Progress must not trigger echo push"
    );

    // 3. Reopen p-2 (which had no ParentContext) from Archived -> Todo creates Idle ParentContext
    let reopened_p2 = make_updated_issue("p-2", "P-2", "Todo", IssueStatus::Ready, 3, vec![]);
    engine.apply_linear_issue_update(
        &IssueId("p-2".into()),
        &reopened_p2,
        true,
        "Parent issue archived by Supervisor",
    );
    let p2 = engine.state().issue_by_id(&IssueId("p-2".into())).unwrap();
    assert_eq!(p2.status, IssueStatus::Ready);
    assert_eq!(p2.linear_fields.as_ref().unwrap().state_name, "Todo");
    assert_eq!(
        engine
            .state()
            .parent_context(&IssueId("p-2".into()))
            .expect("ParentContext should be created when reopening archived parent")
            .state,
        ParentState::Idle
    );
    engine.push_status_changes_to_linear();
    assert!(
        rx.try_recv().is_err(),
        "reopening to Ready must not trigger echo push"
    );
}
