use super::*;
use crate::config::{PrCreationMode, ReviewConfig};
use crate::ReviewOwner;
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

type LaunchedSpecs = Arc<Mutex<Vec<AgentLaunchSpec>>>;
type RunnerEvents = Arc<Mutex<Vec<RunnerEvent>>>;

struct RecordingRunner {
    launched: LaunchedSpecs,
    events: RunnerEvents,
}

impl RecordingRunner {
    fn new() -> (Self, LaunchedSpecs, RunnerEvents) {
        let launched = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                launched: Arc::clone(&launched),
                events: Arc::clone(&events),
            },
            launched,
            events,
        )
    }
}

impl AgentRunner for RecordingRunner {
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

fn init_temp_git_repo(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!(
        "kura-close-completed-{tag}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo).unwrap();
    fs::write(repo.join("README.md"), "hello\n").unwrap();
    for args in [
        &["init", "-b", "main"][..],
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
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    (base, repo, wt_root)
}

fn build_live_engine(
    repo: &Path,
    wt_root: &Path,
    issues: Vec<Issue>,
    review_owner: ReviewOwner,
) -> (
    KuraEngine,
    LaunchedSpecs,
    RunnerEvents,
    mpsc::Receiver<StatusPushJob>,
) {
    let cfg = KuraConfig {
        linear: crate::config::LinearConfig {
            api_key: None,
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        storage: crate::config::StorageConfig {
            worktree_root: wt_root.to_string_lossy().to_string(),
            ..Default::default()
        },
        review: ReviewConfig {
            owner: review_owner,
            pr_creation: PrCreationMode::AutoDraft,
            auto_review: true,
            cleanup_worktree_on_approve: true,
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "repo-1".into(),
            name: "demo-repo".into(),
            path: repo.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues,
            ..Default::default()
        })
        .unwrap();
    let (runner, launched, events) = RecordingRunner::new();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
    let (tx, rx) = mpsc::channel();
    if let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear
            .by_workspace
            .insert(None, LinearClient::new("test-key".into()).unwrap());
    }
    engine.linear_status.pusher.as_mut().unwrap().jobs = tx;
    (engine, launched, events, rx)
}

#[test]
fn worker_finishing_without_code_changes_marks_done_immediately_and_cleans_worktree() {
    let (base, repo, wt_root) = init_temp_git_repo("no-changes-parent");
    let parent_id = IssueId("p-1".into());
    let mut issue = linear_test_issue("p-1", IssueStatus::InProgress);
    issue.key = "ENG-1".into();

    let (mut engine, launched, events, push_rx) =
        build_live_engine(&repo, &wt_root, vec![issue], ReviewOwner::Team);

    engine.state.parent_contexts.push(ParentContext {
        issue_id: parent_id.clone(),
        state: ParentState::Sleeping,
        summary: "dispatched".into(),
        plan: vec![],
        decisions: vec![],
        messages: vec![],
        wake_count: 1,
        total_tokens: 0,
        last_woke_reason: None,
        last_woke_at: None,
        awake_ticks_remaining: 0,
    });

    engine.launch_live_worker_session(&parent_id, None).unwrap();
    let worker_spec = launched.lock().unwrap()[0].clone();
    let wt_path = PathBuf::from(&worker_spec.working_dir);
    assert!(wt_path.exists(), "worktree should exist while worker runs");

    // Worker finishes cleanly without editing or committing any files.
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: worker_spec.session_id.clone(),
        success: true,
        final_text: "Confirmed already fixed upstream; no code changes required.".into(),
        structured_output: None,
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    let updated = engine.state().issue_by_id(&parent_id).unwrap();
    assert_eq!(updated.status, IssueStatus::Done);
    assert!(engine.state().pending_reviews(None).is_empty());
    assert!(!engine.state().is_awaiting_pr_for_team_review(updated));
    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::Completed
    );
    assert!(
        !wt_path.exists(),
        "empty worktree should be cleaned up automatically"
    );
    assert_eq!(
        launched.lock().unwrap().len(),
        1,
        "must not launch PR draft or AI review when there are no code changes"
    );

    let pushed: Vec<IssueStatus> = push_rx.try_iter().map(|j| j.desired).collect();
    assert_eq!(pushed, vec![IssueStatus::Done]);

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn sub_issue_worker_without_code_changes_completes_parent_when_last_sub() {
    let (base, repo, wt_root) = init_temp_git_repo("no-changes-last-sub");
    let parent_id = IssueId("p-1".into());
    let sub_id = IssueId("s-1".into());
    let mut parent = linear_test_issue("p-1", IssueStatus::InProgress);
    parent.key = "ENG-1".into();
    let mut sub = linear_test_issue("s-1", IssueStatus::InProgress);
    sub.key = "ENG-2".into();
    sub.kind = IssueKind::Sub {
        parent_id: parent_id.clone(),
    };

    let (mut engine, launched, events, _push_rx) =
        build_live_engine(&repo, &wt_root, vec![parent, sub], ReviewOwner::Team);
    engine.state.parent_contexts.push(ParentContext {
        issue_id: parent_id.clone(),
        state: ParentState::Sleeping,
        summary: "dispatched sub".into(),
        plan: vec![],
        decisions: vec![],
        messages: vec![],
        wake_count: 1,
        total_tokens: 0,
        last_woke_reason: None,
        last_woke_at: None,
        awake_ticks_remaining: 0,
    });

    engine.launch_live_worker_session(&sub_id, None).unwrap();
    let worker_spec = launched.lock().unwrap()[0].clone();

    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: worker_spec.session_id.clone(),
        success: true,
        final_text: "No implementation needed.".into(),
        structured_output: None,
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(
        engine.state().issue_by_id(&sub_id).unwrap().status,
        IssueStatus::Done
    );
    assert_eq!(
        engine.state().issue_by_id(&parent_id).unwrap().status,
        IssueStatus::Done
    );
    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::Completed
    );
    assert_eq!(
        launched.lock().unwrap().len(),
        1,
        "parent should complete immediately without extra wake when all sub-issues are Done"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn sub_issue_worker_without_code_changes_wakes_parent_when_siblings_remain() {
    let (base, repo, wt_root) = init_temp_git_repo("no-changes-sibling-remains");
    let parent_id = IssueId("p-1".into());
    let sub1_id = IssueId("s-1".into());
    let mut parent = linear_test_issue("p-1", IssueStatus::InProgress);
    parent.key = "ENG-1".into();
    let mut sub1 = linear_test_issue("s-1", IssueStatus::InProgress);
    sub1.key = "ENG-2".into();
    sub1.kind = IssueKind::Sub {
        parent_id: parent_id.clone(),
    };
    let mut sub2 = linear_test_issue("s-2", IssueStatus::Ready);
    sub2.key = "ENG-3".into();
    sub2.kind = IssueKind::Sub {
        parent_id: parent_id.clone(),
    };

    let (mut engine, launched, events, _push_rx) =
        build_live_engine(&repo, &wt_root, vec![parent, sub1, sub2], ReviewOwner::Team);
    engine.state.parent_contexts.push(ParentContext {
        issue_id: parent_id.clone(),
        state: ParentState::Sleeping,
        summary: "dispatched s-1".into(),
        plan: vec![],
        decisions: vec![],
        messages: vec![],
        wake_count: 1,
        total_tokens: 0,
        last_woke_reason: None,
        last_woke_at: None,
        awake_ticks_remaining: 0,
    });

    engine.launch_live_worker_session(&sub1_id, None).unwrap();
    let worker_spec = launched.lock().unwrap()[0].clone();

    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: worker_spec.session_id.clone(),
        success: true,
        final_text: "Verified already complete.".into(),
        structured_output: None,
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(
        engine.state().issue_by_id(&sub1_id).unwrap().status,
        IssueStatus::Done
    );
    assert_eq!(
        engine.state().issue_by_id(&parent_id).unwrap().status,
        IssueStatus::InProgress
    );
    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::Awake
    );
    assert_eq!(
        launched.lock().unwrap().len(),
        2,
        "parent should wake to evaluate remaining sibling sub-issue"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn parent_closing_issue_via_linear_before_finishing_is_not_reopened_to_in_review() {
    let (base, repo, wt_root) = init_temp_git_repo("parent-closed-via-linear");
    let parent_id = IssueId("p-1".into());
    let mut parent = linear_test_issue("p-1", IssueStatus::Ready);
    parent.key = "ENG-1".into();

    let (mut engine, launched, events, push_rx) =
        build_live_engine(&repo, &wt_root, vec![parent], ReviewOwner::Team);

    engine
        .dispatch(Command::StartParentIssue {
            issue_id: parent_id.clone(),
        })
        .unwrap();
    // Drain the initial InProgress push
    let _ = push_rx.try_iter().count();

    let parent_spec = launched.lock().unwrap()[0].clone();
    assert_eq!(parent_spec.role, SessionRole::ParentOrchestrator);

    // Simulate Parent closing the ticket in Linear (Canceled/Done) via kura_linear_update_issue
    // before returning its final structured JSON output with `all_done: true`.
    let closed_update = LinearUpdatedIssue {
        id: "p-1".into(),
        key: "ENG-1".into(),
        title: "p-1".into(),
        description: String::new(),
        url: String::new(),
        priority: 0,
        state_name: "Canceled".into(),
        status: IssueStatus::Archived,
        labels: vec![],
        repo_id: RepoId("repo-1".into()),
        branch_name: None,
    };
    engine.apply_linear_issue_update(
        &parent_id,
        &closed_update,
        true,
        "Issue archived by Parent ENG-1",
    );

    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: parent_spec.session_id.clone(),
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "Ticket is obsolete; closed in Linear without implementation.",
            "plan": [],
            "decisions_to_record": [],
            "dispatch_sub_keys": [],
            "all_done": true,
            "attention_request": null
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    let updated = engine.state().issue_by_id(&parent_id).unwrap();
    assert_eq!(
        updated.status,
        IssueStatus::Archived,
        "closed parent must stay Archived and never be overwritten back to InReview"
    );
    assert_eq!(
        engine.state().parent_context(&parent_id).unwrap().state,
        ParentState::Completed
    );
    assert!(engine.state().pending_reviews(None).is_empty());
    assert!(!engine.state().is_awaiting_pr_for_team_review(updated));
    assert!(
        push_rx.try_recv().is_err(),
        "must not push InReview back to Linear after Parent closed the issue"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn worker_finishing_on_already_archived_issue_preserves_archived_and_skips_review() {
    let (base, repo, wt_root) = init_temp_git_repo("worker-already-archived");
    let issue_id = IssueId("p-1".into());
    let mut issue = linear_test_issue("p-1", IssueStatus::InProgress);
    issue.key = "ENG-1".into();

    let (mut engine, launched, events, push_rx) =
        build_live_engine(&repo, &wt_root, vec![issue], ReviewOwner::Team);

    engine.launch_live_worker_session(&issue_id, None).unwrap();
    let worker_spec = launched.lock().unwrap()[0].clone();

    // Ticket is closed in Linear while the worker is still running.
    let mut archived = linear_test_issue("p-1", IssueStatus::Archived);
    archived.key = "ENG-1".into();
    engine.merge_synced_issues(vec![archived]);
    engine.absorb_linear_synced_statuses(&[(issue_id.clone(), IssueStatus::Archived)]);
    let _ = push_rx.try_iter().count();

    // Even if the worker made a commit before exiting, it must NOT reopen the Archived ticket.
    fs::write(Path::new(&worker_spec.working_dir).join("note.txt"), "hi\n").unwrap();
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: worker_spec.session_id.clone(),
        success: true,
        final_text: "Finished".into(),
        structured_output: None,
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    let updated = engine.state().issue_by_id(&issue_id).unwrap();
    assert_eq!(updated.status, IssueStatus::Archived);
    assert!(engine.state().pending_reviews(None).is_empty());
    assert!(engine.state().pending_attentions(None).is_empty());
    assert_eq!(launched.lock().unwrap().len(), 1);
    assert!(
        push_rx.try_recv().is_err(),
        "must not push InReview back to Linear for an already archived issue"
    );

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn approve_in_review_issue_with_no_changes_completes_without_local_merge() {
    let (base, repo, wt_root) = init_temp_git_repo("approve-no-changes");
    let issue_id = IssueId("p-1".into());
    let mut issue = linear_test_issue("p-1", IssueStatus::InProgress);
    issue.key = "ENG-1".into();

    let (mut engine, launched, _events, _push_rx) =
        build_live_engine(&repo, &wt_root, vec![issue], ReviewOwner::Team);

    engine.launch_live_worker_session(&issue_id, None).unwrap();
    let worker_spec = launched.lock().unwrap()[0].clone();
    let wt_path = PathBuf::from(&worker_spec.working_dir);

    // Simulate an issue that was already persisted in InReview with 0 commits ahead.
    if let Some(sess) = engine
        .state
        .sessions
        .iter_mut()
        .find(|s| s.id == worker_spec.session_id)
    {
        sess.status = SessionStatus::Completed;
    }
    if let Some(i) = engine.state.issues.iter_mut().find(|i| i.id == issue_id) {
        i.status = IssueStatus::InReview;
        i.review_summary = Some(ReviewSummary {
            base_branch: "main".into(),
            commits_ahead: 0,
            files_changed: 0,
            insertions: 0,
            deletions: 0,
            has_uncommitted_changes: false,
            commit_subjects: vec![],
            conflict_files: vec![],
        });
    }

    // Dirty the main repository checkout to prove local git merge is bypassed when there are 0 changes.
    fs::write(repo.join("README.md"), "dirty local edit\n").unwrap();

    engine
        .dispatch(Command::ApproveIssue {
            issue_id: issue_id.clone(),
        })
        .unwrap();

    assert_eq!(
        engine.state().issue_by_id(&issue_id).unwrap().status,
        IssueStatus::Done
    );
    assert!(
        !wt_path.exists(),
        "empty worktree should be removed on approve"
    );

    let _ = fs::remove_dir_all(&base);
}
