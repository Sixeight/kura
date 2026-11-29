mod assessment;
mod close_completed;
mod conflict_guards;
mod conflict_resolution;
mod external;
mod harnesses;
mod heartbeat;
mod heartbeat_auto_start;
mod knowledge;
mod linear;
mod linear_comments;
mod linear_status_change;
mod linear_tracked_sync;
mod mcp;
mod parent;
mod parent_status;
mod pr_poll;
mod pr_review_transition;
mod prompts;
mod repo_harnesses;
mod review;
mod review_mute;
mod rui;
mod sandbox_reload;
mod skills;
mod spec_refinement;
mod team_review;
mod worker;

use super::*;

pub(super) fn linear_push_test_engine() -> (KuraEngine, mpsc::Receiver<StatusPushJob>) {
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
    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(NoopRunner)).unwrap();
    let (tx, rx) = mpsc::channel();
    if let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear
            .by_workspace
            .insert(None, LinearClient::new("test-key".into()).unwrap());
    }
    engine.linear_status.pusher.as_mut().unwrap().jobs = tx;
    (engine, rx)
}

pub(super) fn linear_test_issue(id: &str, status: IssueStatus) -> Issue {
    Issue {
        id: IssueId(id.into()),
        key: id.to_uppercase(),
        title: id.into(),
        description: String::new(),
        repo_id: RepoId("repo-1".into()),
        kind: IssueKind::Parent,
        status,
        linear_url: String::new(),
        branch_name: None,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    }
}

pub(super) struct QueueTestRunner {
    launched: std::sync::Arc<std::sync::Mutex<Vec<AgentLaunchSpec>>>,
}
impl AgentRunner for QueueTestRunner {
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

pub(super) struct QueueFixture {
    base: PathBuf,
    cfg: KuraConfig,
    initial: StateSnapshot,
}

impl Drop for QueueFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

/// A live config with one repo, `max_concurrent_workers = 1`, and a parent ENG-10
/// with In Progress sub-issues ENG-11, ENG-12, ENG-13.
pub(super) fn worker_queue_fixture(name: &str) -> QueueFixture {
    use std::process::Command as ProcessCommand;

    let base = std::env::temp_dir().join(format!(
        "kura-{name}-{}",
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
        max_concurrent_workers: Some(1),
        storage: crate::config::StorageConfig {
            db_path: base.join("kura.db").to_string_lossy().to_string(),
            worktree_root: base.join("wt").to_string_lossy().to_string(),
            socket_path: base.join("kura.sock").to_string_lossy().to_string(),
            daemon_log_path: base.join("daemon.log").to_string_lossy().to_string(),
        },
        review: crate::config::ReviewConfig::default(),
        knowledge: crate::config::KnowledgeConfig {
            dir: base.join("knowledge").to_string_lossy().to_string(),
            ..Default::default()
        },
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

    let issue = |id: &str, key: &str, kind: IssueKind, status: IssueStatus| Issue {
        id: IssueId(id.into()),
        key: key.into(),
        title: format!("{key} title"),
        description: format!("{key} description"),
        repo_id: RepoId("r1".into()),
        kind,
        status,
        linear_url: format!("https://linear.app/x/{key}"),
        branch_name: None,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    };
    let sub = || IssueKind::Sub {
        parent_id: IssueId("p-1".into()),
    };
    let initial = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![
            issue("p-1", "ENG-10", IssueKind::Parent, IssueStatus::InProgress),
            issue("s-1", "ENG-11", sub(), IssueStatus::InProgress),
            issue("s-2", "ENG-12", sub(), IssueStatus::InProgress),
            issue("s-3", "ENG-13", sub(), IssueStatus::InProgress),
        ],
        ..Default::default()
    };
    QueueFixture { base, cfg, initial }
}

pub(super) fn queue_test_engine(
    fx: &QueueFixture,
    store: Box<dyn StateStore>,
) -> (
    KuraEngine,
    std::sync::Arc<std::sync::Mutex<Vec<AgentLaunchSpec>>>,
) {
    let launched = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let engine = KuraEngine::live_with_backends(
        fx.cfg.clone(),
        store,
        Box::new(QueueTestRunner {
            launched: std::sync::Arc::clone(&launched),
        }),
    )
    .unwrap();
    (engine, launched)
}

pub(super) fn worker_status(engine: &KuraEngine, issue_id: &str) -> Option<SessionStatus> {
    engine
        .state()
        .latest_worker_session_for_issue(&IssueId(issue_id.into()))
        .map(|s| s.status)
}

pub(super) fn launched_keys(launched: &std::sync::Mutex<Vec<AgentLaunchSpec>>) -> Vec<String> {
    launched
        .lock()
        .unwrap()
        .iter()
        .map(|spec| spec.issue_id.0.clone())
        .collect()
}

pub(super) struct WorkspaceTestRunner;
impl AgentRunner for WorkspaceTestRunner {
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

#[test]
fn idle_live_ticks_do_not_rewrite_store_or_bump_state_version() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    struct CountingStore {
        inner: InMemoryStore,
        saves: Arc<AtomicUsize>,
    }
    impl StateStore for CountingStore {
        fn load(&self) -> Result<StateSnapshot> {
            self.inner.load()
        }
        fn save(&mut self, state: &StateSnapshot) -> Result<()> {
            self.saves.fetch_add(1, Ordering::SeqCst);
            self.inner.save(state)
        }
    }

    struct NoopRunner;
    impl AgentRunner for NoopRunner {
        fn launch(&self, _spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
            bail!("unused in test")
        }
        fn stop(&self, _session_id: &SessionId) -> Result<()> {
            Ok(())
        }
        fn drain_events(&self) -> Vec<RunnerEvent> {
            Vec::new()
        }
    }

    let saves = Arc::new(AtomicUsize::new(0));
    let store = CountingStore {
        inner: InMemoryStore::new(StateSnapshot::default()),
        saves: Arc::clone(&saves),
    };
    let mut cfg = KuraConfig::default();
    cfg.linear.api_key_env = "KURA_TEST_UNSET_KEY".into();
    cfg.linear.sync_interval_secs = 0;
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(NoopRunner)).unwrap();

    let saves_after_init = saves.load(Ordering::SeqCst);
    let version_after_init = engine.state_version();

    for _ in 0..10 {
        engine.dispatch(Command::Tick).unwrap();
    }
    assert_eq!(
        saves.load(Ordering::SeqCst),
        saves_after_init,
        "idle ticks must not rewrite SQLite/StateStore"
    );
    assert_eq!(
        engine.state_version(),
        version_after_init,
        "idle ticks must not bump state_version"
    );

    engine.dispatch(Command::ResetWorkerConfig).unwrap();
    assert_eq!(saves.load(Ordering::SeqCst), saves_after_init + 1);
    assert_eq!(engine.state_version(), version_after_init + 1);
}
