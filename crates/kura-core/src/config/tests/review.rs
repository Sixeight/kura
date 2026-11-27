use super::*;

#[test]
fn review_agent_config_defaults_and_overrides() {
    let default_cfg: KuraConfig = toml::from_str("").unwrap();
    assert!(default_cfg.review.auto_review);
    assert_eq!(default_cfg.review.max_auto_fix_rounds, 2);
    let default_settings = default_cfg.agent_settings();
    assert_eq!(default_settings.review_model, "opus");
    assert_eq!(default_settings.review_effort, None);

    let custom: KuraConfig = toml::from_str(
        r#"
[claude]
worker_model = "opus"
review_model = "sonnet"
review_effort = "high"

[review]
auto_review = false
max_auto_fix_rounds = 4
"#,
    )
    .unwrap();
    assert!(!custom.review.auto_review);
    assert_eq!(custom.review.max_auto_fix_rounds, 4);
    let custom_settings = custom.agent_settings();
    assert_eq!(custom_settings.review_model, "sonnet");
    assert_eq!(custom_settings.review_effort.as_deref(), Some("high"));
}

#[test]
fn review_rui_and_pr_poll_defaults() {
    let default_review = ReviewConfig::default();
    assert!(default_review.rui_enabled);
    assert_eq!(default_review.rui_socket_path, None);
    assert_eq!(default_review.pr_poll_interval_secs, 60);

    let empty_cfg: KuraConfig = toml::from_str("").unwrap();
    assert_eq!(empty_cfg.review, default_review);
}

#[test]
fn review_config_is_backward_compatible_with_existing_toml() {
    let legacy_toml = r#"
[review]
mode = "github_pr"
pr_creation = "auto_draft"
local_merge_strategy = "squash"
cleanup_worktree_on_approve = false
auto_review = false
max_auto_fix_rounds = 1
viewer_command = "rui --local"
pr_viewer_command = "rui {pr_url}"
"#;
    let cfg: KuraConfig = toml::from_str(legacy_toml).unwrap();
    assert_eq!(
        cfg.review,
        ReviewConfig {
            mode: ReviewMode::GithubPr,
            pr_creation: PrCreationMode::AutoDraft,
            local_merge_strategy: LocalMergeStrategy::Squash,
            cleanup_worktree_on_approve: false,
            auto_review: false,
            max_auto_fix_rounds: 1,
            viewer_command: Some("rui --local".into()),
            pr_viewer_command: Some("rui {pr_url}".into()),
            ..Default::default()
        }
    );
    assert!(cfg.review.rui_enabled);
    assert_eq!(cfg.review.rui_socket_path, None);
    assert_eq!(cfg.review.pr_poll_interval_secs, 60);
}

#[test]
fn review_rui_and_pr_poll_explicit_overrides() {
    let custom: KuraConfig = toml::from_str(
        r#"
[review]
rui_enabled = false
rui_socket_path = "~/custom/rui/control.sock"
pr_poll_interval_secs = 0
"#,
    )
    .unwrap();
    assert_eq!(
        custom.review,
        ReviewConfig {
            rui_enabled: false,
            rui_socket_path: Some("~/custom/rui/control.sock".into()),
            pr_poll_interval_secs: 0,
            ..Default::default()
        }
    );
}

#[test]
fn review_rui_fields_roundtrip_via_save_preserving_comments() {
    let dir = std::env::temp_dir().join(format!(
        "kura-review-rui-cfg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    fs::write(&path, "[review]\nmode = \"auto\"\n").unwrap();

    let mut cfg = KuraConfig::load(&path).unwrap();
    cfg.review.rui_enabled = false;
    cfg.review.rui_socket_path = Some("~/.cache/rui/custom/control.sock".into());
    cfg.review.pr_poll_interval_secs = 120;
    cfg.save_preserving_comments(&path).unwrap();

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded.review, cfg.review);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn review_owner_defaults_and_repo_overrides() {
    let default_cfg: KuraConfig = toml::from_str("").unwrap();
    assert_eq!(default_cfg.review.owner, ReviewOwner::SelfReview);

    let custom: KuraConfig = toml::from_str(
        r#"
[review]
owner = "team"

[[repos]]
id = "r-inherit"
name = "team-app"
path = "/tmp/team-app"
linear_team = "TEAM"

[[repos]]
id = "r-self"
name = "personal-tool"
path = "/tmp/personal-tool"
linear_team = "SELF"
review_owner = "self"
"#,
    )
    .unwrap();

    assert_eq!(custom.review.owner, ReviewOwner::Team);
    assert_eq!(
        custom.review_owner_for_repo(&RepoId("r-inherit".into())),
        ReviewOwner::Team
    );
    assert_eq!(
        custom.review_owner_for_repo(&RepoId("r-self".into())),
        ReviewOwner::SelfReview
    );

    let repos = custom.repositories();
    assert_eq!(repos[0].review_owner, ReviewOwner::Team);
    assert_eq!(repos[1].review_owner, ReviewOwner::SelfReview);
}

#[test]
fn review_owner_roundtrips_via_save_preserving_comments() {
    let dir = std::env::temp_dir().join(format!(
        "kura-review-owner-cfg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    fs::write(
        &path,
        r#"
[review]
mode = "auto"

[[repos]]
id = "r1"
name = "team-repo"
path = "/tmp/team-repo"
linear_team = "ENG"
"#,
    )
    .unwrap();

    let mut cfg = KuraConfig::load(&path).unwrap();
    cfg.review.owner = ReviewOwner::Team;
    cfg.repos[0].review_owner = Some(ReviewOwner::SelfReview);
    cfg.save_preserving_comments(&path).unwrap();

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded.review.owner, ReviewOwner::Team);
    assert_eq!(
        reloaded.repos[0].review_owner,
        Some(ReviewOwner::SelfReview)
    );

    let _ = fs::remove_dir_all(&dir);
}
