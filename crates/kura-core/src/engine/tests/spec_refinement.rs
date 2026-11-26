use super::*;

#[test]
fn start_parent_auto_plan_includes_spec_clarity_check_and_continues_refining_on_attention_answer() {
    use std::sync::{Arc, Mutex};

    struct EventRecordingRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
        events: Arc<Mutex<Vec<RunnerEvent>>>,
    }
    impl AgentRunner for EventRecordingRunner {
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
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "claude-code"

[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[claude]
parent_model = "sonnet"
parent_effort = "low"
planner_model = "opus-planner"
planner_effort = "high"
worker_model = "opus"

[[repos]]
id = "repo-1"
name = "demo-repo"
path = "."
default_branch = "main"
linear_team = "ENG"
"#,
    )
    .unwrap();

    let mut store = SqliteStore::open_in_memory().unwrap();
    let parent_id = IssueId("lin-vague-1".into());
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![Issue {
                id: parent_id.clone(),
                key: "ENG-50".into(),
                title: "曖昧なタスク".into(),
                description: String::new(),
                repo_id: RepoId("repo-1".into()),
                kind: IssueKind::Parent,
                status: IssueStatus::Ready,
                linear_url: "https://linear.app/test/ENG-50".into(),
                branch_name: None,
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            }],
            ..Default::default()
        })
        .unwrap();

    let launched = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::new(Mutex::new(Vec::new()));
    let runner = EventRecordingRunner {
        launched: Arc::clone(&launched),
        events: Arc::clone(&events),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    // 1) StartParentIssue wakes Parent in AutoPlan with spec clarity check & approval gate.
    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();
    let first_session_id = {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].model, "opus-planner");
        assert!(specs[0].prompt.contains("Spec Clarity Check"));
        assert!(specs[0].prompt.contains("kura_linear_update_issue"));
        assert!(specs[0].prompt.contains("severity: \"approval\""));
        specs[0].session_id.clone()
    };

    // 2) Parent decides spec is unclear -> raises attention_request with empty dispatch_sub_keys.
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: first_session_id,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "仕様が未整理のため確認事項を提示",
            "plan": ["1. 仕様確認", "2. Linear description 更新", "3. Approval 後に実装"],
            "decisions_to_record": [],
            "dispatch_sub_keys": [],
            "all_done": false,
            "reply": null,
            "attention_request": {
                "severity": "decision",
                "title": "ENG-50: 仕様確認",
                "question": "スコープを確認したいです",
                "context": "description が空です",
                "options": ["案A", "案B"]
            }
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    // No worker was launched, and attention is pending.
    assert!(
        engine
            .state()
            .latest_worker_session_for_issue(&parent_id)
            .is_none()
    );
    let att_id = engine
        .state()
        .pending_attention_for_issue(&parent_id)
        .expect("pending attention for spec clarification")
        .id
        .clone();

    // 3) Operator answers attention -> Parent wakes again in AutoPlan with planner model.
    engine
        .dispatch(Command::ResolveAttention {
            attention_id: att_id,
            answer: "案A で進める".into(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[1].model, "opus-planner");
        assert!(specs[1].prompt.contains("Spec Clarity Check"));
        assert!(specs[1].prompt.contains("案A で進める"));
    }
}

#[test]
fn refine_parent_issue_keeps_backlog_or_ready_status_and_uses_planner_model() {
    use std::sync::{Arc, Mutex};

    struct EventRecordingRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
        events: Arc<Mutex<Vec<RunnerEvent>>>,
    }
    impl AgentRunner for EventRecordingRunner {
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
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "claude-code"

[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[claude]
parent_model = "sonnet"
parent_effort = "low"
planner_model = "opus-planner"
planner_effort = "high"
worker_model = "opus"

[[repos]]
id = "repo-1"
name = "demo-repo"
path = "."
default_branch = "main"
linear_team = "ENG"
"#,
    )
    .unwrap();

    let mut store = SqliteStore::open_in_memory().unwrap();
    let backlog_parent = IssueId("lin-backlog-1".into());
    let running_parent = IssueId("lin-running-1".into());
    let sub_issue = IssueId("lin-sub-1".into());
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: backlog_parent.clone(),
                    key: "ENG-60".into(),
                    title: "Backlog spec refinement task".into(),
                    description: "TBD".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Parent,
                    status: IssueStatus::Backlog,
                    linear_url: "https://linear.app/test/ENG-60".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: running_parent.clone(),
                    key: "ENG-61".into(),
                    title: "Already running parent".into(),
                    description: "In progress".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Parent,
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-61".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub_issue.clone(),
                    key: "ENG-62".into(),
                    title: "Sub issue".into(),
                    description: "Child".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Sub {
                        parent_id: running_parent.clone(),
                    },
                    status: IssueStatus::Ready,
                    linear_url: "https://linear.app/test/ENG-62".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
            ],
            ..Default::default()
        })
        .unwrap();

    let launched = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::new(Mutex::new(Vec::new()));
    let runner = EventRecordingRunner {
        launched: Arc::clone(&launched),
        events: Arc::clone(&events),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    // 1) RefineParentIssue on Backlog parent keeps Backlog status, launches planner with RefineSpec prompt.
    engine
        .dispatch(Command::RefineParentIssue {
            issue_id: backlog_parent.clone(),
        })
        .unwrap();
    assert_eq!(
        engine.state().issue_by_id(&backlog_parent).unwrap().status,
        IssueStatus::Backlog
    );
    assert!(
        engine
            .state()
            .latest_worker_session_for_issue(&backlog_parent)
            .is_none()
    );
    let first_sid = {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].model, "opus-planner");
        assert_eq!(specs[0].effort.as_deref(), Some("high"));
        assert!(specs[0].prompt.contains("Spec Refinement Mode (Explicit)"));
        assert!(specs[0].prompt.contains("kura_linear_update_issue"));
        assert!(specs[0].prompt.contains("severity: \"approval\""));
        assert!(specs[0].prompt.contains("finalize the spec only"));
        specs[0].session_id.clone()
    };

    // 2) Parent finishes wake with approval request -> follow-up SendParentMessage stays in RefineSpec.
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: first_sid,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "仕様案を整理しました",
            "plan": [],
            "decisions_to_record": [],
            "dispatch_sub_keys": [],
            "all_done": false,
            "reply": null,
            "attention_request": null
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    engine
        .dispatch(Command::SendParentMessage {
            issue_id: backlog_parent.clone(),
            message: "受け入れ条件にテスト追加を入れて".into(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[1].model, "opus-planner");
        assert!(specs[1].prompt.contains("Spec Refinement Mode (Explicit)"));
        assert!(specs[1].prompt.contains("受け入れ条件にテスト追加を入れて"));
    }
    assert_eq!(
        engine.state().issue_by_id(&backlog_parent).unwrap().status,
        IssueStatus::Backlog
    );

    // 3) Rejects InProgress parents and sub-issues.
    assert!(
        engine
            .dispatch(Command::RefineParentIssue {
                issue_id: running_parent,
            })
            .is_err()
    );
    assert!(
        engine
            .dispatch(Command::RefineParentIssue {
                issue_id: sub_issue,
            })
            .is_err()
    );
}

#[test]
fn refine_parent_issue_in_demo_mode_raises_attention_without_starting_worker() {
    let mut engine = KuraEngine::with_demo_data();
    let parent_id = engine
        .state()
        .issues
        .iter()
        .find(|i| i.is_parent() && matches!(i.status, IssueStatus::Backlog | IssueStatus::Ready))
        .expect("demo has a Backlog or Ready parent")
        .id
        .clone();
    let initial_status = engine.state().issue_by_id(&parent_id).unwrap().status;

    engine
        .dispatch(Command::RefineParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();

    assert_eq!(
        engine.state().issue_by_id(&parent_id).unwrap().status,
        initial_status
    );
    assert!(
        engine
            .state()
            .latest_worker_session_for_issue(&parent_id)
            .is_none()
    );
    let att = engine
        .state()
        .pending_attention_for_issue(&parent_id)
        .expect("demo refine should raise a pending attention request");
    assert_eq!(att.role, SessionRole::ParentOrchestrator);
    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::WaitingHuman
    );
}
