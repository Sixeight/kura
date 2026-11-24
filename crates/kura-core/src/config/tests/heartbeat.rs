use super::*;

#[test]
fn heartbeat_config_defaults_and_fallbacks() {
    let default_cfg: KuraConfig = toml::from_str("").unwrap();
    assert!(!default_cfg.heartbeat.enabled);
    assert_eq!(default_cfg.heartbeat.interval_secs, 300);
    assert_eq!(default_cfg.heartbeat.model, None);
    assert_eq!(default_cfg.heartbeat.effort, None);
    assert!(default_cfg.heartbeat.skip_when_idle);
    assert!(!default_cfg.heartbeat.auto_start_todo);
    assert_eq!(default_cfg.heartbeat.max_history, 20);

    let settings = default_cfg.agent_settings();
    assert_eq!(
        default_cfg
            .heartbeat
            .effective_model(&settings.parent_model),
        "sonnet"
    );
    assert_eq!(
        default_cfg
            .heartbeat
            .effective_effort(settings.parent_effort.as_deref())
            .as_deref(),
        Some("low")
    );

    let custom: KuraConfig = toml::from_str(
        r#"
[heartbeat]
enabled = true
interval_secs = 600
model = "opus"
effort = "high"
skip_when_idle = false
auto_start_todo = true
max_history = 50
"#,
    )
    .unwrap();
    assert!(custom.heartbeat.enabled);
    assert_eq!(custom.heartbeat.interval_secs, 600);
    assert_eq!(custom.heartbeat.model.as_deref(), Some("opus"));
    assert_eq!(custom.heartbeat.effort.as_deref(), Some("high"));
    assert!(!custom.heartbeat.skip_when_idle);
    assert!(custom.heartbeat.auto_start_todo);
    assert_eq!(custom.heartbeat.max_history, 50);
    assert_eq!(
        custom.heartbeat.effective_model(&settings.parent_model),
        "opus"
    );
    assert_eq!(
        custom
            .heartbeat
            .effective_effort(settings.parent_effort.as_deref())
            .as_deref(),
        Some("high")
    );

    // Blank model/effort fall back to harness parent settings
    let blank_overrides = HeartbeatConfig {
        model: Some("   ".into()),
        effort: Some("".into()),
        ..Default::default()
    };
    assert_eq!(
        blank_overrides.effective_model(&settings.parent_model),
        "sonnet"
    );
    assert_eq!(
        blank_overrides
            .effective_effort(settings.parent_effort.as_deref())
            .as_deref(),
        Some("low")
    );
}

#[test]
fn heartbeat_config_save_preserving_comments_roundtrips() {
    let dir = std::env::temp_dir().join(format!(
        "kura-heartbeat-cfg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let original = r#"# User top-level comment
max_concurrent_workers = 3

[heartbeat]
# Keep heartbeat comment
enabled = false
interval_secs = 300
skip_when_idle = true
max_history = 20
"#;
    fs::write(&path, original).unwrap();

    let mut cfg = KuraConfig::load(&path).unwrap();
    cfg.heartbeat = HeartbeatConfig {
        enabled: true,
        interval_secs: 180,
        model: Some("opus".into()),
        effort: Some("medium".into()),
        skip_when_idle: false,
        auto_start_todo: true,
        max_history: 30,
    };
    cfg.save_preserving_comments(&path).unwrap();

    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# User top-level comment"));
    assert!(written.contains("# Keep heartbeat comment"));
    assert!(written.contains("[heartbeat]"));
    assert!(written.contains("auto_start_todo = true"));

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded, cfg);

    // Clearing optional fields removes them cleanly on round-trip
    cfg.heartbeat.model = None;
    cfg.heartbeat.effort = None;
    cfg.save_preserving_comments(&path).unwrap();
    let reloaded2 = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded2, cfg);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn starter_config_includes_parseable_heartbeat_section() {
    let dir = std::env::temp_dir().join(format!(
        "kura-starter-hb-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    KuraConfig::write_starter_config(&path, &dir).unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    assert!(raw.contains("[heartbeat]"));

    let cfg = KuraConfig::load(&path).unwrap();
    assert_eq!(cfg.heartbeat, HeartbeatConfig::default());

    let _ = fs::remove_dir_all(&dir);
}
