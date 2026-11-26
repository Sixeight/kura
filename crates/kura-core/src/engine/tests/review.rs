use super::*;

#[test]
fn live_review_lifecycle_auto_commits_diffs_requests_changes_and_approves_locally() {
    use std::fs;
    use std::process::Command as ProcessCommand;
    use std::sync::Mutex;

    struct ScriptedWorkerRunner {
        launched: Mutex<Vec<AgentLaunchSpec>>,
        events: Mutex<Vec<RunnerEvent>>,
        worker_runs: Mutex<usize>,
    }
    impl AgentRunner for ScriptedWorkerRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.launched.lock().unwrap().push(spec.clone());
            if spec.one_shot {
                let runs = *self.worker_runs.lock().unwrap();
                let dispatch = if runs == 0 {
                    vec!["ENG-2".to_string()]
                } else {
                    vec![]
                };
                self.events.lock().unwrap().push(RunnerEvent::Finished {
                    session_id: spec.session_id.clone(),
                    success: true,
                    final_text: String::new(),
                    structured_output: Some(serde_json::json!({
                        "summary": "Orchestrated ENG-2",
                        "plan": ["[ ] 1. ENG-2"],
                        "decisions_to_record": [],
                        "dispatch_sub_keys": dispatch,
                        "all_done": runs > 0,
                        "attention_request": null
                    })),
                    error: None,
                });
            } else {
                let mut count = self.worker_runs.lock().unwrap();
                *count += 1;
                let run_no = *count;
                // Simulate worker editing a file inside the worktree without committing
                let wt = Path::new(&spec.working_dir);
                if run_no == 1 {
                    fs::write(
                        wt.join("hello.rs"),
                        "pub fn hi() -> &'static str { \"hi\" }\n",
                    )
                    .unwrap();
                } else {
                    fs::write(
                        wt.join("hello.rs"),
                        "pub fn hi() -> &'static str { \"hello world\" }\n",
                    )
                    .unwrap();
                }
                self.events.lock().unwrap().push(RunnerEvent::SessionBound {
                    session_id: spec.session_id.clone(),
                    external_session_id: "claude-ext-1".into(),
                });
                self.events.lock().unwrap().push(RunnerEvent::Finished {
                    session_id: spec.session_id.clone(),
                    success: true,
                    final_text: format!("Implemented run {run_no}"),
                    structured_output: None,
                    error: None,
                });
            }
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
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    let base = std::env::temp_dir().join(format!(
        "kura-engine-review-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo).unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.email", "test@kura.dev"][..],
        &["config", "user.name", "Kura Test"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }
    fs::write(repo.join("README.md"), "init\n").unwrap();
    for args in [&["add", "README.md"][..], &["commit", "-m", "Init"][..]] {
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
        review: crate::config::ReviewConfig::default(),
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
                    title: "Parent".into(),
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
                    title: "Add hello helper".into(),
                    description: "Add hi()".into(),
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

    let runner = ScriptedWorkerRunner {
        launched: Mutex::new(Vec::new()),
        events: Mutex::new(Vec::new()),
        worker_runs: Mutex::new(0),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    // 1) Start parent -> dispatches ENG-2 -> worker runs & completes cleanly
    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let sub = engine.state().issue_by_id(&sub_id).unwrap();
    assert_eq!(sub.status, IssueStatus::InReview);
    let summary = sub
        .review_summary
        .as_ref()
        .expect("review summary populated");
    assert_eq!(summary.commits_ahead, 1);
    assert_eq!(summary.files_changed, 1);
    assert_eq!(
        engine
            .state()
            .latest_worker_session_for_issue(&sub_id)
            .unwrap()
            .final_report
            .as_deref(),
        Some("Implemented run 1")
    );

    let diff = engine.get_issue_diff(&sub_id).unwrap();
    assert!(diff.unified_diff.contains("\"hi\""));
    assert!(!diff.github_pr_available);

    // 2) Creating PR on a repo without GitHub remote returns an actionable error
    let pr_err = engine
        .dispatch(Command::CreatePullRequest {
            issue_id: sub_id.clone(),
            draft: true,
        })
        .unwrap_err();
    assert!(format!("{pr_err:#}").contains("no GitHub remote"));

    // 3) Request changes -> resumes worker via --resume -> finishes with updated file
    engine
        .dispatch(Command::RequestChanges {
            issue_id: sub_id.clone(),
            feedback: "Return 'hello world' instead of 'hi'".into(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();
    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(
        engine
            .state()
            .latest_worker_session_for_issue(&sub_id)
            .unwrap()
            .final_report
            .as_deref(),
        Some("Implemented run 2")
    );

    let diff2 = engine.get_issue_diff(&sub_id).unwrap();
    assert!(diff2.unified_diff.contains("\"hello world\""));
    assert_eq!(diff2.commits.len(), 2);

    // 4) Approve locally -> merges into main, cleans up worktree, marks sub & parent Done
    let wt_before = diff2.worktree_path.clone().unwrap();
    engine
        .dispatch(Command::ApproveIssue {
            issue_id: sub_id.clone(),
        })
        .unwrap();

    assert_eq!(
        engine.state().issue_by_id(&sub_id).unwrap().status,
        IssueStatus::Done
    );
    assert_eq!(
        engine.state().issue_by_id(&parent_id).unwrap().status,
        IssueStatus::Done
    );
    assert!(repo.join("hello.rs").exists());
    assert!(
        fs::read_to_string(repo.join("hello.rs"))
            .unwrap()
            .contains("hello world")
    );
    assert!(!Path::new(&wt_before).exists());

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_conflicts_resumes_worker_and_unblocks_local_approve() {
    use std::process::Command as ProcessCommand;
    use std::sync::{Arc, Mutex};

    type RecordedLaunch = (SessionRole, Option<String>, Option<String>, String);

    struct ConflictResolvingRunner {
        prompts: Arc<Mutex<Vec<RecordedLaunch>>>,
        events: Mutex<Vec<RunnerEvent>>,
        worker_runs: Mutex<usize>,
    }

    impl AgentRunner for ConflictResolvingRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.prompts.lock().unwrap().push((
                spec.role,
                spec.resume_session_id.clone(),
                spec.effort.clone(),
                spec.prompt.clone(),
            ));
            let mut evs = self.events.lock().unwrap();
            match spec.role {
                SessionRole::ParentOrchestrator => {
                    let runs = *self.worker_runs.lock().unwrap();
                    let dispatch = if runs == 0 {
                        vec!["ENG-2".to_string()]
                    } else {
                        vec![]
                    };
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: String::new(),
                        structured_output: Some(serde_json::json!({
                            "summary": "Dispatch ENG-2",
                            "plan": ["Implement ENG-2"],
                            "decisions_to_record": [],
                            "dispatch_sub_keys": dispatch,
                            "all_done": false,
                            "attention_request": null
                        })),
                        error: None,
                    });
                }
                SessionRole::SubWorker => {
                    let mut runs = self.worker_runs.lock().unwrap();
                    *runs += 1;
                    let wt = Path::new(&spec.working_dir);
                    if *runs == 1 {
                        fs::write(wt.join("shared.txt"), "worker line\n").unwrap();
                        for args in [
                            &["add", "shared.txt"][..],
                            &["commit", "-m", "ENG-2: worker edit"][..],
                        ] {
                            let out = ProcessCommand::new("git")
                                .current_dir(wt)
                                .args(args)
                                .output()
                                .unwrap();
                            assert!(out.status.success());
                        }
                    } else {
                        // Worker resolves merge conflict with main and commits cleanly
                        let _ = ProcessCommand::new("git")
                            .current_dir(wt)
                            .args(["merge", "main"])
                            .output()
                            .unwrap();
                        fs::write(wt.join("shared.txt"), "main line\nworker line\n").unwrap();
                        for args in [
                            &["add", "shared.txt"][..],
                            &["commit", "-m", "Merge main and resolve shared.txt"][..],
                        ] {
                            let out = ProcessCommand::new("git")
                                .current_dir(wt)
                                .args(args)
                                .output()
                                .unwrap();
                            assert!(out.status.success());
                        }
                    }
                    evs.push(RunnerEvent::SessionBound {
                        session_id: spec.session_id.clone(),
                        external_session_id: "ext-worker-cf".into(),
                    });
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: "done".into(),
                        structured_output: None,
                        error: None,
                    });
                }
                SessionRole::Reviewer => {
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: String::new(),
                        structured_output: Some(serde_json::json!({
                            "verdict": "approve",
                            "summary": "LGTM",
                            "findings": [],
                            "feedback_for_worker": null
                        })),
                        error: None,
                    });
                }
                SessionRole::Supervisor | SessionRole::Knowledge | SessionRole::External => {}
            }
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
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    let base = std::env::temp_dir().join(format!(
        "kura-engine-conflict-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo).unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.email", "test@kura.dev"][..],
        &["config", "user.name", "Kura Test"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }
    fs::write(repo.join("shared.txt"), "initial\n").unwrap();
    for args in [&["add", "shared.txt"][..], &["commit", "-m", "Init"][..]] {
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
        claude: crate::config::ClaudeConfig {
            worker_effort: Some("high".into()),
            ..Default::default()
        },
        storage: crate::config::StorageConfig {
            worktree_root: wt_root.to_string_lossy().to_string(),
            ..Default::default()
        },
        review: crate::config::ReviewConfig::default(),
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
    let parent_id = IssueId("lin-parent-cf".into());
    let sub_id = IssueId("lin-sub-cf".into());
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
                    title: "Edit shared.txt".into(),
                    description: "Update shared.txt".into(),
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

    let prompts = Arc::new(Mutex::new(Vec::new()));
    let runner = ConflictResolvingRunner {
        prompts: prompts.clone(),
        events: Mutex::new(Vec::new()),
        worker_runs: Mutex::new(0),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    // 1) Start parent -> worker edits shared.txt -> InReview
    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();
    engine.dispatch(Command::Tick).unwrap();
    assert_eq!(
        engine.state().issue_by_id(&sub_id).unwrap().status,
        IssueStatus::InReview
    );

    // 2) Conflicting commit lands on main
    fs::write(repo.join("shared.txt"), "main line\n").unwrap();
    for args in [
        &["add", "shared.txt"][..],
        &["commit", "-m", "Main edit to shared.txt"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    // 3) Approve fails with clear conflict message and records conflict_files on issue
    let err = engine
        .dispatch(Command::ApproveIssue {
            issue_id: sub_id.clone(),
        })
        .unwrap_err();
    assert!(format!("{err:#}").contains("Merge conflict in shared.txt"));
    assert_eq!(
        engine
            .state()
            .issue_by_id(&sub_id)
            .unwrap()
            .review_summary
            .as_ref()
            .unwrap()
            .conflict_files,
        vec!["shared.txt".to_string()]
    );
    let diff_before = engine.get_issue_diff(&sub_id).unwrap();
    assert_eq!(diff_before.conflict_files, vec!["shared.txt".to_string()]);

    // 4) Request conflict resolution -> worker resumes with conflict prompt & resolves
    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let recorded = prompts.lock().unwrap();
    let worker_launches: Vec<_> = recorded
        .iter()
        .filter(|(role, _, _, _)| *role == SessionRole::SubWorker)
        .collect();
    assert_eq!(worker_launches.len(), 2);
    assert_eq!(worker_launches[0].2.as_deref(), Some("high"));
    let (_, resume_id, conflict_effort, conflict_prompt) = worker_launches[1];
    assert_eq!(resume_id.as_deref(), Some("ext-worker-cf"));
    assert_eq!(conflict_effort.as_deref(), Some("low"));
    assert!(conflict_prompt.contains("shared.txt"));
    assert!(conflict_prompt.contains("git merge main"));
    drop(recorded);

    let diff_after = engine.get_issue_diff(&sub_id).unwrap();
    assert!(diff_after.conflict_files.is_empty());

    // 5) Approve now succeeds cleanly and merges resolved content into main
    engine
        .dispatch(Command::ApproveIssue {
            issue_id: sub_id.clone(),
        })
        .unwrap();
    assert_eq!(
        engine.state().issue_by_id(&sub_id).unwrap().status,
        IssueStatus::Done
    );
    assert_eq!(
        fs::read_to_string(repo.join("shared.txt")).unwrap(),
        "main line\nworker line\n"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_conflicts_without_prior_session_forces_low_effort() {
    use std::process::Command as ProcessCommand;
    use std::sync::{Arc, Mutex};

    struct RecordingRunner {
        efforts: Arc<Mutex<Vec<Option<String>>>>,
    }

    impl AgentRunner for RecordingRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.efforts.lock().unwrap().push(spec.effort.clone());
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

    let base = std::env::temp_dir().join(format!(
        "kura-engine-conflict-fresh-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo).unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.email", "test@kura.dev"][..],
        &["config", "user.name", "Kura Test"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }
    fs::write(repo.join("shared.txt"), "initial\n").unwrap();
    for args in [&["add", "shared.txt"][..], &["commit", "-m", "Init"][..]] {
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
        claude: crate::config::ClaudeConfig {
            worker_effort: Some("high".into()),
            ..Default::default()
        },
        storage: crate::config::StorageConfig {
            worktree_root: wt_root.to_string_lossy().to_string(),
            ..Default::default()
        },
        review: crate::config::ReviewConfig::default(),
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
    let parent_id = IssueId("lin-parent-cf-fresh".into());
    let sub_id = IssueId("lin-sub-cf-fresh".into());
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: parent_id.clone(),
                    key: "ENG-10".into(),
                    title: "Parent".into(),
                    description: "Desc".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Parent,
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-10".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub_id.clone(),
                    key: "ENG-11".into(),
                    title: "Edit shared.txt".into(),
                    description: "Update shared.txt".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Sub {
                        parent_id: parent_id.clone(),
                    },
                    status: IssueStatus::InReview,
                    linear_url: "https://linear.app/test/ENG-11".into(),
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

    let efforts = Arc::new(Mutex::new(Vec::new()));
    let runner = RecordingRunner {
        efforts: efforts.clone(),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap();

    let recorded = efforts.lock().unwrap();
    assert_eq!(recorded.as_slice(), &[Some("low".to_string())]);

    let _ = fs::remove_dir_all(&base);
}

mod childless_parent {
    use super::*;
    use std::fs;
    use std::process::Command as ProcessCommand;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct SharedRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
        events: Arc<Mutex<Vec<RunnerEvent>>>,
        parent_output: Arc<Mutex<serde_json::Value>>,
    }
    impl AgentRunner for SharedRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.launched.lock().unwrap().push(spec.clone());
            if spec.one_shot {
                self.events.lock().unwrap().push(RunnerEvent::Finished {
                    session_id: spec.session_id.clone(),
                    success: true,
                    final_text: String::new(),
                    structured_output: Some(self.parent_output.lock().unwrap().clone()),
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

    fn decision(dispatch: &[&str], all_done: bool) -> serde_json::Value {
        serde_json::json!({
            "summary": "s",
            "plan": [],
            "decisions_to_record": ["Implement directly"],
            "dispatch_sub_keys": dispatch,
            "all_done": all_done,
            "attention_request": null
        })
    }

    fn setup(output: serde_json::Value) -> (KuraEngine, SharedRunner, IssueId, std::path::PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "kura-engine-childless-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        fs::create_dir_all(&repo).unwrap();
        fs::write(repo.join("README.md"), "hello\n").unwrap();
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
            storage: crate::config::StorageConfig {
                worktree_root: base.join("worktrees").to_string_lossy().to_string(),
                ..Default::default()
            },
            repos: vec![crate::config::RepoConfig {
                id: "repo-1".into(),
                name: "demo-repo".into(),
                path: repo.to_string_lossy().to_string(),
                default_branch: "HEAD".into(),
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
                    title: "Small task".into(),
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
        let runner = SharedRunner::default();
        *runner.parent_output.lock().unwrap() = output;
        let engine =
            KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner.clone())).unwrap();
        (engine, runner, parent_id, base)
    }

    #[test]
    fn parent_without_sub_issues_dispatches_worker_on_itself_and_completes() {
        let (mut engine, runner, parent_id, base) = setup(decision(&["ENG-1"], false));

        engine
            .dispatch(Command::StartParentIssue {
                issue_id: parent_id.clone(),
            })
            .unwrap();
        engine.dispatch(Command::Tick).unwrap();

        let parent_prompt = runner.launched.lock().unwrap()[0].prompt.clone();
        assert!(parent_prompt.contains("no sub-issues"));
        let worker = runner
            .launched
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.role == SessionRole::SubWorker)
            .cloned()
            .expect("worker launched on parent issue");
        assert_eq!(worker.issue_id, parent_id);
        assert!(worker.prompt.contains("Implement directly"));

        runner.events.lock().unwrap().push(RunnerEvent::Finished {
            session_id: worker.session_id.clone(),
            success: true,
            final_text: "done".into(),
            structured_output: None,
            error: None,
        });
        engine.dispatch(Command::Tick).unwrap();

        assert_eq!(
            engine.state().issue_by_id(&parent_id).unwrap().status,
            IssueStatus::InReview
        );
        assert_eq!(
            engine.state().parent_context(&parent_id).unwrap().state,
            ParentState::Completed
        );
        assert_eq!(runner.launched.lock().unwrap().len(), 2);

        engine
            .dispatch(Command::ApproveIssue {
                issue_id: parent_id.clone(),
            })
            .unwrap();
        assert_eq!(
            engine.state().issue_by_id(&parent_id).unwrap().status,
            IssueStatus::Done
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn refine_parent_issue_can_dispatch_self_via_dispatch_sub_keys_after_approval() {
        let (mut engine, runner, parent_id, base) = setup(decision(&["ENG-1"], false));

        // Keep parent in Ready while refining, then parent dispatches itself via dispatch_sub_keys.
        engine
            .dispatch(Command::RefineParentIssue {
                issue_id: parent_id.clone(),
            })
            .unwrap();
        assert_eq!(
            engine.state().issue_by_id(&parent_id).unwrap().status,
            IssueStatus::Ready
        );

        engine.dispatch(Command::Tick).unwrap();

        assert_eq!(
            engine.state().issue_by_id(&parent_id).unwrap().status,
            IssueStatus::InProgress
        );
        assert!(
            runner
                .launched
                .lock()
                .unwrap()
                .iter()
                .any(|s| s.role == SessionRole::SubWorker && s.issue_id == parent_id)
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn all_done_is_ignored_before_childless_parent_is_implemented() {
        let (mut engine, _runner, parent_id, base) = setup(decision(&[], true));

        engine
            .dispatch(Command::StartParentIssue {
                issue_id: parent_id.clone(),
            })
            .unwrap();
        engine.dispatch(Command::Tick).unwrap();

        assert_eq!(
            engine.state().issue_by_id(&parent_id).unwrap().status,
            IssueStatus::InProgress
        );
        assert_eq!(
            engine.state().parent_context(&parent_id).unwrap().state,
            ParentState::Sleeping
        );
        let _ = fs::remove_dir_all(&base);
    }
}

#[test]
fn parent_agent_drafts_pr_with_repo_conventions_in_english() {
    use std::fs;
    use std::process::Command as ProcessCommand;
    use std::sync::{Arc, Mutex};

    #[derive(Clone)]
    struct CaptureRunner {
        launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
        events: Arc<Mutex<Vec<RunnerEvent>>>,
    }
    impl AgentRunner for CaptureRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.launched.lock().unwrap().push(spec.clone());
            self.events.lock().unwrap().push(RunnerEvent::Finished {
                session_id: spec.session_id.clone(),
                success: true,
                final_text: String::new(),
                structured_output: Some(serde_json::json!({
                    "title": "feat(auth): add token refresh helper",
                    "body": "## Summary\n- Add `refresh_token()` helper\n\n## Test Plan\n- `cargo test`"
                })),
                error: None,
            });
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
        "kura-parent-pr-draft-test-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(repo.join(".github")).unwrap();
    for args in [
        &["init", "-b", "main"][..],
        &["config", "user.email", "test@kura.dev"][..],
        &["config", "user.name", "Kura Test"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }
    fs::write(
        repo.join(".github/pull_request_template.md"),
        "## Summary\n\n## Test Plan\n",
    )
    .unwrap();
    fs::write(repo.join("CLAUDE.md"), "Follow Conventional Commits.\n").unwrap();
    for args in [
        &["add", "-A"][..],
        &["commit", "-m", "chore: initial repo setup"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    let (wt, branch) = ensure_worktree(&repo, "main", &wt_root, "demo-repo", "ENG-2").unwrap();
    fs::write(
        wt.join("auth.rs"),
        "pub fn refresh_token() -> bool { true }\n",
    )
    .unwrap();
    ensure_worktree_committed(&wt, "ENG-2", "トークン更新ヘルパーを追加").unwrap();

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
    let sub_id = IssueId("lin-sub-2".into());
    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: parent_id.clone(),
                    key: "ENG-1".into(),
                    title: "認証改善".into(),
                    description: "親タスク".into(),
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
                    id: sub_id.clone(),
                    key: "ENG-2".into(),
                    title: "トークン更新ヘルパーを追加".into(),
                    description: "auth.rs に refresh_token を追加する".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Sub {
                        parent_id: parent_id.clone(),
                    },
                    status: IssueStatus::InReview,
                    linear_url: "https://linear.app/test/ENG-2".into(),
                    branch_name: Some(branch.clone()),
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
            ],
            parent_contexts: vec![ParentContext {
                issue_id: parent_id.clone(),
                state: ParentState::Sleeping,
                summary: "Auth overhaul in progress".into(),
                plan: vec![],
                decisions: vec!["Use stateless JWT refresh".into()],
                messages: vec![],
                wake_count: 1,
                total_tokens: 0,
                last_woke_reason: None,
                last_woke_at: None,
                awake_ticks_remaining: 0,
            }],
            ..Default::default()
        })
        .unwrap();

    let launched = Arc::new(Mutex::new(Vec::new()));
    let runner = CaptureRunner {
        launched: Arc::clone(&launched),
        events: Arc::new(Mutex::new(Vec::new())),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    let issue_snap = engine.state().issue_by_id(&sub_id).unwrap().clone();
    let repo_snap = engine
        .state()
        .repo_by_id(&RepoId("repo-1".into()))
        .unwrap()
        .clone();

    engine
        .launch_parent_pr_draft(&issue_snap, &repo_snap, &wt, &branch, true)
        .unwrap();

    // Rejects duplicate concurrent PR draft for the same issue
    assert!(
        engine
            .launch_parent_pr_draft(&issue_snap, &repo_snap, &wt, &branch, true)
            .is_err()
    );

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0].role, SessionRole::ParentOrchestrator);
    assert!(specs[0].one_shot);
    assert_eq!(specs[0].json_schema.as_deref(), Some(PR_DRAFT_SCHEMA));
    assert!(specs[0].prompt.contains("## Test Plan"));
    assert!(specs[0].prompt.contains("Follow Conventional Commits."));
    assert!(specs[0].prompt.contains("Use stateless JWT refresh"));
    assert!(specs[0].prompt.contains("pub fn refresh_token()"));
    assert!(!specs[0].prompt.contains("English by default"));
    assert!(specs[0].prompt.contains("same language"));
    drop(specs);

    // Recent merged PRs are shown so the draft matches their language and structure
    let parent_snap = engine.state().issue_by_id(&parent_id).unwrap().clone();
    let ctx_with_prs = PrDraftContext {
        base_branch: "main".into(),
        commits_ahead: 1,
        recent_prs: vec![(
            "SIX-21: Rexの通知プロトコルに対応する".into(),
            "## 概要\n- 通知を送る".into(),
        )],
        ..Default::default()
    };
    let prompt = engine.build_parent_pr_prompt(&issue_snap, &parent_snap.id, &ctx_with_prs, true);
    assert!(prompt.contains("Recent merged Pull Requests"));
    assert!(prompt.contains("SIX-21: Rexの通知プロトコルに対応する"));
    assert!(prompt.contains("## 概要"));

    // Drain parent-pr Finished event -> parses PR draft and logs drafted title
    engine.dispatch(Command::Tick).unwrap();
    let pr_sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.id.0.starts_with("parent-pr-"))
        .expect("parent-pr session recorded");
    assert_eq!(pr_sess.status, SessionStatus::Completed);
    assert!(
        pr_sess
            .logs
            .iter()
            .any(|l| l.message.contains("feat(auth): add token refresh helper"))
    );
    // Does not disturb parent orchestration state
    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::Sleeping
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn auto_review_triggers_on_in_review_and_auto_fixes_until_approved() {
    use std::process::Command as ProcessCommand;
    use std::sync::{Arc, Mutex};

    let ts = Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let base = std::env::temp_dir().join(format!("kura-review-agent-flow-{ts}"));
    let repo_dir = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::create_dir_all(&wt_root).unwrap();

    let git = |dir: &Path, args: &[&str]| {
        let out = ProcessCommand::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&repo_dir, &["init", "-b", "main"]);
    git(&repo_dir, &["config", "user.email", "test@example.com"]);
    git(&repo_dir, &["config", "user.name", "Test"]);
    fs::write(repo_dir.join("lib.rs"), "pub fn val() -> i32 { 0 }\n").unwrap();
    git(&repo_dir, &["add", "."]);
    git(&repo_dir, &["commit", "-m", "initial"]);

    let launched_specs: Arc<Mutex<Vec<AgentLaunchSpec>>> = Arc::new(Mutex::new(Vec::new()));

    struct ReviewFlowRunner {
        specs: Arc<Mutex<Vec<AgentLaunchSpec>>>,
        events: Mutex<Vec<RunnerEvent>>,
        worker_runs: Mutex<u32>,
        review_runs: Mutex<u32>,
    }
    impl AgentRunner for ReviewFlowRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            self.specs.lock().unwrap().push(spec.clone());
            let mut evs = self.events.lock().unwrap();
            match spec.role {
                SessionRole::ParentOrchestrator => {
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: String::new(),
                        structured_output: Some(serde_json::json!({
                            "summary": "Dispatching sub-issue",
                            "plan": ["Implement ENG-2"],
                            "decisions_to_record": [],
                            "dispatch_sub_keys": ["ENG-2"],
                            "all_done": false,
                            "reply": null,
                            "attention_request": null
                        })),
                        error: None,
                    });
                }
                SessionRole::SubWorker => {
                    let mut runs = self.worker_runs.lock().unwrap();
                    *runs += 1;
                    let wt = Path::new(&spec.working_dir);
                    if *runs == 1 {
                        fs::write(wt.join("lib.rs"), "pub fn val() -> i32 { 41 }\n").unwrap();
                    } else {
                        fs::write(wt.join("lib.rs"), "pub fn val() -> i32 { 42 }\n").unwrap();
                    }
                    evs.push(RunnerEvent::SessionBound {
                        session_id: spec.session_id.clone(),
                        external_session_id: "ext-worker-rv".into(),
                    });
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: format!("Worker round {} done", *runs),
                        structured_output: None,
                        error: None,
                    });
                }
                SessionRole::Reviewer => {
                    let mut r = self.review_runs.lock().unwrap();
                    *r += 1;
                    let output = if *r == 1 {
                        serde_json::json!({
                            "verdict": "request_changes",
                            "summary": "val() returns 41 instead of 42.",
                            "findings": [{
                                "severity": "critical",
                                "file": "lib.rs",
                                "message": "Return 42 instead of 41"
                            }],
                            "feedback_for_worker": "Change val() in lib.rs to return 42."
                        })
                    } else {
                        serde_json::json!({
                            "verdict": "approve",
                            "summary": "val() now returns 42 as requested.",
                            "findings": [],
                            "feedback_for_worker": null
                        })
                    };
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: String::new(),
                        structured_output: Some(output),
                        error: None,
                    });
                }
                SessionRole::Supervisor | SessionRole::Knowledge | SessionRole::External => {}
            }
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
            std::mem::take(&mut *self.events.lock().unwrap())
        }
    }

    let mut cfg = KuraConfig {
        linear: crate::config::LinearConfig {
            api_key: None,
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            label: None,
            assignee: vec![],
            sync_interval_secs: 0,
            workspaces: Default::default(),
            ..Default::default()
        },
        claude: crate::config::ClaudeConfig {
            review_model: Some("sonnet".into()),
            review_effort: Some("medium".into()),
            ..Default::default()
        },
        storage: crate::config::StorageConfig {
            db_path: ":memory:".into(),
            worktree_root: wt_root.to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        review: crate::config::ReviewConfig {
            mode: ReviewMode::Local,
            auto_review: true,
            max_auto_fix_rounds: 2,
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "r1".into(),
            name: "repo".into(),
            path: repo_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
            linear_workspace: None,
            linear_label: None,
            review_mode: Some(ReviewMode::Local),
            ..Default::default()
        }],
        ..Default::default()
    };
    cfg.claude.worker_model = "opus".into();

    let store = SqliteStore::open_in_memory().unwrap();
    let initial = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![
            Issue {
                id: IssueId("p1".into()),
                key: "ENG-1".into(),
                title: "Parent".into(),
                description: String::new(),
                repo_id: RepoId("r1".into()),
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
                id: IssueId("s1".into()),
                key: "ENG-2".into(),
                title: "Return 42".into(),
                description: "Make val() return 42".into(),
                repo_id: RepoId("r1".into()),
                kind: IssueKind::Sub {
                    parent_id: IssueId("p1".into()),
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
        parent_contexts: vec![ParentContext {
            issue_id: IssueId("p1".into()),
            state: ParentState::Idle,
            summary: String::new(),
            plan: vec![],
            decisions: vec![],
            messages: vec![],
            wake_count: 0,
            total_tokens: 0,
            last_woke_reason: None,
            last_woke_at: None,
            awake_ticks_remaining: 0,
        }],
        ..Default::default()
    };
    let mut store = store;
    store.save(&initial).unwrap();

    let runner = ReviewFlowRunner {
        specs: Arc::clone(&launched_specs),
        events: Mutex::new(Vec::new()),
        worker_runs: Mutex::new(0),
        review_runs: Mutex::new(0),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    // Start parent -> dispatches worker -> worker finishes -> review round 1 requests changes
    // -> worker resumes & finishes -> review round 2 approves -> stays InReview for human
    engine
        .dispatch(Command::StartParentIssue {
            issue_id: IssueId("p1".into()),
        })
        .unwrap();
    for _ in 0..8 {
        engine.dispatch(Command::Tick).unwrap();
    }

    let sub = engine.state().issue_by_id(&IssueId("s1".into())).unwrap();
    assert_eq!(sub.status, IssueStatus::InReview);
    let review = sub.agent_review.as_ref().expect("agent_review recorded");
    assert_eq!(review.verdict, ReviewVerdict::Approved);
    assert_eq!(review.round, 2);
    assert!(!review.auto_fix_dispatched);
    assert!(!review.auto_fix_limit_reached);

    let specs = launched_specs.lock().unwrap();
    let review_specs: Vec<_> = specs
        .iter()
        .filter(|s| s.role == SessionRole::Reviewer)
        .collect();
    assert_eq!(review_specs.len(), 2);
    assert!(review_specs[0].one_shot);
    assert_eq!(review_specs[0].model, "sonnet");
    assert_eq!(review_specs[0].effort.as_deref(), Some("medium"));
    assert_eq!(
        review_specs[0].builtin_tools.as_deref(),
        Some("Read,Grep,Glob")
    );
    assert!(review_specs[0].json_schema.is_some());
    // Round 2 prompt includes previous round 1 findings
    assert!(review_specs[1].prompt.contains("Return 42 instead of 41"));

    let worker_specs: Vec<_> = specs
        .iter()
        .filter(|s| s.role == SessionRole::SubWorker)
        .collect();
    assert_eq!(worker_specs.len(), 2);
    assert_eq!(
        worker_specs[1].resume_session_id.as_deref(),
        Some("ext-worker-rv")
    );
    assert!(
        worker_specs[1]
            .prompt
            .contains("Change val() in lib.rs to return 42.")
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn auto_review_stops_at_max_auto_fix_rounds_and_waits_for_human() {
    use std::process::Command as ProcessCommand;
    use std::sync::Mutex;

    let ts = Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let base = std::env::temp_dir().join(format!("kura-review-limit-{ts}"));
    let repo_dir = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::create_dir_all(&wt_root).unwrap();

    let git = |dir: &Path, args: &[&str]| {
        let out = ProcessCommand::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    };
    git(&repo_dir, &["init", "-b", "main"]);
    git(&repo_dir, &["config", "user.email", "test@example.com"]);
    git(&repo_dir, &["config", "user.name", "Test"]);
    fs::write(repo_dir.join("lib.rs"), "pub fn x() -> i32 { 0 }\n").unwrap();
    git(&repo_dir, &["add", "."]);
    git(&repo_dir, &["commit", "-m", "initial"]);

    struct AlwaysRejectRunner {
        events: Mutex<Vec<RunnerEvent>>,
        worker_runs: Mutex<u32>,
        review_runs: Mutex<u32>,
    }
    impl AgentRunner for AlwaysRejectRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            let mut evs = self.events.lock().unwrap();
            match spec.role {
                SessionRole::ParentOrchestrator => {
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: String::new(),
                        structured_output: Some(serde_json::json!({
                            "summary": "go",
                            "plan": [],
                            "decisions_to_record": [],
                            "dispatch_sub_keys": ["ENG-2"],
                            "all_done": false,
                            "reply": null,
                            "attention_request": null
                        })),
                        error: None,
                    });
                }
                SessionRole::SubWorker => {
                    let mut runs = self.worker_runs.lock().unwrap();
                    *runs += 1;
                    let wt = Path::new(&spec.working_dir);
                    fs::write(
                        wt.join("lib.rs"),
                        format!("pub fn x() -> i32 {{ {} }}\n", *runs),
                    )
                    .unwrap();
                    evs.push(RunnerEvent::SessionBound {
                        session_id: spec.session_id.clone(),
                        external_session_id: "ext-w-lim".into(),
                    });
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: "done".into(),
                        structured_output: None,
                        error: None,
                    });
                }
                SessionRole::Reviewer => {
                    let mut r = self.review_runs.lock().unwrap();
                    *r += 1;
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: String::new(),
                        structured_output: Some(serde_json::json!({
                            "verdict": "request_changes",
                            "summary": format!("Still broken (round {})", *r),
                            "findings": [{
                                "severity": "warning",
                                "file": "lib.rs",
                                "message": "Fix x()"
                            }],
                            "feedback_for_worker": "Fix x()"
                        })),
                        error: None,
                    });
                }
                SessionRole::Supervisor | SessionRole::Knowledge | SessionRole::External => {}
            }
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
        storage: crate::config::StorageConfig {
            db_path: ":memory:".into(),
            worktree_root: wt_root.to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        review: crate::config::ReviewConfig {
            mode: ReviewMode::Local,
            auto_review: true,
            max_auto_fix_rounds: 1,
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "r1".into(),
            name: "repo".into(),
            path: repo_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
            linear_workspace: None,
            linear_label: None,
            review_mode: Some(ReviewMode::Local),
            ..Default::default()
        }],
        ..Default::default()
    };

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: IssueId("p1".into()),
                    key: "ENG-1".into(),
                    title: "Parent".into(),
                    description: String::new(),
                    repo_id: RepoId("r1".into()),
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
                    id: IssueId("s1".into()),
                    key: "ENG-2".into(),
                    title: "Sub".into(),
                    description: String::new(),
                    repo_id: RepoId("r1".into()),
                    kind: IssueKind::Sub {
                        parent_id: IssueId("p1".into()),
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
            parent_contexts: vec![ParentContext {
                issue_id: IssueId("p1".into()),
                state: ParentState::Idle,
                summary: String::new(),
                plan: vec![],
                decisions: vec![],
                messages: vec![],
                wake_count: 0,
                total_tokens: 0,
                last_woke_reason: None,
                last_woke_at: None,
                awake_ticks_remaining: 0,
            }],
            ..Default::default()
        })
        .unwrap();

    let runner = AlwaysRejectRunner {
        events: Mutex::new(Vec::new()),
        worker_runs: Mutex::new(0),
        review_runs: Mutex::new(0),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    engine
        .dispatch(Command::StartParentIssue {
            issue_id: IssueId("p1".into()),
        })
        .unwrap();
    for _ in 0..10 {
        engine.dispatch(Command::Tick).unwrap();
    }

    let sub = engine.state().issue_by_id(&IssueId("s1".into())).unwrap();
    assert_eq!(sub.status, IssueStatus::InReview);
    let review = sub.agent_review.as_ref().expect("agent_review recorded");
    assert_eq!(review.verdict, ReviewVerdict::ChangesRequested);
    assert_eq!(review.round, 2);
    assert!(!review.auto_fix_dispatched);
    assert!(review.auto_fix_limit_reached);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn auto_review_disabled_skips_auto_launch_and_manual_run_review_works() {
    use std::process::Command as ProcessCommand;
    use std::sync::{Arc, Mutex};

    let ts = Utc::now().timestamp_nanos_opt().unwrap_or(0);
    let base = std::env::temp_dir().join(format!("kura-review-manual-{ts}"));
    let repo_dir = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo_dir).unwrap();
    fs::create_dir_all(&wt_root).unwrap();

    let git = |dir: &Path, args: &[&str]| {
        let out = ProcessCommand::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    };
    git(&repo_dir, &["init", "-b", "main"]);
    git(&repo_dir, &["config", "user.email", "test@example.com"]);
    git(&repo_dir, &["config", "user.name", "Test"]);
    fs::write(repo_dir.join("lib.rs"), "pub fn y() {}\n").unwrap();
    git(&repo_dir, &["add", "."]);
    git(&repo_dir, &["commit", "-m", "initial"]);

    let review_launches = Arc::new(Mutex::new(0u32));

    struct ManualReviewRunner {
        review_launches: Arc<Mutex<u32>>,
        events: Mutex<Vec<RunnerEvent>>,
    }
    impl AgentRunner for ManualReviewRunner {
        fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            let mut evs = self.events.lock().unwrap();
            match spec.role {
                SessionRole::ParentOrchestrator => {
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: String::new(),
                        structured_output: Some(serde_json::json!({
                            "summary": "go",
                            "plan": [],
                            "decisions_to_record": [],
                            "dispatch_sub_keys": ["ENG-2"],
                            "all_done": false,
                            "reply": null,
                            "attention_request": null
                        })),
                        error: None,
                    });
                }
                SessionRole::SubWorker => {
                    let wt = Path::new(&spec.working_dir);
                    fs::write(wt.join("lib.rs"), "pub fn y() -> bool { true }\n").unwrap();
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: "done".into(),
                        structured_output: None,
                        error: None,
                    });
                }
                SessionRole::Reviewer => {
                    *self.review_launches.lock().unwrap() += 1;
                    evs.push(RunnerEvent::Finished {
                        session_id: spec.session_id.clone(),
                        success: true,
                        final_text: String::new(),
                        structured_output: Some(serde_json::json!({
                            "verdict": "approve",
                            "summary": "Looks good",
                            "findings": [],
                            "feedback_for_worker": null
                        })),
                        error: None,
                    });
                }
                SessionRole::Supervisor | SessionRole::Knowledge | SessionRole::External => {}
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
        storage: crate::config::StorageConfig {
            db_path: ":memory:".into(),
            worktree_root: wt_root.to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        review: crate::config::ReviewConfig {
            mode: ReviewMode::Local,
            auto_review: false,
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "r1".into(),
            name: "repo".into(),
            path: repo_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
            linear_workspace: None,
            linear_label: None,
            review_mode: Some(ReviewMode::Local),
            ..Default::default()
        }],
        ..Default::default()
    };

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: IssueId("p1".into()),
                    key: "ENG-1".into(),
                    title: "Parent".into(),
                    description: String::new(),
                    repo_id: RepoId("r1".into()),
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
                    id: IssueId("s1".into()),
                    key: "ENG-2".into(),
                    title: "Sub".into(),
                    description: String::new(),
                    repo_id: RepoId("r1".into()),
                    kind: IssueKind::Sub {
                        parent_id: IssueId("p1".into()),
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
            parent_contexts: vec![ParentContext {
                issue_id: IssueId("p1".into()),
                state: ParentState::Idle,
                summary: String::new(),
                plan: vec![],
                decisions: vec![],
                messages: vec![],
                wake_count: 0,
                total_tokens: 0,
                last_woke_reason: None,
                last_woke_at: None,
                awake_ticks_remaining: 0,
            }],
            ..Default::default()
        })
        .unwrap();

    let runner = ManualReviewRunner {
        review_launches: Arc::clone(&review_launches),
        events: Mutex::new(Vec::new()),
    };
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    engine
        .dispatch(Command::StartParentIssue {
            issue_id: IssueId("p1".into()),
        })
        .unwrap();
    for _ in 0..4 {
        engine.dispatch(Command::Tick).unwrap();
    }
    assert_eq!(*review_launches.lock().unwrap(), 0);
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("s1".into()))
            .unwrap()
            .status,
        IssueStatus::InReview
    );

    // Manual RunReview launches the reviewer and records Approved
    engine
        .dispatch(Command::RunReview {
            issue_id: IssueId("s1".into()),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();
    assert_eq!(*review_launches.lock().unwrap(), 1);
    let review = engine
        .state()
        .issue_by_id(&IssueId("s1".into()))
        .unwrap()
        .agent_review
        .as_ref()
        .expect("manual review recorded");
    assert_eq!(review.verdict, ReviewVerdict::Approved);
    assert_eq!(review.round, 1);

    let _ = fs::remove_dir_all(&base);
}
