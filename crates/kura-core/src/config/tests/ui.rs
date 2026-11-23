use super::*;

#[test]
fn ui_show_backlog_defaults_to_true_and_parses_false() {
    let default_cfg: KuraConfig = toml::from_str("").unwrap();
    assert!(default_cfg.ui.show_backlog);

    let empty_section: KuraConfig = toml::from_str("[ui]\n").unwrap();
    assert!(empty_section.ui.show_backlog);

    let hidden: KuraConfig = toml::from_str(
        r#"
[ui]
show_backlog = false
"#,
    )
    .unwrap();
    assert!(!hidden.ui.show_backlog);
}

#[test]
fn ui_language_defaults_to_en_and_parses_ja_and_aliases() {
    let default_cfg: KuraConfig = toml::from_str("").unwrap();
    assert_eq!(default_cfg.ui.resolved_language(), Language::En);
    assert_eq!(default_cfg.ui.resolved_language().code(), "en");
    assert_eq!(default_cfg.ui.resolved_language().display_name(), "English");

    let empty_section: KuraConfig = toml::from_str("[ui]\n").unwrap();
    assert_eq!(empty_section.ui.resolved_language(), Language::En);

    for raw in ["ja", "japanese", "jp", "ja-JP", "ja_JP"] {
        let parsed: KuraConfig = toml::from_str(&format!("[ui]\nlanguage = \"{raw}\"\n"))
            .unwrap_or_else(|e| panic!("failed to parse {raw}: {e}"));
        assert_eq!(parsed.ui.resolved_language(), Language::Ja, "raw={raw}");
        assert_eq!(parsed.ui.resolved_language().code(), "ja");
        assert_eq!(parsed.ui.resolved_language().display_name(), "日本語");
    }

    for raw in ["en", "english", "en-US", "en_US"] {
        let parsed: KuraConfig = toml::from_str(&format!("[ui]\nlanguage = \"{raw}\"\n"))
            .unwrap_or_else(|e| panic!("failed to parse {raw}: {e}"));
        assert_eq!(parsed.ui.resolved_language(), Language::En, "raw={raw}");
    }

    // Unknown UI language tags gracefully fall back to English for TUI while staying valid for agent_language.
    let other: KuraConfig = toml::from_str("[ui]\nlanguage = \"fr\"\n").unwrap();
    assert_eq!(other.ui.resolved_language(), Language::En);

    assert_eq!("ja".parse::<Language>().unwrap(), Language::Ja);
    assert_eq!("JA".parse::<Language>().unwrap(), Language::Ja);
    assert_eq!("en".parse::<Language>().unwrap(), Language::En);
    assert!("fr".parse::<Language>().is_err());
}

#[test]
fn agent_language_defaults_to_ui_language_and_can_be_overridden() {
    let default_cfg: KuraConfig = toml::from_str("").unwrap();
    assert_eq!(default_cfg.ui.language, "en");
    assert_eq!(default_cfg.agent_language, None);
    assert_eq!(default_cfg.effective_ui_language(), "en");
    assert_eq!(default_cfg.effective_agent_language(), "en");

    let follows_ui: KuraConfig = toml::from_str(
        r#"
[ui]
language = "ja"
"#,
    )
    .unwrap();
    assert_eq!(follows_ui.effective_ui_language(), "ja");
    assert_eq!(follows_ui.effective_agent_language(), "ja");

    let override_ja: KuraConfig = toml::from_str(
        r#"
agent_language = "ja"

[ui]
language = "en"
"#,
    )
    .unwrap();
    assert_eq!(override_ja.effective_ui_language(), "en");
    assert_eq!(override_ja.effective_agent_language(), "ja");

    let override_en: KuraConfig = toml::from_str(
        r#"
agent_language = "en"

[ui]
language = "ja"
"#,
    )
    .unwrap();
    assert_eq!(override_en.effective_ui_language(), "ja");
    assert_eq!(override_en.effective_agent_language(), "en");

    let blank_override: KuraConfig = toml::from_str(
        r#"
agent_language = "   "

[ui]
language = "ja"
"#,
    )
    .unwrap();
    assert_eq!(blank_override.effective_agent_language(), "ja");

    let blank_ui: KuraConfig = toml::from_str(
        r#"
[ui]
language = "   "
"#,
    )
    .unwrap();
    assert_eq!(blank_ui.effective_ui_language(), "en");
    assert_eq!(blank_ui.effective_agent_language(), "en");
}

#[test]
fn format_language_for_prompt_maps_codes_and_preserves_custom_values() {
    assert_eq!(format_language_for_prompt("en"), "English");
    assert_eq!(format_language_for_prompt("ja"), "Japanese");
    assert_eq!(format_language_for_prompt("JA"), "Japanese");
    assert_eq!(format_language_for_prompt("ja-JP"), "Japanese (ja-JP)");
    assert_eq!(format_language_for_prompt("zh-TW"), "Chinese (zh-TW)");
    assert_eq!(format_language_for_prompt("Japanese"), "Japanese");
    assert_eq!(format_language_for_prompt("日本語"), "日本語");
    assert_eq!(format_language_for_prompt("  "), "English");
}
