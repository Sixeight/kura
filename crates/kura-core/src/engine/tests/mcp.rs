use super::*;

#[test]
fn parent_launch_spec_enables_mcp_and_readonly_codebase_tools() {
    use std::sync::{Arc, Mutex};

    struct CaptureRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
    }
    impl AgentRunner for CaptureRunner {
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

    let base = std::env::temp_dir().join(format!(
        "kura-parent-mcp-spec-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo_a = base.join("repo-a");
    let repo_b = base.join("repo-b");
    fs::create_dir_all(&repo_a).unwrap();
    fs::create_dir_all(&repo_b).unwrap();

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
        claude: crate::config::ClaudeConfig::default(),
        storage: crate::config::StorageConfig {
            db_path: ":memory:".into(),
            worktree_root: base.join("wt").to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        review: crate::config::ReviewConfig::default(),
        repos: vec![
            crate::config::RepoConfig {
                id: "a".into(),
                name: "repo-a".into(),
                path: repo_a.to_string_lossy().to_string(),
                default_branch: "main".into(),
                linear_workspace: None,
                linear_team: "ENG".into(),
                linear_label: Some("repo:a".into()),
                review_mode: None,
                ..Default::default()
            },
            crate::config::RepoConfig {
                id: "b".into(),
                name: "repo-b".into(),
                path: repo_b.to_string_lossy().to_string(),
                default_branch: "main".into(),
                linear_workspace: None,
                linear_team: "ENG".into(),
                linear_label: Some("repo:b".into()),
                review_mode: None,
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let mut store = SqliteStore::open_in_memory().unwrap();
    let initial = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![Issue {
            id: IssueId("p-mcp".into()),
            key: "ENG-50".into(),
            title: "Parent MCP test".into(),
            description: "Desc".into(),
            repo_id: RepoId("a".into()),
            kind: IssueKind::Parent,
            status: IssueStatus::Ready,
            linear_url: "https://linear.app/x/ENG-50".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        }],
        ..Default::default()
    };
    store.save(&initial).unwrap();

    let launched = Arc::new(Mutex::new(Vec::new()));
    let mut engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(store),
        Box::new(CaptureRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    engine
        .dispatch(Command::StartParentIssue {
            issue_id: IssueId("p-mcp".into()),
        })
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 1);
    let spec = &specs[0];
    assert!(spec.one_shot);
    assert_eq!(spec.builtin_tools.as_deref(), Some("Read,Grep,Glob"));
    assert_eq!(spec.permission_prompts.as_deref(), Some("none"));
    assert!(spec.allowed_tools.iter().any(|t| t == "mcp__kura__*"));
    assert!(spec.allowed_tools.iter().any(|t| t == "Read"));
    assert!(
        spec.add_dirs
            .iter()
            .any(|d| d == &repo_b.to_string_lossy().to_string())
    );

    let mcp_json: serde_json::Value =
        serde_json::from_str(spec.mcp_config_json.as_deref().unwrap()).unwrap();
    let args = mcp_json["mcpServers"]["kura"]["args"].as_array().unwrap();
    assert_eq!(args[0], "mcp");
    assert_eq!(args[1], "--parent-issue");
    assert_eq!(args[2], "p-mcp");
    assert_eq!(args[3], "--socket");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn mcp_enforces_scope_and_messages_wakes_child_workers() {
    use std::process::Command as ProcessCommand;
    use std::sync::{Arc, Mutex};

    struct TrackingRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
        stopped: Arc<Mutex<Vec<SessionId>>>,
    }
    impl AgentRunner for TrackingRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.launched.lock().unwrap().push(spec.clone());
            Ok(crate::runner::RunnerHandle {
                session_id: spec.session_id.clone(),
                external_session_id: spec.resume_session_id.clone(),
                pid: None,
            })
        }
        fn stop(&self, session_id: &SessionId) -> Result<()> {
            self.stopped.lock().unwrap().push(session_id.clone());
            Ok(())
        }
        fn drain_events(&self) -> Vec<RunnerEvent> {
            vec![]
        }
    }

    let base = std::env::temp_dir().join(format!(
        "kura-mcp-worker-ctrl-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo_dir = base.join("repo");
    fs::create_dir_all(&repo_dir).unwrap();
    let git = |args: &[&str]| {
        assert!(
            ProcessCommand::new("git")
                .args(args)
                .current_dir(&repo_dir)
                .output()
                .unwrap()
                .status
                .success()
        );
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    fs::write(repo_dir.join("README.md"), "hello\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "init"]);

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
        claude: crate::config::ClaudeConfig::default(),
        storage: crate::config::StorageConfig {
            db_path: ":memory:".into(),
            worktree_root: base.join("wt").to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        review: crate::config::ReviewConfig::default(),
        repos: vec![crate::config::RepoConfig {
            id: "r1".into(),
            name: "repo".into(),
            path: repo_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "ENG".into(),
            linear_label: None,
            review_mode: None,
            ..Default::default()
        }],
        ..Default::default()
    };

    let now = Utc::now();
    let mut store = SqliteStore::open_in_memory().unwrap();
    let initial = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![
            Issue {
                id: IssueId("p-1".into()),
                key: "ENG-10".into(),
                title: "Parent 1".into(),
                description: "".into(),
                repo_id: RepoId("r1".into()),
                kind: IssueKind::Parent,
                status: IssueStatus::InProgress,
                linear_url: "https://linear.app/x/ENG-10".into(),
                branch_name: None,
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            },
            Issue {
                id: IssueId("s-1".into()),
                key: "ENG-11".into(),
                title: "Sub 1".into(),
                description: "Build feature".into(),
                repo_id: RepoId("r1".into()),
                kind: IssueKind::Sub {
                    parent_id: IssueId("p-1".into()),
                },
                status: IssueStatus::WaitingHuman,
                linear_url: "https://linear.app/x/ENG-11".into(),
                branch_name: None,
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            },
            Issue {
                id: IssueId("p-2".into()),
                key: "ENG-20".into(),
                title: "Other Parent".into(),
                description: "".into(),
                repo_id: RepoId("r1".into()),
                kind: IssueKind::Parent,
                status: IssueStatus::Ready,
                linear_url: "https://linear.app/x/ENG-20".into(),
                branch_name: None,
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            },
            Issue {
                id: IssueId("s-2".into()),
                key: "ENG-21".into(),
                title: "Other Sub".into(),
                description: "".into(),
                repo_id: RepoId("r1".into()),
                kind: IssueKind::Sub {
                    parent_id: IssueId("p-2".into()),
                },
                status: IssueStatus::Ready,
                linear_url: "https://linear.app/x/ENG-21".into(),
                branch_name: None,
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            },
        ],
        sessions: vec![AgentSession {
            id: SessionId("w-1".into()),
            issue_id: IssueId("s-1".into()),
            repo_id: RepoId("r1".into()),
            role: SessionRole::SubWorker,
            status: SessionStatus::WaitingHuman,
            backend: AgentBackend::ClaudeCode,
            model: "opus".into(),
            effort: None,
            external_session_id: Some("ext-worker-1".into()),
            worktree_path: None,
            progress_pct: 50,
            tokens_used: 1200,
            token_usage: TokenUsage::default(),
            started_at: now,
            updated_at: now,
            logs: vec![LogEntry {
                timestamp: now,
                level: LogLevel::Info,
                message: "Waiting for decision".into(),
            }],
            final_report: None,
            progress: SessionProgress::default(),
        }],
        attentions: vec![AttentionRequest {
            id: AttentionId("att-w1".into()),
            issue_id: IssueId("s-1".into()),
            session_id: SessionId("w-1".into()),
            repo_id: RepoId("r1".into()),
            role: SessionRole::SubWorker,
            severity: AttentionSeverity::Decision,
            title: "Choice".into(),
            question: "A or B?".into(),
            context: "".into(),
            options: vec!["A".into(), "B".into()],
            created_at: now,
            status: AttentionStatus::Pending,
        }],
        ..Default::default()
    };
    store.save(&initial).unwrap();

    let launched = Arc::new(Mutex::new(Vec::new()));
    let stopped = Arc::new(Mutex::new(Vec::new()));
    let mut engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(store),
        Box::new(TrackingRunner {
            launched: Arc::clone(&launched),
            stopped: Arc::clone(&stopped),
        }),
    )
    .unwrap();

    // Scope enforcement: p-1 cannot touch p-2 or s-2
    assert!(
        engine
            .handle_mcp_call(
                &IssueId("p-1".into()),
                "kura_dispatch_worker",
                serde_json::json!({ "issue_key": "ENG-21" }),
            )
            .is_err()
    );
    assert!(
        engine
            .handle_mcp_call(
                &IssueId("p-1".into()),
                "kura_get_worker_logs",
                serde_json::json!({ "issue_key": "ENG-20" }),
            )
            .is_err()
    );

    // Merging is the operator's decision: the Parent cannot approve a sub-issue
    let approve_err = engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_approve_issue",
            serde_json::json!({ "issue_key": "ENG-11" }),
        )
        .unwrap_err();
    assert!(
        approve_err.to_string().contains("Unknown MCP tool"),
        "{approve_err}"
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("s-1".into()))
            .unwrap()
            .status,
        IssueStatus::WaitingHuman
    );

    // Messaging a WaitingHuman worker wakes it via --resume and resolves its pending attention
    let msg_res = engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_message_worker",
            serde_json::json!({ "issue_key": "ENG-11", "message": "Use option A" }),
        )
        .unwrap();
    assert_eq!(msg_res["ok"], true);
    assert_eq!(msg_res["status"], "Running");
    assert!(
        !engine
            .state()
            .attentions
            .iter()
            .find(|a| a.id == AttentionId("att-w1".into()))
            .unwrap()
            .is_pending()
    );
    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].resume_session_id.as_deref(), Some("ext-worker-1"));
        assert!(specs[0].prompt.contains("Use option A"));
    }

    // Messaging a Running worker stops the old process and resumes with the new message
    engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_message_worker",
            serde_json::json!({ "issue_key": "ENG-11", "message": "Also add a unit test" }),
        )
        .unwrap();
    assert_eq!(stopped.lock().unwrap().len(), 1);
    assert_eq!(launched.lock().unwrap().len(), 2);

    // Pause & inspect logs
    engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_pause_worker",
            serde_json::json!({ "issue_key": "ENG-11" }),
        )
        .unwrap();
    let logs = engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_get_worker_logs",
            serde_json::json!({ "issue_key": "ENG-11", "limit": 10 }),
        )
        .unwrap();
    assert_eq!(logs["status"], "Paused");
    assert!(logs["logs"].as_array().unwrap().len() >= 3);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn mcp_dispatch_over_worker_limit_queues_and_starts_fifo_when_a_slot_frees() {
    let fx = worker_queue_fixture("worker-queue-mcp");
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&fx.initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));
    let parent = IssueId("p-1".into());

    let first = engine
        .handle_mcp_call(
            &parent,
            "kura_dispatch_worker",
            serde_json::json!({ "issue_key": "ENG-11" }),
        )
        .unwrap();
    assert_eq!(first["ok"], true);
    assert_eq!(first["queued"], false);

    let second = engine
        .handle_mcp_call(
            &parent,
            "kura_dispatch_worker",
            serde_json::json!({ "issue_key": "ENG-12", "instructions": "Use the v3 API" }),
        )
        .unwrap();
    assert_eq!(second["ok"], true);
    assert_eq!(second["queued"], true);
    assert_eq!(second["queue_position"], 1);

    engine
        .handle_mcp_call(
            &parent,
            "kura_dispatch_worker",
            serde_json::json!({ "issue_key": "ENG-13" }),
        )
        .unwrap();
    // A repeated dispatch of a queued issue keeps a single queue entry.
    let repeat = engine
        .handle_mcp_call(
            &parent,
            "kura_dispatch_worker",
            serde_json::json!({ "issue_key": "ENG-12" }),
        )
        .unwrap();
    assert_eq!(repeat["queued"], true);
    assert_eq!(repeat["queue_position"], 1);
    // A message to a queued worker is held and delivered in its first prompt.
    let msg = engine
        .handle_mcp_call(
            &parent,
            "kura_message_worker",
            serde_json::json!({ "issue_key": "ENG-12", "message": "Also log metrics" }),
        )
        .unwrap();
    assert_eq!(msg["status"], "Queued");

    let queued_count = engine
        .state()
        .sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Queued)
        .count();
    assert_eq!(queued_count, 2);
    assert_eq!(worker_status(&engine, "s-2"), Some(SessionStatus::Queued));
    assert_eq!(launched_keys(&launched), vec!["s-1"]);

    // No slot yet: ticking leaves the queue untouched.
    engine.dispatch(Command::Tick).unwrap();
    assert_eq!(launched_keys(&launched), vec!["s-1"]);

    // Pausing the running worker frees the slot; the oldest queued dispatch starts.
    engine
        .handle_mcp_call(
            &parent,
            "kura_pause_worker",
            serde_json::json!({ "issue_key": "ENG-11" }),
        )
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();
    assert_eq!(launched_keys(&launched), vec!["s-1", "s-2"]);
    assert!(
        launched.lock().unwrap()[1]
            .prompt
            .contains("Use the v3 API")
    );
    assert!(
        launched.lock().unwrap()[1]
            .prompt
            .contains("Also log metrics")
    );
    assert_eq!(worker_status(&engine, "s-2"), Some(SessionStatus::Running));
    assert_eq!(worker_status(&engine, "s-3"), Some(SessionStatus::Queued));
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("s-2".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
}

#[test]
fn mcp_linear_client_selects_workspace_for_repo_and_scopes_repos() {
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
linear_team = "ENG"

[[repos]]
id = "work-api"
name = "work-api"
path = "/tmp/work-api"
linear_workspace = "work"
linear_team = "ENG"

[[repos]]
id = "work-web"
name = "work-web"
path = "/tmp/work-web"
linear_workspace = "work"
linear_team = "ENG"

[[repos]]
id = "broken"
name = "broken"
path = "/tmp/broken"
linear_workspace = "unknown-ws"
linear_team = "ERR"
"#,
    )
    .unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(WorkspaceTestRunner))
            .unwrap();
    if let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear
            .by_workspace
            .insert(None, LinearClient::new("key-default".into()).unwrap());
        linear.by_workspace.insert(
            Some("work".into()),
            LinearClient::new("key-work".into()).unwrap(),
        );
    }

    let (default_client, default_repos) = engine
        .linear_client_and_workspace_repos(&RepoId("personal".into()))
        .unwrap();
    assert_eq!(default_client.api_key(), "key-default");
    let default_ids: Vec<&str> = default_repos.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(default_ids, vec!["personal"]);

    let (work_client, work_repos) = engine
        .linear_client_and_workspace_repos(&RepoId("work-api".into()))
        .unwrap();
    assert_eq!(work_client.api_key(), "key-work");
    let work_ids: Vec<&str> = work_repos.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(work_ids, vec!["work-api", "work-web"]);

    let err = engine
        .linear_client_and_workspace_repos(&RepoId("broken".into()))
        .err()
        .expect("undefined workspace must fail")
        .to_string();
    assert!(err.contains("unknown-ws"), "unexpected error: {err}");
}
