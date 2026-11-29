use super::*;
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

struct ScriptedConflictRunner {
    launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
    events: Arc<Mutex<Vec<RunnerEvent>>>,
    launch_errors: Arc<Mutex<Vec<Option<String>>>>,
    auto_finish_errors: Arc<Mutex<Vec<Option<String>>>>,
}

impl ScriptedConflictRunner {
    fn new() -> Self {
        Self {
            launched: Arc::new(Mutex::new(Vec::new())),
            events: Arc::new(Mutex::new(Vec::new())),
            launch_errors: Arc::new(Mutex::new(Vec::new())),
            auto_finish_errors: Arc::new(Mutex::new(Vec::new())),
        }
    }
}

impl AgentRunner for ScriptedConflictRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
        self.launched.lock().unwrap().push(spec.clone());
        let mut launch_errs = self.launch_errors.lock().unwrap();
        if !launch_errs.is_empty()
            && let Some(err) = launch_errs.remove(0)
        {
            bail!("{err}");
        }
        drop(launch_errs);

        let mut finish_errs = self.auto_finish_errors.lock().unwrap();
        if !finish_errs.is_empty()
            && let Some(err) = finish_errs.remove(0)
        {
            self.events.lock().unwrap().push(RunnerEvent::Finished {
                session_id: spec.session_id.clone(),
                success: false,
                final_text: String::new(),
                structured_output: None,
                error: Some(err),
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

fn setup_conflicting_worktree(name: &str) -> (PathBuf, PathBuf, PathBuf, String) {
    let base = std::env::temp_dir().join(format!(
        "kura-conflict-res-{name}-{}",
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

    let (wt_path, branch_name) =
        ensure_worktree(&repo, "main", &wt_root, "demo-repo", "ENG-60").unwrap();

    // Worker branch edits shared.txt
    fs::write(wt_path.join("shared.txt"), "worker change\n").unwrap();
    for args in [
        &["add", "shared.txt"][..],
        &["commit", "-m", "Worker change"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&wt_path)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    // Local main edits shared.txt in a conflicting way
    fs::write(repo.join("shared.txt"), "main change\n").unwrap();
    for args in [
        &["add", "shared.txt"][..],
        &["commit", "-m", "Main change"][..],
    ] {
        let out = ProcessCommand::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    (base, repo, wt_path, branch_name)
}

fn make_conflict_engine(
    repo: &Path,
    wt_root: &Path,
    wt_path: &Path,
    branch_name: &str,
    with_existing_session: bool,
    has_pr: bool,
    runner: ScriptedConflictRunner,
) -> (KuraEngine, IssueId) {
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
        // Direct conflict-failure escalation tests disable pre-human assessment;
        // worker-failure assessment is tested in `engine::tests::assessment`.
        assess_before_human: false,
        ..Default::default()
    };

    let parent_id = IssueId("parent-60".into());
    let sub_id = IssueId("sub-60".into());
    let now = Utc::now();
    let sessions = if with_existing_session {
        vec![AgentSession {
            id: SessionId("worker-orig".into()),
            issue_id: sub_id.clone(),
            repo_id: RepoId("repo-1".into()),
            role: SessionRole::SubWorker,
            status: SessionStatus::Completed,
            backend: AgentBackend::ClaudeCode,
            model: cfg.claude.worker_model.clone(),
            effort: Some("high".into()),
            external_session_id: Some("ext-worker-60".into()),
            worktree_path: Some(wt_path.to_string_lossy().to_string()),
            progress_pct: 100,
            tokens_used: 0,
            token_usage: TokenUsage::default(),
            started_at: now,
            updated_at: now,
            logs: vec![],
            final_report: None,
            progress: SessionProgress::default(),
        }]
    } else {
        vec![]
    };

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: parent_id.clone(),
                    key: "ENG-59".into(),
                    title: "Parent".into(),
                    description: "Parent desc".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Parent,
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/test/ENG-59".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub_id.clone(),
                    key: "ENG-60".into(),
                    title: "Resolve conflict issue".into(),
                    description: "Sub desc".into(),
                    repo_id: RepoId("repo-1".into()),
                    kind: IssueKind::Sub {
                        parent_id: parent_id.clone(),
                    },
                    status: IssueStatus::InReview,
                    linear_url: "https://linear.app/test/ENG-60".into(),
                    branch_name: Some(branch_name.to_string()),
                    pr_url: has_pr.then(|| "https://github.com/org/repo/pull/60".into()),
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
            ],
            sessions,
            ..Default::default()
        })
        .unwrap();

    let engine = KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
    (engine, sub_id)
}

#[test]
fn resolve_conflicts_failure_resume_preserves_merge_instructions() {
    let (base, repo, wt_path, branch_name) = setup_conflicting_worktree("resume-existing");
    let wt_root = base.join("worktrees");
    let runner = ScriptedConflictRunner::new();
    let launched = Arc::clone(&runner.launched);
    runner
        .auto_finish_errors
        .lock()
        .unwrap()
        .push(Some("process exited immediately with code 1".into()));

    let (mut engine, sub_id) =
        make_conflict_engine(&repo, &wt_root, &wt_path, &branch_name, true, false, runner);

    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    // Failure reason must be visible in events, session logs, and attention context
    let att = engine
        .state()
        .pending_attention_for_issue(&sub_id)
        .expect("attention should be raised on conflict worker failure")
        .clone();
    assert!(
        att.context
            .contains("process exited immediately with code 1")
    );
    assert!(att.context.contains("main"));
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|e| e.message.contains("process exited immediately with code 1")),
        "failure reason should be recorded in engine events"
    );

    // Resuming with the generic resume answer must still pass conflict resolution instructions
    engine
        .dispatch(Command::ResolveAttention {
            attention_id: att.id,
            answer: "Resume session and ask worker to diagnose & fix".into(),
        })
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 2);
    let resumed_prompt = &specs[1].prompt;
    assert!(
        resumed_prompt.contains("git merge main"),
        "resumed prompt must preserve merge instruction, got:\n{resumed_prompt}"
    );
    assert!(
        resumed_prompt.contains("shared.txt"),
        "resumed prompt must include detected conflict file, got:\n{resumed_prompt}"
    );
    assert!(
        resumed_prompt.contains("origin/main"),
        "resumed prompt must warn against checking origin/main alone, got:\n{resumed_prompt}"
    );
    assert_eq!(specs[1].effort.as_deref(), Some("low"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_conflicts_fresh_failure_resume_preserves_merge_instructions() {
    let (base, repo, wt_path, branch_name) = setup_conflicting_worktree("resume-fresh");
    let wt_root = base.join("worktrees");
    let runner = ScriptedConflictRunner::new();
    let launched = Arc::clone(&runner.launched);
    runner
        .auto_finish_errors
        .lock()
        .unwrap()
        .push(Some("startup failed".into()));

    let (mut engine, sub_id) = make_conflict_engine(
        &repo,
        &wt_root,
        &wt_path,
        &branch_name,
        false,
        false,
        runner,
    );

    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let failed_sid = engine.state().sessions[0].id.clone();
    assert_eq!(engine.state().sessions[0].status, SessionStatus::Failed);

    let att = engine
        .state()
        .pending_attention_for_issue(&sub_id)
        .expect("attention should be raised")
        .clone();

    engine
        .dispatch(Command::ResolveAttention {
            attention_id: att.id,
            answer: att.options[0].clone(),
        })
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 2);
    let resumed_prompt = &specs[1].prompt;
    assert!(
        resumed_prompt.contains("git merge main"),
        "fresh retry must preserve conflict merge prompt, got:\n{resumed_prompt}"
    );
    assert!(
        !resumed_prompt.contains("Implement Linear sub-issue"),
        "fresh retry must not fall back to generic implementation prompt"
    );

    // Failed session stays Failed; new session is Running
    let orig = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.id == failed_sid)
        .unwrap();
    assert_eq!(orig.status, SessionStatus::Failed);
    let running_count = engine
        .state()
        .sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count();
    assert_eq!(running_count, 1);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_conflicts_prompt_explicitly_states_comparison_target_ref() {
    let local_prompt =
        build_conflict_resolution_prompt("ENG-60", "main", &["shared.txt".to_string()], true);
    assert!(local_prompt.contains("local `main`") || local_prompt.contains("local branch `main`"));
    assert!(local_prompt.contains("git merge main"));
    assert!(local_prompt.contains("origin/main"));

    let remote_prompt = build_conflict_resolution_prompt(
        "ENG-60",
        "origin/main",
        &["shared.txt".to_string()],
        true,
    );
    assert!(remote_prompt.contains("origin/main"));
    assert!(remote_prompt.contains("git fetch origin main"));
    assert!(remote_prompt.contains("git merge origin/main"));
}

#[test]
fn resolve_conflicts_repeated_same_reason_failure_stops_retry_loop() {
    let (base, repo, wt_path, branch_name) = setup_conflicting_worktree("retry-loop");
    let wt_root = base.join("worktrees");
    let runner = ScriptedConflictRunner::new();
    let launched = Arc::clone(&runner.launched);
    {
        let mut errs = runner.auto_finish_errors.lock().unwrap();
        errs.push(Some("CLI exited with status 2: invalid flag".into()));
        errs.push(Some("CLI exited with status 2: invalid flag".into()));
    }

    let (mut engine, sub_id) =
        make_conflict_engine(&repo, &wt_root, &wt_path, &branch_name, true, false, runner);

    // 1st attempt fails
    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    let att1 = engine
        .state()
        .pending_attention_for_issue(&sub_id)
        .unwrap()
        .clone();
    assert!(att1.options.len() >= 2);

    // 1st retry is allowed and fails with the exact same error
    engine
        .dispatch(Command::ResolveAttention {
            attention_id: att1.id,
            answer: att1.options[0].clone(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    // 2nd failure with same reason blocks further automatic retries
    let att2 = engine
        .state()
        .pending_attention_for_issue(&sub_id)
        .unwrap()
        .clone();
    assert_eq!(
        att2.options,
        vec!["Escalate to Parent Orchestrator".to_string()],
        "retry option must be removed once loop guard triggers"
    );

    // Even if someone manually sends a retry answer, engine refuses to relaunch
    let err = engine
        .dispatch(Command::ResolveAttention {
            attention_id: att2.id,
            answer: "Resume session and ask worker to diagnose & fix".into(),
        })
        .unwrap_err();
    assert!(
        format!("{err:#}").contains("repeated") || format!("{err:#}").contains("same error"),
        "unexpected error: {err:#}"
    );
    assert_eq!(launched.lock().unwrap().len(), 2);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_conflicts_sync_launch_failure_records_event_and_log() {
    let (base, repo, wt_path, branch_name) = setup_conflicting_worktree("sync-fail");
    let wt_root = base.join("worktrees");
    let runner = ScriptedConflictRunner::new();
    runner
        .launch_errors
        .lock()
        .unwrap()
        .push(Some("binary not found: claude".into()));

    let (mut engine, sub_id) =
        make_conflict_engine(&repo, &wt_root, &wt_path, &branch_name, true, false, runner);

    let err = engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap_err();
    assert!(format!("{err:#}").contains("binary not found: claude"));
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|e| e.message.contains("binary not found: claude")),
        "sync launch failure should be recorded in events"
    );
    let sess = engine.state().latest_session_for_issue(&sub_id).unwrap();
    assert!(
        sess.logs
            .iter()
            .any(|l| l.message.contains("binary not found: claude")),
        "sync launch failure should be recorded in session logs"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn resolve_conflicts_pause_and_resume_preserves_merge_instructions() {
    let (base, repo, wt_path, branch_name) = setup_conflicting_worktree("pause-resume");
    let wt_root = base.join("worktrees");
    let runner = ScriptedConflictRunner::new();
    let launched = Arc::clone(&runner.launched);

    let (mut engine, sub_id) = make_conflict_engine(
        &repo,
        &wt_root,
        &wt_path,
        &branch_name,
        false,
        false,
        runner,
    );

    engine
        .dispatch(Command::ResolveConflicts {
            issue_id: sub_id.clone(),
        })
        .unwrap();
    let sid = engine.state().sessions[0].id.clone();

    // Pause then resume
    engine
        .dispatch(Command::TogglePauseSession {
            session_id: sid.clone(),
        })
        .unwrap();
    engine
        .dispatch(Command::TogglePauseSession { session_id: sid })
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 2);
    assert!(
        specs[1].prompt.contains("git merge main"),
        "resuming paused conflict worker must preserve merge prompt, got:\n{}",
        specs[1].prompt
    );

    let _ = fs::remove_dir_all(&base);
}
