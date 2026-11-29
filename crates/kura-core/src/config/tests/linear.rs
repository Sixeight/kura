use super::*;

#[test]
fn linear_assignee_parses_unset_single_and_list_from_toml() {
    let unset: KuraConfig = toml::from_str("").unwrap();
    assert!(unset.linear.assignee.is_empty());
    assert!(unset.linear.normalized_assignees().is_empty());
    assert_eq!(unset.linear.assignee_filter_display(), None);

    let single: KuraConfig = toml::from_str(
        r#"
[linear]
assignee = "me"
"#,
    )
    .unwrap();
    assert_eq!(single.linear.assignee, vec!["me"]);
    assert_eq!(single.linear.normalized_assignees(), vec!["me"]);
    assert_eq!(
        single.linear.assignee_filter_display().as_deref(),
        Some("me")
    );

    let list: KuraConfig = toml::from_str(
        r#"
[linear]
assignee = [" me ", "", "alice@example.com", "  "]
"#,
    )
    .unwrap();
    assert_eq!(
        list.linear.normalized_assignees(),
        vec!["me", "alice@example.com"]
    );
    assert_eq!(
        list.linear.assignee_filter_display().as_deref(),
        Some("me, alice@example.com")
    );
}

#[test]
fn linear_workspaces_parse_inherit_override_and_group_repos() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key = "lin_default"
label = "kura"
assignee = "me"

[linear.workspaces.work]
api_key = "lin_work"
label = "ship"
assignee = ["alice@example.com", "bob"]

[linear.workspaces.oss]
api_key = "lin_oss"
label = ""
assignee = []

[linear.workspaces.inherit_filters]
api_key = "lin_inherit"

[linear.workspaces.missing_key]
api_key_env = "KURA_TEST_UNSET_WORKSPACE_KEY"

[[repos]]
id = "personal"
name = "personal"
path = "/tmp/personal"
linear_team = "SIX"

[[repos]]
id = "work-api"
name = "work-api"
path = "/tmp/work-api"
linear_workspace = "work"
linear_team = "ENG"
linear_label = "repo:api"

[[repos]]
id = "work-web"
name = "work-web"
path = "/tmp/work-web"
linear_workspace = "work"
linear_team = "ENG"
linear_label = "repo:web"

[[repos]]
id = "oss-repo"
name = "oss-repo"
path = "/tmp/oss"
linear_workspace = "oss"
linear_team = "OSS"

[[repos]]
id = "inherit-repo"
name = "inherit-repo"
path = "/tmp/inherit"
linear_workspace = "inherit_filters"
linear_team = "INH"

[[repos]]
id = "broken-repo"
name = "broken-repo"
path = "/tmp/broken"
linear_workspace = "does-not-exist"
linear_team = "ERR"
"#,
    )
    .unwrap();

    let groups = cfg.linear_workspace_groups();
    let names: Vec<&str> = groups.iter().map(|(ws, _)| ws.display_name()).collect();
    // Default workspace comes first, followed by named workspaces alphabetically.
    assert_eq!(
        names,
        vec![
            "default",
            "does-not-exist",
            "inherit_filters",
            "oss",
            "work"
        ]
    );

    let default_ws = &groups[0].0;
    assert_eq!(default_ws.api_key.as_deref(), Some("lin_default"));
    assert_eq!(default_ws.normalized_label(), Some("kura"));
    assert_eq!(default_ws.normalized_assignees(), vec!["me"]);
    assert!(!default_ws.undefined);

    let undefined_ws = &groups[1].0;
    assert!(undefined_ws.undefined);
    assert_eq!(undefined_ws.api_key, None);
    assert!(undefined_ws.api_key_hint().contains("does-not-exist"));

    let inherit_ws = &groups[2].0;
    assert_eq!(inherit_ws.api_key.as_deref(), Some("lin_inherit"));
    assert_eq!(inherit_ws.normalized_label(), Some("kura"));
    assert_eq!(inherit_ws.normalized_assignees(), vec!["me"]);

    let oss_ws = &groups[3].0;
    assert_eq!(oss_ws.api_key.as_deref(), Some("lin_oss"));
    assert_eq!(oss_ws.normalized_label(), None);
    assert!(oss_ws.normalized_assignees().is_empty());

    let (work_ws, work_repos) = &groups[4];
    assert_eq!(work_ws.api_key.as_deref(), Some("lin_work"));
    assert_eq!(work_ws.normalized_label(), Some("ship"));
    assert_eq!(
        work_ws.normalized_assignees(),
        vec!["alice@example.com", "bob"]
    );
    let work_repo_ids: Vec<&str> = work_repos.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(work_repo_ids, vec!["work-api", "work-web"]);

    // Named workspace without an API key does NOT inherit `[linear].api_key`.
    let missing = cfg.linear.resolve_workspace(Some("missing_key"));
    assert!(!missing.undefined);
    assert_eq!(missing.api_key, None);
    assert!(
        missing
            .api_key_hint()
            .contains("KURA_TEST_UNSET_WORKSPACE_KEY")
    );

    // `repos_in_linear_workspace` scopes strictly to that workspace.
    let default_repos = cfg.repos_in_linear_workspace(None);
    assert_eq!(default_repos.len(), 1);
    assert_eq!(default_repos[0].id, "personal");
    assert_eq!(cfg.repos_in_linear_workspace(Some("work")).len(), 2);
}

#[test]
fn linear_comments_defaults_to_all_enabled_and_parses_overrides() {
    let unset: KuraConfig = toml::from_str("").unwrap();
    assert_eq!(unset.linear.comments, LinearCommentsConfig::default());
    assert!(unset.linear.comments.enabled);
    assert!(unset.linear.comments.on_worker_completed);
    assert!(unset.linear.comments.on_pr_created);
    assert!(unset.linear.comments.on_review_completed);
    assert!(unset.linear.comments.on_approved);

    let partial: KuraConfig = toml::from_str(
        r#"
[linear.comments]
on_pr_created = false
on_review_completed = false
"#,
    )
    .unwrap();
    assert!(partial.linear.comments.enabled);
    assert!(partial.linear.comments.on_worker_completed);
    assert!(!partial.linear.comments.on_pr_created);
    assert!(!partial.linear.comments.on_review_completed);
    assert!(partial.linear.comments.on_approved);

    let disabled: KuraConfig = toml::from_str(
        r#"
[linear.comments]
enabled = false
"#,
    )
    .unwrap();
    assert!(!disabled.linear.comments.enabled);
    assert!(disabled.linear.comments.on_worker_completed);
}

#[test]
fn linear_comments_persists_across_save_and_reload() {
    let dir = std::env::temp_dir().join(format!(
        "kura-linear-comments-save-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let mut cfg = KuraConfig::default();
    cfg.linear.comments.on_review_completed = false;
    cfg.linear.comments.on_approved = false;
    cfg.save_preserving_comments(&path).unwrap();

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded.linear.comments, cfg.linear.comments);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn linear_auto_start_in_progress_defaults_false_and_persists() {
    let unset: KuraConfig = toml::from_str("").unwrap();
    assert!(!unset.linear.auto_start_in_progress);
    assert!(!KuraConfig::default().linear.auto_start_in_progress);

    let enabled: KuraConfig = toml::from_str(
        r#"
[linear]
auto_start_in_progress = true
"#,
    )
    .unwrap();
    assert!(enabled.linear.auto_start_in_progress);
    assert!(
        unset.restart_required_changes(&enabled).is_empty(),
        "auto_start_in_progress should be hot-reloadable"
    );

    let dir = std::env::temp_dir().join(format!(
        "kura-linear-auto-start-save-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    KuraConfig::write_starter_config(&path, &dir).unwrap();
    let starter_raw = fs::read_to_string(&path).unwrap();
    assert!(starter_raw.contains("auto_start_in_progress = false"));
    let mut cfg = KuraConfig::load(&path).unwrap();
    assert!(!cfg.linear.auto_start_in_progress);

    cfg.linear.auto_start_in_progress = true;
    cfg.save_preserving_comments(&path).unwrap();
    let reloaded = KuraConfig::load(&path).unwrap();
    assert!(reloaded.linear.auto_start_in_progress);

    cfg.linear.auto_start_in_progress = false;
    cfg.save_preserving_comments(&path).unwrap();
    let reloaded_off = KuraConfig::load(&path).unwrap();
    assert!(!reloaded_off.linear.auto_start_in_progress);

    let _ = fs::remove_dir_all(&dir);
}
