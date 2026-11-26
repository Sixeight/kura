use super::*;

fn temp_prompts_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kura-prompts-test-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn parses_global_and_repo_prompts_from_toml() {
    let raw = r#"
[prompts]
parent = "Global parent rule"
parent_file = "prompts/parent.md"
worker = "Global worker rule"
worker_file = "~/.config/kura/worker.md"

[[repos]]
id = "api"
name = "api"
path = "/tmp/api"
linear_team = "ENG"

[repos.prompts]
parent = "Repo parent rule"
parent_file = ".kura/parent.md"
worker = ""
"#;
    let cfg: KuraConfig = toml::from_str(raw).unwrap();
    assert_eq!(cfg.prompts.parent.as_deref(), Some("Global parent rule"));
    assert_eq!(
        cfg.prompts.parent_file.as_deref(),
        Some("prompts/parent.md")
    );
    assert_eq!(cfg.prompts.worker.as_deref(), Some("Global worker rule"));
    assert_eq!(
        cfg.prompts.worker_file.as_deref(),
        Some("~/.config/kura/worker.md")
    );
    assert_eq!(cfg.repos.len(), 1);
    assert_eq!(
        cfg.repos[0].prompts.parent.as_deref(),
        Some("Repo parent rule")
    );
    assert_eq!(
        cfg.repos[0].prompts.parent_file.as_deref(),
        Some(".kura/parent.md")
    );
    assert_eq!(cfg.repos[0].prompts.worker.as_deref(), Some(""));
    assert_eq!(cfg.repos[0].prompts.worker_file, None);
    assert!(!cfg.repos[0].prompts.is_empty());
}

#[test]
fn repo_prompts_override_global_per_role_and_empty_string_disables_global() {
    let dir = temp_prompts_dir("precedence");
    let repo_dir = dir.join("repo-a");
    fs::create_dir_all(&repo_dir).unwrap();

    let cfg = KuraConfig {
        prompts: PromptsConfig {
            parent: Some("Global parent".into()),
            worker: Some("Global worker".into()),
            ..Default::default()
        },
        repos: vec![
            RepoConfig {
                id: "repo-a".into(),
                name: "repo-a".into(),
                path: repo_dir.to_string_lossy().to_string(),
                linear_team: "ENG".into(),
                prompts: PromptsConfig {
                    parent: Some("Repo parent".into()),
                    worker: Some("".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
            RepoConfig {
                id: "repo-b".into(),
                name: "repo-b".into(),
                path: dir.join("repo-b").to_string_lossy().to_string(),
                linear_team: "ENG".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    // repo-a overrides parent, explicitly disables worker with ""
    assert_eq!(
        cfg.resolve_custom_prompt(&RepoId("repo-a".into()), PromptRole::Parent, Some(&dir))
            .unwrap()
            .as_deref(),
        Some("Repo parent")
    );
    assert_eq!(
        cfg.resolve_custom_prompt(&RepoId("repo-a".into()), PromptRole::Worker, Some(&dir))
            .unwrap(),
        None
    );

    // repo-b falls back to global for both roles
    assert_eq!(
        cfg.resolve_custom_prompt(&RepoId("repo-b".into()), PromptRole::Parent, Some(&dir))
            .unwrap()
            .as_deref(),
        Some("Global parent")
    );
    assert_eq!(
        cfg.resolve_custom_prompt(&RepoId("repo-b".into()), PromptRole::Worker, Some(&dir))
            .unwrap()
            .as_deref(),
        Some("Global worker")
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn same_scope_combines_file_then_inline_with_blank_line_and_trims() {
    let dir = temp_prompts_dir("combine");
    fs::write(dir.join("worker.md"), "  From file line 1\nline 2  \n").unwrap();

    let cfg = KuraConfig {
        prompts: PromptsConfig {
            worker_file: Some("worker.md".into()),
            worker: Some("\n  Inline instruction  \n".into()),
            ..Default::default()
        },
        ..Default::default()
    };

    let resolved = cfg
        .resolve_custom_prompt(&RepoId("unknown".into()), PromptRole::Worker, Some(&dir))
        .unwrap();
    assert_eq!(
        resolved.as_deref(),
        Some("From file line 1\nline 2\n\nInline instruction")
    );

    // Whitespace-only file content is treated as empty
    fs::write(dir.join("blank.md"), "   \n\t\n  ").unwrap();
    let blank_cfg = KuraConfig {
        prompts: PromptsConfig {
            worker_file: Some("blank.md".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        blank_cfg
            .resolve_custom_prompt(&RepoId("unknown".into()), PromptRole::Worker, Some(&dir))
            .unwrap(),
        None
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn resolves_relative_absolute_and_tilde_paths_and_errors_on_missing_file() {
    let dir = temp_prompts_dir("paths");
    let config_dir = dir.join("config");
    let repo_dir = dir.join("repo");
    fs::create_dir_all(config_dir.join("prompts")).unwrap();
    fs::create_dir_all(repo_dir.join(".kura")).unwrap();

    fs::write(config_dir.join("prompts/global-parent.md"), "Global file").unwrap();
    fs::write(repo_dir.join(".kura/worker.md"), "Repo relative file").unwrap();
    let abs_file = dir.join("abs-parent.md");
    fs::write(&abs_file, "Absolute file").unwrap();

    let cfg = KuraConfig {
        prompts: PromptsConfig {
            parent_file: Some("prompts/global-parent.md".into()),
            ..Default::default()
        },
        repos: vec![RepoConfig {
            id: "r1".into(),
            name: "r1".into(),
            path: repo_dir.to_string_lossy().to_string(),
            linear_team: "ENG".into(),
            prompts: PromptsConfig {
                worker_file: Some(".kura/worker.md".into()),
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };

    // Global relative path resolves against config_dir
    assert_eq!(
        cfg.resolve_custom_prompt(&RepoId("r1".into()), PromptRole::Parent, Some(&config_dir))
            .unwrap()
            .as_deref(),
        Some("Global file")
    );
    // Repo relative path resolves against repo local_path
    assert_eq!(
        cfg.resolve_custom_prompt(&RepoId("r1".into()), PromptRole::Worker, Some(&config_dir))
            .unwrap()
            .as_deref(),
        Some("Repo relative file")
    );

    // Absolute path is used as-is
    let abs_cfg = KuraConfig {
        prompts: PromptsConfig {
            parent_file: Some(abs_file.to_string_lossy().to_string()),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        abs_cfg
            .resolve_custom_prompt(&RepoId("r1".into()), PromptRole::Parent, Some(&config_dir))
            .unwrap()
            .as_deref(),
        Some("Absolute file")
    );

    // Tilde expansion resolves under home directory
    if let Some(home) = dirs::home_dir() {
        assert_eq!(
            resolve_prompt_file_path("~/custom/prompt.md", &config_dir),
            home.join("custom/prompt.md")
        );
    }

    // Missing file returns an error containing the resolved path
    let missing_cfg = KuraConfig {
        repos: vec![RepoConfig {
            id: "r1".into(),
            name: "r1".into(),
            path: repo_dir.to_string_lossy().to_string(),
            linear_team: "ENG".into(),
            prompts: PromptsConfig {
                worker_file: Some(".kura/does-not-exist.md".into()),
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let err = missing_cfg
        .resolve_custom_prompt(&RepoId("r1".into()), PromptRole::Worker, Some(&config_dir))
        .unwrap_err();
    let expected_path = repo_dir.join(".kura/does-not-exist.md");
    assert!(
        err.to_string()
            .contains(&expected_path.display().to_string()),
        "error should include resolved path {}, got: {err:#}",
        expected_path.display()
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn append_custom_instructions_formats_non_empty_and_preserves_base_when_empty() {
    let base = "Built-in system prompt.".to_string();
    assert_eq!(append_custom_instructions(base.clone(), None), base);
    assert_eq!(
        append_custom_instructions(base.clone(), Some("   \n ")),
        base
    );
    assert_eq!(
        append_custom_instructions(base, Some("  Always run cargo clippy.  ")),
        "Built-in system prompt.\n\nAdditional Instructions:\nAlways run cargo clippy."
    );
}

#[test]
fn save_preserving_comments_roundtrips_global_and_repo_prompts() {
    let dir = temp_prompts_dir("save-roundtrip");
    let path = dir.join("config.toml");

    let original = r#"# User header comment
[prompts]
# Keep prompt comment
parent = "Global parent prompt"
worker_file = "prompts/worker.md"

[[repos]]
id = "app"
name = "my-app"
path = "/tmp/my-app"
default_branch = "main"
linear_team = "ENG"

[repos.prompts]
worker = ""
parent_file = ".kura/parent.md"
"#;
    fs::write(&path, original).unwrap();

    // Save after modifying an unrelated setting: comments and prompts must remain intact
    let mut cfg = KuraConfig::load(&path).unwrap();
    cfg.ui.show_backlog = false;
    cfg.save_preserving_comments(&path).unwrap();

    let written = fs::read_to_string(&path).unwrap();
    assert!(written.contains("# User header comment"));
    assert!(written.contains("# Keep prompt comment"));
    let reloaded = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded, cfg);

    // Save after modifying repos: [repos.prompts] (including explicit "") must round-trip
    cfg.repos.push(RepoConfig {
        id: "api".into(),
        name: "my-api".into(),
        path: "/tmp/my-api".into(),
        default_branch: "main".into(),
        linear_team: "API".into(),
        prompts: PromptsConfig {
            worker: Some("API worker instruction".into()),
            worker_file: Some(".kura/api-worker.md".into()),
            ..Default::default()
        },
        ..Default::default()
    });
    cfg.save_preserving_comments(&path).unwrap();
    let reloaded2 = KuraConfig::load(&path).unwrap();
    assert_eq!(reloaded2, cfg);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn starter_config_includes_commented_prompts_examples_and_parses() {
    let dir = temp_prompts_dir("starter");
    let path = dir.join("config.toml");
    KuraConfig::write_starter_config(&path, &dir).unwrap();

    let raw = fs::read_to_string(&path).unwrap();
    assert!(raw.contains("# [prompts]"));
    assert!(raw.contains("# [repos.prompts]"));

    let cfg = KuraConfig::load(&path).unwrap();
    assert!(cfg.prompts.is_empty());
    assert!(cfg.repos[0].prompts.is_empty());

    let _ = fs::remove_dir_all(&dir);
}
