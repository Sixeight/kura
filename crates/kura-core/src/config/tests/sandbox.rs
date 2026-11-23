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
