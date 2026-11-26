use super::*;
use crate::config::HarnessesConfig;
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

fn create_temp_git_repo(name: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!(
        "kura-harness-test-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo_dir = base.join("repo");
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
    fs::write(repo_dir.join("README.md"), "hello\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "init"]);
    (base, repo_dir)
}

fn base_config(base: &Path, repo_dir: &Path, harnesses: HarnessesConfig) -> KuraConfig {
    KuraConfig {
        harness: AgentBackend::ClaudeCode,
        harnesses,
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
    }
}

#[test]
fn parent_standard_and_planner_use_distinct_purpose_harnesses_and_mcp_prompt() {
    let (base, repo_dir) = create_temp_git_repo("parent-planner");
    let cfg = base_config(
        &base,
        &repo_dir,
        HarnessesConfig {
            parent: Some(AgentBackend::Codex),
            planner: Some(AgentBackend::GrokBuild),
            ..Default::default()
        },
    );

    let parent_id = IssueId("p-1".into());
    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![Issue {
                id: parent_id.clone(),
                key: "ENG-10".into(),
                title: "Parent task".into(),
                description: "Desc".into(),
                repo_id: RepoId("r1".into()),
                kind: IssueKind::Parent,
                status: IssueStatus::Ready,
                linear_url: "https://linear.app/test/ENG-10".into(),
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
    let mut engine = KuraEngine::live_with_backends(
        cfg.clone(),
        Box::new(store),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    // Planner wake (AutoPlan via StartParentIssue on childless parent) -> GrokBuild (no MCP).
    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].model, cfg.grok.worker_model);
        // GrokBuild has no MCP, so planner prompt must not suggest `kura_linear_create_sub_issue`.
        assert!(!specs[0].prompt.contains("kura_linear_create_sub_issue"));
        assert!(specs[0].prompt.contains("sub_issues_to_create"));
    }
    let planner_sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.role == SessionRole::ParentOrchestrator)
        .unwrap();
    assert_eq!(planner_sess.backend, AgentBackend::GrokBuild);

    // Mark parent sleeping and trigger a Standard wake -> Codex.
    engine.state.parent_contexts[0].state = ParentState::Sleeping;
    engine
        .dispatch(Command::WakeParent {
            issue_id: parent_id.clone(),
            reason: "Check progress".into(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[1].model, cfg.codex.parent_model);
        assert!(
            specs[1]
                .append_system_prompt
                .as_deref()
                .unwrap()
                .contains("kura_get_context")
        );
    }
    let std_sess = engine.state().sessions.last().unwrap();
    assert_eq!(std_sess.backend, AgentBackend::Codex);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn worker_uses_harnesses_worker_and_runtime_override_takes_precedence() {
    let (base, repo_dir) = create_temp_git_repo("worker-override");
    let cfg = base_config(
        &base,
        &repo_dir,
        HarnessesConfig {
            worker: Some(AgentBackend::Codex),
            ..Default::default()
        },
    );

    let sub_id = IssueId("s-1".into());
    let sub2_id = IssueId("s-2".into());
    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: sub_id.clone(),
                    key: "ENG-11".into(),
                    title: "Sub 1".into(),
                    description: "Desc 1".into(),
                    repo_id: RepoId("r1".into()),
                    kind: IssueKind::Sub {
                        parent_id: IssueId("p-1".into()),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-11".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub2_id.clone(),
                    key: "ENG-12".into(),
                    title: "Sub 2".into(),
                    description: "Desc 2".into(),
                    repo_id: RepoId("r1".into()),
                    kind: IssueKind::Sub {
                        parent_id: IssueId("p-1".into()),
                    },
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-12".into(),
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
    let mut engine = KuraEngine::live_with_backends(
        cfg.clone(),
        Box::new(store),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    // Snapshot defaults reflect `[harnesses].worker = "codex"`.
    assert_eq!(engine.state().worker_settings.harness, AgentBackend::Codex);
    assert!(!engine.state().worker_settings.overridden);

    engine.launch_live_worker_session(&sub_id, None).unwrap();
    let first = engine
        .state()
        .latest_worker_session_for_issue(&sub_id)
        .unwrap();
    assert_eq!(first.backend, AgentBackend::Codex);
    assert_eq!(first.model, cfg.codex.worker_model);

    // Runtime worker override takes precedence over `[harnesses].worker`.
    engine
        .dispatch(Command::SetWorkerConfig {
            harness: AgentBackend::Antigravity,
            model: "gemini-4-neon-xhigh".into(),
            effort: Some("high".into()),
        })
        .unwrap();
    assert_eq!(
        engine.state().worker_settings.harness,
        AgentBackend::Antigravity
    );
    assert!(engine.state().worker_settings.overridden);

    engine.launch_live_worker_session(&sub2_id, None).unwrap();
    let second = engine
        .state()
        .latest_worker_session_for_issue(&sub2_id)
        .unwrap();
    assert_eq!(second.backend, AgentBackend::Antigravity);
    assert_eq!(second.model, "gemini-4-neon-xhigh");
    assert_eq!(second.effort.as_deref(), Some("high"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn review_and_pr_draft_use_purpose_harnesses() {
    let (base, repo_dir) = create_temp_git_repo("review-pr-draft");
    let cfg = base_config(
        &base,
        &repo_dir,
        HarnessesConfig {
            review: Some(AgentBackend::Codex),
            pr_draft: Some(AgentBackend::Antigravity),
            ..Default::default()
        },
    );

    let (wt_path, branch_name) =
        ensure_worktree(&repo_dir, "main", &cfg.worktree_root(), "repo", "ENG-20").unwrap();
    fs::write(wt_path.join("feature.txt"), "new feature\n").unwrap();
    for args in [
        &["add", "feature.txt"][..],
        &["commit", "-m", "feat: add feature"][..],
    ] {
        let out = ProcessCommand::new("git")
            .args(args)
            .current_dir(&wt_path)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    let sub_id = IssueId("s-20".into());
    let now = Utc::now();
    let issue = Issue {
        id: sub_id.clone(),
        key: "ENG-20".into(),
        title: "Feature".into(),
        description: "Implement feature".into(),
        repo_id: RepoId("r1".into()),
        kind: IssueKind::Sub {
            parent_id: IssueId("p-20".into()),
        },
        status: IssueStatus::InReview,
        linear_url: "https://linear.app/test/ENG-20".into(),
        branch_name: Some(branch_name.clone()),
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
            issues: vec![issue.clone()],
            sessions: vec![AgentSession {
                id: SessionId("w-20".into()),
                issue_id: sub_id.clone(),
                repo_id: RepoId("r1".into()),
                role: SessionRole::SubWorker,
                status: SessionStatus::Completed,
                backend: AgentBackend::ClaudeCode,
                model: "opus".into(),
                effort: None,
                external_session_id: Some("claude-ext-20".into()),
                worktree_path: Some(wt_path.to_string_lossy().to_string()),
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

    // Review Agent -> Codex
    engine
        .dispatch(Command::RunReview {
            issue_id: sub_id.clone(),
        })
        .unwrap();
    let review_sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.role == SessionRole::Reviewer)
        .unwrap();
    assert_eq!(review_sess.backend, AgentBackend::Codex);
    assert_eq!(review_sess.model, cfg.codex.worker_model);

    // PR Draft -> Antigravity
    let repo = cfg.repositories().into_iter().next().unwrap();
    engine
        .launch_parent_pr_draft(&issue, &repo, &wt_path, &branch_name, true)
        .unwrap();
    let pr_sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.role == SessionRole::ParentOrchestrator)
        .unwrap();
    assert_eq!(pr_sess.backend, AgentBackend::Antigravity);
    assert_eq!(pr_sess.model, cfg.antigravity.parent_model);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_conflicts_starts_fresh_session_when_conflict_harness_differs_from_worker() {
    let (base, repo_dir) = create_temp_git_repo("conflict-cross-harness");
    let cfg = base_config(
        &base,
        &repo_dir,
        HarnessesConfig {
            conflict: Some(AgentBackend::Codex),
            ..Default::default()
        },
    );

    let (wt_path, branch_name) =
        ensure_worktree(&repo_dir, "main", &cfg.worktree_root(), "repo", "ENG-30").unwrap();
    let sub_id = IssueId("s-30".into());
    let now = Utc::now();

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![Issue {
                id: sub_id.clone(),
                key: "ENG-30".into(),
                title: "Conflicting sub".into(),
                description: "Desc".into(),
                repo_id: RepoId("r1".into()),
                kind: IssueKind::Sub {
                    parent_id: IssueId("p-30".into()),
                },
                status: IssueStatus::InReview,
                linear_url: "https://linear.app/test/ENG-30".into(),
                branch_name: Some(branch_name),
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            }],
            sessions: vec![AgentSession {
                id: SessionId("w-orig".into()),
                issue_id: sub_id.clone(),
                repo_id: RepoId("r1".into()),
                role: SessionRole::SubWorker,
                status: SessionStatus::Completed,
                backend: AgentBackend::ClaudeCode,
                model: "opus".into(),
                effort: Some("high".into()),
                external_session_id: Some("claude-ext-30".into()),
                worktree_path: Some(wt_path.to_string_lossy().to_string()),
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

    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap();

    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(
            specs[0].resume_session_id, None,
            "must not carry Claude external_session_id into Codex"
        );
        assert_eq!(specs[0].effort.as_deref(), Some("low"));
        assert_eq!(specs[0].model, cfg.codex.worker_model);
        assert_eq!(specs[0].working_dir, wt_path.to_string_lossy());
    }

    // A new Codex session was created; original Claude session stays intact.
    assert_eq!(engine.state().sessions.len(), 2);
    assert_eq!(engine.state().sessions[0].id, SessionId("w-orig".into()));
    assert_eq!(engine.state().sessions[0].backend, AgentBackend::ClaudeCode);
    assert_eq!(engine.state().sessions[1].backend, AgentBackend::Codex);
    assert_eq!(engine.state().sessions[1].effort.as_deref(), Some("low"));
    assert_eq!(engine.state().sessions[1].status, SessionStatus::Running);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_conflicts_resumes_existing_session_when_conflict_harness_matches() {
    let (base, repo_dir) = create_temp_git_repo("conflict-same-harness");
    let cfg = base_config(
        &base,
        &repo_dir,
        HarnessesConfig {
            conflict: Some(AgentBackend::Codex),
            ..Default::default()
        },
    );

    let (wt_path, branch_name) =
        ensure_worktree(&repo_dir, "main", &cfg.worktree_root(), "repo", "ENG-31").unwrap();
    let sub_id = IssueId("s-31".into());
    let now = Utc::now();

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![Issue {
                id: sub_id.clone(),
                key: "ENG-31".into(),
                title: "Same harness conflict".into(),
                description: "Desc".into(),
                repo_id: RepoId("r1".into()),
                kind: IssueKind::Sub {
                    parent_id: IssueId("p-31".into()),
                },
                status: IssueStatus::InReview,
                linear_url: "https://linear.app/test/ENG-31".into(),
                branch_name: Some(branch_name),
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            }],
            sessions: vec![AgentSession {
                id: SessionId("w-codex".into()),
                issue_id: sub_id.clone(),
                repo_id: RepoId("r1".into()),
                role: SessionRole::SubWorker,
                status: SessionStatus::Completed,
                backend: AgentBackend::Codex,
                model: cfg.codex.worker_model.clone(),
                effort: Some("high".into()),
                external_session_id: Some("codex-ext-31".into()),
                worktree_path: Some(wt_path.to_string_lossy().to_string()),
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

    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap();

    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].resume_session_id.as_deref(), Some("codex-ext-31"));
        assert_eq!(specs[0].effort.as_deref(), Some("low"));
    }
    assert_eq!(engine.state().sessions.len(), 1);
    assert_eq!(engine.state().sessions[0].backend, AgentBackend::Codex);
    assert_eq!(engine.state().sessions[0].status, SessionStatus::Running);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn hot_reload_updates_harnesses_config_without_restart() {
    let (base, repo_dir) = create_temp_git_repo("hot-reload-harnesses");
    let cfg_path = base.join("config.toml");
    let initial = base_config(&base, &repo_dir, HarnessesConfig::default());
    initial.save_preserving_comments(&cfg_path).unwrap();
    let initial_raw = fs::read_to_string(&cfg_path).unwrap();

    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine = KuraEngine::live_with_backends_and_config_path(
        initial,
        Some((cfg_path.clone(), initial_raw)),
        Box::new(store),
        Box::new(WorkspaceTestRunner),
    )
    .unwrap();

    assert_eq!(
        engine.state().worker_settings.harness,
        AgentBackend::ClaudeCode
    );

    let mut updated = KuraConfig::load(&cfg_path).unwrap();
    updated.harnesses.worker = Some(AgentBackend::Codex);
    updated.harnesses.review = Some(AgentBackend::Antigravity);
    updated.save_preserving_comments(&cfg_path).unwrap();

    assert!(engine.reload_config_if_changed());
    assert_eq!(engine.state().worker_settings.harness, AgentBackend::Codex);
    assert!(
        !engine
            .state()
            .events
            .last()
            .unwrap()
            .message
            .contains("restart daemon")
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn all_six_purposes_pass_configured_model_and_effort_to_agent_launch_spec() {
    let (base, repo_dir) = create_temp_git_repo("six-purpose-model-effort");
    let mut cfg = base_config(
        &base,
        &repo_dir,
        HarnessesConfig {
            parent: Some(AgentBackend::Codex),
            planner: Some(AgentBackend::GrokBuild),
            worker: Some(AgentBackend::Antigravity),
            review: Some(AgentBackend::Codex),
            conflict: Some(AgentBackend::GrokBuild),
            pr_draft: Some(AgentBackend::Antigravity),
            ..Default::default()
        },
    );
    cfg.codex.parent_model = "codex-parent-m".into();
    cfg.codex.parent_effort = Some("low".into());
    cfg.codex.review_model = Some("codex-review-m".into());
    cfg.codex.review_effort = Some("medium".into());

    cfg.grok.planner_model = Some("grok-planner-m".into());
    cfg.grok.planner_effort = Some("high".into());
    cfg.grok.conflict_model = Some("grok-conflict-m".into());
    cfg.grok.conflict_effort = Some("high".into());

    cfg.antigravity.worker_model = "ag-worker-m".into();
    cfg.antigravity.worker_effort = Some("xhigh".into());
    cfg.antigravity.pr_draft_model = Some("ag-pr-draft-m".into());
    cfg.antigravity.pr_draft_effort = Some("medium".into());

    let (wt_path, branch_name) =
        ensure_worktree(&repo_dir, "main", &cfg.worktree_root(), "repo", "ENG-65").unwrap();
    fs::write(wt_path.join("change.txt"), "hello\n").unwrap();
    for args in [
        &["add", "change.txt"][..],
        &["commit", "-m", "feat: change"][..],
    ] {
        let out = ProcessCommand::new("git")
            .args(args)
            .current_dir(&wt_path)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    let parent_id = IssueId("p-65".into());
    let sub_id = IssueId("s-65".into());
    let now = Utc::now();
    let sub_issue = Issue {
        id: sub_id.clone(),
        key: "ENG-65".into(),
        title: "Sub task".into(),
        description: "Desc".into(),
        repo_id: RepoId("r1".into()),
        kind: IssueKind::Sub {
            parent_id: parent_id.clone(),
        },
        status: IssueStatus::InReview,
        linear_url: "https://linear.app/test/ENG-65".into(),
        branch_name: Some(branch_name.clone()),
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
                    id: parent_id.clone(),
                    key: "ENG-60".into(),
                    title: "Parent task".into(),
                    description: "Desc".into(),
                    repo_id: RepoId("r1".into()),
                    kind: IssueKind::Parent,
                    status: IssueStatus::Ready,
                    linear_url: "https://linear.app/test/ENG-60".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                sub_issue.clone(),
            ],
            sessions: vec![AgentSession {
                id: SessionId("w-65".into()),
                issue_id: sub_id.clone(),
                repo_id: RepoId("r1".into()),
                role: SessionRole::SubWorker,
                status: SessionStatus::Completed,
                backend: AgentBackend::Antigravity,
                model: "ag-worker-m".into(),
                effort: Some("xhigh".into()),
                external_session_id: Some("ag-ext-65".into()),
                worktree_path: Some(wt_path.to_string_lossy().to_string()),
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

    // 1. Planner (DecomposeParentIssue) -> grok planner_model / planner_effort
    engine
        .dispatch(Command::DecomposeParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        let spec = specs.last().unwrap();
        assert_eq!(spec.model, "grok-planner-m");
        assert_eq!(spec.effort.as_deref(), Some("high"));
    }

    // 2. Parent (WakeParent) -> codex parent_model / parent_effort
    engine.state.parent_contexts[0].state = ParentState::Sleeping;
    engine
        .dispatch(Command::WakeParent {
            issue_id: parent_id.clone(),
            reason: "routine check".into(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        let spec = specs.last().unwrap();
        assert_eq!(spec.model, "codex-parent-m");
        assert_eq!(spec.effort.as_deref(), Some("low"));
    }

    // 3. Review -> codex review_model / review_effort
    engine
        .dispatch(Command::RunReview {
            issue_id: sub_id.clone(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        let spec = specs.last().unwrap();
        assert_eq!(spec.model, "codex-review-m");
        assert_eq!(spec.effort.as_deref(), Some("medium"));
    }

    // 4. Conflict -> grok conflict_model / conflict_effort
    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        let spec = specs.last().unwrap();
        assert_eq!(spec.model, "grok-conflict-m");
        assert_eq!(spec.effort.as_deref(), Some("high"));
    }

    // 5. PR Draft -> antigravity pr_draft_model / pr_draft_effort
    let repo = cfg.repositories().into_iter().next().unwrap();
    engine
        .launch_parent_pr_draft(&sub_issue, &repo, &wt_path, &branch_name, true)
        .unwrap();
    {
        let specs = launched.lock().unwrap();
        let spec = specs.last().unwrap();
        assert_eq!(spec.model, "ag-pr-draft-m");
        assert_eq!(spec.effort.as_deref(), Some("medium"));
    }

    // 6. Worker -> antigravity worker_model / worker_effort
    engine.launch_live_worker_session(&sub_id, None).unwrap();
    {
        let specs = launched.lock().unwrap();
        let spec = specs.last().unwrap();
        assert_eq!(spec.model, "ag-worker-m");
        assert_eq!(spec.effort.as_deref(), Some("xhigh"));
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn heartbeat_uses_harnesses_heartbeat_and_falls_back_to_top_level_harness() {
    let (base, repo_dir) = create_temp_git_repo("heartbeat-harness");

    // 1. `[harnesses].heartbeat = "codex"` with unset `[heartbeat].model` / `effort`
    //    resolves Codex backend, Codex `parent_model` / `parent_effort`, and Codex system prompt.
    let mut cfg = base_config(
        &base,
        &repo_dir,
        HarnessesConfig {
            heartbeat: Some(AgentBackend::Codex),
            ..Default::default()
        },
    );
    cfg.codex.parent_model = "codex-hb-parent".into();
    cfg.codex.parent_effort = Some("medium".into());

    let store = SqliteStore::open_in_memory().unwrap();
    let launched = Arc::new(Mutex::new(Vec::new()));
    let mut engine = KuraEngine::live_with_backends(
        cfg.clone(),
        Box::new(store),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    engine.dispatch(Command::TriggerHeartbeat).unwrap();
    {
        let specs = launched.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].role, SessionRole::Supervisor);
        assert_eq!(specs[0].model, "codex-hb-parent");
        assert_eq!(specs[0].effort.as_deref(), Some("medium"));
        assert_eq!(specs[0].permission_mode, cfg.codex.sandbox);
        assert!(
            specs[0]
                .append_system_prompt
                .as_deref()
                .unwrap()
                .contains("global `kura` MCP server tools")
        );
    }
    let hb_sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.role == SessionRole::Supervisor)
        .unwrap();
    assert_eq!(hb_sess.backend, AgentBackend::Codex);
    assert_eq!(hb_sess.model, "codex-hb-parent");
    assert_eq!(hb_sess.effort.as_deref(), Some("medium"));

    // 2. Explicit `[heartbeat].model` / `effort` override the resolved heartbeat harness defaults.
    let mut cfg_override = base_config(
        &base,
        &repo_dir,
        HarnessesConfig {
            heartbeat: Some(AgentBackend::GrokBuild),
            ..Default::default()
        },
    );
    cfg_override.heartbeat.model = Some("grok-custom-hb".into());
    cfg_override.heartbeat.effort = Some("high".into());

    let store2 = SqliteStore::open_in_memory().unwrap();
    let launched2 = Arc::new(Mutex::new(Vec::new()));
    let mut engine2 = KuraEngine::live_with_backends(
        cfg_override,
        Box::new(store2),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched2),
        }),
    )
    .unwrap();

    engine2.dispatch(Command::TriggerHeartbeat).unwrap();
    {
        let specs = launched2.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].model, "grok-custom-hb");
        assert_eq!(specs[0].effort.as_deref(), Some("high"));
        assert!(
            !specs[0]
                .append_system_prompt
                .as_deref()
                .unwrap()
                .contains("mcp__kura__*")
        );
    }
    let hb_sess2 = engine2
        .state()
        .sessions
        .iter()
        .find(|s| s.role == SessionRole::Supervisor)
        .unwrap();
    assert_eq!(hb_sess2.backend, AgentBackend::GrokBuild);

    // 3. Unset `[harnesses].heartbeat` falls back to top-level `harness`.
    let mut cfg_fallback = base_config(&base, &repo_dir, HarnessesConfig::default());
    cfg_fallback.harness = AgentBackend::Antigravity;
    cfg_fallback.antigravity.parent_model = "ag-parent-fallback".into();
    cfg_fallback.antigravity.parent_effort = Some("low".into());

    let store3 = SqliteStore::open_in_memory().unwrap();
    let launched3 = Arc::new(Mutex::new(Vec::new()));
    let mut engine3 = KuraEngine::live_with_backends(
        cfg_fallback,
        Box::new(store3),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched3),
        }),
    )
    .unwrap();

    engine3.dispatch(Command::TriggerHeartbeat).unwrap();
    {
        let specs = launched3.lock().unwrap();
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].model, "ag-parent-fallback");
        assert_eq!(specs[0].effort.as_deref(), Some("low"));
    }
    let hb_sess3 = engine3
        .state()
        .sessions
        .iter()
        .find(|s| s.role == SessionRole::Supervisor)
        .unwrap();
    assert_eq!(hb_sess3.backend, AgentBackend::Antigravity);

    let _ = fs::remove_dir_all(&base);
}
