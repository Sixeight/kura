use super::*;
use crate::ReviewOwner;
use crate::pr_poll::{GhPrFeedbackItem, GhPrFeedbackKind, GhPrSnapshot, GhPrState};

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
        Vec::new()
    }
}

fn make_team_issue(id: &str, key: &str, repo_id: &str, pr_url: Option<&str>) -> Issue {
    Issue {
        id: IssueId(id.into()),
        key: key.into(),
        title: format!("Title {key}"),
        description: String::new(),
        repo_id: RepoId(repo_id.into()),
        kind: IssueKind::Parent,
        status: IssueStatus::InReview,
        linear_url: format!("https://linear.app/test/issue/{key}"),
        branch_name: Some(format!("kura/{}", key.to_ascii_lowercase())),
        pr_url: pr_url.map(str::to_string),
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    }
}

#[test]
fn pending_reviews_keeps_team_repo_issue_until_pr_is_created_then_excludes_it() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[[repos]]
id = "repo-team"
name = "team-app"
path = "."
linear_team = "TEAM"
review_owner = "team"

[[repos]]
id = "repo-self"
name = "solo-app"
path = "."
linear_team = "SOLO"
review_owner = "self"
"#,
    )
    .unwrap();

    let snapshot = StateSnapshot {
        repos: cfg.repositories(),
        issues: vec![
            make_team_issue("t-no-pr", "TEAM-1", "repo-team", None),
            make_team_issue(
                "t-with-pr",
                "TEAM-2",
                "repo-team",
                Some("https://github.com/acme/team-app/pull/10"),
            ),
            make_team_issue(
                "s-with-pr",
                "SOLO-1",
                "repo-self",
                Some("https://github.com/acme/solo-app/pull/5"),
            ),
        ],
        ..Default::default()
    };

    assert!(snapshot.is_awaiting_pr_for_team_review(&snapshot.issues[0]));
    assert!(!snapshot.is_awaiting_team_review(&snapshot.issues[0]));

    assert!(!snapshot.is_awaiting_pr_for_team_review(&snapshot.issues[1]));
    assert!(snapshot.is_awaiting_team_review(&snapshot.issues[1]));

    assert!(!snapshot.is_awaiting_pr_for_team_review(&snapshot.issues[2]));
    assert!(!snapshot.is_awaiting_team_review(&snapshot.issues[2]));

    let pending_keys: Vec<&str> = snapshot
        .pending_reviews(None)
        .into_iter()
        .map(|i| i.key.as_str())
        .collect();
    assert_eq!(pending_keys, vec!["TEAM-1", "SOLO-1"]);
}

#[test]
fn team_repo_pr_feedback_still_surfaces_as_attention_and_merge_marks_done() {
    let cfg: KuraConfig = toml::from_str(
        r#"
assess_before_human = false

[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[review]
owner = "team"

[[repos]]
id = "repo-team"
name = "team-app"
path = "."
linear_team = "TEAM"
"#,
    )
    .unwrap();

    let issue_id = IssueId("t-pr".into());
    let repo_id = RepoId("repo-team".into());
    let pr_url = "https://github.com/acme/team-app/pull/42";
    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![make_team_issue(
                "t-pr",
                "TEAM-42",
                "repo-team",
                Some(pr_url),
            )],
            ..Default::default()
        })
        .unwrap();

    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(NoopRunner)).unwrap();

    // Open PR in team repo -> excluded from self-review Inbox, and heartbeat treats system as idle
    assert!(engine.state().pending_reviews(None).is_empty());
    assert!(engine.is_system_idle_for_heartbeat());

    // Teammate posts CHANGES_REQUESTED on GitHub -> surfaces as AttentionRequest in Inbox
    let changed = engine.apply_pr_poll_snapshot(
        &issue_id,
        &repo_id,
        "TEAM-42",
        pr_url,
        GhPrSnapshot {
            url: pr_url.into(),
            state: GhPrState::Open,
            feedback: vec![GhPrFeedbackItem {
                id: "review:PRR_1".into(),
                kind: GhPrFeedbackKind::ChangesRequested,
                author: "teammate".into(),
                body: "Please handle nil case".into(),
                path: None,
                line: None,
                created_at: None,
            }],
        },
    );
    assert!(changed);
    assert_eq!(engine.state().pending_attentions(None).len(), 1);
    assert!(!engine.is_system_idle_for_heartbeat());

    // Teammate later merges the PR -> marks issue Done and clears pending attention
    let merged = engine.apply_pr_poll_snapshot(
        &issue_id,
        &repo_id,
        "TEAM-42",
        pr_url,
        GhPrSnapshot {
            url: pr_url.into(),
            state: GhPrState::Merged,
            feedback: vec![],
        },
    );
    assert!(merged);
    assert_eq!(
        engine.state().issue_by_id(&issue_id).unwrap().status,
        IssueStatus::Done
    );
    assert!(engine.state().pending_attentions(None).is_empty());
}

#[test]
fn config_hot_reload_updates_repository_review_owner() {
    let dir = std::env::temp_dir().join(format!(
        "kura-team-review-reload-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.toml");

    let initial_toml = r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[review]
owner = "self"

[[repos]]
id = "repo-1"
name = "team-app"
path = "."
linear_team = "TEAM"
"#;
    fs::write(&cfg_path, initial_toml).unwrap();
    let cfg = KuraConfig::load(&cfg_path).unwrap();

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![make_team_issue(
                "t-1",
                "TEAM-1",
                "repo-1",
                Some("https://github.com/acme/team-app/pull/1"),
            )],
            ..Default::default()
        })
        .unwrap();

    let mut engine = KuraEngine::live_with_backends_and_config_path(
        cfg,
        Some((cfg_path.clone(), initial_toml.to_string())),
        Box::new(store),
        Box::new(NoopRunner),
    )
    .unwrap();

    // Initially `self`: PR-backed InReview issue appears in pending_reviews
    assert_eq!(engine.state().pending_reviews(None).len(), 1);

    // Hot-reload to `owner = "team"`
    let updated_toml = initial_toml.replace("owner = \"self\"", "owner = \"team\"");
    fs::write(&cfg_path, updated_toml).unwrap();
    assert!(engine.reload_config_if_changed());

    assert_eq!(
        engine.state().repo_review_owner(&RepoId("repo-1".into())),
        ReviewOwner::Team
    );
    assert!(engine.state().pending_reviews(None).is_empty());

    let _ = fs::remove_dir_all(&dir);
}
