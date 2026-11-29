use super::*;
use crate::pr_poll::{
    GhPrFeedbackItem, GhPrFeedbackKind, GhPrSnapshot, GhPrState, PR_FEEDBACK_APPROVE_OPTION,
    PR_FEEDBACK_IGNORE_OPTION,
};
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

struct RecordingRunner {
    launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
}

impl AgentRunner for RecordingRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
        self.launched.lock().unwrap().push(spec.clone());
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
        Vec::new()
    }
}

struct PrPollFixture {
    base: PathBuf,
    repo_dir: PathBuf,
    wt_root: PathBuf,
    worktree_path: PathBuf,
    branch_name: String,
    parent_id: IssueId,
    sub_id: IssueId,
    repo_id: RepoId,
    pr_url: String,
}

impl Drop for PrPollFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn setup_pr_poll_fixture(
    label: &str,
    cleanup_worktree: bool,
    pr_poll_interval_secs: u64,
) -> (PrPollFixture, KuraEngine, Arc<Mutex<Vec<AgentLaunchSpec>>>) {
    let base = std::env::temp_dir().join(format!(
        "kura-pr-poll-{label}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo_dir = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo_dir).unwrap();

    let git = |args: &[&str]| {
        let out = ProcessCommand::new("git")
            .current_dir(&repo_dir)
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
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "test@kura.dev"]);
    git(&["config", "user.name", "Kura Test"]);
    fs::write(repo_dir.join("README.md"), "init\n").unwrap();
    git(&["add", "README.md"]);
    git(&["commit", "-m", "Initial commit"]);

    let (worktree_path, branch_name) =
        ensure_worktree(&repo_dir, "main", &wt_root, "kura", "SIX-63").unwrap();

    let cfg = KuraConfig {
        // Direct PR-poll confirmation tests disable pre-human assessment;
        // the assessment phase itself is tested in `engine::tests::assessment`.
        assess_before_human: false,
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
        review: crate::config::ReviewConfig {
            cleanup_worktree_on_approve: cleanup_worktree,
            pr_poll_interval_secs,
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "repo-1".into(),
            name: "kura".into(),
            path: repo_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "SIX".into(),
            linear_label: None,
            review_mode: None,
            ..Default::default()
        }],
        ..Default::default()
    };

    let parent_id = IssueId("parent-1".into());
    let sub_id = IssueId("sub-1".into());
    let repo_id = RepoId("repo-1".into());
    let pr_url = "https://github.com/Sixeight/kura/pull/63".to_string();
    let now = Utc::now();

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: parent_id.clone(),
                    key: "SIX-22".into(),
                    title: "Parent issue".into(),
                    description: String::new(),
                    repo_id: repo_id.clone(),
                    kind: IssueKind::Parent,
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/sixeight/issue/SIX-22".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub_id.clone(),
                    key: "SIX-63".into(),
                    title: "GitHub PR polling".into(),
                    description: String::new(),
                    repo_id: repo_id.clone(),
                    kind: IssueKind::Sub {
                        parent_id: parent_id.clone(),
                    },
                    status: IssueStatus::InReview,
                    linear_url: "https://linear.app/sixeight/issue/SIX-63".into(),
                    branch_name: Some(branch_name.clone()),
                    pr_url: Some(pr_url.clone()),
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
            ],
            parent_contexts: vec![ParentContext {
                issue_id: parent_id.clone(),
                state: ParentState::Sleeping,
                summary: "Tracking SIX-63".into(),
                plan: vec![],
                decisions: vec![],
                messages: vec![],
                wake_count: 1,
                total_tokens: 0,
                last_woke_reason: None,
                last_woke_at: None,
                awake_ticks_remaining: 0,
            }],
            sessions: vec![AgentSession {
                id: SessionId("worker-1".into()),
                issue_id: sub_id.clone(),
                repo_id: repo_id.clone(),
                role: SessionRole::SubWorker,
                status: SessionStatus::Completed,
                backend: AgentBackend::ClaudeCode,
                model: "opus".into(),
                effort: None,
                external_session_id: Some("ext-session-63".into()),
                worktree_path: Some(worktree_path.to_string_lossy().to_string()),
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
    let engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(store),
        Box::new(RecordingRunner {
            launched: Arc::clone(&launched),
        }),
    )
    .unwrap();

    let fx = PrPollFixture {
        base,
        repo_dir,
        wt_root,
        worktree_path,
        branch_name,
        parent_id,
        sub_id,
        repo_id,
        pr_url,
    };
    (fx, engine, launched)
}

#[test]
fn pr_poll_merged_transitions_to_done_cleans_worktree_resolves_attention_and_completes_parent() {
    let (fx, mut engine, _launched) = setup_pr_poll_fixture("merged-cleanup", true, 0);
    assert!(fx.worktree_path.exists());

    // First emit a pending PR feedback attention so we verify merge supersedes it.
    let open_snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![GhPrFeedbackItem {
            id: "comment:IC_1".into(),
            kind: GhPrFeedbackKind::IssueComment,
            author: "sixeight".into(),
            body: "Minor nit".into(),
            path: None,
            line: None,
            created_at: None,
        }],
    };
    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        open_snap
    ));
    assert_eq!(engine.state().pending_attentions(None).len(), 1);

    let merged_snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Merged,
        feedback: vec![],
    };
    let changed = engine.apply_review_job_result(ReviewJobResult::PrPollCompleted {
        results: vec![PrPollIssueResult {
            issue_id: fx.sub_id.clone(),
            repo_id: fx.repo_id.clone(),
            issue_key: "SIX-63".into(),
            pr_url: fx.pr_url.clone(),
            result: Ok(merged_snap),
        }],
        discovered: vec![],
    });
    assert!(changed);

    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::Done
    );
    assert_eq!(
        engine.state().issue_by_id(&fx.parent_id).unwrap().status,
        IssueStatus::Done
    );
    assert_eq!(
        engine.state().parent_context(&fx.parent_id).unwrap().state,
        ParentState::Completed
    );
    assert!(engine.state().pending_attentions(None).is_empty());
    assert!(engine.state().pending_pr_feedback_attentions.is_empty());
    assert!(!fx.worktree_path.exists());
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|e| e.message.contains("GitHub PR merged for SIX-63 -> Done"))
    );
}

#[test]
fn pr_poll_merged_respects_cleanup_worktree_disabled() {
    let (fx, mut engine, _launched) = setup_pr_poll_fixture("merged-keep-wt", false, 0);
    assert!(fx.worktree_path.exists());

    let changed = engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        GhPrSnapshot {
            url: fx.pr_url.clone(),
            state: GhPrState::Merged,
            feedback: vec![],
        },
    );
    assert!(changed);
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::Done
    );
    assert!(
        fx.worktree_path.exists(),
        "worktree should be preserved when cleanup_worktree_on_approve = false"
    );
    let _ = (&fx.repo_dir, &fx.wt_root, &fx.branch_name);
}

#[test]
fn pr_poll_closed_notifies_once_without_marking_done() {
    let (fx, mut engine, _launched) = setup_pr_poll_fixture("closed", true, 0);

    let closed_snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Closed,
        feedback: vec![],
    };

    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        closed_snap.clone()
    ));
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::InReview,
        "unmerged CLOSED PR must not transition issue to Done"
    );
    let closed_events_after_first = engine
        .state()
        .events
        .iter()
        .filter(|e| e.message.contains("closed without merge"))
        .count();
    assert_eq!(closed_events_after_first, 1);

    // Repeating the CLOSED poll does not emit a duplicate notification.
    assert!(!engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        closed_snap.clone()
    ));
    let closed_events_after_second = engine
        .state()
        .events
        .iter()
        .filter(|e| e.message.contains("closed without merge"))
        .count();
    assert_eq!(closed_events_after_second, 1);

    // If PR is reopened and later closed again, notify once more.
    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        GhPrSnapshot {
            url: fx.pr_url.clone(),
            state: GhPrState::Open,
            feedback: vec![],
        }
    ));
    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        closed_snap
    ));
    let closed_events_after_reclose = engine
        .state()
        .events
        .iter()
        .filter(|e| e.message.contains("closed without merge"))
        .count();
    assert_eq!(closed_events_after_reclose, 2);
}

#[test]
fn pr_poll_new_feedback_issues_attention_and_approve_resumes_worker_without_renotifying() {
    let (fx, mut engine, launched) = setup_pr_poll_fixture("feedback-approve", true, 0);

    let feedback_snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![
            GhPrFeedbackItem {
                id: "review:PRR_10".into(),
                kind: GhPrFeedbackKind::ChangesRequested,
                author: "sixeight".into(),
                body: "Please handle timeout errors".into(),
                path: None,
                line: None,
                created_at: None,
            },
            GhPrFeedbackItem {
                id: "inline:PRRC_20".into(),
                kind: GhPrFeedbackKind::InlineComment,
                author: "sixeight".into(),
                body: "Avoid unwrap here".into(),
                path: Some("crates/kura-core/src/pr_poll.rs".into()),
                line: Some(88),
                created_at: None,
            },
        ],
    };

    // Detection emits confirmation AttentionRequest without launching the worker.
    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        feedback_snap.clone()
    ));
    assert!(launched.lock().unwrap().is_empty());
    let pending = engine.state().pending_attentions(None);
    assert_eq!(pending.len(), 1);
    let att_id = pending[0].id.clone();
    assert!(pending[0].title.contains("CHANGES_REQUESTED"));
    assert!(pending[0].context.contains("Please handle timeout errors"));
    assert!(
        pending[0]
            .context
            .contains("crates/kura-core/src/pr_poll.rs:88")
    );
    assert_eq!(
        pending[0].options,
        vec![
            PR_FEEDBACK_APPROVE_OPTION.to_string(),
            PR_FEEDBACK_IGNORE_OPTION.to_string()
        ]
    );

    // Polling the exact same feedback while attention is still pending must not duplicate it.
    assert!(!engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        feedback_snap.clone()
    ));
    assert_eq!(engine.state().pending_attentions(None).len(), 1);

    // Operator approves -> worker resumes via request_changes with formatted feedback.
    engine
        .dispatch(Command::ResolveAttention {
            attention_id: att_id,
            answer: PR_FEEDBACK_APPROVE_OPTION.to_string(),
        })
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 1);
    assert_eq!(
        specs[0].resume_session_id.as_deref(),
        Some("ext-session-63")
    );
    assert!(specs[0].prompt.contains("Please handle timeout errors"));
    assert!(
        specs[0]
            .prompt
            .contains("crates/kura-core/src/pr_poll.rs:88")
    );
    drop(specs);

    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::InProgress
    );
    assert!(engine.state().pending_attentions(None).is_empty());
    assert!(engine.state().pending_pr_feedback_attentions.is_empty());

    // Once back in InReview, polling the already-processed feedback must not re-notify.
    engine
        .state
        .issues
        .iter_mut()
        .find(|i| i.id == fx.sub_id)
        .unwrap()
        .status = IssueStatus::InReview;
    assert!(!engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        feedback_snap
    ));
    assert!(engine.state().pending_attentions(None).is_empty());
}

#[test]
fn pr_poll_ignore_and_dismiss_mark_feedback_read_without_launching_worker() {
    let (fx, mut engine, launched) = setup_pr_poll_fixture("feedback-ignore", true, 0);

    let first_snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![GhPrFeedbackItem {
            id: "comment:IC_100".into(),
            kind: GhPrFeedbackKind::IssueComment,
            author: "reviewer".into(),
            body: "Just a note".into(),
            path: None,
            line: None,
            created_at: None,
        }],
    };
    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        first_snap.clone()
    ));
    let att_id = engine.state().pending_attentions(None)[0].id.clone();

    engine
        .dispatch(Command::ResolveAttention {
            attention_id: att_id,
            answer: PR_FEEDBACK_IGNORE_OPTION.to_string(),
        })
        .unwrap();

    assert!(launched.lock().unwrap().is_empty());
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::InReview
    );
    assert!(engine.state().pending_attentions(None).is_empty());

    // Re-polling the ignored comment does not re-notify.
    assert!(!engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        first_snap
    ));
    assert!(engine.state().pending_attentions(None).is_empty());

    // A brand-new comment triggers a new attention; dismissing it also marks it as read.
    let second_snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![
            GhPrFeedbackItem {
                id: "comment:IC_100".into(),
                kind: GhPrFeedbackKind::IssueComment,
                author: "reviewer".into(),
                body: "Just a note".into(),
                path: None,
                line: None,
                created_at: None,
            },
            GhPrFeedbackItem {
                id: "comment:IC_101".into(),
                kind: GhPrFeedbackKind::IssueComment,
                author: "reviewer".into(),
                body: "Another note".into(),
                path: None,
                line: None,
                created_at: None,
            },
        ],
    };
    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        second_snap.clone()
    ));
    let att2_id = engine.state().pending_attentions(None)[0].id.clone();
    engine
        .dispatch(Command::DismissAttention {
            attention_id: att2_id,
        })
        .unwrap();

    assert!(launched.lock().unwrap().is_empty());
    assert!(!engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-63",
        &fx.pr_url,
        second_snap
    ));
    assert!(engine.state().pending_attentions(None).is_empty());
}

#[test]
fn pr_poll_interval_zero_disables_polling() {
    let (_fx, mut engine, _launched) = setup_pr_poll_fixture("interval-zero", true, 0);

    for _ in 0..16 {
        engine.dispatch(Command::Tick).unwrap();
    }

    let in_flight = matches!(
        &engine.mode,
        EngineMode::Live {
            pr_poll_in_flight: true,
            ..
        }
    );
    assert!(!in_flight, "pr_poll_interval_secs = 0 must disable polling");
}
