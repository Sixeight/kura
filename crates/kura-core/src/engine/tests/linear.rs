use super::*;

#[test]
fn config_hot_reload_updates_repos_and_recovers_from_invalid_toml() {
    struct NoopRunner;
    impl AgentRunner for NoopRunner {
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
            vec![]
        }
    }

    let base = std::env::temp_dir().join(format!(
        "kura-config-reload-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&base).unwrap();
    let cfg_path = base.join("config.toml");

    let initial_toml = r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
label = "kura"
sync_interval_secs = 0

[[repos]]
id = "repo-1"
name = "repo-one"
path = "."
default_branch = "main"
linear_team = "ENG"
"#;
    fs::write(&cfg_path, initial_toml).unwrap();
    let initial_cfg = KuraConfig::load(&cfg_path).unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine = KuraEngine::live_with_backends_and_config_path(
        initial_cfg,
        Some((cfg_path.clone(), initial_toml.to_string())),
        Box::new(store),
        Box::new(NoopRunner),
    )
    .unwrap();

    assert_eq!(engine.state().repos.len(), 1);
    assert_eq!(engine.config_path(), Some(cfg_path.as_path()));

    // Edit config.toml to add a second repo and drop label filter
    let updated_toml = r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[[repos]]
id = "repo-1"
name = "repo-one"
path = "."
default_branch = "main"
linear_team = "ENG"

[[repos]]
id = "repo-2"
name = "repo-two"
path = "."
default_branch = "main"
linear_team = "OPS"
"#;
    fs::write(&cfg_path, updated_toml).unwrap();

    for _ in 0..4 {
        engine.dispatch(Command::Tick).unwrap();
    }

    assert_eq!(engine.state().repos.len(), 2);
    assert_eq!(engine.state().repos[1].linear_team, "OPS");
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|e| e.message.contains("Reloaded") && e.message.contains("syncing Linear"))
    );

    // Temporarily broken TOML preserves previous config and logs error only once
    fs::write(&cfg_path, "this is not valid toml = [").unwrap();
    for _ in 0..8 {
        engine.dispatch(Command::Tick).unwrap();
    }
    assert_eq!(engine.state().repos.len(), 2);
    let err_count = engine
        .state()
        .events
        .iter()
        .filter(|e| e.message.contains("Failed to reload"))
        .count();
    assert_eq!(err_count, 1);

    // Fixing TOML resumes hot-reload cleanly
    let third_toml = r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[[repos]]
id = "repo-3"
name = "repo-three"
path = "."
default_branch = "main"
linear_team = "CORE"
"#;
    fs::write(&cfg_path, third_toml).unwrap();
    for _ in 0..4 {
        engine.dispatch(Command::Tick).unwrap();
    }
    assert_eq!(engine.state().repos.len(), 1);
    assert_eq!(engine.state().repos[0].id, RepoId("repo-3".into()));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn kura_status_transitions_are_pushed_to_linear_in_order() {
    let (mut engine, rx) = linear_push_test_engine();
    let id = IssueId("eng-1".into());
    engine
        .state
        .issues
        .push(linear_test_issue("eng-1", IssueStatus::Ready));
    engine.dispatch(Command::Tick).unwrap();
    assert!(rx.try_recv().is_err(), "baseline must not push");

    for status in [
        IssueStatus::InProgress,
        IssueStatus::WaitingHuman,
        IssueStatus::InReview,
        IssueStatus::Done,
    ] {
        engine
            .state
            .issues
            .iter_mut()
            .find(|i| i.id == id)
            .unwrap()
            .status = status;
        engine.dispatch(Command::Tick).unwrap();
    }

    let pushed: Vec<IssueStatus> = rx.try_iter().map(|j| j.desired).collect();
    assert_eq!(
        pushed,
        vec![
            IssueStatus::InProgress,
            IssueStatus::InReview,
            IssueStatus::Done
        ]
    );
}

#[test]
fn move_issue_to_todo_sets_ready_and_pushes_to_linear() {
    let (mut engine, rx) = linear_push_test_engine();
    engine
        .state
        .issues
        .push(linear_test_issue("eng-1", IssueStatus::Backlog));
    engine.dispatch(Command::Tick).unwrap();

    engine
        .dispatch(Command::MoveIssueToTodo {
            issue_id: IssueId("eng-1".into()),
        })
        .unwrap();

    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("eng-1".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );
    let pushed: Vec<IssueStatus> = rx.try_iter().map(|j| j.desired).collect();
    assert_eq!(pushed, vec![IssueStatus::Ready]);
}

#[test]
fn move_issue_to_todo_rejects_non_backlog_issue() {
    let (mut engine, rx) = linear_push_test_engine();
    engine
        .state
        .issues
        .push(linear_test_issue("eng-1", IssueStatus::InProgress));
    engine.dispatch(Command::Tick).unwrap();

    let result = engine.dispatch(Command::MoveIssueToTodo {
        issue_id: IssueId("eng-1".into()),
    });

    assert!(result.is_err());
    assert!(rx.try_recv().is_err());
}

#[test]
fn reset_to_ready_from_other_statuses_is_not_pushed() {
    let (mut engine, rx) = linear_push_test_engine();
    engine
        .state
        .issues
        .push(linear_test_issue("eng-1", IssueStatus::Failed));
    engine.dispatch(Command::Tick).unwrap();

    engine.state.issues[0].status = IssueStatus::Ready;
    engine.dispatch(Command::Tick).unwrap();

    assert!(rx.try_recv().is_err());
}

#[test]
fn linear_sync_changes_are_not_pushed_back() {
    let (mut engine, rx) = linear_push_test_engine();
    engine
        .state
        .issues
        .push(linear_test_issue("eng-1", IssueStatus::Ready));
    engine.dispatch(Command::Tick).unwrap();

    let sync_tx = match &engine.mode {
        EngineMode::Live { sync_tx, .. } => sync_tx.clone(),
        _ => unreachable!(),
    };
    sync_tx
        .send(LinearSyncOutcome {
            issues: vec![
                linear_test_issue("eng-1", IssueStatus::Done),
                linear_test_issue("eng-2", IssueStatus::InProgress),
            ],
            synced_repo_ids: HashSet::from([RepoId("r1".into())]),
            errors: Vec::new(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("eng-1".into()))
            .unwrap()
            .status,
        IssueStatus::Done
    );
    assert!(
        rx.try_recv().is_err(),
        "sync-originated changes must not push"
    );
}

#[test]
fn kura_changes_made_during_sync_merge_are_still_pushed() {
    let (mut engine, rx) = linear_push_test_engine();
    engine
        .state
        .issues
        .push(linear_test_issue("eng-1", IssueStatus::Ready));
    engine.dispatch(Command::Tick).unwrap();

    // 同期の取り込み中に kura 側が開始した（自動開始など）場合を模す
    engine
        .state
        .issues
        .push(linear_test_issue("eng-2", IssueStatus::InProgress));
    engine.state.issues[0].status = IssueStatus::InProgress;
    engine.absorb_linear_synced_statuses(&[
        (IssueId("eng-1".into()), IssueStatus::Ready),
        (IssueId("eng-2".into()), IssueStatus::Ready),
    ]);
    engine.dispatch(Command::Tick).unwrap();

    let mut pushed: Vec<String> = rx.try_iter().map(|j| j.issue_id).collect();
    pushed.sort();
    assert_eq!(pushed, vec!["eng-1".to_string(), "eng-2".to_string()]);
}

#[test]
fn linear_sync_updates_linear_fields_while_keeping_local_running_status() {
    let mut engine = KuraEngine::with_demo_data();
    let parent_id = IssueId("issue-core-100".into());
    let before = engine.state().issue_by_id(&parent_id).unwrap().clone();
    assert_eq!(before.status, IssueStatus::InProgress);

    let fields = LinearFields {
        state_name: "Todo".into(),
        priority: 1,
        assignee: Some("Alice".into()),
        labels: vec!["kura".into()],
    };
    engine.merge_synced_issues(vec![Issue {
        status: IssueStatus::Ready,
        linear_fields: Some(fields.clone()),
        ..before
    }]);

    let after = engine.state().issue_by_id(&parent_id).unwrap();
    assert_eq!(after.status, IssueStatus::InProgress);
    assert_eq!(after.linear_fields, Some(fields));
}

#[test]
fn linear_status_push_result_updates_shown_linear_state_name() {
    let mut engine = KuraEngine::with_demo_data();
    let (job_tx, _job_rx) = std::sync::mpsc::channel();
    let (result_tx, result_rx) = std::sync::mpsc::channel();
    engine.linear_status.pusher = Some(StatusPusher {
        jobs: job_tx,
        results: result_rx,
    });
    result_tx
        .send(StatusPushResult {
            issue_id: "issue-core-101".into(),
            issue_key: "CORE-101".into(),
            desired: IssueStatus::Done,
            explicit_state_name: None,
            resolved_state_type: None,
            rollback: None,
            outcome: Ok(StateChange::Update {
                state_id: "s-done".into(),
                state_name: "Done".into(),
            }),
        })
        .unwrap();

    engine.drain_linear_status_results();

    let issue = engine
        .state()
        .issue_by_id(&IssueId("issue-core-101".into()))
        .unwrap();
    assert_eq!(
        issue.linear_fields.as_ref().map(|f| f.state_name.as_str()),
        Some("Done")
    );
}

#[test]
fn linear_sync_archives_completed_issues_and_reopens_cleanly() {
    let mut engine = KuraEngine::with_demo_data();
    let parent_id = IssueId("issue-core-100".into());
    let sub_review_id = IssueId("issue-core-101".into());
    let sub_waiting_id = IssueId("issue-core-102".into());
    let new_archived_parent_id = IssueId("issue-core-999".into());

    // Preconditions from demo data
    assert_eq!(
        engine.state().issue_by_id(&parent_id).unwrap().status,
        IssueStatus::InProgress
    );
    assert_eq!(
        engine.state().issue_by_id(&sub_review_id).unwrap().status,
        IssueStatus::InReview
    );
    assert_eq!(
        engine.state().issue_by_id(&sub_waiting_id).unwrap().status,
        IssueStatus::WaitingHuman
    );

    let make_issue = |id: &IssueId, key: &str, kind: IssueKind, status: IssueStatus| Issue {
        id: id.clone(),
        key: key.into(),
        title: format!("Title {key}"),
        description: String::new(),
        repo_id: RepoId("repo-api".into()),
        kind,
        status,
        linear_url: format!("https://linear.app/acme/issue/{key}"),
        branch_name: None,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    };

    // 1) Syncing Archived overrides local InProgress / InReview / WaitingHuman
    engine.merge_synced_issues(vec![
        make_issue(
            &parent_id,
            "CORE-100",
            IssueKind::Parent,
            IssueStatus::Archived,
        ),
        make_issue(
            &sub_review_id,
            "CORE-101",
            IssueKind::Sub {
                parent_id: parent_id.clone(),
            },
            IssueStatus::Archived,
        ),
        make_issue(
            &sub_waiting_id,
            "CORE-102",
            IssueKind::Sub {
                parent_id: parent_id.clone(),
            },
            IssueStatus::Archived,
        ),
        make_issue(
            &new_archived_parent_id,
            "CORE-999",
            IssueKind::Parent,
            IssueStatus::Archived,
        ),
    ]);

    assert_eq!(
        engine.state().issue_by_id(&parent_id).unwrap().status,
        IssueStatus::Archived
    );
    assert_eq!(
        engine.state().issue_by_id(&sub_review_id).unwrap().status,
        IssueStatus::Archived
    );
    assert_eq!(
        engine.state().issue_by_id(&sub_waiting_id).unwrap().status,
        IssueStatus::Archived
    );
    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::Completed
    );
    assert!(
        engine
            .state()
            .parent_context(&new_archived_parent_id)
            .is_none()
    );
    assert!(
        engine
            .dispatch(Command::StartParentIssue {
                issue_id: new_archived_parent_id.clone(),
            })
            .is_err()
    );

    // Archived parent and its sub-issues are excluded from visible lists and pending attentions
    assert!(
        engine
            .state()
            .visible_parent_issues(None)
            .iter()
            .all(|i| i.id != parent_id && i.id != new_archived_parent_id)
    );
    assert!(
        engine
            .state()
            .visible_sub_issues(&parent_id, None)
            .is_empty()
    );
    assert!(
        engine
            .state()
            .pending_attention_for_issue(&sub_waiting_id)
            .is_none()
    );

    // 2) Reopening an archived parent in Linear restores it and creates a ParentContext
    engine.merge_synced_issues(vec![make_issue(
        &new_archived_parent_id,
        "CORE-999",
        IssueKind::Parent,
        IssueStatus::Ready,
    )]);
    assert_eq!(
        engine
            .state()
            .issue_by_id(&new_archived_parent_id)
            .unwrap()
            .status,
        IssueStatus::Ready
    );
    assert!(
        engine
            .state()
            .parent_context(&new_archived_parent_id)
            .is_some()
    );
    assert!(
        engine
            .state()
            .visible_parent_issues(None)
            .iter()
            .any(|i| i.id == new_archived_parent_id)
    );

    // 3) Previously synced issues omitted from a subsequent Linear sync (e.g. moved to Done
    //    and therefore excluded by the Linear query filter) are archived automatically.
    let other_parent_id = IssueId("issue-core-120".into());
    let other_sub_id = IssueId("issue-core-121".into());
    engine.merge_synced_issues(vec![make_issue(
        &new_archived_parent_id,
        "CORE-999",
        IssueKind::Parent,
        IssueStatus::Ready,
    )]);
    assert_eq!(
        engine.state().issue_by_id(&other_parent_id).unwrap().status,
        IssueStatus::Archived
    );
    assert_eq!(
        engine.state().issue_by_id(&other_sub_id).unwrap().status,
        IssueStatus::Archived
    );
    assert_eq!(
        engine
            .state()
            .parent_context(&other_parent_id)
            .unwrap()
            .state,
        ParentState::Completed
    );
    assert!(
        engine
            .state()
            .visible_parent_issues(None)
            .iter()
            .all(|i| i.id != other_parent_id)
    );
    assert!(
        engine
            .state()
            .pending_attention_for_issue(&other_sub_id)
            .is_none()
    );
}

mod linear_status_auto_start {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct RecordingRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
        events: Arc<Mutex<Vec<RunnerEvent>>>,
        parent_output: Arc<Mutex<Option<serde_json::Value>>>,
    }
    impl AgentRunner for RecordingRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.launched.lock().unwrap().push(spec.clone());
            if spec.one_shot
                && let Some(out) = self.parent_output.lock().unwrap().clone()
            {
                self.events.lock().unwrap().push(RunnerEvent::Finished {
                    session_id: spec.session_id.clone(),
                    success: true,
                    final_text: String::new(),
                    structured_output: Some(out),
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

    struct FailingRunner;
    impl AgentRunner for FailingRunner {
        fn launch(&self, _spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            bail!("claude not found")
        }
        fn stop(&self, _session_id: &SessionId) -> Result<()> {
            Ok(())
        }
        fn drain_events(&self) -> Vec<RunnerEvent> {
            Vec::new()
        }
    }

    const PARENT: &str = "lin-parent";
    const SUB: &str = "lin-sub";

    fn issue(id: &str, key: &str, kind: IssueKind, status: IssueStatus) -> Issue {
        Issue {
            id: IssueId(id.into()),
            key: key.into(),
            title: key.into(),
            description: String::new(),
            repo_id: RepoId("repo-1".into()),
            kind,
            status,
            linear_url: format!("https://linear.app/test/{key}"),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        }
    }

    fn parent(status: IssueStatus) -> Issue {
        issue(PARENT, "ENG-1", IssueKind::Parent, status)
    }

    fn sub(status: IssueStatus) -> Issue {
        issue(
            SUB,
            "ENG-2",
            IssueKind::Sub {
                parent_id: IssueId(PARENT.into()),
            },
            status,
        )
    }

    fn setup_with_auto_start(
        runner: Box<dyn AgentRunner>,
        issues: Vec<Issue>,
        parent_state: Option<ParentState>,
        auto_start_in_progress: bool,
    ) -> KuraEngine {
        let mut cfg: KuraConfig = toml::from_str(
            r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[[repos]]
id = "repo-1"
name = "demo-repo"
path = "/nonexistent/kura-test-repo"
default_branch = "HEAD"
linear_team = "ENG"
"#,
        )
        .unwrap();
        cfg.linear.auto_start_in_progress = auto_start_in_progress;
        let parent_contexts = parent_state
            .map(|state| {
                vec![ParentContext {
                    issue_id: IssueId(PARENT.into()),
                    state,
                    summary: String::new(),
                    plan: vec![],
                    decisions: vec![],
                    messages: vec![],
                    wake_count: 0,
                    total_tokens: 0,
                    last_woke_reason: None,
                    last_woke_at: None,
                    awake_ticks_remaining: 0,
                }]
            })
            .unwrap_or_default();
        let mut store = SqliteStore::open_in_memory().unwrap();
        store
            .save(&StateSnapshot {
                repos: cfg.repositories(),
                issues,
                parent_contexts,
                ..Default::default()
            })
            .unwrap();
        KuraEngine::live_with_backends(cfg, Box::new(store), runner).unwrap()
    }

    fn setup_with(
        runner: Box<dyn AgentRunner>,
        issues: Vec<Issue>,
        parent_state: Option<ParentState>,
    ) -> KuraEngine {
        setup_with_auto_start(runner, issues, parent_state, true)
    }

    fn setup_default(
        issues: Vec<Issue>,
        parent_state: Option<ParentState>,
    ) -> (KuraEngine, RecordingRunner) {
        let runner = RecordingRunner::default();
        let engine = setup_with_auto_start(Box::new(runner.clone()), issues, parent_state, false);
        (engine, runner)
    }

    fn setup(
        issues: Vec<Issue>,
        parent_state: Option<ParentState>,
    ) -> (KuraEngine, RecordingRunner) {
        let runner = RecordingRunner::default();
        let engine = setup_with(Box::new(runner.clone()), issues, parent_state);
        (engine, runner)
    }

    fn parent_launches(runner: &RecordingRunner) -> usize {
        runner
            .launched
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.role == SessionRole::ParentOrchestrator)
            .count()
    }

    fn worker_launched(runner: &RecordingRunner) -> bool {
        runner
            .launched
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.role == SessionRole::SubWorker)
    }

    fn status_of(engine: &KuraEngine, id: &str) -> IssueStatus {
        engine
            .state()
            .issue_by_id(&IssueId(id.into()))
            .unwrap()
            .status
    }

    fn decision(dispatch: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "summary": "s",
            "plan": [],
            "decisions_to_record": [],
            "dispatch_sub_keys": dispatch,
            "all_done": false,
            "attention_request": null
        })
    }

    #[test]
    fn default_disabled_does_not_auto_start_parent_moved_to_in_progress() {
        for initial in [IssueStatus::Backlog, IssueStatus::Ready] {
            let (mut engine, runner) =
                setup_default(vec![parent(initial)], Some(ParentState::Idle));

            engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);

            assert_eq!(parent_launches(&runner), 0, "{initial:?}");
            assert_eq!(status_of(&engine, PARENT), IssueStatus::InProgress);
            assert_eq!(
                engine
                    .state()
                    .parent_context(&IssueId(PARENT.into()))
                    .unwrap()
                    .state,
                ParentState::Idle
            );
        }
    }

    #[test]
    fn default_disabled_does_not_wake_parent_for_sub_in_progress_but_manual_start_works() {
        let (mut engine, runner) = setup_default(
            vec![parent(IssueStatus::InProgress), sub(IssueStatus::Ready)],
            Some(ParentState::Sleeping),
        );

        engine.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::InProgress),
        ]);

        assert_eq!(parent_launches(&runner), 0);
        assert_eq!(status_of(&engine, SUB), IssueStatus::InProgress);

        // First-seen In Progress sub-issue also does not wake Sleeping parent when disabled
        let (mut engine2, runner2) = setup_default(
            vec![parent(IssueStatus::InProgress)],
            Some(ParentState::Sleeping),
        );
        engine2.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::InProgress),
        ]);
        assert_eq!(parent_launches(&runner2), 0);
        assert_eq!(status_of(&engine2, SUB), IssueStatus::InProgress);

        // Manual start from kura still works when auto_start_in_progress is disabled
        let (mut engine3, runner3) = setup_default(
            vec![parent(IssueStatus::InProgress)],
            Some(ParentState::Idle),
        );
        engine3
            .dispatch(Command::StartParentIssue {
                issue_id: IssueId(PARENT.into()),
            })
            .unwrap();
        assert_eq!(parent_launches(&runner3), 1);
    }

    #[test]
    fn parent_moved_from_todo_to_in_progress_starts_automatically() {
        let (mut engine, runner) = setup(vec![parent(IssueStatus::Ready)], Some(ParentState::Idle));

        engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);

        assert_eq!(parent_launches(&runner), 1);
        assert_eq!(status_of(&engine, PARENT), IssueStatus::InProgress);
    }

    #[test]
    fn parent_moved_from_backlog_to_in_progress_starts_automatically() {
        let (mut engine, runner) =
            setup(vec![parent(IssueStatus::Backlog)], Some(ParentState::Idle));

        engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);

        assert_eq!(parent_launches(&runner), 1);
    }

    #[test]
    fn parent_moved_from_backlog_to_todo_does_not_start() {
        let (mut engine, runner) =
            setup(vec![parent(IssueStatus::Backlog)], Some(ParentState::Idle));

        engine.merge_synced_issues(vec![parent(IssueStatus::Ready)]);

        assert_eq!(parent_launches(&runner), 0);
        assert_eq!(status_of(&engine, PARENT), IssueStatus::Ready);
    }

    #[test]
    fn parent_moved_to_in_review_does_not_start() {
        let (mut engine, runner) = setup(vec![parent(IssueStatus::Ready)], Some(ParentState::Idle));

        engine.merge_synced_issues(vec![parent(IssueStatus::InReview)]);

        assert_eq!(parent_launches(&runner), 0);
    }

    #[test]
    fn parent_first_seen_in_progress_does_not_start() {
        let (mut engine, runner) = setup(vec![], None);

        engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);
        engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);

        assert_eq!(parent_launches(&runner), 0);
        assert_eq!(status_of(&engine, PARENT), IssueStatus::InProgress);
    }

    #[test]
    fn newly_synced_in_progress_parent_on_subsequent_sync_does_not_start() {
        let existing_parent = issue(
            "lin-existing",
            "ENG-10",
            IssueKind::Parent,
            IssueStatus::Ready,
        );
        let (mut engine, runner) = setup(vec![existing_parent.clone()], None);

        engine.merge_synced_issues(vec![existing_parent, parent(IssueStatus::InProgress)]);

        assert_eq!(parent_launches(&runner), 0);
        assert_eq!(status_of(&engine, PARENT), IssueStatus::InProgress);
    }

    #[test]
    fn parent_already_orchestrated_is_not_started_again() {
        for state in [
            ParentState::Sleeping,
            ParentState::Awake,
            ParentState::Completed,
        ] {
            let (mut engine, runner) = setup(vec![parent(IssueStatus::Ready)], Some(state));

            engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);

            assert_eq!(parent_launches(&runner), 0, "{state:?}");
        }
    }

    #[test]
    fn echo_of_local_start_does_not_restart_parent() {
        let (mut engine, runner) = setup(vec![parent(IssueStatus::Ready)], Some(ParentState::Idle));
        engine
            .dispatch(Command::StartParentIssue {
                issue_id: IssueId(PARENT.into()),
            })
            .unwrap();
        assert_eq!(parent_launches(&runner), 1);

        engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);
        engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);

        assert_eq!(parent_launches(&runner), 1);
    }

    #[test]
    fn failed_auto_start_restores_status_and_records_event() {
        let mut engine = setup_with(
            Box::new(FailingRunner),
            vec![parent(IssueStatus::Ready)],
            Some(ParentState::Idle),
        );

        engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);

        assert_eq!(status_of(&engine, PARENT), IssueStatus::Ready);
        assert_eq!(
            engine
                .state()
                .parent_context(&IssueId(PARENT.into()))
                .unwrap()
                .state,
            ParentState::Idle
        );
        assert!(
            engine
                .state()
                .events
                .iter()
                .any(|e| e.message.contains("Failed to auto-start"))
        );
    }

    #[test]
    fn backlog_and_todo_sub_issues_are_not_dispatched() {
        for sub_status in [IssueStatus::Backlog, IssueStatus::Ready] {
            let (mut engine, runner) = setup(
                vec![parent(IssueStatus::Ready), sub(sub_status)],
                Some(ParentState::Idle),
            );
            *runner.parent_output.lock().unwrap() = Some(decision(&["ENG-2"]));

            engine
                .dispatch(Command::StartParentIssue {
                    issue_id: IssueId(PARENT.into()),
                })
                .unwrap();
            engine.dispatch(Command::Tick).unwrap();

            assert!(!worker_launched(&runner), "{sub_status:?}");
            assert_eq!(status_of(&engine, SUB), sub_status);
            assert!(
                engine
                    .state()
                    .events
                    .iter()
                    .any(|e| e.message.contains("move it to In Progress in Linear"))
            );
        }
    }

    #[test]
    fn sub_moved_to_in_progress_wakes_sleeping_parent() {
        let (mut engine, runner) = setup(
            vec![parent(IssueStatus::InProgress), sub(IssueStatus::Ready)],
            Some(ParentState::Sleeping),
        );

        engine.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::InProgress),
        ]);

        assert_eq!(parent_launches(&runner), 1);
        assert_eq!(status_of(&engine, SUB), IssueStatus::InProgress);
    }

    #[test]
    fn sub_moved_to_in_progress_does_not_wake_idle_parent() {
        let (mut engine, runner) = setup(
            vec![parent(IssueStatus::Ready), sub(IssueStatus::Backlog)],
            Some(ParentState::Idle),
        );

        engine.merge_synced_issues(vec![
            parent(IssueStatus::Ready),
            sub(IssueStatus::InProgress),
        ]);

        assert_eq!(parent_launches(&runner), 0);
    }

    #[test]
    fn sub_moved_to_in_progress_while_parent_awake_wakes_parent_after_run() {
        let (mut engine, runner) = setup(
            vec![parent(IssueStatus::Ready), sub(IssueStatus::Ready)],
            Some(ParentState::Idle),
        );
        engine.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::Ready),
        ]);
        assert_eq!(parent_launches(&runner), 1);

        engine.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::InProgress),
        ]);
        assert_eq!(parent_launches(&runner), 1);

        let first = runner.launched.lock().unwrap()[0].session_id.clone();
        runner.events.lock().unwrap().push(RunnerEvent::Finished {
            session_id: first,
            success: true,
            final_text: String::new(),
            structured_output: Some(decision(&[])),
            error: None,
        });
        engine.dispatch(Command::Tick).unwrap();

        assert_eq!(parent_launches(&runner), 2);
        let prompt = runner.launched.lock().unwrap()[1].prompt.clone();
        assert!(prompt.contains("ENG-2 [InProgress (no worker)]"));
    }

    #[test]
    fn parent_and_sub_moved_together_start_parent_once() {
        let (mut engine, runner) = setup(
            vec![parent(IssueStatus::Ready), sub(IssueStatus::Ready)],
            Some(ParentState::Idle),
        );

        engine.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::InProgress),
        ]);
        engine.dispatch(Command::Tick).unwrap();

        assert_eq!(parent_launches(&runner), 1);
    }

    #[test]
    fn sub_first_seen_in_progress_wakes_sleeping_parent() {
        let (mut engine, runner) = setup(
            vec![parent(IssueStatus::InProgress)],
            Some(ParentState::Sleeping),
        );

        engine.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::InProgress),
        ]);

        assert_eq!(parent_launches(&runner), 1);
        assert_eq!(status_of(&engine, SUB), IssueStatus::InProgress);
    }

    #[test]
    fn sub_first_seen_in_progress_does_not_wake_idle_parent() {
        let (mut engine, runner) = setup(vec![parent(IssueStatus::Ready)], Some(ParentState::Idle));

        engine.merge_synced_issues(vec![
            parent(IssueStatus::Ready),
            sub(IssueStatus::InProgress),
        ]);

        assert_eq!(parent_launches(&runner), 0);
        assert_eq!(status_of(&engine, SUB), IssueStatus::InProgress);
    }

    #[test]
    fn sub_first_seen_in_progress_while_parent_awake_wakes_parent_after_run() {
        let (mut engine, runner) = setup(vec![parent(IssueStatus::Ready)], Some(ParentState::Idle));
        engine.merge_synced_issues(vec![parent(IssueStatus::InProgress)]);
        assert_eq!(parent_launches(&runner), 1);

        engine.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::InProgress),
        ]);
        assert_eq!(parent_launches(&runner), 1);

        let first = runner.launched.lock().unwrap()[0].session_id.clone();
        runner.events.lock().unwrap().push(RunnerEvent::Finished {
            session_id: first,
            success: true,
            final_text: String::new(),
            structured_output: Some(decision(&[])),
            error: None,
        });
        engine.dispatch(Command::Tick).unwrap();

        assert_eq!(parent_launches(&runner), 2);
        let prompt = runner.launched.lock().unwrap()[1].prompt.clone();
        assert!(prompt.contains("ENG-2 [InProgress (no worker)]"));
    }

    #[test]
    fn parent_and_sub_first_seen_in_progress_together_do_not_start() {
        let (mut engine, runner) = setup(vec![], None);

        engine.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::InProgress),
        ]);
        engine.dispatch(Command::Tick).unwrap();

        assert_eq!(parent_launches(&runner), 0);
        assert_eq!(status_of(&engine, PARENT), IssueStatus::InProgress);
        assert_eq!(status_of(&engine, SUB), IssueStatus::InProgress);
    }

    #[test]
    fn failed_auto_start_for_first_seen_in_progress_sub_keeps_status_and_records_event() {
        let mut engine = setup_with(
            Box::new(FailingRunner),
            vec![parent(IssueStatus::InProgress)],
            Some(ParentState::Sleeping),
        );

        engine.merge_synced_issues(vec![
            parent(IssueStatus::InProgress),
            sub(IssueStatus::InProgress),
        ]);

        assert_eq!(status_of(&engine, SUB), IssueStatus::InProgress);
        assert!(
            engine
                .state()
                .events
                .iter()
                .any(|e| e.message.contains("Failed to auto-start"))
        );
    }
}

#[test]
fn empty_linear_sync_event_includes_assignee_filter_hint() {
    let mut cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
label = "kura"
assignee = "me"
sync_interval_secs = 0

[[repos]]
id = "r1"
name = "repo-1"
path = "/tmp/repo-1"
linear_team = "SIX"
"#,
    )
    .unwrap();
    cfg.storage.db_path = ":memory:".into();
    let store = SqliteStore::open_in_memory().unwrap();
    let runner = ClaudeCodeRunner::new("claude");
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    engine.merge_synced_issues(vec![]);

    let last_event = engine.state.events.last().unwrap();
    assert!(
        last_event
            .message
            .contains(r#"[filter: teams=["SIX"], label=kura, assignee=me]"#),
        "unexpected event: {}",
        last_event.message
    );
}

#[test]
fn reloading_config_with_changed_linear_assignee_marks_sync_needed() {
    let dir = std::env::temp_dir().join(format!("kura-reload-assignee-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let cfg_path = dir.join("config.toml");
    let base_toml = r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[[repos]]
id = "r1"
name = "repo-1"
path = "/tmp/repo-1"
linear_team = "SIX"
"#;
    std::fs::write(&cfg_path, base_toml).unwrap();

    let cfg = KuraConfig::load(&cfg_path).unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let runner = ClaudeCodeRunner::new("claude");
    let mut engine = KuraEngine::live_with_backends_and_config_path(
        cfg,
        Some((cfg_path.clone(), base_toml.to_string())),
        Box::new(store),
        Box::new(runner),
    )
    .unwrap();

    let updated_toml = base_toml.replace(
        "sync_interval_secs = 0",
        "assignee = \"me\"\nsync_interval_secs = 0",
    );
    std::fs::write(&cfg_path, updated_toml).unwrap();

    assert!(engine.reload_config_if_changed());
    let last_event = engine.state.events.last().unwrap();
    assert!(
        last_event.message.contains("-> syncing Linear"),
        "expected sync trigger on assignee change, got: {}",
        last_event.message
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn status_pushes_route_to_each_repos_linear_workspace_client() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[linear.workspaces.work]
api_key_env = "KURA_TEST_UNSET_WORK_KEY"

[[repos]]
id = "personal"
name = "personal"
path = "/tmp/personal"
linear_team = "SIX"

[[repos]]
id = "company"
name = "company"
path = "/tmp/company"
linear_workspace = "work"
linear_team = "ENG"
"#,
    )
    .unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(WorkspaceTestRunner))
            .unwrap();
    let (tx, rx) = mpsc::channel();
    if let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear
            .by_workspace
            .insert(None, LinearClient::new("key-default".into()).unwrap());
        linear.by_workspace.insert(
            Some("work".into()),
            LinearClient::new("key-work".into()).unwrap(),
        );
    }
    engine.linear_status.pusher.as_mut().unwrap().jobs = tx;

    let mut personal_issue = linear_test_issue("six-1", IssueStatus::Ready);
    personal_issue.repo_id = RepoId("personal".into());
    let mut work_issue = linear_test_issue("eng-1", IssueStatus::Ready);
    work_issue.repo_id = RepoId("company".into());
    engine.state.issues.push(personal_issue);
    engine.state.issues.push(work_issue);
    engine.dispatch(Command::Tick).unwrap();

    for issue in &mut engine.state.issues {
        issue.status = IssueStatus::InProgress;
    }
    engine.dispatch(Command::Tick).unwrap();

    let jobs: Vec<StatusPushJob> = rx.try_iter().collect();
    assert_eq!(jobs.len(), 2);
    let personal_job = jobs.iter().find(|j| j.issue_id == "six-1").unwrap();
    let work_job = jobs.iter().find(|j| j.issue_id == "eng-1").unwrap();
    assert_eq!(personal_job.client.api_key(), "key-default");
    assert_eq!(work_job.client.api_key(), "key-work");
}

#[test]
fn partial_workspace_sync_preserves_unfetched_workspace_issues() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[linear.workspaces.work]
api_key_env = "KURA_TEST_UNSET_WORK_KEY"

[[repos]]
id = "personal"
name = "personal"
path = "/tmp/personal"
linear_team = "SIX"

[[repos]]
id = "company"
name = "company"
path = "/tmp/company"
linear_workspace = "work"
linear_team = "ENG"
"#,
    )
    .unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(WorkspaceTestRunner))
            .unwrap();

    let mut old_personal = linear_test_issue("six-old", IssueStatus::Ready);
    old_personal.repo_id = RepoId("personal".into());
    let mut existing_work = linear_test_issue("eng-1", IssueStatus::Ready);
    existing_work.repo_id = RepoId("company".into());
    engine.state.issues.push(old_personal);
    engine.state.issues.push(existing_work);

    let sync_tx = match &engine.mode {
        EngineMode::Live { sync_tx, .. } => sync_tx.clone(),
        _ => unreachable!(),
    };
    let mut new_personal = linear_test_issue("six-new", IssueStatus::Ready);
    new_personal.repo_id = RepoId("personal".into());
    sync_tx
        .send(LinearSyncOutcome {
            issues: vec![new_personal],
            synced_repo_ids: HashSet::from([RepoId("personal".into())]),
            errors: vec!["workspace 'work': HTTP 401".into()],
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    // Synced workspace archived its removed issue and added its new issue.
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("six-old".into()))
            .unwrap()
            .status,
        IssueStatus::Archived
    );
    assert!(
        engine
            .state()
            .issue_by_id(&IssueId("six-new".into()))
            .is_some()
    );
    // Failed workspace kept its existing issue intact (not archived).
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("eng-1".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|e| e.message.contains("workspace 'work': HTTP 401"))
    );
}

#[test]
fn named_workspace_only_config_has_linear_client_without_default_key() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_DEFAULT_KEY"
sync_interval_secs = 0

[linear.workspaces.work]
api_key = "lin_work_only"

[[repos]]
id = "company"
name = "company"
path = "/tmp/company"
linear_workspace = "work"
linear_team = "ENG"
"#,
    )
    .unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(WorkspaceTestRunner))
            .unwrap();
    assert!(engine.has_linear_client());

    let (client, ws_repos) = engine
        .linear_client_and_workspace_repos(&RepoId("company".into()))
        .unwrap();
    assert_eq!(client.api_key(), "lin_work_only");
    assert_eq!(ws_repos.len(), 1);
    assert_eq!(ws_repos[0].id, "company");
}

#[test]
fn reloading_config_with_changed_workspace_triggers_sync() {
    let dir = std::env::temp_dir().join(format!(
        "kura-reload-workspace-{}-{}",
        std::process::id(),
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    ));
    fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.toml");
    let initial_raw = r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[linear.workspaces.work]
api_key_env = "KURA_TEST_UNSET_WORK_KEY"

[[repos]]
id = "company"
name = "company"
path = "/tmp/company"
linear_workspace = "work"
linear_team = "ENG"
"#;
    fs::write(&cfg_path, initial_raw).unwrap();
    let cfg: KuraConfig = toml::from_str(initial_raw).unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine = KuraEngine::live_with_backends_and_config_path(
        cfg,
        Some((cfg_path.clone(), initial_raw.into())),
        Box::new(store),
        Box::new(WorkspaceTestRunner),
    )
    .unwrap();
    assert!(!engine.has_linear_client());

    let updated_raw = r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[linear.workspaces.work]
api_key = "lin_work_new"

[[repos]]
id = "company"
name = "company"
path = "/tmp/company"
linear_workspace = "work"
linear_team = "ENG"
"#;
    fs::write(&cfg_path, updated_raw).unwrap();

    assert!(engine.reload_config_if_changed());
    assert!(engine.has_linear_client());
    let reload_event = engine
        .state()
        .events
        .iter()
        .find(|e| e.message.contains("Reloaded "))
        .expect("expected reload event");
    assert!(
        reload_event.message.contains("-> syncing Linear"),
        "unexpected reload event: {}",
        reload_event.message
    );
    let _ = fs::remove_dir_all(&dir);
}
