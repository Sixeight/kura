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
    assert!(base.restart_required_changes(&hot).is_empty());

    let mut needs_restart = base.clone();
    needs_restart.claude.binary = "/custom/claude".into();
    needs_restart.storage.socket_path = "/tmp/other.sock".into();
    let notes = base.restart_required_changes(&needs_restart);
    assert!(notes.contains(&"claude.binary"));
    assert!(notes.contains(&"storage.socket_path"));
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
