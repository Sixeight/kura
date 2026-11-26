use super::*;
use crate::config::{SandboxBackendKind, SandboxConfig};
use crate::runner::RunnerHandle;
use std::os::unix::fs::PermissionsExt;
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct TempRepoFixture {
    base: PathBuf,
    repo_dir: PathBuf,
    cfg_path: PathBuf,
}

impl TempRepoFixture {
    fn new(name: &str) -> Self {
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

        let cfg_path = base.join("config.toml");
        Self {
            base,
            repo_dir,
            cfg_path,
        }
    }

    fn base_config(&self) -> KuraConfig {
        KuraConfig {
            linear: crate::config::LinearConfig {
                api_key: None,
                api_key_env: "KURA_TEST_UNSET_KEY".into(),
                label: None,
                assignee: vec![],
                sync_interval_secs: 0,
                workspaces: Default::default(),
                ..Default::default()
            },
            max_concurrent_workers: Some(4),
            storage: crate::config::StorageConfig {
                db_path: self.base.join("kura.db").to_string_lossy().to_string(),
                worktree_root: self.base.join("wt").to_string_lossy().to_string(),
                socket_path: self.base.join("kura.sock").to_string_lossy().to_string(),
                daemon_log_path: self.base.join("daemon.log").to_string_lossy().to_string(),
            },
            repos: vec![RepoConfig {
                id: "r1".into(),
                name: "repo".into(),
                path: self.repo_dir.to_string_lossy().to_string(),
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

    fn write_executable(&self, name: &str, body: &str) -> PathBuf {
        let path = self.base.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}

impl Drop for TempRepoFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn two_sub_issues_snapshot(cfg: &KuraConfig) -> StateSnapshot {
    let make_issue = |id: &str, key: &str, kind: IssueKind| Issue {
        id: IssueId(id.into()),
        key: key.into(),
        title: format!("{key} title"),
        description: format!("{key} desc"),
        repo_id: RepoId("r1".into()),
        kind,
        status: IssueStatus::Ready,
        linear_url: format!("https://linear.app/test/{key}"),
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
    StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![
            make_issue("p-1", "ENG-10", IssueKind::Parent),
            make_issue("s-1", "ENG-11", sub()),
            make_issue("s-2", "ENG-12", sub()),
            make_issue("s-3", "ENG-13", sub()),
        ],
        ..Default::default()
    }
}

#[derive(Debug, Clone)]
struct BuiltRunnerRecord {
    id: usize,
    backend: AgentBackend,
    sandbox: SandboxConfig,
    binary: String,
    launched: Arc<Mutex<Vec<SessionId>>>,
    stopped: Arc<Mutex<Vec<SessionId>>>,
    pending_events: Arc<Mutex<Vec<RunnerEvent>>>,
}

struct ControlledRunner {
    launched: Arc<Mutex<Vec<SessionId>>>,
    stopped: Arc<Mutex<Vec<SessionId>>>,
    pending_events: Arc<Mutex<Vec<RunnerEvent>>>,
}

impl AgentRunner for ControlledRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<RunnerHandle> {
        self.launched.lock().unwrap().push(spec.session_id.clone());
        Ok(RunnerHandle {
            session_id: spec.session_id.clone(),
            external_session_id: Some(format!("ext-{}", spec.session_id.0)),
            pid: None,
        })
    }

    fn stop(&self, session_id: &SessionId) -> Result<()> {
        self.stopped.lock().unwrap().push(session_id.clone());
        Ok(())
    }

    fn drain_events(&self) -> Vec<RunnerEvent> {
        std::mem::take(&mut *self.pending_events.lock().unwrap())
    }
}

fn recording_builder() -> (RunnerFactory, Arc<Mutex<Vec<BuiltRunnerRecord>>>) {
    let records: Arc<Mutex<Vec<BuiltRunnerRecord>>> = Arc::new(Mutex::new(Vec::new()));
    let records_for_closure = Arc::clone(&records);
    let factory: RunnerFactory = Box::new(move |cfg, backend| {
        let launched = Arc::new(Mutex::new(Vec::new()));
        let stopped = Arc::new(Mutex::new(Vec::new()));
        let pending_events = Arc::new(Mutex::new(Vec::new()));
        let binary = match backend {
            AgentBackend::ClaudeCode | AgentBackend::Simulated => cfg.claude.binary.clone(),
            AgentBackend::Antigravity => cfg.antigravity.binary.clone(),
            AgentBackend::Codex => cfg.codex.binary.clone(),
            AgentBackend::GrokBuild => cfg.grok.binary.clone(),
        };
        let mut guard = records_for_closure.lock().unwrap();
        let id = guard.len() + 1;
        guard.push(BuiltRunnerRecord {
            id,
            backend,
            sandbox: cfg.harness_sandbox_for(backend),
            binary,
            launched: Arc::clone(&launched),
            stopped: Arc::clone(&stopped),
            pending_events: Arc::clone(&pending_events),
        });
        Ok(Box::new(ControlledRunner {
            launched,
            stopped,
            pending_events,
        }))
    });
    (factory, records)
}

#[test]
fn hot_reload_applies_sandbox_and_harness_profile_to_real_runners() {
    let fx = TempRepoFixture::new("sandbox-hot-reload-real");
    let nono_log = fx.base.join("nono-argv.log");
    let fake_nono = fx.write_executable(
        "fake-nono",
        &format!(
            r#"#!/bin/sh
nono_args=""
while [ "$#" -gt 0 ]; do
    if [ "$1" = "--" ]; then
        shift
        break
    fi
    nono_args="$nono_args $1"
    shift
done
printf '%s\n' "$nono_args" >> "{}"
exec "$@"
"#,
            nono_log.display()
        ),
    );
    let fake_claude = fx.write_executable(
        "fake-claude",
        r#"#!/bin/sh
printf '%s\n' '{"type":"result","subtype":"success","result":"done"}'
"#,
    );

    let mut cfg = fx.base_config();
    cfg.claude.binary = fake_claude.to_string_lossy().to_string();
    cfg.sandbox.backend = SandboxBackendKind::Nono;
    cfg.sandbox.binary = Some(fake_nono.to_string_lossy().to_string());
    cfg.sandbox.profile = Some("profile-v1".into());
    cfg.save_preserving_comments(&fx.cfg_path).unwrap();

    // Seed initial issues into SQLite before starting KuraEngine::live_from_path.
    let mut store = SqliteStore::open(&cfg.db_path()).unwrap();
    store.save(&two_sub_issues_snapshot(&cfg)).unwrap();
    drop(store);

    let mut engine = KuraEngine::live_from_path(&fx.cfg_path).unwrap();

    let wait_finished = |engine: &mut KuraEngine, issue_id: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            engine.dispatch(Command::Tick).unwrap();
            if matches!(
                worker_status(engine, issue_id),
                Some(SessionStatus::Completed | SessionStatus::Failed)
            ) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("worker for {issue_id} did not finish in time");
    };

    // 1) Initial launch uses [sandbox].profile = "profile-v1"
    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    wait_finished(&mut engine, "s-1");
    assert_eq!(
        worker_status(&engine, "s-1"),
        Some(SessionStatus::Completed)
    );

    // 2) Update [sandbox].profile -> "profile-v2" and reload
    let mut updated = KuraConfig::load(&fx.cfg_path).unwrap();
    updated.sandbox.profile = Some("profile-v2".into());
    updated.save_preserving_comments(&fx.cfg_path).unwrap();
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

    engine
        .launch_live_worker_session(&IssueId("s-2".into()), None)
        .unwrap();
    wait_finished(&mut engine, "s-2");
    assert_eq!(
        worker_status(&engine, "s-2"),
        Some(SessionStatus::Completed)
    );

    // 3) Override [claude].sandbox_profile -> "claude-override" and reload
    let mut updated2 = KuraConfig::load(&fx.cfg_path).unwrap();
    updated2.claude.sandbox_profile = Some("claude-override".into());
    updated2.save_preserving_comments(&fx.cfg_path).unwrap();
    assert!(engine.reload_config_if_changed());

    engine
        .launch_live_worker_session(&IssueId("s-3".into()), None)
        .unwrap();
    wait_finished(&mut engine, "s-3");
    assert_eq!(
        worker_status(&engine, "s-3"),
        Some(SessionStatus::Completed)
    );

    let worker_lines: Vec<String> = fs::read_to_string(&nono_log)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    let find_line = |slug: &str| {
        worker_lines
            .iter()
            .find(|line| line.contains(&format!("/.git/worktrees/{slug}")))
            .unwrap_or_else(|| panic!("missing worker launch for {slug} in {worker_lines:?}"))
    };
    let line_11 = find_line("kura-eng-11");
    let line_12 = find_line("kura-eng-12");
    let line_13 = find_line("kura-eng-13");
    assert!(
        line_11.contains("--profile profile-v1"),
        "launch 1 should use profile-v1: {line_11}"
    );
    assert!(
        line_12.contains("--profile profile-v2"),
        "launch 2 should use profile-v2: {line_12}"
    );
    assert!(
        line_13.contains("--profile claude-override"),
        "launch 3 should use claude-override: {line_13}"
    );
}

#[test]
fn hot_reload_preserves_running_session_events_and_stop_while_new_session_uses_new_config() {
    let fx = TempRepoFixture::new("sandbox-hot-reload-active");
    let mut cfg = fx.base_config();
    cfg.sandbox.backend = SandboxBackendKind::Nono;
    cfg.sandbox.profile = Some("old-profile".into());
    cfg.save_preserving_comments(&fx.cfg_path).unwrap();
    let initial_raw = fs::read_to_string(&fx.cfg_path).unwrap();

    let (builder, records) = recording_builder();
    let store = InMemoryStore::new(two_sub_issues_snapshot(&cfg));
    let mut engine = KuraEngine::live_with_dynamic_runner_builder(
        cfg,
        Some((fx.cfg_path.clone(), initial_raw)),
        Box::new(store),
        builder,
    )
    .unwrap();

    // Launch s-1 on runner #1 (old-profile)
    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    let sid_1 = engine
        .state()
        .latest_worker_session_for_issue(&IssueId("s-1".into()))
        .unwrap()
        .id
        .clone();

    // Update [claude].sandbox_profile and reload while s-1 is still running
    let mut updated = KuraConfig::load(&fx.cfg_path).unwrap();
    updated.claude.sandbox_profile = Some("new-profile".into());
    updated.save_preserving_comments(&fx.cfg_path).unwrap();
    assert!(engine.reload_config_if_changed());

    // Runner #1 must stay alive because s-1 is still active
    assert_eq!(engine.dynamic_runner_count(), 1);

    // Events emitted by runner #1 for s-1 must still be drained and applied
    {
        let recs = records.lock().unwrap();
        assert_eq!(recs.len(), 1);
        recs[0]
            .pending_events
            .lock()
            .unwrap()
            .push(RunnerEvent::Log {
                session_id: sid_1.clone(),
                level: LogLevel::Info,
                message: "still alive after reload".into(),
            });
    }
    engine.dispatch(Command::Tick).unwrap();
    let sess_1 = engine
        .state()
        .latest_worker_session_for_issue(&IssueId("s-1".into()))
        .unwrap();
    assert!(
        sess_1
            .logs
            .iter()
            .any(|l| l.message == "still alive after reload"),
        "expected log event from retired runner #1"
    );

    // Launching s-2 must build runner #2 with the updated sandbox profile
    engine
        .launch_live_worker_session(&IssueId("s-2".into()), None)
        .unwrap();
    let sid_2 = engine
        .state()
        .latest_worker_session_for_issue(&IssueId("s-2".into()))
        .unwrap()
        .id
        .clone();

    assert_eq!(engine.dynamic_runner_count(), 2);
    {
        let recs = records.lock().unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].id, 1);
        assert_eq!(recs[0].sandbox.profile.as_deref(), Some("old-profile"));
        assert_eq!(recs[1].id, 2);
        assert_eq!(recs[1].sandbox.profile.as_deref(), Some("new-profile"));
        assert_eq!(*recs[0].launched.lock().unwrap(), vec![sid_1.clone()]);
        assert_eq!(*recs[1].launched.lock().unwrap(), vec![sid_2.clone()]);
    }

    // Pausing s-1 must call stop() on retired runner #1, not runner #2
    engine
        .dispatch(Command::TogglePauseSession {
            session_id: sid_1.clone(),
        })
        .unwrap();
    {
        let recs = records.lock().unwrap();
        assert_eq!(*recs[0].stopped.lock().unwrap(), vec![sid_1.clone()]);
        assert!(recs[1].stopped.lock().unwrap().is_empty());
    }

    // Once runner #1 emits Finished for s-1, draining prunes retired runner #1
    {
        let recs = records.lock().unwrap();
        recs[0]
            .pending_events
            .lock()
            .unwrap()
            .push(RunnerEvent::Finished {
                session_id: sid_1.clone(),
                success: false,
                final_text: String::new(),
                structured_output: None,
                error: Some("paused".into()),
            });
    }
    engine.dispatch(Command::Tick).unwrap();
    assert_eq!(
        engine.dynamic_runner_count(),
        1,
        "retired runner #1 should be pruned once its sessions finish"
    );
}

#[test]
fn hot_reload_invalidates_only_affected_backend_and_reloads_binary() {
    let fx = TempRepoFixture::new("sandbox-hot-reload-per-backend");
    let mut cfg = fx.base_config();
    cfg.sandbox.backend = SandboxBackendKind::Nono;
    cfg.sandbox.profile = Some("shared".into());
    cfg.harnesses.worker = Some(AgentBackend::Codex);
    cfg.save_preserving_comments(&fx.cfg_path).unwrap();
    let initial_raw = fs::read_to_string(&fx.cfg_path).unwrap();

    let (builder, records) = recording_builder();
    let store = InMemoryStore::new(two_sub_issues_snapshot(&cfg));
    let mut engine = KuraEngine::live_with_dynamic_runner_builder(
        cfg,
        Some((fx.cfg_path.clone(), initial_raw)),
        Box::new(store),
        builder,
    )
    .unwrap();

    // Launch s-1 on Codex -> caches Codex runner (#2; initial #1 is ClaudeCode)
    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    let sid_1 = engine
        .state()
        .latest_worker_session_for_issue(&IssueId("s-1".into()))
        .unwrap()
        .id
        .clone();
    {
        let recs = records.lock().unwrap();
        assert_eq!(recs.len(), 2);
        assert_eq!(recs[0].backend, AgentBackend::ClaudeCode);
        assert_eq!(recs[1].backend, AgentBackend::Codex);
        recs[1]
            .pending_events
            .lock()
            .unwrap()
            .push(RunnerEvent::Finished {
                session_id: sid_1,
                success: true,
                final_text: "done".into(),
                structured_output: None,
                error: None,
            });
    }
    engine.dispatch(Command::Tick).unwrap();

    // Change only codex.sandbox_profile and codex.binary -> Codex invalidated, ClaudeCode untouched
    let mut updated = KuraConfig::load(&fx.cfg_path).unwrap();
    updated.codex.sandbox_profile = Some("codex-only".into());
    updated.codex.binary = "/custom/codex-bin".into();
    updated.save_preserving_comments(&fx.cfg_path).unwrap();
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
    // Idle Codex runner was pruned immediately; ClaudeCode runner remains cached
    assert_eq!(engine.dynamic_runner_count(), 1);

    // Launch s-2 on Codex -> builds runner #3 with updated binary & sandbox_profile
    engine
        .launch_live_worker_session(&IssueId("s-2".into()), None)
        .unwrap();
    {
        let recs = records.lock().unwrap();
        assert_eq!(recs.len(), 3);
        assert_eq!(recs[2].backend, AgentBackend::Codex);
        assert_eq!(recs[2].binary, "/custom/codex-bin");
        assert_eq!(recs[2].sandbox.profile.as_deref(), Some("codex-only"));
    }

    // Switch worker harness to ClaudeCode without changing ClaudeCode config -> reuses cached runner #1
    let mut updated2 = KuraConfig::load(&fx.cfg_path).unwrap();
    updated2.harnesses.worker = Some(AgentBackend::ClaudeCode);
    updated2.save_preserving_comments(&fx.cfg_path).unwrap();
    assert!(engine.reload_config_if_changed());

    engine
        .launch_live_worker_session(&IssueId("s-3".into()), None)
        .unwrap();
    let sid_3 = engine
        .state()
        .latest_worker_session_for_issue(&IssueId("s-3".into()))
        .unwrap()
        .id
        .clone();
    {
        let recs = records.lock().unwrap();
        assert_eq!(
            recs.len(),
            3,
            "unchanged ClaudeCode runner should be reused without rebuilding"
        );
        assert!(
            recs[0].launched.lock().unwrap().contains(&sid_3),
            "s-3 should have been launched on the original cached ClaudeCode runner #1"
        );
    }
}
