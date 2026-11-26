use super::*;
use crate::config::RepoHarnessesConfig;
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

fn create_temp_git_repo(base: &Path, name: &str) -> PathBuf {
    let repo_dir = base.join(name);
    fs::create_dir_all(&repo_dir).unwrap();
    let git = |args: &[&str]| {
        let out = ProcessCommand::new("git")
            .args(args)
            .current_dir(&repo_dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed");
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    fs::write(repo_dir.join("README.md"), format!("{name}\n")).unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "init"]);
    repo_dir
}

fn temp_base(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "kura-repo-harness-test-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

#[test]
fn engine_launches_all_six_purposes_with_repo_specific_harnesses() {
    let base = temp_base("six-purposes");
    let api_dir = create_temp_git_repo(&base, "api");
    let web_dir = create_temp_git_repo(&base, "web");

    let cfg = KuraConfig {
        harness: AgentBackend::ClaudeCode,
        linear: crate::config::LinearConfig {
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        storage: crate::config::StorageConfig {
            db_path: base.join("kura.db").to_string_lossy().to_string(),
            worktree_root: base.join("wt").to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        repos: vec![
            RepoConfig {
                id: "api".into(),
                name: "api".into(),
                path: api_dir.to_string_lossy().to_string(),
                default_branch: "main".into(),
                linear_team: "ENG".into(),
                harness: Some(AgentBackend::Codex),
                harnesses: RepoHarnessesConfig {
                    parent: Some(AgentBackend::Antigravity),
                    planner: Some(AgentBackend::GrokBuild),
                    worker: Some(AgentBackend::Codex),
                    review: Some(AgentBackend::Antigravity),
                    conflict: Some(AgentBackend::GrokBuild),
                    pr_draft: Some(AgentBackend::Codex),
                },
                ..Default::default()
            },
            RepoConfig {
                id: "web".into(),
                name: "web".into(),
                path: web_dir.to_string_lossy().to_string(),
                default_branch: "main".into(),
                linear_team: "WEB".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let (api_wt, api_branch) =
        ensure_worktree(&api_dir, "main", &cfg.worktree_root(), "api", "ENG-101").unwrap();
    fs::write(api_wt.join("api.txt"), "api change\n").unwrap();
    for args in [
        &["add", "api.txt"][..],
        &["commit", "-m", "feat: api change"][..],
    ] {
        let out = ProcessCommand::new("git")
            .args(args)
            .current_dir(&api_wt)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    let api_parent_id = IssueId("p-api".into());
    let api_sub_id = IssueId("s-api".into());
    let web_sub_id = IssueId("s-web".into());
    let now = Utc::now();

    let api_sub = Issue {
        id: api_sub_id.clone(),
        key: "ENG-101".into(),
        title: "API sub".into(),
        description: "Implement API".into(),
        repo_id: RepoId("api".into()),
        kind: IssueKind::Sub {
            parent_id: api_parent_id.clone(),
        },
        status: IssueStatus::InReview,
        linear_url: "https://linear.app/test/ENG-101".into(),
        branch_name: Some(api_branch.clone()),
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    };

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: api_parent_id.clone(),
                    key: "ENG-100".into(),
                    title: "API parent".into(),
                    description: "Desc".into(),
                    repo_id: RepoId("api".into()),
                    kind: IssueKind::Parent,
                    status: IssueStatus::Ready,
                    linear_url: "https://linear.app/test/ENG-100".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                api_sub.clone(),
                Issue {
                    id: web_sub_id.clone(),
                    key: "WEB-1".into(),
                    title: "Web sub".into(),
                    description: "Implement Web".into(),
                    repo_id: RepoId("web".into()),
                    kind: IssueKind::Sub {
                        parent_id: IssueId("p-web".into()),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/WEB-1".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
            ],
            sessions: vec![AgentSession {
                id: SessionId("w-api-init".into()),
                issue_id: api_sub_id.clone(),
                repo_id: RepoId("api".into()),
                role: SessionRole::SubWorker,
                status: SessionStatus::Completed,
                backend: AgentBackend::Codex,
                model: cfg.codex.worker_model.clone(),
                effort: None,
                external_session_id: Some("codex-ext-101".into()),
                worktree_path: Some(api_wt.to_string_lossy().to_string()),
                progress_pct: 100,
                tokens_used: 0,
                token_usage: TokenUsage::default(),
                started_at: now,
                updated_at: now,
                logs: vec![],
                final_report: None,
                progress: SessionProgress::default(),
            }],
            ..Default::default()
        })
        .unwrap();

    let launched = Arc::new(Mutex::new(Vec::new()));
    let mut engine = KuraEngine::live_with_backends(
        cfg.clone(),
        Box::new(store),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    // 1. Planner on `api` -> GrokBuild (and `has_mcp` is false in prompt)
    engine
        .dispatch(Command::DecomposeParentIssue {
            issue_id: api_parent_id.clone(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        let spec = specs.last().unwrap();
        assert_eq!(spec.model, cfg.grok.worker_model);
        assert!(!spec.prompt.contains("kura_linear_create_sub_issue"));
    }
    assert_eq!(
        engine.state().sessions.last().unwrap().backend,
        AgentBackend::GrokBuild
    );

    // 2. Parent standard wake on `api` -> Antigravity
    engine.state.parent_contexts[0].state = ParentState::Sleeping;
    engine
        .dispatch(Command::WakeParent {
            issue_id: api_parent_id.clone(),
            reason: "Check status".into(),
        })
        .unwrap();
    assert_eq!(
        engine.state().sessions.last().unwrap().backend,
        AgentBackend::Antigravity
    );

    // 3. Review on `api` -> Antigravity
    engine
        .dispatch(Command::RunReview {
            issue_id: api_sub_id.clone(),
        })
        .unwrap();
    let review_sess = engine
        .state()
        .sessions
        .iter()
        .rev()
        .find(|s| s.role == SessionRole::Reviewer)
        .unwrap();
    assert_eq!(review_sess.backend, AgentBackend::Antigravity);

    // 4. Conflict on `api` -> GrokBuild (starts fresh since previous worker was Codex)
    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: api_sub_id.clone(),
        })
        .unwrap();
    let conflict_sess = engine.state().sessions.last().unwrap();
    assert_eq!(conflict_sess.backend, AgentBackend::GrokBuild);
    assert_eq!(
        launched.lock().unwrap().last().unwrap().resume_session_id,
        None
    );

    // 5. PR Draft on `api` -> Codex
    let api_repo = cfg
        .repositories()
        .into_iter()
        .find(|r| r.id.0 == "api")
        .unwrap();
    engine
        .launch_parent_pr_draft(&api_sub, &api_repo, &api_wt, &api_branch, true)
        .unwrap();
    assert_eq!(
        engine.state().sessions.last().unwrap().backend,
        AgentBackend::Codex
    );

    // 6. Worker on `web` (no repo overrides) -> falls back to global ClaudeCode
    engine
        .launch_live_worker_session(&web_sub_id, None)
        .unwrap();
    let web_worker = engine
        .state()
        .latest_worker_session_for_issue(&web_sub_id)
        .unwrap();
    assert_eq!(web_worker.backend, AgentBackend::ClaudeCode);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn worker_override_takes_precedence_over_repo_harness_and_resume_keeps_original_backend() {
    let base = temp_base("override-and-resume");
    let api_dir = create_temp_git_repo(&base, "api");

    let cfg = KuraConfig {
        harness: AgentBackend::ClaudeCode,
        linear: crate::config::LinearConfig {
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        storage: crate::config::StorageConfig {
            db_path: base.join("kura.db").to_string_lossy().to_string(),
            worktree_root: base.join("wt").to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        repos: vec![RepoConfig {
            id: "api".into(),
            name: "api".into(),
            path: api_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
            harness: Some(AgentBackend::Codex),
            ..Default::default()
        }],
        ..Default::default()
    };

    let sub1 = IssueId("s-1".into());
    let sub2 = IssueId("s-2".into());
    let now = Utc::now();
    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: sub1.clone(),
                    key: "ENG-201".into(),
                    title: "Sub 1".into(),
                    description: "Desc 1".into(),
                    repo_id: RepoId("api".into()),
                    kind: IssueKind::Sub {
                        parent_id: IssueId("p-1".into()),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-201".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub2.clone(),
                    key: "ENG-202".into(),
                    title: "Sub 2".into(),
                    description: "Desc 2".into(),
                    repo_id: RepoId("api".into()),
                    kind: IssueKind::Sub {
                        parent_id: IssueId("p-1".into()),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-202".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
            ],
            sessions: vec![AgentSession {
                id: SessionId("w-orig-claude".into()),
                issue_id: sub2.clone(),
                repo_id: RepoId("api".into()),
                role: SessionRole::SubWorker,
                status: SessionStatus::Paused,
                backend: AgentBackend::ClaudeCode,
                model: "opus".into(),
                effort: Some("high".into()),
                external_session_id: Some("claude-ext-202".into()),
                worktree_path: None,
                progress_pct: 50,
                tokens_used: 0,
                token_usage: TokenUsage::default(),
                started_at: now,
                updated_at: now,
                logs: vec![],
                final_report: None,
                progress: SessionProgress::default(),
            }],
            ..Default::default()
        })
        .unwrap();

    let launched = Arc::new(Mutex::new(Vec::new()));
    let mut engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(store),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    // Runtime worker_override wins over repo.harness = Codex.
    engine
        .dispatch(Command::SetWorkerConfig {
            harness: AgentBackend::Antigravity,
            model: "gemini-4-neon-xhigh".into(),
            effort: Some("medium".into()),
        })
        .unwrap();
    engine.launch_live_worker_session(&sub1, None).unwrap();
    let s1 = engine
        .state()
        .latest_worker_session_for_issue(&sub1)
        .unwrap();
    assert_eq!(s1.backend, AgentBackend::Antigravity);
    assert_eq!(s1.model, "gemini-4-neon-xhigh");

    // Resuming an existing external session keeps its original ClaudeCode backend.
    engine
        .launch_live_worker_session(
            &sub2,
            Some(WorkerResumePrompt::ContinueWork {
                session_id: SessionId("w-orig-claude".into()),
                external_session_id: "claude-ext-202".into(),
                reason: "Resume work".into(),
            }),
        )
        .unwrap();
    let last_spec = launched.lock().unwrap().last().unwrap().clone();
    assert_eq!(
        last_spec.resume_session_id.as_deref(),
        Some("claude-ext-202")
    );
    assert_eq!(last_spec.model, "opus");

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn hot_reload_updates_repo_harnesses_without_daemon_restart() {
    let base = temp_base("hot-reload");
    let api_dir = create_temp_git_repo(&base, "api");
    let cfg_path = base.join("config.toml");

    let initial = KuraConfig {
        harness: AgentBackend::ClaudeCode,
        linear: crate::config::LinearConfig {
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        storage: crate::config::StorageConfig {
            db_path: base.join("kura.db").to_string_lossy().to_string(),
            worktree_root: base.join("wt").to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        repos: vec![RepoConfig {
            id: "api".into(),
            name: "api".into(),
            path: api_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    initial.save_preserving_comments(&cfg_path).unwrap();
    let initial_raw = fs::read_to_string(&cfg_path).unwrap();

    let sub1 = IssueId("s-hr-1".into());
    let sub2 = IssueId("s-hr-2".into());
    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: initial.repositories(),
            issues: vec![
                Issue {
                    id: sub1.clone(),
                    key: "ENG-301".into(),
                    title: "Sub before reload".into(),
                    description: "Desc".into(),
                    repo_id: RepoId("api".into()),
                    kind: IssueKind::Sub {
                        parent_id: IssueId("p-hr".into()),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-301".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub2.clone(),
                    key: "ENG-302".into(),
                    title: "Sub after reload".into(),
                    description: "Desc".into(),
                    repo_id: RepoId("api".into()),
                    kind: IssueKind::Sub {
                        parent_id: IssueId("p-hr".into()),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-302".into(),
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

    let mut engine = KuraEngine::live_with_backends_and_config_path(
        initial,
        Some((cfg_path.clone(), initial_raw)),
        Box::new(store),
        Box::new(WorkspaceTestRunner),
    )
    .unwrap();

    engine.launch_live_worker_session(&sub1, None).unwrap();
    assert_eq!(
        engine
            .state()
            .latest_worker_session_for_issue(&sub1)
            .unwrap()
            .backend,
        AgentBackend::ClaudeCode
    );

    let mut updated = KuraConfig::load(&cfg_path).unwrap();
    updated.repos[0].harness = Some(AgentBackend::Codex);
    updated.repos[0].harnesses.worker = Some(AgentBackend::GrokBuild);
    updated.save_preserving_comments(&cfg_path).unwrap();

    assert!(engine.reload_config_if_changed());
    assert!(
        !engine
            .state()
            .events
            .last()
            .unwrap()
            .message
            .contains("restart daemon")
    );

    engine.launch_live_worker_session(&sub2, None).unwrap();
    assert_eq!(
        engine
            .state()
            .latest_worker_session_for_issue(&sub2)
            .unwrap()
            .backend,
        AgentBackend::GrokBuild
    );

    let _ = fs::remove_dir_all(&base);
}
