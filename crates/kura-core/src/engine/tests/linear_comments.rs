use super::*;
use crate::config::LinearCommentsConfig;
use crate::linear_comment::{CommentPostJob, CommentPostResult, LinearCommentEvent};
use std::process::Command as ProcessCommand;

struct CommentTestRunner;

impl AgentRunner for CommentTestRunner {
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

fn comment_test_engine(
    comments: LinearCommentsConfig,
    with_linear_client: bool,
) -> (
    KuraEngine,
    mpsc::Receiver<CommentPostJob>,
    mpsc::Sender<CommentPostResult>,
) {
    let mut cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[review]
auto_review = false

[[repos]]
id = "repo-1"
name = "repo-one"
path = "."
default_branch = "main"
linear_team = "ENG"
"#,
    )
    .unwrap();
    cfg.linear.comments = comments;

    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(CommentTestRunner)).unwrap();

    if with_linear_client && let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear
            .by_workspace
            .insert(None, LinearClient::new("test-key".into()).unwrap());
    }

    let (job_tx, job_rx) = mpsc::channel();
    let (res_tx, res_rx) = mpsc::channel();
    engine.linear_comment_pusher = Some(CommentPusher {
        jobs: job_tx,
        results: res_rx,
    });
    (engine, job_rx, res_tx)
}

fn sample_issue(id: &str, key: &str, status: IssueStatus) -> Issue {
    Issue {
        id: IssueId(id.into()),
        key: key.into(),
        title: format!("{key} title"),
        description: String::new(),
        repo_id: RepoId("repo-1".into()),
        kind: IssueKind::Parent,
        status,
        linear_url: format!("https://linear.app/sixeight/issue/{key}"),
        branch_name: Some(format!("kura/{}", key.to_lowercase())),
        pr_url: None,
        review_summary: Some(ReviewSummary {
            base_branch: "main".into(),
            commits_ahead: 2,
            files_changed: 3,
            insertions: 45,
            deletions: 7,
            has_uncommitted_changes: false,
            commit_subjects: vec!["a1b2c3d feat: implement".into()],
            conflict_files: vec![],
        }),
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    }
}

#[test]
fn worker_completed_posts_formatted_summary_comment() {
    let (mut engine, job_rx, _res_tx) = comment_test_engine(LinearCommentsConfig::default(), true);
    let issue_id = IssueId("issue-1".into());
    let repo_id = RepoId("repo-1".into());
    let session_id = SessionId("worker-1".into());

    engine
        .state
        .issues
        .push(sample_issue("issue-1", "SIX-67", IssueStatus::InProgress));
    engine.state.sessions.push(AgentSession {
        id: session_id.clone(),
        issue_id: issue_id.clone(),
        repo_id: repo_id.clone(),
        role: SessionRole::SubWorker,
        status: SessionStatus::Running,
        backend: AgentBackend::ClaudeCode,
        model: "opus".into(),
        effort: None,
        external_session_id: None,
        worktree_path: None,
        progress_pct: 50,
        tokens_used: 0,
        token_usage: TokenUsage::default(),
        started_at: Utc::now(),
        updated_at: Utc::now(),
        logs: vec![],
        final_report: None,
        progress: SessionProgress::default(),
    });

    engine.handle_live_worker_finished(
        &session_id,
        &issue_id,
        &repo_id,
        true,
        "実装完了しました。ユニットテスト通過済み。",
        None,
    );

    let jobs: Vec<CommentPostJob> = job_rx.try_iter().collect();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].issue_id, "issue-1");
    assert_eq!(jobs[0].issue_key, "SIX-67");
    assert_eq!(jobs[0].event, LinearCommentEvent::WorkerCompleted);
    assert!(jobs[0].body.contains("### Implementation Completed"));
    assert!(jobs[0].body.contains("`kura/six-67`"));
    assert!(
        jobs[0]
            .body
            .contains("実装完了しました。ユニットテスト通過済み。")
    );
}

#[test]
fn pr_created_posts_single_comment_through_shared_pipeline() {
    let (mut engine, job_rx, _res_tx) = comment_test_engine(LinearCommentsConfig::default(), true);
    engine
        .state
        .issues
        .push(sample_issue("issue-2", "SIX-68", IssueStatus::InReview));

    let pr_url = "https://github.com/Sixeight/kura/pull/99";
    engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("issue-2".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "SIX-68".into(),
        result: Ok(pr_url.into()),
    });

    let jobs: Vec<CommentPostJob> = job_rx.try_iter().collect();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].issue_id, "issue-2");
    assert_eq!(jobs[0].event, LinearCommentEvent::PrCreated);
    assert!(jobs[0].body.contains("### Pull Request Created"));
    assert!(jobs[0].body.contains(pr_url));
    assert!(jobs[0].body.contains("`kura/six-68`"));
    assert!(jobs[0].body.contains("3 file(s), +45 / -7"));
}

#[test]
fn review_completed_posts_verdict_findings_and_autofix_status() {
    let (mut engine, job_rx, _res_tx) = comment_test_engine(LinearCommentsConfig::default(), true);
    let issue_id = IssueId("issue-3".into());
    let repo_id = RepoId("repo-1".into());
    let session_id = SessionId("review-1".into());

    engine
        .state
        .issues
        .push(sample_issue("issue-3", "SIX-69", IssueStatus::InReview));
    engine.state.sessions.push(AgentSession {
        id: session_id.clone(),
        issue_id: issue_id.clone(),
        repo_id: repo_id.clone(),
        role: SessionRole::Reviewer,
        status: SessionStatus::Running,
        backend: AgentBackend::ClaudeCode,
        model: "sonnet".into(),
        effort: None,
        external_session_id: None,
        worktree_path: None,
        progress_pct: 50,
        tokens_used: 0,
        token_usage: TokenUsage::default(),
        started_at: Utc::now(),
        updated_at: Utc::now(),
        logs: vec![],
        final_report: None,
        progress: SessionProgress::default(),
    });

    let output = serde_json::json!({
        "verdict": "approve",
        "summary": "All checks passed with clean diff.",
        "findings": [
            {
                "severity": "suggestion",
                "file": "src/linear_comment.rs",
                "message": "Consider documenting truncation limit"
            }
        ],
        "feedback_for_worker": null
    });

    engine.handle_live_review_finished(
        &session_id,
        &issue_id,
        &repo_id,
        true,
        "",
        Some(output),
        None,
    );

    let jobs: Vec<CommentPostJob> = job_rx.try_iter().collect();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].event, LinearCommentEvent::ReviewCompleted);
    assert!(
        jobs[0]
            .body
            .contains("### AI Review Completed (Round 1) — Approved")
    );
    assert!(jobs[0].body.contains("All checks passed with clean diff."));
    assert!(jobs[0].body.contains("`src/linear_comment.rs`"));
    assert!(jobs[0].body.contains("- **Auto-fix**: Not dispatched"));
}

#[test]
fn pr_merged_and_local_approve_post_approved_comments() {
    // 1) GitHub PR merge path
    let (mut engine, job_rx, _res_tx) = comment_test_engine(LinearCommentsConfig::default(), true);
    let mut pr_issue = sample_issue("issue-4", "SIX-70", IssueStatus::InReview);
    pr_issue.pr_url = Some("https://github.com/Sixeight/kura/pull/100".into());
    engine.state.issues.push(pr_issue);

    engine.apply_review_job_result(ReviewJobResult::PrMerged {
        issue_id: IssueId("issue-4".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "SIX-70".into(),
        worktree_path: None,
        branch_name: Some("kura/six-70".into()),
        result: Ok(()),
    });

    let jobs: Vec<CommentPostJob> = job_rx.try_iter().collect();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[0].event, LinearCommentEvent::Approved);
    assert!(jobs[0].body.contains("### Approved & Merged"));
    assert!(jobs[0].body.contains("GitHub PR"));
    assert!(
        jobs[0]
            .body
            .contains("https://github.com/Sixeight/kura/pull/100")
    );
    assert!(jobs[0].body.contains("`kura/six-70`"));

    // 2) Local merge path (`approve_issue`)
    let base = std::env::temp_dir().join(format!(
        "kura-local-approve-comment-{}",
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
    git(&["checkout", "-b", "kura/six-71"]);
    fs::write(repo_dir.join("feature.txt"), "feature\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "feat: add feature"]);
    git(&["checkout", "main"]);

    let (mut local_engine, local_rx, _local_res_tx) =
        comment_test_engine(LinearCommentsConfig::default(), true);
    local_engine.state.repos[0].local_path = repo_dir.to_string_lossy().to_string();
    if let EngineMode::Live { config, .. } = &mut local_engine.mode {
        config.repos[0].path = repo_dir.to_string_lossy().to_string();
        config.review.cleanup_worktree_on_approve = false;
        config.review.local_merge_strategy = crate::config::LocalMergeStrategy::Squash;
    }
    local_engine
        .state
        .issues
        .push(sample_issue("issue-5", "SIX-71", IssueStatus::InReview));

    local_engine
        .approve_issue(&IssueId("issue-5".into()))
        .unwrap();

    let local_jobs: Vec<CommentPostJob> = local_rx.try_iter().collect();
    assert_eq!(local_jobs.len(), 1);
    assert_eq!(local_jobs[0].event, LinearCommentEvent::Approved);
    assert!(local_jobs[0].body.contains("### Approved & Merged"));
    assert!(local_jobs[0].body.contains("Local (squash) into `main`"));
    assert!(local_jobs[0].body.contains("`kura/six-71`"));

    let _ = fs::remove_dir_all(&base);
}

#[test]
fn config_flags_and_missing_client_and_demo_mode_gate_comments() {
    // Master switch disabled -> no comments posted
    let (mut engine, job_rx, _) = comment_test_engine(
        LinearCommentsConfig {
            enabled: false,
            ..Default::default()
        },
        true,
    );
    engine
        .state
        .issues
        .push(sample_issue("issue-1", "SIX-67", IssueStatus::InReview));
    engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("issue-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "SIX-67".into(),
        result: Ok("https://github.com/Sixeight/kura/pull/1".into()),
    });
    assert!(job_rx.try_recv().is_err());

    // Per-event switch disabled -> only that event suppressed
    let (mut engine, job_rx, _) = comment_test_engine(
        LinearCommentsConfig {
            on_pr_created: false,
            ..Default::default()
        },
        true,
    );
    engine
        .state
        .issues
        .push(sample_issue("issue-1", "SIX-67", IssueStatus::InReview));
    engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("issue-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "SIX-67".into(),
        result: Ok("https://github.com/Sixeight/kura/pull/1".into()),
    });
    assert!(job_rx.try_recv().is_err());

    engine.apply_review_job_result(ReviewJobResult::PrMerged {
        issue_id: IssueId("issue-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "SIX-67".into(),
        worktree_path: None,
        branch_name: Some("kura/six-67".into()),
        result: Ok(()),
    });
    let merged_job = job_rx.try_recv().unwrap();
    assert_eq!(merged_job.event, LinearCommentEvent::Approved);

    // No Linear client configured -> skipped
    let (mut no_client_engine, no_client_rx, _) =
        comment_test_engine(LinearCommentsConfig::default(), false);
    no_client_engine
        .state
        .issues
        .push(sample_issue("issue-1", "SIX-67", IssueStatus::InReview));
    no_client_engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("issue-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "SIX-67".into(),
        result: Ok("https://github.com/Sixeight/kura/pull/1".into()),
    });
    assert!(no_client_rx.try_recv().is_err());

    // Demo mode -> pusher is None and posting is a no-op
    let demo = KuraEngine::with_demo_data();
    assert!(demo.linear_comment_pusher.is_none());
}

#[test]
fn failed_comment_post_is_logged_in_tick_live_without_blocking() {
    let (mut engine, _job_rx, res_tx) = comment_test_engine(LinearCommentsConfig::default(), true);
    res_tx
        .send(CommentPostResult {
            issue_id: "issue-1".into(),
            issue_key: "SIX-67".into(),
            event: LinearCommentEvent::WorkerCompleted,
            outcome: Err("Linear API returned HTTP 500".into()),
        })
        .unwrap();

    engine.dispatch(Command::Tick).unwrap();

    assert!(engine.state().events.iter().any(|e| {
        e.issue_key.as_deref() == Some("SIX-67")
            && e.message
                .contains("Failed to post Linear worker completion comment for SIX-67")
            && e.message.contains("HTTP 500")
    }));
}

#[test]
fn hot_reload_applies_linear_comments_toggle_immediately() {
    let base = std::env::temp_dir().join(format!(
        "kura-comments-hot-reload-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&base).unwrap();
    let cfg_path = base.join("config.toml");

    let initial_toml = r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[linear.comments]
enabled = true
on_pr_created = true

[[repos]]
id = "repo-1"
name = "repo-one"
path = "."
default_branch = "main"
linear_team = "ENG"
"#;
    fs::write(&cfg_path, initial_toml).unwrap();
    let initial_cfg = KuraConfig::load(&cfg_path).unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine = KuraEngine::live_with_backends_and_config_path(
        initial_cfg,
        Some((cfg_path.clone(), initial_toml.to_string())),
        Box::new(store),
        Box::new(CommentTestRunner),
    )
    .unwrap();
    if let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear
            .by_workspace
            .insert(None, LinearClient::new("test-key".into()).unwrap());
    }
    let (job_tx, job_rx) = mpsc::channel();
    let (_res_tx, res_rx) = mpsc::channel();
    engine.linear_comment_pusher = Some(CommentPusher {
        jobs: job_tx,
        results: res_rx,
    });
    engine
        .state
        .issues
        .push(sample_issue("issue-1", "SIX-67", IssueStatus::InReview));

    // Disable on_pr_created in config.toml and tick 4 times to trigger hot reload
    let updated_toml = initial_toml.replace("on_pr_created = true", "on_pr_created = false");
    fs::write(&cfg_path, updated_toml).unwrap();
    for _ in 0..4 {
        engine.dispatch(Command::Tick).unwrap();
    }

    engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("issue-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "SIX-67".into(),
        result: Ok("https://github.com/Sixeight/kura/pull/42".into()),
    });
    assert!(
        job_rx.try_recv().is_err(),
        "hot-reloaded on_pr_created = false should immediately suppress PR comments"
    );

    let _ = fs::remove_dir_all(&base);
}
