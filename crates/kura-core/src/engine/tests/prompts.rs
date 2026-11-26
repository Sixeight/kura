use super::*;
use crate::config::PromptsConfig;
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

fn temp_prompt_engine_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kura-engine-prompts-{name}-{}",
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
fn parent_wake_modes_append_custom_prompt_to_builtin_system_prompt() {
    let base = temp_prompt_engine_dir("parent-modes");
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
        prompts: PromptsConfig {
            parent: Some("Always prefer minimal vertical slices.".into()),
            ..Default::default()
        },
        repos: vec![RepoConfig {
            id: "r1".into(),
            name: "repo".into(),
            path: repo_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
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

    for mode in [
        ParentWakeMode::Standard,
        ParentWakeMode::AutoPlan,
        ParentWakeMode::ForcePlan,
        ParentWakeMode::RefineSpec,
    ] {
        engine
            .launch_live_parent_session(&parent_id, "test wake", mode)
            .unwrap();
    }

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 4);
    for spec in specs.iter() {
        let sys = spec.append_system_prompt.as_deref().unwrap();
        assert!(sys.contains("stateless Parent Orchestrator"));
        assert!(
            sys.ends_with("\n\nAdditional Instructions:\nAlways prefer minimal vertical slices.")
        );
    }

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn worker_launch_respects_global_repo_override_and_empty_disable() {
    let base = temp_prompt_engine_dir("worker-precedence");
    let repo_override = init_git_repo(&base, "repo-override");
    let repo_fallback = init_git_repo(&base, "repo-fallback");
    let repo_disabled = init_git_repo(&base, "repo-disabled");

    let cfg = KuraConfig {
        linear: crate::config::LinearConfig {
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        max_concurrent_workers: Some(5),
        storage: crate::config::StorageConfig {
            db_path: base.join("kura.db").to_string_lossy().to_string(),
            worktree_root: base.join("wt").to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        prompts: PromptsConfig {
            worker: Some("Global worker rule".into()),
            ..Default::default()
        },
        repos: vec![
            RepoConfig {
                id: "override".into(),
                name: "repo-override".into(),
                path: repo_override.to_string_lossy().to_string(),
                default_branch: "main".into(),
                linear_team: "ENG".into(),
                prompts: PromptsConfig {
                    worker: Some("Repo override worker rule".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
            RepoConfig {
                id: "fallback".into(),
                name: "repo-fallback".into(),
                path: repo_fallback.to_string_lossy().to_string(),
                default_branch: "main".into(),
                linear_team: "ENG".into(),
                ..Default::default()
            },
            RepoConfig {
                id: "disabled".into(),
                name: "repo-disabled".into(),
                path: repo_disabled.to_string_lossy().to_string(),
                default_branch: "main".into(),
                linear_team: "ENG".into(),
                prompts: PromptsConfig {
                    worker: Some("".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let initial = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![
            make_issue(
                "s-ov",
                "ENG-11",
                "override",
                IssueKind::Parent,
                IssueStatus::InProgress,
            ),
            make_issue(
                "s-fb",
                "ENG-12",
                "fallback",
                IssueKind::Parent,
                IssueStatus::InProgress,
            ),
            make_issue(
                "s-dis",
                "ENG-13",
                "disabled",
                IssueKind::Parent,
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

    engine
        .launch_live_worker_session(&IssueId("s-ov".into()), None)
        .unwrap();
    engine
        .launch_live_worker_session(&IssueId("s-fb".into()), None)
        .unwrap();
    engine
        .launch_live_worker_session(&IssueId("s-dis".into()), None)
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 3);

    let ov_sys = specs[0].append_system_prompt.as_deref().unwrap();
    assert!(ov_sys.contains("kura Sub-Issue Worker"));
    assert!(ov_sys.ends_with("\n\nAdditional Instructions:\nRepo override worker rule"));
    assert!(!ov_sys.contains("Global worker rule"));

    let fb_sys = specs[1].append_system_prompt.as_deref().unwrap();
    assert!(fb_sys.contains("kura Sub-Issue Worker"));
    assert!(fb_sys.ends_with("\n\nAdditional Instructions:\nGlobal worker rule"));

    let dis_sys = specs[2].append_system_prompt.as_deref().unwrap();
    assert!(dis_sys.contains("kura Sub-Issue Worker"));
    assert!(!dis_sys.contains("Additional Instructions:"));
    assert!(!dis_sys.contains("Global worker rule"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn prompt_files_and_config_hot_reload_apply_on_next_session_launch() {
    let base = temp_prompt_engine_dir("hot-reload");
    let config_dir = base.join("config");
    fs::create_dir_all(&config_dir).unwrap();
    let repo_dir = init_git_repo(&base, "repo");
    fs::create_dir_all(repo_dir.join(".kura")).unwrap();

    let parent_file = config_dir.join("parent.md");
    let worker_file = repo_dir.join(".kura/worker.md");
    fs::write(&parent_file, "Parent prompt v1").unwrap();
    fs::write(&worker_file, "Worker prompt v1").unwrap();

    let config_path = config_dir.join("config.toml");
    let make_raw = |inline_worker: &str| {
        format!(
            r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[storage]
db_path = "{}"
worktree_root = "{}"
socket_path = "{}"
daemon_log_path = "{}"

[prompts]
parent_file = "parent.md"

[[repos]]
id = "r1"
name = "repo"
path = "{}"
default_branch = "main"
linear_team = "ENG"

[repos.prompts]
worker_file = ".kura/worker.md"
worker = "{inline_worker}"
"#,
            base.join("kura.db").display(),
            base.join("wt").display(),
            base.join("kura.sock").display(),
            base.join("daemon.log").display(),
            repo_dir.display(),
        )
    };

    let raw_v1 = make_raw("Inline v1");
    fs::write(&config_path, &raw_v1).unwrap();
    let cfg_v1: KuraConfig = toml::from_str(&raw_v1).unwrap();

    let initial = StateSnapshot {
        repos: cfg_v1.repositories(),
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
    let mut engine = KuraEngine::live_with_backends_and_config_path(
        cfg_v1,
        Some((config_path.clone(), raw_v1)),
        Box::new(InMemoryStore::new(initial)),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    // First launch picks up v1 files and inline
    engine
        .launch_live_parent_session(&IssueId("p-1".into()), "wake 1", ParentWakeMode::Standard)
        .unwrap();
    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();

    // Edit prompt files and config.toml, then trigger hot reload via Tick (checked every 4 ticks)
    fs::write(&parent_file, "Parent prompt v2").unwrap();
    fs::write(&worker_file, "Worker prompt v2").unwrap();
    fs::write(&config_path, make_raw("Inline v2")).unwrap();
    for _ in 0..4 {
        engine.dispatch(Command::Tick).unwrap();
    }

    engine
        .launch_live_parent_session(&IssueId("p-1".into()), "wake 2", ParentWakeMode::Standard)
        .unwrap();
    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 4);
    assert!(
        specs[0]
            .append_system_prompt
            .as_deref()
            .unwrap()
            .ends_with("\n\nAdditional Instructions:\nParent prompt v1")
    );
    assert!(
        specs[1]
            .append_system_prompt
            .as_deref()
            .unwrap()
            .ends_with("\n\nAdditional Instructions:\nWorker prompt v1\n\nInline v1")
    );
    assert!(
        specs[2]
            .append_system_prompt
            .as_deref()
            .unwrap()
            .ends_with("\n\nAdditional Instructions:\nParent prompt v2")
    );
    assert!(
        specs[3]
            .append_system_prompt
            .as_deref()
            .unwrap()
            .ends_with("\n\nAdditional Instructions:\nWorker prompt v2\n\nInline v2")
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn missing_prompt_file_fails_parent_and_worker_launch_with_resolved_path() {
    let base = temp_prompt_engine_dir("missing-file");
    let config_dir = base.join("config");
    fs::create_dir_all(&config_dir).unwrap();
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
        prompts: PromptsConfig {
            parent_file: Some("missing-parent.md".into()),
            ..Default::default()
        },
        repos: vec![RepoConfig {
            id: "r1".into(),
            name: "repo".into(),
            path: repo_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
            prompts: PromptsConfig {
                worker_file: Some(".kura/missing-worker.md".into()),
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };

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
    let mut engine = KuraEngine::live_with_backends_and_config_path(
        cfg,
        Some((config_dir.join("config.toml"), String::new())),
        Box::new(InMemoryStore::new(initial)),
        Box::new(QueueTestRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    let parent_err = engine
        .wake_parent(&IssueId("p-1".into()), "test".into())
        .unwrap_err();
    let expected_parent_path = config_dir.join("missing-parent.md");
    assert!(
        parent_err
            .to_string()
            .contains(&expected_parent_path.display().to_string()),
        "parent error should include resolved path {}, got: {parent_err:#}",
        expected_parent_path.display()
    );
    assert_eq!(
        engine
            .state()
            .parent_context(&IssueId("p-1".into()))
            .unwrap()
            .state,
        ParentState::Idle
    );

    let worker_err = engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap_err();
    let expected_worker_path = repo_dir.join(".kura/missing-worker.md");
    assert!(
        worker_err
            .to_string()
            .contains(&expected_worker_path.display().to_string()),
        "worker error should include resolved path {}, got: {worker_err:#}",
        expected_worker_path.display()
    );

    assert!(launched.lock().unwrap().is_empty());

    let _ = fs::remove_dir_all(&base);
}
