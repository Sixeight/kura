use super::*;

#[test]
fn harnesses_table_falls_back_to_top_level_harness() {
    let cfg: KuraConfig = toml::from_str(r#"harness = "codex""#).unwrap();
    assert_eq!(cfg.harnesses, HarnessesConfig::default());

    for purpose in [
        HarnessPurpose::Parent,
        HarnessPurpose::Planner,
        HarnessPurpose::Worker,
        HarnessPurpose::Review,
        HarnessPurpose::Conflict,
        HarnessPurpose::PrDraft,
        HarnessPurpose::Heartbeat,
    ] {
        assert_eq!(cfg.harness_for(purpose), AgentBackend::Codex, "{purpose:?}");
        assert_eq!(
            cfg.agent_settings_for_purpose(purpose).backend,
            AgentBackend::Codex,
            "{purpose:?}"
        );
    }
}

#[test]
fn harnesses_table_overrides_each_purpose_independently() {
    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "claude-code"

[harnesses]
parent = "claude-code"
planner = "antigravity"
worker = "codex"
review = "grok-build"
conflict = "antigravity"
pr_draft = "codex"
heartbeat = "codex"

[codex]
parent_model = "gpt-6.2-sol"
worker_model = "gpt-6.2-astra"
parent_effort = "medium"

[grok]
review_model = "grok-review"
"#,
    )
    .unwrap();

    assert_eq!(
        cfg.harness_for(HarnessPurpose::Parent),
        AgentBackend::ClaudeCode
    );
    assert_eq!(
        cfg.harness_for(HarnessPurpose::Planner),
        AgentBackend::Antigravity
    );
    assert_eq!(cfg.harness_for(HarnessPurpose::Worker), AgentBackend::Codex);
    assert_eq!(
        cfg.harness_for(HarnessPurpose::Review),
        AgentBackend::GrokBuild
    );
    assert_eq!(
        cfg.harness_for(HarnessPurpose::Conflict),
        AgentBackend::Antigravity
    );
    assert_eq!(
        cfg.harness_for(HarnessPurpose::PrDraft),
        AgentBackend::Codex
    );
    assert_eq!(
        cfg.harness_for(HarnessPurpose::Heartbeat),
        AgentBackend::Codex
    );

    assert_eq!(
        cfg.agent_settings_for_purpose(HarnessPurpose::Worker)
            .worker_model,
        "gpt-6.2-astra"
    );
    assert_eq!(
        cfg.agent_settings_for_purpose(HarnessPurpose::Review)
            .review_model,
        "grok-review"
    );
    assert_eq!(
        cfg.agent_settings_for_purpose(HarnessPurpose::PrDraft)
            .parent_model,
        "gpt-6.2-sol"
    );
    let hb_settings = cfg.agent_settings_for_purpose(HarnessPurpose::Heartbeat);
    assert_eq!(hb_settings.backend, AgentBackend::Codex);
    assert_eq!(hb_settings.parent_model, "gpt-6.2-sol");
    assert_eq!(hb_settings.parent_effort.as_deref(), Some("medium"));
}

#[test]
fn conflict_purpose_falls_back_to_worker_harness_before_top_level() {
    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "claude-code"

[harnesses]
worker = "codex"
"#,
    )
    .unwrap();

    assert_eq!(
        cfg.harness_for(HarnessPurpose::Conflict),
        AgentBackend::Codex
    );
    assert_eq!(
        cfg.agent_settings_for_purpose(HarnessPurpose::Conflict)
            .backend,
        AgentBackend::Codex
    );
    assert_eq!(
        cfg.harness_for(HarnessPurpose::Review),
        AgentBackend::ClaudeCode
    );
}

#[test]
fn save_preserving_comments_roundtrips_harnesses_and_removes_empty_table() {
    let dir = std::env::temp_dir().join(format!(
        "kura-save-harnesses-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let original = r#"# User comment
harness = "claude-code"
"#;
    fs::write(&path, original).unwrap();

    let mut cfg = KuraConfig::load(&path).unwrap();
    cfg.harnesses.review = Some(AgentBackend::Codex);
    cfg.harnesses.conflict = Some(AgentBackend::Antigravity);
    cfg.harnesses.pr_draft = Some(AgentBackend::GrokBuild);
    cfg.harnesses.heartbeat = Some(AgentBackend::Codex);
    cfg.save_preserving_comments(&path).unwrap();

    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# User comment"));
    assert!(written.contains("[harnesses]"));
    assert!(written.contains(r#"review = "codex""#));
    assert!(written.contains(r#"conflict = "antigravity""#));
    assert!(written.contains(r#"pr_draft = "grok-build""#));
    assert!(written.contains(r#"heartbeat = "codex""#));

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded, cfg);

    // Clearing all overrides removes the now-empty `[harnesses]` table cleanly.
    cfg.harnesses = HarnessesConfig::default();
    cfg.save_preserving_comments(&path).unwrap();
    let cleared = fs::read_to_string(&path).unwrap();
    assert!(!cleared.contains("[harnesses]"));
    assert_eq!(KuraConfig::load(&path).unwrap(), cfg);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn starter_config_includes_role_based_agents_template() {
    let dir = std::env::temp_dir().join(format!(
        "kura-starter-harnesses-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path = dir.join("config.toml");
    KuraConfig::write_starter_config(&path, Path::new("/tmp/example-repo")).unwrap();
    let content = fs::read_to_string(&path).unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert!(content.contains("# [agents.parent]"));
    assert!(content.contains("# [agents.worker]"));
    assert!(content.contains("# [agents.review]"));
    assert!(content.contains("# [agents.conflict]"));
    assert!(content.contains("# [agents.pr_draft]"));
    assert!(content.contains("# [agents.heartbeat]"));

    let parsed: KuraConfig = toml::from_str(&content).unwrap();
    assert_eq!(parsed.agents, AgentsConfig::default());
    assert_eq!(parsed.harnesses, HarnessesConfig::default());
}
