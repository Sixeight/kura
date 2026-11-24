use super::*;

#[test]
fn hyperlight_sandbox_config_parses_and_roundtrips() {
    let dir = std::env::temp_dir().join(format!(
        "kura-hyperlight-cfg-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let raw = r#"
[sandbox]
backend = "hyperlight"
binary = "/opt/bin/hluk"
allow_dirs = ["~/.cache"]
extra_args = ["--resolv-conf", "/etc/resolv.conf"]

[sandbox.hyperlight]
runtime = "bash"
initrd = "~/.local/share/kura/vm/rootfs.cpio"
snapshot = "~/.local/share/kura/vm/snap"
network = true
net_allow = ["api.anthropic.com", "github.com"]
scratch_mb = "1024"
guest_workdir = "/workspace"
env_passthrough = ["ANTHROPIC_API_KEY", "GH_TOKEN"]
"#;
    fs::write(&path, raw).unwrap();

    let cfg = KuraConfig::load(&path).unwrap();
    assert_eq!(cfg.sandbox.backend, SandboxBackendKind::Hyperlight);
    assert_eq!(cfg.sandbox.binary.as_deref(), Some("/opt/bin/hluk"));
    assert_eq!(cfg.sandbox.allow_dirs, ["~/.cache"]);
    assert_eq!(
        cfg.sandbox.extra_args,
        ["--resolv-conf", "/etc/resolv.conf"]
    );
    assert_eq!(cfg.sandbox.hyperlight.runtime.as_deref(), Some("bash"));
    assert_eq!(
        cfg.sandbox.hyperlight.initrd.as_deref(),
        Some("~/.local/share/kura/vm/rootfs.cpio")
    );
    assert_eq!(
        cfg.sandbox.hyperlight.snapshot.as_deref(),
        Some("~/.local/share/kura/vm/snap")
    );
    assert!(cfg.sandbox.hyperlight.network);
    assert_eq!(
        cfg.sandbox.hyperlight.net_allow,
        ["api.anthropic.com", "github.com"]
    );
    assert_eq!(cfg.sandbox.hyperlight.scratch_mb.as_deref(), Some("1024"));
    assert_eq!(
        cfg.sandbox.hyperlight.guest_workdir.as_deref(),
        Some("/workspace")
    );
    assert_eq!(
        cfg.sandbox.hyperlight.env_passthrough,
        ["ANTHROPIC_API_KEY", "GH_TOKEN"]
    );

    let mut updated = cfg.clone();
    updated.sandbox.hyperlight.scratch_mb = Some("max".into());
    updated.sandbox.hyperlight.snapshot = None;
    updated.save_preserving_comments(&path).unwrap();

    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded, updated);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn save_omits_hyperlight_table_when_default() {
    let dir = std::env::temp_dir().join(format!(
        "kura-hyperlight-omit-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");

    let mut cfg = KuraConfig::default();
    cfg.sandbox.backend = SandboxBackendKind::Nono;
    cfg.save_preserving_comments(&path).unwrap();

    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("backend = \"nono\""));
    assert!(!written.contains("[sandbox.hyperlight]"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn starter_config_documents_hyperlight_backend() {
    let dir = std::env::temp_dir().join(format!(
        "kura-hyperlight-starter-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path = dir.join("config.toml");
    KuraConfig::write_starter_config(&path, Path::new("/tmp/example-repo")).unwrap();
    let content = fs::read_to_string(&path).unwrap();
    let _ = fs::remove_dir_all(&dir);

    assert!(content.contains("\"hyperlight\""));
    assert!(content.contains("# [sandbox.hyperlight]"));
    let parsed: KuraConfig = toml::from_str(&content).unwrap();
    assert_eq!(parsed.sandbox.backend, SandboxBackendKind::None);
    assert_eq!(parsed.sandbox.hyperlight, HyperlightConfig::default());
}

#[test]
fn sandbox_profile_normalizes_blank_falls_back_and_expands_tilde() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[sandbox]
backend = "nono"
profile = "  ~/profiles/shared.json  "

[claude]
sandbox_profile = ""

[antigravity]
sandbox_profile = "   "

[codex]
sandbox_profile = "  ~/profiles/codex.json  "

[grok]
sandbox_profile = "  grok-custom  "
"#,
    )
    .unwrap();

    let shared_expanded = expand_tilde("~/profiles/shared.json")
        .to_string_lossy()
        .into_owned();
    let codex_expanded = expand_tilde("~/profiles/codex.json")
        .to_string_lossy()
        .into_owned();

    // Blank harness overrides fall back to normalized/expanded `[sandbox].profile`.
    assert_eq!(
        cfg.harness_sandbox_for(AgentBackend::ClaudeCode)
            .profile
            .as_deref(),
        Some(shared_expanded.as_str())
    );
    assert_eq!(
        cfg.harness_sandbox_for(AgentBackend::Antigravity)
            .profile
            .as_deref(),
        Some(shared_expanded.as_str())
    );
    // Path-style harness override is tilde-expanded.
    assert_eq!(
        cfg.harness_sandbox_for(AgentBackend::Codex)
            .profile
            .as_deref(),
        Some(codex_expanded.as_str())
    );
    // Plain profile name stays unchanged (trimmed).
    assert_eq!(
        cfg.harness_sandbox_for(AgentBackend::GrokBuild)
            .profile
            .as_deref(),
        Some("grok-custom")
    );
}

#[test]
fn sandbox_profile_treats_blank_global_and_harness_as_none() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[sandbox]
backend = "nono"
profile = "   "

[claude]
sandbox_profile = ""

[antigravity]
sandbox_profile = " \t "

[codex]
sandbox_profile = ""

[grok]
sandbox_profile = "  "
"#,
    )
    .unwrap();

    for harness in [
        AgentBackend::ClaudeCode,
        AgentBackend::Antigravity,
        AgentBackend::Codex,
        AgentBackend::GrokBuild,
    ] {
        assert_eq!(
            cfg.harness_sandbox_for(harness).profile,
            None,
            "{harness:?} should resolve blank profile to None"
        );
        assert_eq!(cfg.effective_sandbox_profile_for(harness), None);
    }
}

#[test]
fn normalize_sandbox_profile_handles_blank_names_and_paths() {
    assert_eq!(normalize_sandbox_profile(None), None);
    assert_eq!(normalize_sandbox_profile(Some("")), None);
    assert_eq!(normalize_sandbox_profile(Some("   \t\n ")), None);
    assert_eq!(
        normalize_sandbox_profile(Some("  claude-code  ")).as_deref(),
        Some("claude-code")
    );
    assert_eq!(
        normalize_sandbox_profile(Some("/etc/nono/claude.json")).as_deref(),
        Some("/etc/nono/claude.json")
    );
    assert_eq!(
        normalize_sandbox_profile(Some("./profiles/agent.json")).as_deref(),
        Some("./profiles/agent.json")
    );
    let expected_tilde = expand_tilde("~/profiles/agent.json")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        normalize_sandbox_profile(Some("  ~/profiles/agent.json  ")).as_deref(),
        Some(expected_tilde.as_str())
    );

    let cfg = SandboxConfig {
        profile: Some("  ~/profiles/agent.json  ".into()),
        ..SandboxConfig::default()
    };
    assert_eq!(
        cfg.normalized_profile().as_deref(),
        Some(expected_tilde.as_str())
    );
}
