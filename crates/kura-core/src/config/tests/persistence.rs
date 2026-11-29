use super::*;

#[test]
fn save_preserving_comments_roundtrips_and_keeps_comments() {
    let dir = std::env::temp_dir().join(format!(
        "kura-save-cfg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let original = r#"# Top-level user comment
max_concurrent_workers = 3

[linear]
# Keep this comment
api_key_env = "LINEAR_API_KEY"
label = "kura"
sync_interval_secs = 60

[review]
mode = "auto"
pr_creation = "manual"
local_merge_strategy = "merge"
cleanup_worktree_on_approve = true

[ui]
show_backlog = true

[[repos]]
id = "app"
name = "my-app"
path = "/tmp/my-app"
default_branch = "main"
linear_team = "ENG"
"#;
    fs::write(&path, original).unwrap();

    let mut cfg = KuraConfig::load(&path).unwrap();
    cfg.harness = AgentBackend::Codex;
    cfg.max_concurrent_workers = Some(5);
    cfg.linear.label = Some("team-a".into());
    cfg.linear.assignee = vec!["me".into(), "alice@example.com".into()];
    cfg.review.pr_creation = PrCreationMode::AutoDraft;
    cfg.ui.show_backlog = false;
    cfg.codex.worker_model = "gpt-6.2-sol".into();

    cfg.save_preserving_comments(&path).unwrap();

    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# Top-level user comment"));
    assert!(written.contains("# Keep this comment"));
    assert!(written.contains("[codex]"));
    assert!(!written.contains("[grok]"));

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded, cfg);

    // Now add a repository and verify [[repos]] round-trips
    cfg.repos.push(RepoConfig {
        id: "api".into(),
        name: "my-api".into(),
        path: "/tmp/my-api".into(),
        default_branch: "main".into(),
        linear_workspace: None,
        linear_team: "API".into(),
        linear_label: Some("repo:api".into()),
        review_mode: Some(ReviewMode::Local),
        ..Default::default()
    });
    cfg.save_preserving_comments(&path).unwrap();
    let reloaded2 = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded2, cfg);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn restart_required_changes_flags_only_restart_bound_fields() {
    let base = KuraConfig::default();
    let mut hot = base.clone();
    hot.max_concurrent_workers = Some(6);
    hot.linear.sync_interval_secs = 30;
    hot.review.mode = ReviewMode::Local;
    hot.ui.show_backlog = false;
    hot.sandbox.backend = SandboxBackendKind::Nono;
    hot.sandbox.binary = Some("/usr/local/bin/nono".into());
    hot.sandbox.profile = Some("default-profile".into());
    hot.sandbox.allow_dirs = vec!["~/extra".into()];
    hot.sandbox.extra_args = vec!["--verbose".into()];
    hot.claude.binary = "/custom/claude".into();
    hot.claude.sandbox_profile = Some("claude-profile".into());
    hot.antigravity.binary = "/custom/agy".into();
    hot.antigravity.dangerously_skip_permissions = true;
    hot.antigravity.sandbox_profile = Some("agy-profile".into());
    hot.codex.binary = "/custom/codex".into();
    hot.codex.sandbox_profile = Some("codex-profile".into());
    hot.grok.binary = "/custom/grok".into();
    hot.grok.sandbox_profile = Some("grok-profile".into());
    assert!(
        base.restart_required_changes(&hot).is_empty(),
        "hot-reloadable fields should not require restart: {:?}",
        base.restart_required_changes(&hot)
    );

    let mut needs_restart = base.clone();
    needs_restart.storage.db_path = "/tmp/other.db".into();
    needs_restart.storage.socket_path = "/tmp/other.sock".into();
    needs_restart.storage.daemon_log_path = "/tmp/other.log".into();
    let notes = base.restart_required_changes(&needs_restart);
    assert_eq!(
        notes,
        vec![
            "storage.db_path",
            "storage.socket_path",
            "storage.daemon_log_path"
        ]
    );
}

#[cfg(unix)]
#[test]
fn save_preserving_comments_keeps_file_mode() {
    use std::os::unix::fs::PermissionsExt;

    let dir = std::env::temp_dir().join(format!(
        "kura-save-cfg-mode-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    fs::write(&path, "max_concurrent_workers = 3\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

    let mut cfg = KuraConfig::load(&path).unwrap();
    cfg.max_concurrent_workers = Some(5);
    cfg.save_preserving_comments(&path).unwrap();

    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let fresh = dir.join("fresh.toml");
    cfg.save_preserving_comments(&fresh).unwrap();
    let mode = fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn save_preserving_comments_roundtrips_all_harness_models_and_efforts() {
    let dir = std::env::temp_dir().join(format!(
        "kura-save-harness-fields-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let mut cfg = KuraConfig::default();

    cfg.claude.parent_model = "c-parent".into();
    cfg.claude.planner_model = Some("c-planner".into());
    cfg.claude.worker_model = "c-worker".into();
    cfg.claude.review_model = Some("c-review".into());
    cfg.claude.conflict_model = Some("c-conflict".into());
    cfg.claude.pr_draft_model = Some("c-pr-draft".into());
    cfg.claude.parent_effort = Some("low".into());
    cfg.claude.planner_effort = Some("max".into());
    cfg.claude.worker_effort = Some("high".into());
    cfg.claude.review_effort = Some("medium".into());
    cfg.claude.conflict_effort = Some("medium".into());
    cfg.claude.pr_draft_effort = Some("high".into());

    cfg.antigravity.parent_model = "a-parent".into();
    cfg.antigravity.planner_model = Some("a-planner".into());
    cfg.antigravity.worker_model = "a-worker".into();
    cfg.antigravity.review_model = Some("a-review".into());
    cfg.antigravity.conflict_model = Some("a-conflict".into());
    cfg.antigravity.pr_draft_model = Some("a-pr-draft".into());
    cfg.antigravity.parent_effort = Some("low".into());
    cfg.antigravity.planner_effort = Some("xhigh".into());
    cfg.antigravity.worker_effort = Some("high".into());
    cfg.antigravity.review_effort = Some("medium".into());
    cfg.antigravity.conflict_effort = Some("high".into());
    cfg.antigravity.pr_draft_effort = Some("low".into());

    cfg.codex.parent_model = "x-parent".into();
    cfg.codex.planner_model = Some("x-planner".into());
    cfg.codex.worker_model = "x-worker".into();
    cfg.codex.review_model = Some("x-review".into());
    cfg.codex.conflict_model = Some("x-conflict".into());
    cfg.codex.pr_draft_model = Some("x-pr-draft".into());
    cfg.codex.parent_effort = Some("low".into());
    cfg.codex.planner_effort = Some("high".into());
    cfg.codex.worker_effort = Some("medium".into());
    cfg.codex.review_effort = Some("high".into());
    cfg.codex.conflict_effort = Some("medium".into());
    cfg.codex.pr_draft_effort = Some("low".into());

    cfg.grok.parent_model = "g-parent".into();
    cfg.grok.planner_model = Some("g-planner".into());
    cfg.grok.worker_model = "g-worker".into();
    cfg.grok.review_model = Some("g-review".into());
    cfg.grok.conflict_model = Some("g-conflict".into());
    cfg.grok.pr_draft_model = Some("g-pr-draft".into());
    cfg.grok.parent_effort = Some("low".into());
    cfg.grok.planner_effort = Some("high".into());
    cfg.grok.worker_effort = Some("medium".into());
    cfg.grok.review_effort = Some("high".into());
    cfg.grok.conflict_effort = Some("medium".into());
    cfg.grok.pr_draft_effort = Some("low".into());

    cfg.save_preserving_comments(&path).unwrap();
    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded, cfg);

    // Clearing optional fields removes them on save and reloads as None.
    cfg.claude.conflict_model = None;
    cfg.claude.pr_draft_effort = None;
    cfg.antigravity.planner_model = None;
    cfg.codex.review_effort = None;
    cfg.grok.conflict_effort = None;
    cfg.save_preserving_comments(&path).unwrap();
    let reloaded2 = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded2, cfg);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn assess_before_human_defaults_true_and_round_trips_preserving_comments() {
    let default_cfg = KuraConfig::default();
    assert!(default_cfg.assess_before_human);

    let parsed_empty: KuraConfig = toml::from_str("").unwrap();
    assert!(parsed_empty.assess_before_human);

    let dir = std::env::temp_dir().join(format!(
        "kura-cfg-assess-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    fs::write(&path, "# Top comment\nharness = \"claude-code\"\n").unwrap();

    let mut cfg = KuraConfig::load(&path).unwrap();
    assert!(cfg.assess_before_human);

    cfg.assess_before_human = false;
    cfg.save_preserving_comments(&path).unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    assert!(raw.contains("# Top comment"));
    assert!(raw.contains("assess_before_human = false"));

    let reloaded = KuraConfig::load(&path).unwrap();
    assert!(!reloaded.assess_before_human);

    let _ = fs::remove_dir_all(&dir);
}
