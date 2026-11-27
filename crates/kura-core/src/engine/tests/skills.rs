use super::*;
use crate::config::SkillsConfig;
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

fn temp_skills_engine_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kura-engine-skills-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn init_git_repo(base: &Path, name: &str) -> PathBuf {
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

fn make_issue(id: &str, key: &str, repo_id: &str, kind: IssueKind, status: IssueStatus) -> Issue {
    Issue {
        id: IssueId(id.into()),
        key: key.into(),
        title: format!("{key} title"),
        description: format!("{key} description"),
        repo_id: RepoId(repo_id.into()),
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

#[test]
fn parent_and_planner_wakes_resolve_role_skills_and_announce_repo_skills() {
    let base = temp_skills_engine_dir("parent-planner");
    let repo_dir = init_git_repo(&base, "repo");

    let cfg = KuraConfig {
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
            linear_team: "ENG".into(),
            skills: SkillsConfig {
                parent: Some("/repo-orchestrate".into()),
                planner: Some("repo-plan".into()),
                worker: Some("repo-dev".into()),
                review: Some("repo-review".into()),
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };

    let parent_id = IssueId("p-1".into());
    let initial = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![make_issue(
            "p-1",
            "ENG-1",
            "r1",
            IssueKind::Parent,
            IssueStatus::Ready,
        )],
        ..Default::default()
    };

    let launched = Arc::new(Mutex::new(Vec::new()));
    let mut engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(InMemoryStore::new(initial)),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    engine
        .launch_live_parent_session(&parent_id, "routine", ParentWakeMode::Standard)
        .unwrap();
    engine
        .launch_live_parent_session(&parent_id, "auto plan", ParentWakeMode::AutoPlan)
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 2);

    assert_eq!(specs[0].skill.as_deref(), Some("repo-orchestrate"));
    assert!(
        specs[0]
            .append_system_prompt
            .as_deref()
            .unwrap()
            .contains("`/repo-orchestrate`")
    );
    assert!(specs[0].prompt.contains("Configured Repository Skills"));
    assert!(specs[0].prompt.contains("- worker: `repo-dev`"));

    assert_eq!(specs[1].skill.as_deref(), Some("repo-plan"));
    assert!(
        specs[1]
            .append_system_prompt
            .as_deref()
            .unwrap()
            .contains("`/repo-plan`")
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn worker_and_conflict_launches_use_their_own_role_skills() {
    let base = temp_skills_engine_dir("worker-conflict");
    let repo_dir = init_git_repo(&base, "repo");

    let cfg = KuraConfig {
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
            linear_team: "ENG".into(),
            skills: SkillsConfig {
                worker: Some("repo-dev".into()),
                conflict: Some("repo-merge-fix".into()),
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };

    let sub_id = IssueId("s-1".into());
    let initial = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![
            make_issue(
                "p-1",
                "ENG-1",
                "r1",
                IssueKind::Parent,
                IssueStatus::InProgress,
            ),
            make_issue(
                "s-1",
                "ENG-2",
                "r1",
                IssueKind::Sub {
                    parent_id: IssueId("p-1".into()),
                },
                IssueStatus::InProgress,
            ),
        ],
        ..Default::default()
    };

    let launched = Arc::new(Mutex::new(Vec::new()));
    let mut engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(InMemoryStore::new(initial)),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    engine.launch_live_worker_session(&sub_id, None).unwrap();
    engine
        .launch_live_worker_session(
            &sub_id,
            Some(WorkerResumePrompt::ResolveConflictsFresh {
                reuse_session_id: None,
                base_ref: "main".into(),
                conflict_files: vec!["README.md".into()],
                has_pr: false,
                operator_note: None,
            }),
        )
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[0].skill.as_deref(), Some("repo-dev"));
    assert!(
        specs[0]
            .append_system_prompt
            .as_deref()
            .unwrap()
            .contains("`/repo-dev`")
    );
    assert_eq!(specs[1].skill.as_deref(), Some("repo-merge-fix"));
    assert!(
        specs[1]
            .append_system_prompt
            .as_deref()
            .unwrap()
            .contains("`/repo-merge-fix`")
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn review_and_pr_draft_launches_apply_role_skills_and_repo_auto_review_override() {
    let base = temp_skills_engine_dir("review-pr-draft");
    let repo_dir = init_git_repo(&base, "repo");

    let cfg = KuraConfig {
        linear: crate::config::LinearConfig {
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        review: crate::config::ReviewConfig {
            auto_review: true,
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
            linear_team: "ENG".into(),
            auto_review: Some(false),
            skills: SkillsConfig {
                worker: Some("repo-dev".into()),
                review: Some("repo-review".into()),
                pr_draft: Some("repo-pr-draft".into()),
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };

    let sub_id = IssueId("s-1".into());
    let initial = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![
            make_issue(
                "p-1",
                "ENG-1",
                "r1",
                IssueKind::Parent,
                IssueStatus::InProgress,
            ),
            make_issue(
                "s-1",
                "ENG-2",
                "r1",
                IssueKind::Sub {
                    parent_id: IssueId("p-1".into()),
                },
                IssueStatus::InProgress,
            ),
        ],
        ..Default::default()
    };

    let launched = Arc::new(Mutex::new(Vec::new()));
    let mut engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(InMemoryStore::new(initial)),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    // Launch worker to create worktree, then commit a change inside it
    engine.launch_live_worker_session(&sub_id, None).unwrap();
    let wt_path = PathBuf::from(
        engine
            .state()
            .latest_worker_session_for_issue(&sub_id)
            .unwrap()
            .worktree_path
            .as_ref()
            .unwrap(),
    );
    fs::write(wt_path.join("feature.txt"), "hello\n").unwrap();
    for args in [
        &["add", "feature.txt"][..],
        &["commit", "-m", "feat: add feature"][..],
    ] {
        let out = ProcessCommand::new("git")
            .args(args)
            .current_dir(&wt_path)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?} failed");
    }

    // Complete worker: repo auto_review = false must suppress automatic review launch
    let worker_sid = engine
        .state()
        .latest_worker_session_for_issue(&sub_id)
        .unwrap()
        .id
        .clone();
    engine.handle_live_worker_finished(
        &worker_sid,
        &sub_id,
        &RepoId("r1".into()),
        true,
        "Done",
        None,
    );
    assert!(
        !engine.state().has_running_review(&sub_id),
        "per-repo auto_review = false must override global auto_review = true"
    );

    // Manual review launch uses `skills.review`
    engine.launch_live_review_session(&sub_id).unwrap();

    // PR draft launch uses `skills.pr_draft` and enables Skill tool
    let issue_snap = engine.state().issue_by_id(&sub_id).unwrap().clone();
    let repo_snap = engine
        .state()
        .repo_by_id(&RepoId("r1".into()))
        .unwrap()
        .clone();
    engine
        .launch_parent_pr_draft(&issue_snap, &repo_snap, &wt_path, "kura/eng-2", true)
        .unwrap();

    let specs = launched.lock().unwrap();
    let review_spec = specs
        .iter()
        .find(|s| s.role == SessionRole::Reviewer)
        .expect("review launch");
    assert_eq!(review_spec.skill.as_deref(), Some("repo-review"));
    assert!(
        review_spec
            .append_system_prompt
            .as_deref()
            .unwrap()
            .contains("`/repo-review`")
    );

    let pr_draft_spec = specs
        .iter()
        .find(|s| s.json_schema.as_deref() == Some(PR_DRAFT_SCHEMA))
        .expect("pr draft launch");
    assert_eq!(pr_draft_spec.skill.as_deref(), Some("repo-pr-draft"));
    assert_eq!(
        pr_draft_spec.builtin_tools.as_deref(),
        Some("Read,Grep,Glob,Skill")
    );
    assert!(pr_draft_spec.allowed_tools.iter().any(|t| t == "Skill"));

    let _ = fs::remove_dir_all(&base);
}
