use super::*;
use std::process::Command as ProcessCommand;

#[test]
fn demo_engine_rejects_approve_create_pr_and_run_review_on_conflict() {
    let mut engine = KuraEngine::with_demo_data();
    let core101 = engine
        .state()
        .issues
        .iter()
        .find(|i| i.key == "CORE-101")
        .unwrap()
        .id
        .clone();

    if let Some(issue) = engine.state.issues.iter_mut().find(|i| i.id == core101) {
        issue.pr_url = None;
        issue.review_summary = Some(ReviewSummary {
            base_branch: "main".into(),
            commits_ahead: 1,
            files_changed: 1,
            insertions: 4,
            deletions: 2,
            has_uncommitted_changes: false,
            commit_subjects: vec!["abc1234 feat: update auth".into()],
            conflict_files: vec!["src/auth.rs".into()],
        });
    }

    let approve_err = engine
        .dispatch(Command::ApproveIssue {
            issue_id: core101.clone(),
        })
        .unwrap_err();
    assert!(
        format!("{approve_err:#}").contains("Merge conflict in src/auth.rs"),
        "got: {approve_err:#}"
    );

    let pr_err = engine
        .dispatch(Command::CreatePullRequest {
            issue_id: core101.clone(),
            draft: true,
        })
        .unwrap_err();
    assert!(
        format!("{pr_err:#}").contains("Merge conflict in src/auth.rs"),
        "got: {pr_err:#}"
    );

    let review_err = engine
        .dispatch(Command::RunReview {
            issue_id: core101.clone(),
        })
        .unwrap_err();
    assert!(
        format!("{review_err:#}").contains("Merge conflict in src/auth.rs"),
        "got: {review_err:#}"
    );
    assert!(!engine.state().has_running_review(&core101));
}

#[test]
fn live_engine_rejects_approve_create_pr_and_run_review_when_origin_base_conflicts() {
    let base = std::env::temp_dir().join(format!(
        "kura-engine-conflict-guards-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let bare = base.join("origin.git");
    let repo = base.join("repo");
    let other = base.join("other");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&bare).unwrap();
    fs::create_dir_all(&repo).unwrap();

    let run_git = |dir: &Path, args: &[&str]| {
        let out = ProcessCommand::new("git")
            .current_dir(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} in {} failed: {}",
            args,
            dir.display(),
            String::from_utf8_lossy(&out.stderr)
        );
    };

    run_git(&bare, &["init", "--bare", "-b", "main"]);
    run_git(&repo, &["init", "-b", "main"]);
    run_git(&repo, &["config", "user.email", "test@kura.dev"]);
    run_git(&repo, &["config", "user.name", "Kura Test"]);
    fs::write(repo.join("README.md"), "initial\n").unwrap();
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-m", "Init"]);
    run_git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
    run_git(&repo, &["push", "-u", "origin", "main"]);

    let (wt, branch) = ensure_worktree(&repo, "main", &wt_root, "kura", "ENG-88").unwrap();
    fs::write(wt.join("README.md"), "worker change\n").unwrap();
    ensure_worktree_committed(&wt, "ENG-88", "Worker edit").unwrap();

    // Advance origin/main via a second clone so local `main` stays stale
    run_git(
        &base,
        &["clone", bare.to_str().unwrap(), other.to_str().unwrap()],
    );
    run_git(&other, &["config", "user.email", "other@kura.dev"]);
    run_git(&other, &["config", "user.name", "Other"]);
    fs::write(other.join("README.md"), "origin main change\n").unwrap();
    run_git(&other, &["add", "README.md"]);
    run_git(&other, &["commit", "-m", "Origin edit"]);
    run_git(&other, &["push", "origin", "main"]);
    run_git(&repo, &["fetch", "origin"]);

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
        repos: vec![crate::config::RepoConfig {
            id: "repo-1".into(),
            name: "kura".into(),
            path: repo.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
            ..Default::default()
        }],
        ..Default::default()
    };

    let issue_id = IssueId("lin-sub-88".into());
    let now = Utc::now();
    let initial = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![Issue {
            id: issue_id.clone(),
            key: "ENG-88".into(),
            title: "Conflict test".into(),
            description: String::new(),
            repo_id: RepoId("repo-1".into()),
            kind: IssueKind::Parent,
            status: IssueStatus::InReview,
            linear_url: "https://linear.app/test/ENG-88".into(),
            branch_name: Some(branch),
            pr_url: None,
            review_summary: Some(ReviewSummary {
                base_branch: "main".into(),
                commits_ahead: 1,
                files_changed: 1,
                insertions: 1,
                deletions: 1,
                has_uncommitted_changes: false,
                commit_subjects: vec!["ENG-88: Worker edit".into()],
                conflict_files: vec![],
            }),
            agent_review: Some(AgentReview {
                verdict: ReviewVerdict::Approved,
                summary: "Looks good".into(),
                findings: vec![],
                round: 1,
                reviewed_at: now,
                auto_fix_dispatched: false,
                auto_fix_limit_reached: false,
            }),
            linear_fields: None,
            review_muted: false,
        }],
        sessions: vec![AgentSession {
            id: SessionId("sess-88".into()),
            issue_id: issue_id.clone(),
            repo_id: RepoId("repo-1".into()),
            role: SessionRole::SubWorker,
            status: SessionStatus::Completed,
            backend: AgentBackend::ClaudeCode,
            model: "sonnet".into(),
            effort: None,
            external_session_id: None,
            worktree_path: Some(wt.to_string_lossy().to_string()),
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
    };

    let mut engine = KuraEngine::live_with_backends(
        cfg,
        Box::new(InMemoryStore::new(initial)),
        Box::new(WorkspaceTestRunner),
    )
    .unwrap();

    // 1) ApproveIssue is rejected because of origin/main conflict
    let approve_err = engine
        .dispatch(Command::ApproveIssue {
            issue_id: issue_id.clone(),
        })
        .unwrap_err();
    assert!(
        format!("{approve_err:#}").contains("Merge conflict in README.md"),
        "got: {approve_err:#}"
    );
    assert_eq!(
        engine.state().issue_by_id(&issue_id).unwrap().status,
        IssueStatus::InReview
    );

    // 2) CreatePullRequest is rejected because of origin/main conflict
    let pr_err = engine
        .dispatch(Command::CreatePullRequest {
            issue_id: issue_id.clone(),
            draft: true,
        })
        .unwrap_err();
    assert!(
        format!("{pr_err:#}").contains("Merge conflict in README.md"),
        "got: {pr_err:#}"
    );

    // 3) RunReview is rejected and preserves existing agent_review
    let review_err = engine
        .dispatch(Command::RunReview {
            issue_id: issue_id.clone(),
        })
        .unwrap_err();
    assert!(
        format!("{review_err:#}").contains("Merge conflict in README.md"),
        "got: {review_err:#}"
    );
    assert!(!engine.state().has_running_review(&issue_id));
    let issue = engine.state().issue_by_id(&issue_id).unwrap();
    assert!(
        issue.agent_review.is_some(),
        "rejected RunReview must not clear existing agent_review"
    );
    assert_eq!(
        issue.review_summary.as_ref().unwrap().conflict_files,
        vec!["README.md".to_string()]
    );

    let _ = fs::remove_dir_all(&base);
}
