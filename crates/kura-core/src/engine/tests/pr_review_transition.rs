use super::*;

fn make_worker_session(
    session_id: &str,
    issue_id: &str,
    status: SessionStatus,
) -> AgentSession {
    let now = Utc::now();
    AgentSession {
        id: SessionId(session_id.into()),
        issue_id: IssueId(issue_id.into()),
        repo_id: RepoId("repo-1".into()),
        role: SessionRole::SubWorker,
        status,
        backend: AgentBackend::Simulated,
        model: "test".into(),
        effort: None,
        external_session_id: None,
        worktree_path: None,
        progress_pct: 50,
        tokens_used: 0,
        token_usage: TokenUsage::default(),
        started_at: now,
        updated_at: now,
        logs: vec![],
        final_report: None,
        progress: SessionProgress::default(),
    }
}

#[test]
fn pr_created_moves_idle_in_progress_issue_to_in_review_and_keeps_active_worker_running() {
    let (mut engine, _push_rx) = linear_push_test_engine();

    let mut idle_issue = linear_test_issue("iss-idle", IssueStatus::InProgress);
    idle_issue.key = "ENG-10".into();
    let mut busy_issue = linear_test_issue("iss-busy", IssueStatus::InProgress);
    busy_issue.key = "ENG-11".into();

    engine.state.issues.extend([idle_issue, busy_issue]);
    engine
        .state
        .sessions
        .push(make_worker_session("w-busy", "iss-busy", SessionStatus::Running));

    engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("iss-idle".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "ENG-10".into(),
        result: Ok("https://github.com/acme/repo/pull/10".into()),
    });
    engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("iss-busy".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "ENG-11".into(),
        result: Ok("https://github.com/acme/repo/pull/11".into()),
    });

    let idle = engine
        .state()
        .issue_by_id(&IssueId("iss-idle".into()))
        .unwrap();
    assert_eq!(idle.status, IssueStatus::InReview);
    assert_eq!(
        idle.pr_url.as_deref(),
        Some("https://github.com/acme/repo/pull/10")
    );

    let busy = engine
        .state()
        .issue_by_id(&IssueId("iss-busy".into()))
        .unwrap();
    assert_eq!(busy.status, IssueStatus::InProgress);
    assert_eq!(
        busy.pr_url.as_deref(),
        Some("https://github.com/acme/repo/pull/11")
    );
}

#[test]
fn demo_create_pull_request_moves_in_progress_issue_to_in_review() {
    let mut engine = KuraEngine::with_demo_data();
    let target_id = IssueId("demo-inprog-pr".into());
    let repo_id = engine.state().repos[0].id.clone();
    engine.state.issues.push(Issue {
        id: target_id.clone(),
        key: "DEMO-99".into(),
        title: "Demo running issue".into(),
        description: String::new(),
        repo_id,
        kind: IssueKind::Parent,
        status: IssueStatus::InProgress,
        linear_url: "https://linear.app/demo/issue/DEMO-99".into(),
        branch_name: Some("feat/demo-99".into()),
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    });

    engine
        .dispatch(Command::CreatePullRequest {
            issue_id: target_id.clone(),
            draft: false,
        })
        .unwrap();

    let issue = engine.state().issue_by_id(&target_id).unwrap();
    assert_eq!(issue.status, IssueStatus::InReview);
    assert!(issue.pr_url.is_some());
}

#[test]
fn startup_promotes_persisted_idle_in_progress_issue_with_pr_to_in_review() {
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

    let cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[[repos]]
id = "repo-1"
name = "repo-one"
path = "."
default_branch = "main"
linear_team = "ENG"
"#,
    )
    .unwrap();

    let mut idle_with_pr = linear_test_issue("iss-1", IssueStatus::InProgress);
    idle_with_pr.pr_url = Some("https://github.com/acme/repo/pull/42".into());

    let mut active_with_pr = linear_test_issue("iss-2", IssueStatus::InProgress);
    active_with_pr.pr_url = Some("https://github.com/acme/repo/pull/43".into());

    let idle_without_pr = linear_test_issue("iss-3", IssueStatus::InProgress);

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![idle_with_pr, active_with_pr, idle_without_pr],
            sessions: vec![
                make_worker_session("w-1", "iss-1", SessionStatus::Completed),
                make_worker_session("w-2", "iss-2", SessionStatus::Running),
            ],
            ..Default::default()
        })
        .unwrap();

    let engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(NoopRunner)).unwrap();

    // iss-1 has a PR and only a Completed worker -> moved to InReview on startup
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("iss-1".into()))
            .unwrap()
            .status,
        IssueStatus::InReview
    );
    // iss-2 had a Running worker (now Paused after restart) -> stays InProgress
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("iss-2".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    // iss-3 has no PR -> stays InProgress
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("iss-3".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
}

#[test]
fn linear_sync_promotes_in_progress_issues_with_open_pr_to_in_review_without_pushing_back() {
    let (mut engine, push_rx) = linear_push_test_engine();

    // Existing idle InProgress issue (without local pr_url yet) that receives a PR URL from Linear
    let mut existing_idle = linear_test_issue("p-existing", IssueStatus::InProgress);
    existing_idle.key = "ENG-100".into();

    // Existing InProgress issue with a running worker that also has a PR URL in Linear
    let mut existing_running = linear_test_issue("p-running", IssueStatus::InProgress);
    existing_running.key = "ENG-101".into();

    // Existing Ready issue that Linear moves to InProgress with an already-opened PR
    let mut existing_ready = linear_test_issue("p-ready", IssueStatus::Ready);
    existing_ready.key = "ENG-102".into();

    // Newly synced InProgress parent with an open PR
    let mut new_with_pr = linear_test_issue("p-new-pr", IssueStatus::InProgress);
    new_with_pr.key = "ENG-103".into();
    new_with_pr.pr_url = Some("https://github.com/acme/repo/pull/103".into());

    // Container parent with sub-issue stays InProgress even if it has a PR attached
    let mut container_parent = linear_test_issue("p-container", IssueStatus::InProgress);
    container_parent.key = "ENG-104".into();
    container_parent.pr_url = Some("https://github.com/acme/repo/pull/104".into());
    let mut sub_with_pr = linear_test_issue("s-sub", IssueStatus::InProgress);
    sub_with_pr.key = "ENG-105".into();
    sub_with_pr.kind = IssueKind::Sub {
        parent_id: IssueId("p-container".into()),
    };
    sub_with_pr.pr_url = Some("https://github.com/acme/repo/pull/105".into());

    engine.state.issues.extend([
        existing_idle.clone(),
        existing_running.clone(),
        existing_ready.clone(),
    ]);
    engine
        .state
        .sessions
        .push(make_worker_session("w-run", "p-running", SessionStatus::Running));
    engine.dispatch(Command::Tick).unwrap();
    assert!(push_rx.try_recv().is_err());

    let sync_tx = match &engine.mode {
        EngineMode::Live { sync_tx, .. } => sync_tx.clone(),
        _ => unreachable!(),
    };
    sync_tx
        .send(LinearSyncOutcome {
            issues: vec![
                Issue {
                    pr_url: Some("https://github.com/acme/repo/pull/100".into()),
                    ..existing_idle
                },
                Issue {
                    pr_url: Some("https://github.com/acme/repo/pull/101".into()),
                    ..existing_running
                },
                Issue {
                    status: IssueStatus::InProgress,
                    pr_url: Some("https://github.com/acme/repo/pull/102".into()),
                    ..existing_ready
                },
                new_with_pr,
                container_parent,
                sub_with_pr,
            ],
            synced_repo_ids: HashSet::from([RepoId("repo-1".into())]),
            errors: Vec::new(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let iss_100 = engine
        .state()
        .issue_by_id(&IssueId("p-existing".into()))
        .unwrap();
    assert_eq!(iss_100.status, IssueStatus::InReview);
    assert_eq!(
        iss_100.pr_url.as_deref(),
        Some("https://github.com/acme/repo/pull/100")
    );

    // Active worker stays InProgress while still recording the PR URL
    let iss_101 = engine
        .state()
        .issue_by_id(&IssueId("p-running".into()))
        .unwrap();
    assert_eq!(iss_101.status, IssueStatus::InProgress);
    assert_eq!(
        iss_101.pr_url.as_deref(),
        Some("https://github.com/acme/repo/pull/101")
    );

    // Ready -> InProgress with PR goes straight to InReview without auto-starting parent
    let iss_102 = engine
        .state()
        .issue_by_id(&IssueId("p-ready".into()))
        .unwrap();
    assert_eq!(iss_102.status, IssueStatus::InReview);
    assert!(
        engine
            .state()
            .parent_context(&IssueId("p-ready".into()))
            .is_none_or(|c| c.state != ParentState::Awake)
    );

    // Newly synced leaf parent with PR starts in InReview
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-new-pr".into()))
            .unwrap()
            .status,
        IssueStatus::InReview
    );

    // Container parent stays InProgress while its PR-backed sub-issue moves to InReview
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-container".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("s-sub".into()))
            .unwrap()
            .status,
        IssueStatus::InReview
    );

    assert!(
        push_rx.try_recv().is_err(),
        "PR-based InReview promotion during Linear sync must not echo status pushes back to Linear"
    );
}

#[test]
fn discovered_open_pr_moves_idle_in_progress_issue_to_in_review_without_echoing_linear() {
    let (mut engine, push_rx) = linear_push_test_engine();

    let mut idle_issue = linear_test_issue("iss-disc", IssueStatus::InProgress);
    idle_issue.key = "ENG-200".into();
    idle_issue.branch_name = Some("feat/eng-200".into());

    let mut running_issue = linear_test_issue("iss-active", IssueStatus::InProgress);
    running_issue.key = "ENG-201".into();
    running_issue.branch_name = Some("feat/eng-201".into());

    engine.state.issues.extend([idle_issue, running_issue]);
    engine
        .state
        .sessions
        .push(make_worker_session("w-201", "iss-active", SessionStatus::Running));
    engine.dispatch(Command::Tick).unwrap();
    assert!(push_rx.try_recv().is_err());

    let review_tx = match &engine.mode {
        EngineMode::Live { review_tx, .. } => review_tx.clone(),
        _ => unreachable!(),
    };
    review_tx
        .send(ReviewJobResult::PrPollCompleted {
            results: vec![],
            discovered: vec![
                DiscoveredPr {
                    issue_id: IssueId("iss-disc".into()),
                    repo_id: RepoId("repo-1".into()),
                    issue_key: "ENG-200".into(),
                    pr_url: "https://github.com/acme/repo/pull/200".into(),
                },
                DiscoveredPr {
                    issue_id: IssueId("iss-active".into()),
                    repo_id: RepoId("repo-1".into()),
                    issue_key: "ENG-201".into(),
                    pr_url: "https://github.com/acme/repo/pull/201".into(),
                },
            ],
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let disc = engine
        .state()
        .issue_by_id(&IssueId("iss-disc".into()))
        .unwrap();
    assert_eq!(disc.status, IssueStatus::InReview);
    assert_eq!(
        disc.pr_url.as_deref(),
        Some("https://github.com/acme/repo/pull/200")
    );

    let active = engine
        .state()
        .issue_by_id(&IssueId("iss-active".into()))
        .unwrap();
    assert_eq!(active.status, IssueStatus::InProgress);
    assert!(active.pr_url.is_none());

    assert!(
        push_rx.try_recv().is_err(),
        "Discovering an existing open GitHub PR must not echo status pushes back to Linear"
    );
}
