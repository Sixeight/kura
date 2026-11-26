use super::*;

#[test]
fn build_runner_accepts_sandbox_for_every_harness() {
    use crate::config::SandboxBackendKind;
    let mut config: KuraConfig = toml::from_str("").unwrap();
    config.sandbox.backend = SandboxBackendKind::Nono;
    for harness in [
        AgentBackend::ClaudeCode,
        AgentBackend::GrokBuild,
        AgentBackend::Codex,
        AgentBackend::Antigravity,
    ] {
        config.harness = harness;
        assert!(build_runner(&config).is_ok(), "{harness:?}");
    }
}

#[test]
fn resolving_attention_resumes_worker_and_records_decision() {
    let mut engine = KuraEngine::with_demo_data();
    let att_id = AttentionId("att-1".into());

    engine
        .dispatch(Command::ResolveAttention {
            attention_id: att_id,
            answer: "自動統合する".into(),
        })
        .unwrap();

    let sub = engine
        .state()
        .issue_by_id(&IssueId("issue-core-102".into()))
        .unwrap();
    assert_eq!(sub.status, IssueStatus::InProgress);
    let parent_ctx = engine
        .state()
        .parent_context(&IssueId("issue-core-100".into()))
        .unwrap();
    assert!(
        parent_ctx
            .decisions
            .iter()
            .any(|d| d.contains("自動統合する"))
    );
}

#[test]
fn worker_launch_failure_raises_blocker_and_retry_recovers() {
    use std::fs;
    use std::process::Command as ProcessCommand;
    use std::sync::Mutex;

    struct MockRunner {
        launched: Mutex<Vec<AgentLaunchSpec>>,
        events: Mutex<Vec<RunnerEvent>>,
    }
    impl AgentRunner for MockRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.launched.lock().unwrap().push(spec.clone());
            if spec.one_shot {
                self.events.lock().unwrap().push(RunnerEvent::Finished {
                    session_id: spec.session_id.clone(),
                    success: true,
                    final_text: String::new(),
                    structured_output: Some(serde_json::json!({
                        "summary": "Dispatching ENG-2",
                        "plan": ["[ ] 1. ENG-2"],
                        "decisions_to_record": [],
                        "dispatch_sub_keys": ["ENG-2"],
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

    let base = std::env::temp_dir().join(format!(
        "kura-engine-unborn-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo).unwrap();
    let git_init = ProcessCommand::new("git")
        .current_dir(&repo)
        .args(["init"])
        .output()
        .unwrap();
    assert!(git_init.status.success());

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
        storage: crate::config::StorageConfig {
            worktree_root: wt_root.to_string_lossy().to_string(),
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "repo-1".into(),
            name: "demo-repo".into(),
            path: repo.to_string_lossy().to_string(),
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
    let sub_id = IssueId("lin-sub-2".into());
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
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
                },
                Issue {
                    id: sub_id.clone(),
                    key: "ENG-2".into(),
                    title: "Sub task".into(),
                    description: "Sub desc".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Sub {
                        parent_id: parent_id.clone(),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-2".into(),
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

    let runner = MockRunner {
        launched: Mutex::new(Vec::new()),
        events: Mutex::new(Vec::new()),
    };

    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    // Starting parent triggers dispatch of ENG-2, which fails because repo has no commits
    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let sub = engine.state().issue_by_id(&sub_id).unwrap();
    assert_eq!(sub.status, IssueStatus::WaitingHuman);
    let att = engine.state().pending_attention_for_issue(&sub_id).unwrap();
    assert_eq!(att.severity, AttentionSeverity::Blocker);
    assert!(att.context.contains("no commits yet"));
    let att_id = att.id.clone();

    // Retrying before fixing the repo keeps the attention pending and issue WaitingHuman
    assert!(
        engine
            .dispatch(Command::ResolveAttention {
                attention_id: att_id.clone(),
                answer: "Retry worker launch".into(),
            })
            .is_err()
    );
    assert!(
        engine
            .state()
            .pending_attention_for_issue(&sub_id)
            .is_some()
    );
    assert_eq!(
        engine.state().issue_by_id(&sub_id).unwrap().status,
        IssueStatus::WaitingHuman
    );

    // Create an initial commit in the repo, then resolve attention to retry launch
    fs::write(repo.join("README.md"), "hello\n").unwrap();
    for args in [
        &["config", "user.email", "test@kura.dev"][..],
        &["config", "user.name", "Kura Test"][..],
        &["add", "README.md"][..],
        &["commit", "-m", "Initial commit"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    engine
        .dispatch(Command::ResolveAttention {
            attention_id: att_id,
            answer: "Retry worker launch".into(),
        })
        .unwrap();

    assert!(
        engine
            .state()
            .pending_attention_for_issue(&sub_id)
            .is_none()
    );
    assert_eq!(
        engine.state().issue_by_id(&sub_id).unwrap().status,
        IssueStatus::InProgress
    );
    let latest = engine.state().latest_session_for_issue(&sub_id).unwrap();
    assert_eq!(latest.status, SessionStatus::Running);
    assert!(latest.worktree_path.is_some());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn send_parent_message_live_queues_when_awake_and_delivers_in_followup_wake() {
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct SharedRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
        events: Arc<Mutex<Vec<RunnerEvent>>>,
    }
    impl AgentRunner for SharedRunner {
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

    let launched = Arc::new(Mutex::new(Vec::new()));
    let events = Arc::new(Mutex::new(Vec::new()));
    let runner = SharedRunner {
        launched: Arc::clone(&launched),
        events: Arc::clone(&events),
    };

    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    // 1) First message wakes parent immediately
    engine
        .dispatch(Command::SendParentMessage {
            issue_id: parent_id.clone(),
            message: "最初の指示: REST API を優先".into(),
        })
        .unwrap();

    let first_session_id = {
        let calls = launched.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert!(calls[0].prompt.contains("最初の指示: REST API を優先"));
        calls[0].session_id.clone()
    };

    // 2) Second message while still Awake is queued without launching a concurrent wake
    engine
        .dispatch(Command::SendParentMessage {
            issue_id: parent_id.clone(),
            message: "追加の指示: OpenAPI スキーマも更新して".into(),
        })
        .unwrap();
    assert_eq!(launched.lock().unwrap().len(), 1);

    // 3) First run finishes with a reply -> automatically triggers follow-up wake for queued message
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: first_session_id,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "REST API を優先する計画に更新しました",
            "plan": ["[ ] 1. REST API"],
            "decisions_to_record": ["REST API を優先"],
            "dispatch_sub_keys": [],
            "all_done": false,
            "reply": "了解しました。REST API を優先して進めます。",
            "attention_request": null
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    let second_session_id = {
        let calls = launched.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert!(
            calls[1]
                .prompt
                .contains("追加の指示: OpenAPI スキーマも更新して")
        );
        assert!(
            calls[1]
                .prompt
                .contains("了解しました。REST API を優先して進めます。")
        );
        calls[1].session_id.clone()
    };

    // 4) Second run finishes with reply -> parent returns to Sleeping and messages are in chronological order
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: second_session_id,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "REST API と OpenAPI スキーマ更新を計画に反映",
            "plan": ["[ ] 1. REST API", "[ ] 2. OpenAPI schema"],
            "decisions_to_record": ["OpenAPI スキーマも同時更新"],
            "dispatch_sub_keys": [],
            "all_done": false,
            "reply": "承知しました。OpenAPI スキーマ更新も計画に追加しました。",
            "attention_request": null
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    let ctx = engine.state().parent_context(&parent_id).unwrap();
    assert_eq!(ctx.state, ParentState::Sleeping);
    assert_eq!(ctx.messages.len(), 4);
    assert_eq!(ctx.messages[0].sender, ParentMessageSender::Operator);
    assert_eq!(ctx.messages[1].sender, ParentMessageSender::Parent);
    assert_eq!(
        ctx.messages[1].content,
        "了解しました。REST API を優先して進めます。"
    );
    assert_eq!(ctx.messages[2].sender, ParentMessageSender::Operator);
    assert_eq!(ctx.messages[3].sender, ParentMessageSender::Parent);
    assert_eq!(
        ctx.messages[3].content,
        "承知しました。OpenAPI スキーマ更新も計画に追加しました。"
    );
}

#[test]
fn shutdown_and_resume_worker_uses_claude_resume_and_handles_missing_external_id() {
    use std::fs;
    use std::process::Command as ProcessCommand;
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct RecordingRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
    }
    impl AgentRunner for RecordingRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.launched.lock().unwrap().push(spec.clone());
            Ok(crate::runner::RunnerHandle {
                session_id: spec.session_id.clone(),
                external_session_id: spec.resume_session_id.clone(),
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
        "kura-resume-worker-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join("README.md"), "init\n").unwrap();
    for args in [
        &["init"][..],
        &["config", "user.email", "test@kura.dev"][..],
        &["config", "user.name", "Kura Test"][..],
        &["add", "README.md"][..],
        &["commit", "-m", "Initial commit"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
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
        storage: crate::config::StorageConfig {
            worktree_root: wt_root.to_string_lossy().to_string(),
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "repo-1".into(),
            name: "demo-repo".into(),
            path: repo.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "ENG".into(),
            linear_label: None,
            review_mode: None,
            ..Default::default()
        }],
        ..Default::default()
    };

    let parent_id = IssueId("lin-parent-1".into());
    let sub1_id = IssueId("lin-sub-1".into());
    let sub2_id = IssueId("lin-sub-2".into());
    let s1_id = SessionId("worker-1".into());
    let s2_id = SessionId("worker-2".into());
    let now = Utc::now();

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: parent_id.clone(),
                    key: "ENG-1".into(),
                    title: "Parent".into(),
                    description: "Desc".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Parent,
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-1".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub1_id.clone(),
                    key: "ENG-2".into(),
                    title: "Sub with ext id".into(),
                    description: "Sub1".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Sub {
                        parent_id: parent_id.clone(),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-2".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub2_id.clone(),
                    key: "ENG-3".into(),
                    title: "Sub without ext id".into(),
                    description: "Sub2".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Sub {
                        parent_id: parent_id.clone(),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-3".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
            ],
            sessions: vec![
                AgentSession {
                    id: s1_id.clone(),
                    issue_id: sub1_id.clone(),
                    repo_id: RepoId("repo-1".into()),
                    role: SessionRole::SubWorker,
                    status: SessionStatus::Running,
                    backend: AgentBackend::ClaudeCode,
                    model: "opus".into(),
                    effort: None,
                    external_session_id: Some("claude-ext-123".into()),
                    worktree_path: None,
                    progress_pct: 40,
                    tokens_used: 1000,
                    token_usage: TokenUsage::default(),
                    started_at: now,
                    updated_at: now,
                    logs: vec![],
                    final_report: None,
                    progress: SessionProgress::default(),
                },
                AgentSession {
                    id: s2_id.clone(),
                    issue_id: sub2_id.clone(),
                    repo_id: RepoId("repo-1".into()),
                    role: SessionRole::SubWorker,
                    status: SessionStatus::Running,
                    backend: AgentBackend::ClaudeCode,
                    model: "opus".into(),
                    effort: None,
                    external_session_id: None,
                    worktree_path: None,
                    progress_pct: 5,
                    tokens_used: 0,
                    token_usage: TokenUsage::default(),
                    started_at: now,
                    updated_at: now,
                    logs: vec![],
                    final_report: None,
                    progress: SessionProgress::default(),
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

    // On startup, previously Running sessions are safely marked Paused
    assert_eq!(
        engine
            .state()
            .sessions
            .iter()
            .find(|s| s.id == s1_id)
            .unwrap()
            .status,
        SessionStatus::Paused
    );
    assert_eq!(
        engine
            .state()
            .sessions
            .iter()
            .find(|s| s.id == s2_id)
            .unwrap()
            .status,
        SessionStatus::Paused
    );

    // Resuming s1 uses --resume with its external_session_id
    engine
        .dispatch(Command::TogglePauseSession {
            session_id: s1_id.clone(),
        })
        .unwrap();
    // Resuming s2 (no external_session_id yet) restarts cleanly in the same worktree & session ID
    engine
        .dispatch(Command::TogglePauseSession {
            session_id: s2_id.clone(),
        })
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].session_id, s1_id);
    assert_eq!(
        specs[0].resume_session_id.as_deref(),
        Some("claude-ext-123")
    );
    assert!(
        specs[0]
            .prompt
            .contains("Session resumed after pause/restart")
    );
    assert_eq!(specs[1].session_id, s2_id);
    assert_eq!(specs[1].resume_session_id, None);
    assert!(specs[1].prompt.contains("ENG-3"));

    // No duplicate sessions created
    assert_eq!(engine.state().sessions.len(), 2);
    assert!(
        engine
            .state()
            .sessions
            .iter()
            .all(|s| s.status == SessionStatus::Running)
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn pausing_running_worker_ignores_exit_of_killed_process() {
    use std::sync::{Arc, Mutex};

    // Mirrors `ClaudeCodeRunner`: killing the child makes its reader thread
    // report a failed exit.
    struct KillingRunner {
        events: Arc<Mutex<Vec<RunnerEvent>>>,
    }
    impl AgentRunner for KillingRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            Ok(crate::runner::RunnerHandle {
                session_id: spec.session_id.clone(),
                external_session_id: None,
                pid: None,
            })
        }
        fn stop(&self, session_id: &SessionId) -> Result<()> {
            self.events.lock().unwrap().push(RunnerEvent::Finished {
                session_id: session_id.clone(),
                success: false,
                final_text: String::new(),
                structured_output: None,
                error: Some("Claude Code process exited with non-zero status".into()),
            });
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
        repos: vec![],
        ..Default::default()
    };
    let runner = KillingRunner {
        events: Arc::new(Mutex::new(Vec::new())),
    };
    let mut engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(SqliteStore::open_in_memory().unwrap()),
        Box::new(runner),
    )
    .unwrap();

    let now = Utc::now();
    let sub_id = IssueId("lin-sub-1".into());
    let sid = SessionId("worker-1".into());
    engine.state.issues.push(Issue {
        id: sub_id.clone(),
        key: "ENG-2".into(),
        title: "Sub".into(),
        description: "Sub".into(),
        repo_id: RepoId("repo-1".into()),
        kind: IssueKind::Sub {
            parent_id: IssueId("lin-parent-1".into()),
        },
        status: IssueStatus::InProgress,
        linear_url: "https://linear.app/test/ENG-2".into(),
        branch_name: None,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    });
    engine.state.sessions.push(AgentSession {
        id: sid.clone(),
        issue_id: sub_id.clone(),
        repo_id: RepoId("repo-1".into()),
        role: SessionRole::SubWorker,
        status: SessionStatus::Running,
        backend: AgentBackend::ClaudeCode,
        model: "opus".into(),
        effort: None,
        external_session_id: Some("claude-ext-123".into()),
        worktree_path: None,
        progress_pct: 40,
        tokens_used: 0,
        token_usage: TokenUsage::default(),
        started_at: now,
        updated_at: now,
        logs: vec![],
        final_report: None,
        progress: SessionProgress::default(),
    });

    engine
        .dispatch(Command::TogglePauseSession {
            session_id: sid.clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.id == sid)
        .unwrap();
    assert_eq!(sess.status, SessionStatus::Paused);
    assert!(engine.state().pending_attentions(None).is_empty());
    assert_eq!(
        engine.state().issue_by_id(&sub_id).unwrap().status,
        IssueStatus::InProgress
    );
}

#[test]
fn parent_decision_over_worker_limit_queues_remaining_dispatches() {
    let fx = worker_queue_fixture("worker-queue-parent");
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&fx.initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));

    engine.handle_live_parent_finished(
        &SessionId("parent-run".into()),
        &IssueId("p-1".into()),
        &RepoId("r1".into()),
        true,
        "",
        Some(serde_json::json!({
            "summary": "Dispatching",
            "plan": [],
            "decisions_to_record": [],
            "dispatch_sub_keys": ["ENG-11", "ENG-12", "ENG-13"],
            "all_done": false,
            "attention_request": null
        })),
        None,
    );

    assert_eq!(launched_keys(&launched), vec!["s-1"]);
    assert_eq!(worker_status(&engine, "s-2"), Some(SessionStatus::Queued));
    assert_eq!(worker_status(&engine, "s-3"), Some(SessionStatus::Queued));
}

#[test]
fn queued_dispatch_survives_restart_and_starts_when_a_slot_is_free() {
    let fx = worker_queue_fixture("worker-queue-restart");
    let db_path = PathBuf::from(&fx.cfg.storage.db_path);
    {
        let mut store = SqliteStore::open(&db_path).unwrap();
        store.save(&fx.initial).unwrap();
        let (mut engine, _launched) = queue_test_engine(&fx, Box::new(store));
        for key in ["ENG-11", "ENG-12"] {
            engine
                .handle_mcp_call(
                    &IssueId("p-1".into()),
                    "kura_dispatch_worker",
                    serde_json::json!({ "issue_key": key }),
                )
                .unwrap();
        }
        assert_eq!(worker_status(&engine, "s-2"), Some(SessionStatus::Queued));
        engine.shutdown_all_running();
    }

    let store = SqliteStore::open(&db_path).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));
    assert_eq!(worker_status(&engine, "s-2"), Some(SessionStatus::Queued));
    engine.dispatch(Command::Tick).unwrap();
    assert_eq!(launched_keys(&launched), vec!["s-2"]);
    assert_eq!(worker_status(&engine, "s-2"), Some(SessionStatus::Running));
}

#[test]
fn start_sub_issue_moves_sub_to_in_progress_and_wakes_sleeping_parent() {
    let fx = worker_queue_fixture("start-sub-sleeping");
    let mut initial = fx.initial.clone();
    initial
        .issues
        .iter_mut()
        .find(|i| i.id.0 == "s-1")
        .unwrap()
        .status = IssueStatus::Ready;
    initial
        .issues
        .iter_mut()
        .find(|i| i.id.0 == "s-2")
        .unwrap()
        .status = IssueStatus::Done;
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));

    // Done sub-issue cannot be started
    let err = engine
        .dispatch(Command::StartSubIssue {
            issue_id: IssueId("s-2".into()),
        })
        .unwrap_err();
    assert!(err.to_string().contains("cannot be started"), "err: {err}");

    // Ready sub-issue moves to InProgress and wakes sleeping parent
    engine
        .dispatch(Command::StartSubIssue {
            issue_id: IssueId("s-1".into()),
        })
        .unwrap();

    assert_eq!(
        engine
            .state
            .issue_by_id(&IssueId("s-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    let ctx = engine.state.parent_context(&IssueId("p-1".into())).unwrap();
    assert_eq!(ctx.state, ParentState::Awake);
    assert!(
        ctx.last_woke_reason
            .as_deref()
            .unwrap_or_default()
            .contains("ENG-11")
    );
    assert_eq!(launched_keys(&launched), vec!["p-1"]);
}

#[test]
fn start_sub_issue_queues_rewake_when_parent_is_already_awake() {
    let fx = worker_queue_fixture("start-sub-awake");
    let mut initial = fx.initial.clone();
    initial
        .issues
        .iter_mut()
        .find(|i| i.id.0 == "s-1")
        .unwrap()
        .status = IssueStatus::Backlog;
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));
    engine.state.parent_contexts.push(ParentContext {
        issue_id: IssueId("p-1".into()),
        state: ParentState::Awake,
        summary: String::new(),
        plan: vec![],
        decisions: vec![],
        messages: vec![],
        wake_count: 1,
        total_tokens: 0,
        last_woke_reason: None,
        last_woke_at: None,
        awake_ticks_remaining: 0,
    });

    engine
        .dispatch(Command::StartSubIssue {
            issue_id: IssueId("s-1".into()),
        })
        .unwrap();

    assert_eq!(
        engine
            .state
            .issue_by_id(&IssueId("s-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert!(launched_keys(&launched).is_empty());
    assert!(engine.parents_to_rewake.contains(&IssueId("p-1".into())));

    // When the in-flight parent finishes, it immediately re-wakes
    engine.handle_live_parent_finished(
        &SessionId("parent-run".into()),
        &IssueId("p-1".into()),
        &RepoId("r1".into()),
        true,
        "",
        Some(serde_json::json!({
            "summary": "Done with first turn",
            "plan": [],
            "decisions_to_record": [],
            "dispatch_sub_keys": [],
            "all_done": false,
            "attention_request": null
        })),
        None,
    );
    assert_eq!(launched_keys(&launched), vec!["p-1"]);
}

#[test]
fn start_sub_issue_promotes_ready_parent_to_in_progress() {
    let fx = worker_queue_fixture("start-sub-promote-parent");
    let mut initial = fx.initial.clone();
    initial
        .issues
        .iter_mut()
        .find(|i| i.id.0 == "p-1")
        .unwrap()
        .status = IssueStatus::Ready;
    initial
        .issues
        .iter_mut()
        .find(|i| i.id.0 == "s-1")
        .unwrap()
        .status = IssueStatus::Ready;
    initial.parent_contexts.clear();
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));

    engine
        .dispatch(Command::StartSubIssue {
            issue_id: IssueId("s-1".into()),
        })
        .unwrap();

    assert_eq!(
        engine
            .state
            .issue_by_id(&IssueId("p-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert_eq!(
        engine
            .state
            .issue_by_id(&IssueId("s-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert_eq!(launched_keys(&launched), vec!["p-1"]);
}

#[test]
fn agent_language_flows_into_parent_and_worker_system_prompts() {
    for (ui_lang, agent_lang, expected_lang) in [
        ("ja", None, "Japanese"),
        ("en", Some("ja"), "Japanese"),
        ("ja", Some("en"), "English"),
    ] {
        let mut fx = worker_queue_fixture(&format!(
            "agent-lang-{ui_lang}-{}",
            agent_lang.unwrap_or("follow")
        ));
        fx.cfg.ui.language = ui_lang.into();
        fx.cfg.agent_language = agent_lang.map(str::to_string);

        let mut store = SqliteStore::open_in_memory().unwrap();
        store.save(&fx.initial).unwrap();
        let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));

        engine
            .dispatch(Command::WakeParent {
                issue_id: IssueId("p-1".into()),
                reason: "test language".into(),
            })
            .unwrap();
        engine
            .launch_live_worker_session(&IssueId("s-1".into()), None)
            .unwrap();

        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 2);
        let parent_sys = specs[0].append_system_prompt.as_deref().unwrap();
        let worker_sys = specs[1].append_system_prompt.as_deref().unwrap();
        assert!(
            parent_sys.contains(expected_lang),
            "parent prompt missing {expected_lang}: {parent_sys}"
        );
        assert!(
            !parent_sys.contains("matching the operator's language"),
            "parent prompt should use configured language instead of operator's language"
        );
        assert!(
            worker_sys.contains(expected_lang),
            "worker prompt missing {expected_lang}: {worker_sys}"
        );
    }

    for backend in [
        AgentBackend::ClaudeCode,
        AgentBackend::Codex,
        AgentBackend::Antigravity,
        AgentBackend::GrokBuild,
    ] {
        let prompt = parent_system_prompt(backend, "ja");
        assert!(
            prompt.contains("Japanese"),
            "{backend:?} parent prompt missing Japanese: {prompt}"
        );
        assert!(!prompt.contains("matching the operator's language"));
    }
}

#[test]
fn dismiss_attention_clears_worker_attention_without_launching_worker() {
    let fx = worker_queue_fixture("dismiss-worker-att");
    let now = Utc::now();
    let mut initial = fx.initial.clone();
    initial
        .issues
        .iter_mut()
        .find(|i| i.id.0 == "s-1")
        .unwrap()
        .status = IssueStatus::WaitingHuman;
    initial.sessions.push(AgentSession {
        id: SessionId("w-1".into()),
        issue_id: IssueId("s-1".into()),
        repo_id: RepoId("r1".into()),
        role: SessionRole::SubWorker,
        status: SessionStatus::WaitingHuman,
        backend: AgentBackend::ClaudeCode,
        model: "sonnet".into(),
        effort: None,
        external_session_id: Some("ext-1".into()),
        worktree_path: None,
        progress_pct: 50,
        tokens_used: 1000,
        token_usage: TokenUsage::default(),
        started_at: now,
        updated_at: now,
        logs: vec![],
        final_report: None,
        progress: SessionProgress::default(),
    });
    initial.attentions.push(AttentionRequest {
        id: AttentionId("att-dismiss-1".into()),
        issue_id: IssueId("s-1".into()),
        session_id: SessionId("w-1".into()),
        repo_id: RepoId("r1".into()),
        role: SessionRole::SubWorker,
        severity: AttentionSeverity::Blocker,
        title: "Worker failed on ENG-11".into(),
        question: "How should we proceed?".into(),
        context: "exit 1".into(),
        options: vec!["Resume".into(), "Escalate".into()],
        created_at: now,
        status: AttentionStatus::Pending,
    });
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));

    engine
        .dispatch(Command::DismissAttention {
            attention_id: AttentionId("att-dismiss-1".into()),
        })
        .unwrap();

    assert!(launched.lock().unwrap().is_empty());
    assert!(engine.state.pending_attentions(None).is_empty());
    assert_eq!(
        engine
            .state
            .issue_by_id(&IssueId("s-1".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );
    assert_eq!(
        engine
            .state
            .sessions
            .iter()
            .find(|s| s.id == SessionId("w-1".into()))
            .unwrap()
            .status,
        SessionStatus::Completed
    );
    assert!(!engine.has_active_worker(&IssueId("s-1".into())));

    // Dismissing an already-resolved attention returns an error.
    assert!(
        engine
            .dispatch(Command::DismissAttention {
                attention_id: AttentionId("att-dismiss-1".into()),
            })
            .is_err()
    );
}

#[test]
fn dismiss_attention_for_parent_returns_parent_to_sleeping() {
    let fx = worker_queue_fixture("dismiss-parent-att");
    let now = Utc::now();
    let mut initial = fx.initial.clone();
    if let Some(ctx) = initial
        .parent_contexts
        .iter_mut()
        .find(|c| c.issue_id.0 == "p-1")
    {
        ctx.state = ParentState::WaitingHuman;
    } else {
        initial.parent_contexts.push(ParentContext {
            issue_id: IssueId("p-1".into()),
            state: ParentState::WaitingHuman,
            summary: String::new(),
            plan: vec![],
            decisions: vec![],
            messages: vec![],
            wake_count: 1,
            total_tokens: 0,
            last_woke_reason: None,
            last_woke_at: None,
            awake_ticks_remaining: 0,
        });
    }
    initial.attentions.push(AttentionRequest {
        id: AttentionId("att-parent-1".into()),
        issue_id: IssueId("p-1".into()),
        session_id: SessionId("p-sess-1".into()),
        repo_id: RepoId("r1".into()),
        role: SessionRole::ParentOrchestrator,
        severity: AttentionSeverity::Decision,
        title: "Parent decision".into(),
        question: "Proceed?".into(),
        context: String::new(),
        options: vec!["Yes".into(), "No".into()],
        created_at: now,
        status: AttentionStatus::Pending,
    });
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));

    engine
        .dispatch(Command::DismissAttention {
            attention_id: AttentionId("att-parent-1".into()),
        })
        .unwrap();

    assert!(launched.lock().unwrap().is_empty());
    assert!(engine.state.pending_attentions(None).is_empty());
    assert_eq!(
        engine
            .state
            .parent_context(&IssueId("p-1".into()))
            .unwrap()
            .state,
        ParentState::Sleeping
    );
}

#[test]
fn discard_worktree_and_approve_issue_clear_pending_worker_attentions() {
    let mut engine = KuraEngine::with_demo_data();
    let att_issue_id = engine
        .state
        .pending_attentions(None)
        .into_iter()
        .find(|a| a.role == SessionRole::SubWorker)
        .map(|a| a.issue_id.clone())
        .expect("demo data should include a pending SubWorker attention");

    // Mark its worker session Failed so discard_worktree / approve_issue aren't blocked by an active worker
    if let Some(sess) = engine
        .state
        .sessions
        .iter_mut()
        .rev()
        .find(|s| s.issue_id == att_issue_id && s.role == SessionRole::SubWorker)
    {
        sess.status = SessionStatus::Failed;
    }

    engine
        .dispatch(Command::DiscardWorktree {
            issue_id: att_issue_id.clone(),
        })
        .unwrap();
    assert!(
        engine
            .state
            .pending_attention_for_issue(&att_issue_id)
            .is_none(),
        "discarding worktree must clear pending SubWorker attention"
    );

    // Raise another pending attention on the same issue and verify ApproveIssue clears it
    let sid = engine
        .state
        .latest_worker_session_for_issue(&att_issue_id)
        .unwrap()
        .id
        .clone();
    let repo_id = engine
        .state
        .issue_by_id(&att_issue_id)
        .unwrap()
        .repo_id
        .clone();
    engine.raise_attention(
        &att_issue_id,
        &sid,
        &repo_id,
        SessionRole::SubWorker,
        AttentionPayload {
            severity: "decision".into(),
            title: "Need check".into(),
            question: "OK?".into(),
            context: String::new(),
            options: vec!["Yes".into()],
        },
    );
    assert!(
        engine
            .state
            .pending_attention_for_issue(&att_issue_id)
            .is_some()
    );

    engine
        .dispatch(Command::ApproveIssue {
            issue_id: att_issue_id.clone(),
        })
        .unwrap();
    assert!(
        engine
            .state
            .pending_attention_for_issue(&att_issue_id)
            .is_none(),
        "approving issue must clear pending attention"
    );
}

#[test]
fn runtime_worker_config_override_changes_new_workers_without_affecting_parent() {
    let fx = worker_queue_fixture("runtime-worker-override");
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&fx.initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));

    // Initially uses config defaults (claude-code / opus / None)
    assert_eq!(
        engine.state().worker_settings.harness,
        AgentBackend::ClaudeCode
    );
    assert_eq!(engine.state().worker_settings.model, "opus");
    assert_eq!(engine.state().worker_settings.effort, None);
    assert!(!engine.state().worker_settings.overridden);

    // Switch worker harness/model/effort at runtime without touching config
    engine
        .dispatch(Command::SetWorkerConfig {
            harness: AgentBackend::Codex,
            model: "gpt-6.2-astra".into(),
            effort: Some("high".into()),
        })
        .unwrap();
    assert_eq!(engine.state().worker_settings.harness, AgentBackend::Codex);
    assert_eq!(engine.state().worker_settings.model, "gpt-6.2-astra");
    assert_eq!(
        engine.state().worker_settings.effort.as_deref(),
        Some("high")
    );
    assert!(engine.state().worker_settings.overridden);

    // Parent wake still uses config.toml's parent harness/model (claude-code / sonnet)
    engine
        .dispatch(Command::WakeParent {
            issue_id: IssueId("p-1".into()),
            reason: "check".into(),
        })
        .unwrap();
    let parent_spec = launched.lock().unwrap().last().unwrap().clone();
    assert_eq!(parent_spec.role, SessionRole::ParentOrchestrator);
    assert_eq!(parent_spec.model, "sonnet");
    assert_eq!(parent_spec.effort.as_deref(), Some("low"));

    // Newly dispatched worker uses the runtime override
    engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_dispatch_worker",
            serde_json::json!({ "issue_key": "ENG-11" }),
        )
        .unwrap();
    let worker_spec = launched.lock().unwrap().last().unwrap().clone();
    assert_eq!(worker_spec.role, SessionRole::SubWorker);
    assert_eq!(worker_spec.model, "gpt-6.2-astra");
    assert_eq!(worker_spec.effort.as_deref(), Some("high"));
    assert_eq!(worker_spec.permission_mode, "workspace-write");
    let worker_sess = engine
        .state()
        .latest_worker_session_for_issue(&IssueId("s-1".into()))
        .unwrap();
    assert_eq!(worker_sess.backend, AgentBackend::Codex);
    assert_eq!(worker_sess.model, "gpt-6.2-astra");
    assert_eq!(worker_sess.effort.as_deref(), Some("high"));

    // Reset restores config.toml defaults
    engine.dispatch(Command::ResetWorkerConfig).unwrap();
    assert!(!engine.state().worker_settings.overridden);
    assert_eq!(
        engine.state().worker_settings.harness,
        AgentBackend::ClaudeCode
    );
    assert_eq!(engine.state().worker_settings.model, "opus");
    assert_eq!(engine.state().worker_settings.effort, None);
}

#[test]
fn resuming_worker_preserves_original_backend_when_harness_override_changes() {
    let fx = worker_queue_fixture("resume-preserves-backend");
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&fx.initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));

    // Dispatch a worker under default ClaudeCode
    engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_dispatch_worker",
            serde_json::json!({ "issue_key": "ENG-11" }),
        )
        .unwrap();
    let sid = engine
        .state()
        .latest_worker_session_for_issue(&IssueId("s-1".into()))
        .unwrap()
        .id
        .clone();
    // Bind an external session id and pause it
    if let Some(sess) = engine.state.sessions.iter_mut().find(|s| s.id == sid) {
        sess.external_session_id = Some("claude-ext-1".into());
        sess.status = SessionStatus::Paused;
    }

    // Switch runtime override to Antigravity
    engine
        .dispatch(Command::SetWorkerConfig {
            harness: AgentBackend::Antigravity,
            model: "gemini-4-neon-high".into(),
            effort: Some("max".into()),
        })
        .unwrap();

    // Resuming the paused Claude session must keep Claude backend & model so `--resume` works
    engine
        .dispatch(Command::TogglePauseSession {
            session_id: sid.clone(),
        })
        .unwrap();
    let resumed_spec = launched.lock().unwrap().last().unwrap().clone();
    assert_eq!(
        resumed_spec.resume_session_id.as_deref(),
        Some("claude-ext-1")
    );
    assert_eq!(resumed_spec.model, "opus");
    let resumed_sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.id == sid)
        .unwrap();
    assert_eq!(resumed_sess.backend, AgentBackend::ClaudeCode);
}

#[test]
fn decompose_parent_issue_in_demo_mode_creates_sub_issues_and_starts_worker() {
    let mut engine = KuraEngine::with_demo_data();
    let parent_id = engine
        .state()
        .issues
        .iter()
        .find(|i| i.is_parent() && !i.is_archived())
        .unwrap()
        .id
        .clone();
    let subs_before = engine.state().sub_issues(&parent_id, None).len();

    engine
        .dispatch(Command::DecomposeParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();

    let subs_after = engine.state().sub_issues(&parent_id, None);
    assert_eq!(subs_after.len(), subs_before + 2);
    assert!(
        subs_after
            .iter()
            .any(|s| s.status == IssueStatus::InProgress)
    );
    assert!(subs_after.iter().any(|s| s.status == IssueStatus::Ready));
}
