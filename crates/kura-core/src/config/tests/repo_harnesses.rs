use super::*;

#[test]
fn repo_harnesses_parse_table_and_inline_and_backward_compat() {
    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "claude-code"

[[repos]]
id = "api"
name = "api"
path = "~/src/api"
linear_team = "ENG"
harness = "codex"

[repos.harnesses]
review = "claude-code"
pr_draft = "antigravity"

[[repos]]
id = "web"
name = "web"
path = "~/src/web"
linear_team = "WEB"
harnesses = { parent = "grok-build", worker = "antigravity", conflict = "codex" }

[[repos]]
id = "legacy"
name = "legacy"
path = "~/src/legacy"
linear_team = "OPS"
"#,
    )
    .unwrap();

    assert_eq!(cfg.repos.len(), 3);

    assert_eq!(cfg.repos[0].harness, Some(AgentBackend::Codex));
    assert_eq!(
        cfg.repos[0].harnesses.review,
        Some(AgentBackend::ClaudeCode)
    );
    assert_eq!(
        cfg.repos[0].harnesses.pr_draft,
        Some(AgentBackend::Antigravity)
    );
    assert_eq!(cfg.repos[0].harnesses.worker, None);

    assert_eq!(cfg.repos[1].harness, None);
    assert_eq!(cfg.repos[1].harnesses.parent, Some(AgentBackend::GrokBuild));
    assert_eq!(
        cfg.repos[1].harnesses.worker,
        Some(AgentBackend::Antigravity)
    );
    assert_eq!(cfg.repos[1].harnesses.conflict, Some(AgentBackend::Codex));

    // Backward compatibility: repos without `harness` or `harnesses` default to None/empty.
    assert_eq!(cfg.repos[2].harness, None);
    assert_eq!(cfg.repos[2].harnesses, RepoHarnessesConfig::default());
    assert!(cfg.repos[2].harnesses.is_empty());
}

#[test]
fn repo_harness_resolution_precedence_for_general_purposes() {
    let cfg: KuraConfig = toml::from_str(
        r#"
harness = "claude-code"

[harnesses]
planner = "antigravity"
review = "grok-build"
heartbeat = "codex"

[codex]
worker_model = "gpt-repo-worker"

[grok]
review_model = "grok-global-review"

[[repos]]
id = "api"
name = "api"
path = "/tmp/api"
linear_team = "ENG"
harness = "codex"

[repos.harnesses]
parent = "grok-build"
pr_draft = "antigravity"

[[repos]]
id = "web"
name = "web"
path = "/tmp/web"
linear_team = "WEB"
"#,
    )
    .unwrap();

    let api = RepoId("api".into());
    let web = RepoId("web".into());
    let unknown = RepoId("missing".into());

    // 1. repo.harnesses.<purpose> wins over repo.harness and global
    assert_eq!(
        cfg.harness_for_repo(&api, HarnessPurpose::Parent),
        AgentBackend::GrokBuild
    );
    assert_eq!(
        cfg.harness_for_repo(&api, HarnessPurpose::PrDraft),
        AgentBackend::Antigravity
    );

    // 2. repo.harness wins over global [harnesses].<purpose> and global harness
    assert_eq!(
        cfg.harness_for_repo(&api, HarnessPurpose::Planner),
        AgentBackend::Codex
    );
    assert_eq!(
        cfg.harness_for_repo(&api, HarnessPurpose::Review),
        AgentBackend::Codex
    );
    assert_eq!(
        cfg.harness_for_repo(&api, HarnessPurpose::Worker),
        AgentBackend::Codex
    );
    assert_eq!(
        cfg.agent_settings_for_repo_purpose(&api, HarnessPurpose::Worker)
            .worker_model,
        "gpt-repo-worker"
    );

    // 3. global [harnesses].<purpose> when repo has no overrides
    assert_eq!(
        cfg.harness_for_repo(&web, HarnessPurpose::Planner),
        AgentBackend::Antigravity
    );
    assert_eq!(
        cfg.harness_for_repo(&web, HarnessPurpose::Review),
        AgentBackend::GrokBuild
    );
    assert_eq!(
        cfg.agent_settings_for_repo_purpose(&web, HarnessPurpose::Review)
            .review_model,
        "grok-global-review"
    );

    // 4. global harness fallback
    assert_eq!(
        cfg.harness_for_repo(&web, HarnessPurpose::Worker),
        AgentBackend::ClaudeCode
    );
    assert_eq!(
        cfg.harness_for_repo(&web, HarnessPurpose::Parent),
        AgentBackend::ClaudeCode
    );

    // Unknown repo falls back to global resolution.
    assert_eq!(
        cfg.harness_for_repo(&unknown, HarnessPurpose::Review),
        AgentBackend::GrokBuild
    );
    assert_eq!(
        cfg.harness_for_repo(&unknown, HarnessPurpose::Worker),
        AgentBackend::ClaudeCode
    );

    // Heartbeat always uses global Supervisor config regardless of repo overrides.
    assert_eq!(
        cfg.harness_for_repo(&api, HarnessPurpose::Heartbeat),
        AgentBackend::Codex
    );
    assert_eq!(
        cfg.harness_for_repo(&web, HarnessPurpose::Heartbeat),
        AgentBackend::Codex
    );
}

#[test]
fn repo_harness_resolution_precedence_for_conflict() {
    let base_toml = r#"
harness = "claude-code"

[harnesses]
conflict = "grok-build"
worker = "antigravity"

[[repos]]
id = "r1"
name = "r1"
path = "/tmp/r1"
linear_team = "ENG"
"#;
    let mut cfg: KuraConfig = toml::from_str(base_toml).unwrap();
    let r1 = RepoId("r1".into());

    // 4. global [harnesses].conflict
    assert_eq!(
        cfg.harness_for_repo(&r1, HarnessPurpose::Conflict),
        AgentBackend::GrokBuild
    );

    // 5. global [harnesses].worker (when global conflict is unset)
    cfg.harnesses.conflict = None;
    assert_eq!(
        cfg.harness_for_repo(&r1, HarnessPurpose::Conflict),
        AgentBackend::Antigravity
    );

    // 6. global harness (when global conflict & worker are unset)
    cfg.harnesses.worker = None;
    assert_eq!(
        cfg.harness_for_repo(&r1, HarnessPurpose::Conflict),
        AgentBackend::ClaudeCode
    );

    // Restore global conflict & worker to verify repo overrides outrank them.
    cfg.harnesses.conflict = Some(AgentBackend::GrokBuild);
    cfg.harnesses.worker = Some(AgentBackend::Antigravity);

    // 3. repo.harness outranks global [harnesses].conflict
    cfg.repos[0].harness = Some(AgentBackend::Codex);
    assert_eq!(
        cfg.harness_for_repo(&r1, HarnessPurpose::Conflict),
        AgentBackend::Codex
    );

    // 2. repo.harnesses.worker outranks repo.harness
    cfg.repos[0].harnesses.worker = Some(AgentBackend::ClaudeCode);
    assert_eq!(
        cfg.harness_for_repo(&r1, HarnessPurpose::Conflict),
        AgentBackend::ClaudeCode
    );

    // 1. repo.harnesses.conflict outranks repo.harnesses.worker
    cfg.repos[0].harnesses.conflict = Some(AgentBackend::Antigravity);
    assert_eq!(
        cfg.harness_for_repo(&r1, HarnessPurpose::Conflict),
        AgentBackend::Antigravity
    );
}

#[test]
fn save_preserving_comments_roundtrips_repo_harnesses_and_omits_unset() {
    let dir = std::env::temp_dir().join(format!(
        "kura-save-repo-harnesses-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let original = r#"# User top-level comment
harness = "claude-code"

[[repos]]
id = "api"
name = "api"
path = "/tmp/api"
linear_team = "ENG"

[[repos]]
id = "web"
name = "web"
path = "/tmp/web"
linear_team = "WEB"
"#;
    fs::write(&path, original).unwrap();

    let mut cfg = KuraConfig::load(&path).unwrap();
    cfg.repos[0].harness = Some(AgentBackend::Codex);
    cfg.repos[0].harnesses.review = Some(AgentBackend::ClaudeCode);
    cfg.repos[0].harnesses.pr_draft = Some(AgentBackend::Antigravity);
    cfg.save_preserving_comments(&path).unwrap();

    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# User top-level comment"));
    assert!(written.contains(r#"harness = "codex""#));
    assert!(written.contains("[repos.harnesses]"));
    assert!(written.contains(r#"review = "claude-code""#));
    assert!(written.contains(r#"pr_draft = "antigravity""#));

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded, cfg);
    assert_eq!(reloaded.repos[0].harness, Some(AgentBackend::Codex));
    assert_eq!(
        reloaded.repos[0].harnesses.review,
        Some(AgentBackend::ClaudeCode)
    );
    assert_eq!(
        reloaded.repos[0].harnesses.pr_draft,
        Some(AgentBackend::Antigravity)
    );
    assert_eq!(reloaded.repos[1].harness, None);
    assert!(reloaded.repos[1].harnesses.is_empty());

    // Clearing repo harness overrides omits them cleanly from TOML.
    cfg.repos[0].harness = None;
    cfg.repos[0].harnesses = RepoHarnessesConfig::default();
    cfg.save_preserving_comments(&path).unwrap();

    let cleared = fs::read_to_string(&path).unwrap();
    assert!(!cleared.contains("[repos.harnesses]"));
    assert_eq!(KuraConfig::load(&path).unwrap(), cfg);

    let _ = fs::remove_dir_all(&dir);
}
