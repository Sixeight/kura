use super::*;
use std::path::PathBuf;

fn temp_skills_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "kura-skills-test-{name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn parses_global_and_repo_skills_and_review_overrides_from_toml() {
    let raw = r#"
[skills]
parent = "/global-parent"
worker = "global-worker"
review = "$global-review"

[[repos]]
id = "repo-a"
name = "repo-a"
path = "/tmp/repo-a"
linear_team = "ENG"
pr_creation = "auto_draft"
auto_review = false

[repos.skills]
planner = "repo-plan"
worker = "plugin:repo-dev"
review = ""
conflict = "/repo-conflict"
pr_draft = "repo-pr"
"#;

    let cfg: KuraConfig = toml::from_str(raw).unwrap();
    assert_eq!(cfg.skills.parent.as_deref(), Some("/global-parent"));
    assert_eq!(cfg.skills.worker.as_deref(), Some("global-worker"));
    assert_eq!(cfg.skills.review.as_deref(), Some("$global-review"));

    let repo = &cfg.repos[0];
    assert_eq!(repo.pr_creation, Some(PrCreationMode::AutoDraft));
    assert_eq!(repo.auto_review, Some(false));
    assert_eq!(repo.skills.planner.as_deref(), Some("repo-plan"));
    assert_eq!(repo.skills.worker.as_deref(), Some("plugin:repo-dev"));
    assert_eq!(repo.skills.review.as_deref(), Some(""));
    assert_eq!(repo.skills.conflict.as_deref(), Some("/repo-conflict"));
    assert_eq!(repo.skills.pr_draft.as_deref(), Some("repo-pr"));
    assert!(!repo.skills.is_empty());
}

#[test]
fn skill_resolution_precedence_normalization_and_empty_disable() {
    let cfg = KuraConfig {
        skills: SkillsConfig {
            parent: Some("/global-parent".into()),
            planner: None,
            worker: Some("global-worker".into()),
            review: Some("$global-review".into()),
            conflict: Some("global-conflict".into()),
            pr_draft: None,
        },
        review: ReviewConfig {
            pr_creation: PrCreationMode::Manual,
            auto_review: true,
            ..Default::default()
        },
        repos: vec![
            RepoConfig {
                id: "repo-a".into(),
                name: "repo-a".into(),
                path: "/tmp/repo-a".into(),
                linear_team: "ENG".into(),
                pr_creation: Some(PrCreationMode::Auto),
                auto_review: Some(false),
                skills: SkillsConfig {
                    parent: Some("  /repo-a-parent  ".into()),
                    planner: None,
                    worker: Some("repo-a-worker".into()),
                    review: Some("".into()),
                    conflict: None,
                    pr_draft: Some("repo-a-pr".into()),
                },
                ..Default::default()
            },
            RepoConfig {
                id: "repo-b".into(),
                name: "repo-b".into(),
                path: "/tmp/repo-b".into(),
                linear_team: "ENG".into(),
                skills: SkillsConfig {
                    planner: Some("".into()),
                    ..Default::default()
                },
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let repo_a = RepoId("repo-a".into());
    let repo_b = RepoId("repo-b".into());

    // repo-a: overrides parent (planner falls back to repo-a parent), worker, pr_draft;
    // disables review via ""; inherits global conflict.
    assert_eq!(
        cfg.resolve_skill(&repo_a, HarnessPurpose::Parent)
            .as_deref(),
        Some("repo-a-parent")
    );
    assert_eq!(
        cfg.resolve_skill(&repo_a, HarnessPurpose::Planner)
            .as_deref(),
        Some("repo-a-parent")
    );
    assert_eq!(
        cfg.resolve_skill(&repo_a, HarnessPurpose::Worker)
            .as_deref(),
        Some("repo-a-worker")
    );
    assert_eq!(cfg.resolve_skill(&repo_a, HarnessPurpose::Review), None);
    assert_eq!(
        cfg.resolve_skill(&repo_a, HarnessPurpose::Conflict)
            .as_deref(),
        Some("global-conflict")
    );
    assert_eq!(
        cfg.resolve_skill(&repo_a, HarnessPurpose::PrDraft)
            .as_deref(),
        Some("repo-a-pr")
    );
    assert_eq!(cfg.resolve_skill(&repo_a, HarnessPurpose::Heartbeat), None);
    assert_eq!(cfg.effective_pr_creation(&repo_a), PrCreationMode::Auto);
    assert!(!cfg.effective_auto_review(&repo_a));

    // repo-b: inherits global parent, worker, review, conflict; explicitly disables planner
    assert_eq!(
        cfg.resolve_skill(&repo_b, HarnessPurpose::Parent)
            .as_deref(),
        Some("global-parent")
    );
    assert_eq!(cfg.resolve_skill(&repo_b, HarnessPurpose::Planner), None);
    assert_eq!(
        cfg.resolve_skill(&repo_b, HarnessPurpose::Worker)
            .as_deref(),
        Some("global-worker")
    );
    assert_eq!(
        cfg.resolve_skill(&repo_b, HarnessPurpose::Review)
            .as_deref(),
        Some("global-review")
    );
    assert_eq!(cfg.effective_pr_creation(&repo_b), PrCreationMode::Manual);
    assert!(cfg.effective_auto_review(&repo_b));
}

#[test]
fn conflict_does_not_inherit_worker_skill() {
    let cfg = KuraConfig {
        repos: vec![RepoConfig {
            id: "r1".into(),
            name: "r1".into(),
            path: "/tmp/r1".into(),
            linear_team: "ENG".into(),
            skills: SkillsConfig {
                worker: Some("ship-feature".into()),
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };

    let r1 = RepoId("r1".into());
    assert_eq!(
        cfg.resolve_skill(&r1, HarnessPurpose::Worker).as_deref(),
        Some("ship-feature")
    );
    assert_eq!(cfg.resolve_skill(&r1, HarnessPurpose::Conflict), None);
}

#[test]
fn normalize_and_prompt_formatting_helpers() {
    assert_eq!(
        normalize_skill_name("  /plugin:dev-flow  ").as_deref(),
        Some("plugin:dev-flow")
    );
    assert_eq!(normalize_skill_name("$ship").as_deref(), Some("ship"));
    assert_eq!(normalize_skill_name("   /  "), None);
    assert_eq!(normalize_skill_name(""), None);

    assert_eq!(
        format_claude_skill_prompt("Implement ENG-1", "/my-skill"),
        "/my-skill Implement ENG-1"
    );
    assert_eq!(
        format_claude_skill_prompt("/my-skill already prefixed", "my-skill"),
        "/my-skill already prefixed"
    );
    assert_eq!(
        format_codex_skill_prompt("Implement ENG-1", "/my-skill"),
        "Use the $my-skill skill to handle this task.\n\nImplement ENG-1"
    );
    assert!(
        format_generic_skill_prompt("Implement ENG-1", "my-skill")
            .contains("Use the `my-skill` skill")
    );

    let sys = append_skill_instructions(
        "Base system prompt.".into(),
        Some("/my-skill"),
        HarnessPurpose::Worker,
        AgentBackend::ClaudeCode,
    );
    assert!(sys.contains("Skill Workflow:"));
    assert!(sys.contains("`/my-skill`"));
}

#[test]
fn save_preserving_comments_roundtrips_skills_and_repo_review_overrides() {
    let dir = temp_skills_dir("save-roundtrip");
    let cfg_path = dir.join("config.toml");

    let initial = r#"# Top comment
harness = "claude-code"

[skills]
# Global worker skill
worker = "global-dev"

[[repos]]
id = "r1"
name = "repo-1"
path = "/tmp/repo-1"
linear_team = "ENG"
pr_creation = "auto_draft"
auto_review = false

[repos.skills]
worker = "repo-dev"
review = ""
"#;
    fs::write(&cfg_path, initial).unwrap();

    let mut cfg = KuraConfig::load(&cfg_path).unwrap();
    cfg.max_concurrent_workers = Some(4);
    cfg.save_preserving_comments(&cfg_path).unwrap();

    let reloaded = KuraConfig::load(&cfg_path).unwrap();
    assert_eq!(reloaded.skills.worker.as_deref(), Some("global-dev"));
    assert_eq!(
        reloaded.repos[0].pr_creation,
        Some(PrCreationMode::AutoDraft)
    );
    assert_eq!(reloaded.repos[0].auto_review, Some(false));
    assert_eq!(reloaded.repos[0].skills.worker.as_deref(), Some("repo-dev"));
    assert_eq!(reloaded.repos[0].skills.review.as_deref(), Some(""));

    // Modify repos and verify serialization recreates [repos.skills], pr_creation, auto_review
    let mut cfg2 = reloaded;
    cfg2.repos.push(RepoConfig {
        id: "r2".into(),
        name: "repo-2".into(),
        path: "/tmp/repo-2".into(),
        linear_team: "ENG".into(),
        pr_creation: Some(PrCreationMode::Auto),
        auto_review: Some(true),
        skills: SkillsConfig {
            planner: Some("repo-2-plan".into()),
            worker: Some("".into()),
            ..Default::default()
        },
        ..Default::default()
    });
    cfg2.save_preserving_comments(&cfg_path).unwrap();

    let reloaded2 = KuraConfig::load(&cfg_path).unwrap();
    assert_eq!(reloaded2.repos.len(), 2);
    assert_eq!(
        reloaded2.repos[0].pr_creation,
        Some(PrCreationMode::AutoDraft)
    );
    assert_eq!(reloaded2.repos[0].auto_review, Some(false));
    assert_eq!(reloaded2.repos[0].skills.review.as_deref(), Some(""));
    assert_eq!(reloaded2.repos[1].pr_creation, Some(PrCreationMode::Auto));
    assert_eq!(reloaded2.repos[1].auto_review, Some(true));
    assert_eq!(
        reloaded2.repos[1].skills.planner.as_deref(),
        Some("repo-2-plan")
    );
    assert_eq!(reloaded2.repos[1].skills.worker.as_deref(), Some(""));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn starter_config_includes_commented_skills_examples_and_parses() {
    let dir = temp_skills_dir("starter");
    let cfg_path = dir.join("config.toml");
    KuraConfig::write_starter_config(&cfg_path, &dir).unwrap();

    let raw = fs::read_to_string(&cfg_path).unwrap();
    assert!(raw.contains("# [skills]"));
    assert!(raw.contains("# [repos.skills]"));

    let cfg = KuraConfig::load(&cfg_path).unwrap();
    assert!(cfg.skills.is_empty());
    assert!(cfg.repos[0].skills.is_empty());

    let _ = fs::remove_dir_all(&dir);
}
