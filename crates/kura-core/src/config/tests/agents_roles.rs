use super::*;

#[test]
fn role_based_agents_table_resolves_cross_harness_without_bleeding_models() {
    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "claude-code"

[agents.parent]
model = "haiku"
effort = "medium"

[agents.worker]
harness = "codex"
model = "gpt-6.2-pro"
effort = "high"

[agents.review]
harness = "antigravity"

[agents.supervisor]
harness = "grok-build"
model = "grok-super"
effort = "low"
"#,
    )
    .unwrap();

    // Parent uses explicit override on default claude-code
    let parent = cfg.resolved_role(HarnessPurpose::Parent);
    assert_eq!(parent.backend, AgentBackend::ClaudeCode);
    assert_eq!(parent.model, "haiku");
    assert_eq!(parent.effort.as_deref(), Some("medium"));

    // Planner stays on claude-code (different backend from worker's codex) -> uses claude worker default, NOT codex model!
    let planner = cfg.resolved_role(HarnessPurpose::Planner);
    assert_eq!(planner.backend, AgentBackend::ClaudeCode);
    assert_eq!(planner.model, "opus");
    assert_eq!(planner.effort, None);

    // Worker uses codex override
    let worker = cfg.resolved_role(HarnessPurpose::Worker);
    assert_eq!(worker.backend, AgentBackend::Codex);
    assert_eq!(worker.model, "gpt-6.2-pro");
    assert_eq!(worker.effort.as_deref(), Some("high"));

    // Conflict inherits worker's harness (codex) AND worker's model since same backend, with default effort "low"
    let conflict = cfg.resolved_role(HarnessPurpose::Conflict);
    assert_eq!(conflict.backend, AgentBackend::Codex);
    assert_eq!(conflict.model, "gpt-6.2-pro");
    assert_eq!(conflict.effort.as_deref(), Some("low"));

    // Review uses antigravity -> uses antigravity's built-in worker default, NOT codex model
    let review = cfg.resolved_role(HarnessPurpose::Review);
    assert_eq!(review.backend, AgentBackend::Antigravity);
    assert_eq!(review.model, "gemini-4-neon-high");
    assert_eq!(review.effort, None);

    // PrDraft stays on claude-code (same backend as parent) -> inherits parent's model & effort!
    let pr_draft = cfg.resolved_role(HarnessPurpose::PrDraft);
    assert_eq!(pr_draft.backend, AgentBackend::ClaudeCode);
    assert_eq!(pr_draft.model, "haiku");
    assert_eq!(pr_draft.effort.as_deref(), Some("medium"));

    // Supervisor (Heartbeat) uses its own role config (and accepts `[agents.supervisor]` alias)
    let supervisor = cfg.resolved_role(HarnessPurpose::Heartbeat);
    assert_eq!(supervisor.backend, AgentBackend::GrokBuild);
    assert_eq!(supervisor.model, "grok-super");
    assert_eq!(supervisor.effort.as_deref(), Some("low"));
}

#[test]
fn agents_table_takes_precedence_over_legacy_harnesses_and_heartbeat() {
    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "claude-code"
parent_max_decisions = 15

[harnesses]
worker = "antigravity"

[claude]
parent_max_decisions = 99
worker_model = "legacy-claude"

[codex]
worker_model = "legacy-codex"

[heartbeat]
model = "legacy-hb"
effort = "high"

[agents.worker]
harness = "codex"
model = "canonical-codex"
effort = "medium"

[agents.supervisor]
model = "canonical-supervisor"
effort = "low"
"#,
    )
    .unwrap();

    assert_eq!(cfg.parent_max_decisions(), 15);
    let worker = cfg.resolved_role(HarnessPurpose::Worker);
    assert_eq!(worker.backend, AgentBackend::Codex);
    assert_eq!(worker.model, "canonical-codex");
    assert_eq!(worker.effort.as_deref(), Some("medium"));

    let supervisor = cfg.resolved_role(HarnessPurpose::Heartbeat);
    assert_eq!(supervisor.backend, AgentBackend::ClaudeCode);
    assert_eq!(supervisor.model, "canonical-supervisor");
    assert_eq!(supervisor.effort.as_deref(), Some("low"));
}

#[test]
fn top_level_parent_max_decisions_falls_back_to_legacy_claude_field() {
    let default_cfg: KuraConfig = toml::from_str("").unwrap();
    assert_eq!(default_cfg.parent_max_decisions(), 20);

    let legacy: KuraConfig = toml::from_str(
        r#"
[claude]
parent_max_decisions = 8
"#,
    )
    .unwrap();
    assert_eq!(legacy.parent_max_decisions(), 8);

    let top_level: KuraConfig = toml::from_str("parent_max_decisions = 0\n").unwrap();
    assert_eq!(top_level.parent_max_decisions(), 0);
}

#[test]
fn save_preserving_comments_roundtrips_agents_workspaces_review_and_omits_legacy_bloat() {
    let dir = std::env::temp_dir().join(format!(
        "kura-reorg-cfg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let mut cfg = KuraConfig {
        parent_max_decisions: Some(10),
        ..Default::default()
    };
    cfg.agents.worker = AgentRoleConfig {
        harness: Some(AgentBackend::Codex),
        model: Some("gpt-6.2-pro".into()),
        effort: Some("high".into()),
    };
    cfg.agents.heartbeat = AgentRoleConfig {
        harness: Some(AgentBackend::Antigravity),
        model: Some("gemini-4-neon-medium".into()),
        effort: Some("low".into()),
    };
    cfg.claude.binary = "/custom/claude".into();
    cfg.review.auto_review = false;
    cfg.review.max_auto_fix_rounds = 4;
    cfg.linear.workspaces.insert(
        "work".into(),
        LinearWorkspaceConfig {
            api_key: None,
            api_key_env: Some("LINEAR_WORK_KEY".into()),
            label: Some("".into()),
            assignee: Some(vec![]),
        },
    );
    cfg.linear.workspaces.insert(
        "oss".into(),
        LinearWorkspaceConfig {
            api_key: None,
            api_key_env: Some("LINEAR_OSS_KEY".into()),
            label: Some("oss".into()),
            assignee: Some(vec!["me".into()]),
        },
    );

    cfg.save_preserving_comments(&path).unwrap();
    let written = fs::read_to_string(&path).unwrap();

    // Canonical sections are written cleanly
    assert!(written.contains("parent_max_decisions = 10"));
    assert!(written.contains("[agents.worker]"));
    assert!(written.contains("[agents.heartbeat]"));
    assert!(written.contains("auto_review = false"));
    assert!(written.contains("max_auto_fix_rounds = 4"));
    assert!(written.contains("[linear.workspaces.work]"));
    assert!(written.contains("[linear.workspaces.oss]"));

    // Clean [claude] section does NOT bloat with default legacy model/effort keys
    assert!(!written.contains("parent_model ="));
    assert!(!written.contains("worker_model ="));
    assert!(!written.contains("parent_effort ="));

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded, cfg);

    // Removing a workspace and clearing [agents] removes those tables cleanly
    cfg.linear.workspaces.remove("work");
    cfg.agents = AgentsConfig::default();
    cfg.save_preserving_comments(&path).unwrap();
    let written2 = fs::read_to_string(&path).unwrap();
    assert!(!written2.contains("[linear.workspaces.work]"));
    assert!(written2.contains("[linear.workspaces.oss]"));
    assert!(!written2.contains("[agents"));

    let reloaded2 = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded2, cfg);

    let _ = fs::remove_dir_all(&dir);
}
