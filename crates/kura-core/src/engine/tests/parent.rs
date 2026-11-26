use super::*;

#[test]
fn start_parent_wakes_dispatches_sub_and_sleeps() {
    let mut engine = KuraEngine::with_demo_data();
    let parent_id = IssueId("issue-cli-42".into());

    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();

    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::Awake
    );

    for _ in 0..6 {
        engine.dispatch(Command::Tick).unwrap();
    }

    let ctx = engine.state().parent_context(&parent_id).unwrap();
    assert_eq!(ctx.state, ParentState::Sleeping);
    let subs = engine.state().sub_issues(&parent_id, None);
    assert!(subs.iter().any(|s| s.status == IssueStatus::InProgress));
}

#[test]
fn live_engine_parent_decision_and_sqlite_persistence() {
    use std::sync::Mutex;

    struct MockRunner {
        launched: Mutex<Vec<AgentLaunchSpec>>,
        events: Mutex<Vec<RunnerEvent>>,
    }
    impl AgentRunner for MockRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.launched.lock().unwrap().push(spec.clone());
            if spec.one_shot {
                self.events.lock().unwrap().push(RunnerEvent::Tokens {
                    session_id: spec.session_id.clone(),
                    tokens_used: 1_500,
                    usage: TokenUsage {
                        input_tokens: 100,
                        output_tokens: 200,
                        cache_creation_input_tokens: 400,
                        cache_read_input_tokens: 800,
                        cost_usd: 0.01,
                    },
                });
                self.events.lock().unwrap().push(RunnerEvent::Finished {
                    session_id: spec.session_id.clone(),
                    success: true,
                    final_text: String::new(),
                    structured_output: Some(serde_json::json!({
                        "summary": "Planned sub-issues and sleeping now",
                        "plan": ["[ ] 1. ENG-2"],
                        "decisions_to_record": ["Use SQLite WAL"],
                        "dispatch_sub_keys": [],
                        "all_done": false,
                        "attention_request": null
                    })),
                    error: None,
                });
            }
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

    let cfg = KuraConfig {
        linear: crate::config::LinearConfig {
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
        repos: vec![crate::config::RepoConfig {
            id: "repo-1".into(),
            name: "demo-repo".into(),
            path: ".".into(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "ENG".into(),
            linear_label: None,
            review_mode: None,
            ..Default::default()
        }],
        ..Default::default()
    };

    let mut store = SqliteStore::open_in_memory().unwrap();
    let parent_id = IssueId("lin-parent-1".into());
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![Issue {
                id: parent_id.clone(),
                key: "ENG-1".into(),
                title: "Parent task".into(),
                description: "Desc".into(),
                repo_id: RepoId("repo-1".into()),
                kind: IssueKind::Parent,
                status: IssueStatus::Ready,
                linear_url: "https://linear.app/test/ENG-1".into(),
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

    let runner = MockRunner {
        launched: Mutex::new(Vec::new()),
        events: Mutex::new(Vec::new()),
    };

    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let ctx = engine.state().parent_context(&parent_id).unwrap();
    assert_eq!(ctx.state, ParentState::Sleeping);
    assert_eq!(ctx.total_tokens, 1_500);
    assert_eq!(ctx.summary, "Planned sub-issues and sleeping now");
    assert!(ctx.decisions.contains(&"Use SQLite WAL".to_string()));
    let parent_sess = engine.state().latest_session_for_issue(&parent_id).unwrap();
    assert_eq!(parent_sess.token_usage.cache_creation_input_tokens, 400);
    assert_eq!(parent_sess.token_usage.output_tokens, 200);
}

#[test]
fn parent_prompt_caps_decisions_and_passes_effort_and_budget_to_specs() {
    assert_eq!(
        slice_recent_decisions(&["d1".into(), "d2".into(), "d3".into()], 2),
        &["d2".to_string(), "d3".to_string()]
    );
    assert_eq!(
        slice_recent_decisions(&["d1".into(), "d2".into(), "d3".into()], 0).len(),
        3
    );
}

#[test]
fn parent_wake_uses_selected_harness_settings() {
    struct IdleRunner;
    impl AgentRunner for IdleRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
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
            Vec::new()
        }
    }

    let mut cfg: KuraConfig = toml::from_str(
        r#"
harness = "codex"

[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[codex]
parent_model = "gpt-5.5"

[[repos]]
id = "repo-1"
name = "demo-repo"
path = "."
linear_team = "ENG"
"#,
    )
    .unwrap();
    cfg.storage = Default::default();

    let mut store = SqliteStore::open_in_memory().unwrap();
    let parent_id = IssueId("lin-parent-1".into());
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![Issue {
                id: parent_id.clone(),
                key: "ENG-1".into(),
                title: "Parent task".into(),
                description: "Desc".into(),
                repo_id: RepoId("repo-1".into()),
                kind: IssueKind::Parent,
                status: IssueStatus::Ready,
                linear_url: "https://linear.app/test/ENG-1".into(),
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

    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(IdleRunner)).unwrap();
    engine
        .dispatch(Command::WakeParent {
            issue_id: parent_id.clone(),
            reason: "Routine check".into(),
        })
        .unwrap();

    let sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.role == SessionRole::ParentOrchestrator)
        .unwrap();
    assert_eq!(sess.backend, AgentBackend::Codex);
    assert_eq!(sess.model, "gpt-5.5");
    assert_eq!(sess.effort, None);
}

#[test]
fn send_parent_message_in_demo_wakes_and_replies() {
    let mut engine = KuraEngine::with_demo_data();
    let parent_id = IssueId("issue-core-100".into());
    let initial_len = engine
        .state()
        .parent_context(&parent_id)
        .unwrap()
        .messages
        .len();

    // Rejects empty messages and sub-issues
    assert!(
        engine
            .dispatch(Command::SendParentMessage {
                issue_id: parent_id.clone(),
                message: "   ".into(),
            })
            .is_err()
    );
    assert!(
        engine
            .dispatch(Command::SendParentMessage {
                issue_id: IssueId("issue-core-101".into()),
                message: "hello".into(),
            })
            .is_err()
    );

    engine
        .dispatch(Command::SendParentMessage {
            issue_id: parent_id.clone(),
            message: "テストを優先して進めてください".into(),
        })
        .unwrap();

    let ctx = engine.state().parent_context(&parent_id).unwrap();
    assert_eq!(ctx.state, ParentState::Awake);
    assert_eq!(ctx.messages.len(), initial_len + 1);
    assert_eq!(
        ctx.messages.last().unwrap().sender,
        ParentMessageSender::Operator
    );
    assert!(!ctx.messages.last().unwrap().delivered);

    for _ in 0..6 {
        engine.dispatch(Command::Tick).unwrap();
    }

    let ctx = engine.state().parent_context(&parent_id).unwrap();
    assert_eq!(ctx.state, ParentState::Sleeping);
    assert_eq!(ctx.messages.len(), initial_len + 2);
    assert!(ctx.messages[initial_len].delivered);
    assert_eq!(
        ctx.messages.last().unwrap().sender,
        ParentMessageSender::Parent
    );
    assert!(
        ctx.messages
            .last()
            .unwrap()
            .content
            .contains("テストを優先して進めてください")
    );
}

#[test]
fn childless_parent_start_uses_planner_model_while_routine_wake_uses_parent_model() {
    use std::sync::{Arc, Mutex};

    struct RecordingRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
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
            Vec::new()
        }
    }

    let mut cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[claude]
parent_model = "sonnet"
planner_model = "opus-planner"
worker_model = "opus"
parent_effort = "low"
planner_effort = "high"

[[repos]]
id = "repo-1"
name = "demo-repo"
path = "."
linear_team = "ENG"
"#,
    )
    .unwrap();
    cfg.storage = Default::default();

    let parent_id = IssueId("lin-parent-plan".into());
    let sub_id = IssueId("lin-sub-existing".into());
    let parent_with_sub_id = IssueId("lin-parent-with-sub".into());

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: parent_id.clone(),
                    key: "ENG-10".into(),
                    title: "Build multi-step feature".into(),
                    description: "Large feature".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Parent,
                    status: IssueStatus::Ready,
                    linear_url: "https://linear.app/test/ENG-10".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: parent_with_sub_id.clone(),
                    key: "ENG-20".into(),
                    title: "Already split parent".into(),
                    description: "Has sub".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Parent,
                    status: IssueStatus::Ready,
                    linear_url: "https://linear.app/test/ENG-20".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub_id,
                    key: "ENG-21".into(),
                    title: "Existing sub".into(),
                    description: "Sub desc".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Sub {
                        parent_id: parent_with_sub_id.clone(),
                    },
                    status: IssueStatus::Ready,
                    linear_url: "https://linear.app/test/ENG-21".into(),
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
    let runner = RecordingRunner {
        launched: Arc::clone(&launched),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    // 1) Starting a childless parent uses planner_model + planner_effort + AutoPlan prompt.
    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].model, "opus-planner");
        assert_eq!(specs[0].effort.as_deref(), Some("high"));
        assert!(specs[0].prompt.contains("Planning Mode (Auto)"));
        assert!(specs[0].prompt.contains("kura_linear_create_sub_issue"));
        assert!(specs[0].prompt.contains("Configured Repositories:"));
    }

    // 2) Starting a parent that already has sub-issues uses lightweight parent_model.
    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_with_sub_id.clone(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[1].model, "sonnet");
        assert_eq!(specs[1].effort.as_deref(), Some("low"));
        assert!(!specs[1].prompt.contains("Planning Mode"));
    }

    // 3) Explicitly decomposing a parent uses planner_model + ForcePlan prompt even if it has subs.
    // Put ENG-20 back to Sleeping first so it can be woken again.
    engine
        .state
        .parent_contexts
        .iter_mut()
        .find(|c| c.issue_id == parent_with_sub_id)
        .unwrap()
        .state = ParentState::Sleeping;
    engine
        .dispatch(Command::DecomposeParentIssue {
            issue_id: parent_with_sub_id.clone(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 3);
        assert_eq!(specs[2].model, "opus-planner");
        assert_eq!(specs[2].effort.as_deref(), Some("high"));
        assert!(
            specs[2]
                .prompt
                .contains("Planning Mode (Explicit Split Requested)")
        );
    }
}
