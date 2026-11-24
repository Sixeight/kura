use super::*;

#[test]
fn knowledge_config_defaults_and_fallbacks() {
    let default_cfg: KuraConfig = toml::from_str("").unwrap();
    assert!(default_cfg.knowledge.enabled);
    assert_eq!(default_cfg.knowledge.dir, "~/.local/share/kura/knowledge");
    assert_eq!(default_cfg.knowledge.inject_max_chars, 8000);
    assert!(default_cfg.knowledge.auto_extract);
    assert!(default_cfg.knowledge.consolidate_enabled);
    assert_eq!(default_cfg.knowledge.consolidate_interval_secs, 86400);
    assert_eq!(default_cfg.knowledge.consolidate_min_entries, 3);
    assert_eq!(default_cfg.knowledge.model, None);
    assert_eq!(default_cfg.knowledge.effort, None);

    let settings = default_cfg.agent_settings();
    assert_eq!(
        default_cfg
            .knowledge
            .effective_model(&settings.parent_model),
        "sonnet"
    );
    assert_eq!(
        default_cfg
            .knowledge
            .effective_effort(settings.parent_effort.as_deref())
            .as_deref(),
        Some("low")
    );
    assert_eq!(
        default_cfg.knowledge.resolved_dir(),
        expand_tilde("~/.local/share/kura/knowledge")
    );
    assert_eq!(
        default_cfg.knowledge_dir(),
        default_cfg.knowledge.resolved_dir()
    );

    let custom: KuraConfig = toml::from_str(
        r#"
[knowledge]
enabled = false
dir = "/var/tmp/kura-knowledge"
inject_max_chars = 4096
auto_extract = false
consolidate_enabled = false
consolidate_interval_secs = 3600
consolidate_min_entries = 10
model = "opus"
effort = "high"
"#,
    )
    .unwrap();
    assert!(!custom.knowledge.enabled);
    assert_eq!(custom.knowledge.dir, "/var/tmp/kura-knowledge");
    assert_eq!(
        custom.knowledge.resolved_dir(),
        PathBuf::from("/var/tmp/kura-knowledge")
    );
    assert_eq!(custom.knowledge.inject_max_chars, 4096);
    assert!(!custom.knowledge.auto_extract);
    assert!(!custom.knowledge.consolidate_enabled);
    assert_eq!(custom.knowledge.consolidate_interval_secs, 3600);
    assert_eq!(custom.knowledge.consolidate_min_entries, 10);
    assert_eq!(custom.knowledge.model.as_deref(), Some("opus"));
    assert_eq!(custom.knowledge.effort.as_deref(), Some("high"));
    assert_eq!(
        custom.knowledge.effective_model(&settings.parent_model),
        "opus"
    );
    assert_eq!(
        custom
            .knowledge
            .effective_effort(settings.parent_effort.as_deref())
            .as_deref(),
        Some("high")
    );

    // Blank model/effort/dir fall back to parent settings / default directory
    let blank_overrides = KnowledgeConfig {
        dir: "   ".into(),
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
    assert_eq!(
        blank_overrides.resolved_dir(),
        expand_tilde("~/.local/share/kura/knowledge")
    );
}

#[test]
fn knowledge_config_save_preserving_comments_roundtrips() {
    let dir = std::env::temp_dir().join(format!(
        "kura-knowledge-cfg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let original = r#"# User top-level comment
max_concurrent_workers = 3

[knowledge]
# Keep knowledge comment
enabled = true
dir = "~/.local/share/kura/knowledge"
inject_max_chars = 8000
auto_extract = true
consolidate_enabled = true
consolidate_interval_secs = 86400
consolidate_min_entries = 3
"#;
    fs::write(&path, original).unwrap();

    let mut cfg = KuraConfig::load(&path).unwrap();
    cfg.knowledge = KnowledgeConfig {
        enabled: false,
        dir: "/tmp/custom-knowledge".into(),
        inject_max_chars: 12000,
        auto_extract: false,
        consolidate_enabled: true,
        consolidate_interval_secs: 7200,
        consolidate_min_entries: 5,
        model: Some("opus".into()),
        effort: Some("medium".into()),
    };
    cfg.save_preserving_comments(&path).unwrap();

    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# User top-level comment"));
    assert!(written.contains("# Keep knowledge comment"));
    assert!(written.contains("[knowledge]"));

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded, cfg);

    // Clearing optional fields removes them cleanly on round-trip
    cfg.knowledge.model = None;
    cfg.knowledge.effort = None;
    cfg.save_preserving_comments(&path).unwrap();
    let reloaded2 = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded2, cfg);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn starter_config_includes_parseable_knowledge_section() {
    let dir = std::env::temp_dir().join(format!(
        "kura-starter-knowledge-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    KuraConfig::write_starter_config(&path, &dir).unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    assert!(raw.contains("[knowledge]"));

    let cfg = KuraConfig::load(&path).unwrap();
    assert_eq!(cfg.knowledge, KnowledgeConfig::default());

    let _ = fs::remove_dir_all(&dir);
}
