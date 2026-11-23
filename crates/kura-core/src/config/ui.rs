use super::{default_show_backlog, default_ui_language};
use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Supported display and agent languages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    #[serde(alias = "english", alias = "en-US", alias = "en_US")]
    En,
    #[serde(alias = "japanese", alias = "jp", alias = "ja-JP", alias = "ja_JP")]
    Ja,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ja => "ja",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::En => "English",
            Self::Ja => "日本語",
        }
    }
}

impl std::fmt::Display for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::str::FromStr for Language {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "en" | "english" | "en-us" | "en_us" => Ok(Self::En),
            "ja" | "jp" | "japanese" | "ja-jp" | "ja_jp" => Ok(Self::Ja),
            other => anyhow::bail!("Unsupported language `{other}` (expected \"en\" or \"ja\")"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiConfig {
    /// Show Backlog issues in Tree and Board on startup (toggle anytime with `b`).
    #[serde(default = "default_show_backlog")]
    pub show_backlog: bool,
    /// Display language for the UI (e.g. `"en"`, `"ja"`). Also used as the default for `agent_language`.
    #[serde(default = "default_ui_language")]
    pub language: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            show_backlog: default_show_backlog(),
            language: default_ui_language(),
        }
    }
}

impl UiConfig {
    /// Resolve the configured UI language string into a supported TUI `Language` (default: `En`).
    pub fn resolved_language(&self) -> Language {
        self.language.parse().unwrap_or(Language::En)
    }
}

/// Formats a configured language code or name (e.g. `"ja"`, `"zh-TW"`, `"日本語"`)
/// into a clear label for LLM system prompts.
pub fn format_language_for_prompt(lang: &str) -> String {
    let trimmed = lang.trim();
    if trimmed.is_empty() {
        return "English".into();
    }
    let (base, has_subtag) = match trimmed.split_once(['-', '_']) {
        Some((b, _)) => (b, true),
        None => (trimmed, false),
    };
    let known_name = match base.to_ascii_lowercase().as_str() {
        "en" => Some("English"),
        "ja" => Some("Japanese"),
        "zh" => Some("Chinese"),
        "ko" => Some("Korean"),
        "fr" => Some("French"),
        "de" => Some("German"),
        "es" => Some("Spanish"),
        "pt" => Some("Portuguese"),
        "it" => Some("Italian"),
        _ => None,
    };
    match (known_name, has_subtag) {
        (Some(name), false) => name.into(),
        (Some(name), true) => format!("{name} ({trimmed})"),
        (None, _) => trimmed.into(),
    }
}
