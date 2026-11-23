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
