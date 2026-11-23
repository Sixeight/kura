use super::*;

#[test]
fn harness_defaults_to_claude_code() {
    let explicit: KuraConfig = toml::from_str(r#"harness = "claude-code""#).unwrap();
    assert_eq!(explicit.harness, AgentBackend::ClaudeCode);
    let cfg: KuraConfig = toml::from_str("").unwrap();
    assert_eq!(cfg.harness, AgentBackend::ClaudeCode);
    let s = cfg.agent_settings();
    assert_eq!(s.backend, AgentBackend::ClaudeCode);
    assert_eq!(s.parent_model, "sonnet");
    assert_eq!(s.worker_model, "opus");
    assert_eq!(s.permission_mode, "acceptEdits");
    assert_eq!(cfg.claude.parent_effort.as_deref(), Some("low"));
    assert_eq!(cfg.claude.worker_effort, None);
    assert_eq!(cfg.claude.worker_max_budget_usd, None);
    assert_eq!(cfg.claude.parent_max_decisions, 20);
}

#[test]
fn sandbox_profile_follows_the_harness() {
    let mut cfg: KuraConfig = toml::from_str(
        r#"
[sandbox]
backend = "nono"
profile = "shared"
allow_dirs = ["~/.cache"]

[claude]
sandbox_profile = "claude"

[antigravity]
sandbox_profile = "antigravity"

[grok]
sandbox_profile = "grok"
"#,
    )
    .unwrap();
    for (harness, profile) in [
        (AgentBackend::ClaudeCode, "claude"),
        (AgentBackend::Antigravity, "antigravity"),
        (AgentBackend::GrokBuild, "grok"),
        // No `[codex] sandbox_profile`, so `[sandbox] profile` applies.
        (AgentBackend::Codex, "shared"),
    ] {
        cfg.harness = harness;
        let sandbox = cfg.harness_sandbox();
        assert_eq!(sandbox.profile.as_deref(), Some(profile), "{harness:?}");
        assert_eq!(sandbox.backend, SandboxBackendKind::Nono);
        assert_eq!(sandbox.allow_dirs, ["~/.cache"]);
    }
}

#[test]
fn claude_budget_and_effort_options_parse_from_toml() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[claude]
parent_effort = "medium"
worker_effort = "high"
worker_max_budget_usd = 7.5
parent_max_decisions = 12
"#,
    )
    .unwrap();
    assert_eq!(cfg.claude.parent_effort.as_deref(), Some("medium"));
    assert_eq!(cfg.claude.worker_effort.as_deref(), Some("high"));
    assert_eq!(cfg.claude.worker_max_budget_usd, Some(7.5));
    assert_eq!(cfg.claude.parent_max_decisions, 12);
}

#[test]
fn antigravity_harness_uses_antigravity_settings() {
    let defaults: KuraConfig = toml::from_str(r#"harness = "antigravity""#).unwrap();
    assert_eq!(defaults.harness, AgentBackend::Antigravity);
    assert_eq!(defaults.antigravity.binary, "antigravity");
    assert!(!defaults.antigravity.dangerously_skip_permissions);
    let ds = defaults.agent_settings();
    assert_eq!(ds.backend, AgentBackend::Antigravity);
    assert_eq!(ds.parent_model, "gemini-4-neon-medium");
    assert_eq!(ds.worker_model, "gemini-4-neon-high");
    // Headless `accept-edits` denies shell commands, so the default leaves the CLI's own mode.
    assert_eq!(ds.permission_mode, "");

    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "antigravity"

[antigravity]
parent_model = ""
worker_model = "gemini-4-neon-xhigh"
dangerously_skip_permissions = true
"#,
    )
    .unwrap();
    assert!(cfg.antigravity.dangerously_skip_permissions);
    let s = cfg.agent_settings();
    assert_eq!(s.parent_model, "");
    assert_eq!(s.worker_model, "gemini-4-neon-xhigh");
}

#[test]
fn codex_harness_uses_codex_settings() {
    let defaults: KuraConfig = toml::from_str(r#"harness = "codex""#).unwrap();
    assert_eq!(defaults.harness, AgentBackend::Codex);
    assert_eq!(defaults.codex.binary, "codex");
    let ds = defaults.agent_settings();
    assert_eq!(ds.backend, AgentBackend::Codex);
    assert_eq!(ds.parent_model, "gpt-6.2-sol");
    assert_eq!(ds.worker_model, "gpt-6.2-astra");
    assert_eq!(ds.permission_mode, "workspace-write");

    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "codex"

[codex]
parent_model = ""
worker_model = "gpt-6.2-sol"
"#,
    )
    .unwrap();
    let s = cfg.agent_settings();
    assert_eq!(s.parent_model, "");
    assert_eq!(s.worker_model, "gpt-6.2-sol");
}

#[test]
fn starter_config_lists_default_models_for_codex_and_antigravity() {
    let dir = std::env::temp_dir().join(format!("kura-starter-cfg-{}", std::process::id()));
    let path = dir.join("config.toml");
    KuraConfig::write_starter_config(&path, Path::new("/tmp/example-repo")).unwrap();
    let content = fs::read_to_string(&path).unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert!(content.contains(r#"# parent_model = "gemini-4-neon-medium""#));
    assert!(content.contains(r#"# worker_model = "gemini-4-neon-high""#));
    assert!(content.contains(r#"# parent_model = "gpt-6.2-sol""#));
    assert!(content.contains(r#"# worker_model = "gpt-6.2-astra""#));

    // Top-level `max_concurrent_workers` must appear before the first `[section]`.
    let max_workers_pos = content.find("max_concurrent_workers = 3").unwrap();
    let first_section_pos = content.find("[linear]").unwrap();
    assert!(max_workers_pos < first_section_pos);
    let parsed: KuraConfig = toml::from_str(&content).unwrap();
    assert_eq!(parsed.max_concurrent_workers, Some(3));
    assert_eq!(parsed.claude.max_concurrent_workers, None);
    assert_eq!(parsed.max_concurrent_workers(), 3);
    assert!(parsed.ui.show_backlog);
    assert_eq!(parsed.ui.language, "en");
    assert_eq!(parsed.agent_language, None);
    assert_eq!(parsed.effective_agent_language(), "en");
    let agent_lang_pos = content.find("# agent_language =").unwrap();
    assert!(agent_lang_pos < first_section_pos);
    assert!(content.contains(r#"# assignee = "me""#));
    assert!(parsed.linear.assignee.is_empty());
}

#[test]
fn max_concurrent_workers_prefers_top_level_and_falls_back_to_claude_section() {
    let default_cfg: KuraConfig = toml::from_str("").unwrap();
    assert_eq!(default_cfg.max_concurrent_workers(), 3);

    let top_level: KuraConfig = toml::from_str(
        r#"
harness = "codex"
max_concurrent_workers = 5
"#,
    )
    .unwrap();
    assert_eq!(top_level.max_concurrent_workers(), 5);

    let legacy: KuraConfig = toml::from_str(
        r#"
harness = "antigravity"

[claude]
max_concurrent_workers = 2
"#,
    )
    .unwrap();
    assert_eq!(legacy.max_concurrent_workers(), 2);

    let both: KuraConfig = toml::from_str(
        r#"
max_concurrent_workers = 4

[claude]
max_concurrent_workers = 1
"#,
    )
    .unwrap();
    assert_eq!(both.max_concurrent_workers(), 4);
}

#[test]
fn grok_build_harness_reads_grok_section() {
    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "grok-build"

[claude]
worker_model = "opus"

[grok]
binary = "/opt/grok"
worker_model = "grok-4.6"
permission_mode = "bypassPermissions"
"#,
    )
    .unwrap();
    assert_eq!(cfg.grok.binary, "/opt/grok");
    assert_eq!(
        cfg.agent_settings(),
        AgentSettings {
            backend: AgentBackend::GrokBuild,
            parent_model: "grok-4.7-build-fast".into(),
            planner_model: "grok-4.6".into(),
            worker_model: "grok-4.6".into(),
            review_model: "grok-4.6".into(),
            parent_effort: None,
            planner_effort: None,
            worker_effort: None,
            review_effort: None,
            permission_mode: "bypassPermissions".into(),
        }
    );
}

#[test]
fn planner_model_and_effort_fall_back_to_worker_and_support_overrides() {
    let defaults: KuraConfig = toml::from_str("").unwrap();
    let ds = defaults.agent_settings();
    assert_eq!(ds.parent_model, "sonnet");
    assert_eq!(ds.planner_model, "opus");
    assert_eq!(ds.worker_model, "opus");
    assert_eq!(ds.planner_effort, None);

    let fallback_effort: KuraConfig = toml::from_str(
        r#"
[claude]
worker_model = "opus"
worker_effort = "high"
"#,
    )
    .unwrap();
    let fs = fallback_effort.agent_settings();
    assert_eq!(fs.planner_model, "opus");
    assert_eq!(fs.planner_effort.as_deref(), Some("high"));

    let overridden: KuraConfig = toml::from_str(
        r#"
[claude]
parent_model = "sonnet"
planner_model = "opus-4-6"
worker_model = "sonnet"
planner_effort = "max"
worker_effort = "medium"
"#,
    )
    .unwrap();
    let os = overridden.agent_settings();
    assert_eq!(os.parent_model, "sonnet");
    assert_eq!(os.planner_model, "opus-4-6");
    assert_eq!(os.worker_model, "sonnet");
    assert_eq!(os.planner_effort.as_deref(), Some("max"));
    assert_eq!(os.worker_effort.as_deref(), Some("medium"));

    let codex_override: KuraConfig = toml::from_str(
        r#"
harness = "codex"

[codex]
parent_model = "gpt-6.2-sol"
planner_model = "gpt-6.2-pro"
worker_model = "gpt-6.2-astra"
"#,
    )
    .unwrap();
    let cs = codex_override.agent_settings();
    assert_eq!(cs.planner_model, "gpt-6.2-pro");
    assert_eq!(cs.worker_model, "gpt-6.2-astra");
}

#[test]
fn persisted_backend_names_are_unchanged() {
    // Sessions store `backend` as JSON in SQLite; the config aliases must not change it.
    assert_eq!(
        serde_json::to_string(&AgentBackend::ClaudeCode).unwrap(),
        "\"ClaudeCode\""
    );
    assert_eq!(
        serde_json::from_str::<AgentBackend>("\"ClaudeCode\"").unwrap(),
        AgentBackend::ClaudeCode
    );
    assert_eq!(
        serde_json::from_str::<AgentBackend>("\"Codex\"").unwrap(),
        AgentBackend::Codex
    );
}
