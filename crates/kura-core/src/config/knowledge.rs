use super::agents::normalize_effort;
use super::{
    default_knowledge_auto_extract, default_knowledge_consolidate_enabled,
    default_knowledge_consolidate_interval_secs, default_knowledge_consolidate_min_entries,
    default_knowledge_dir, default_knowledge_enabled, default_knowledge_inject_max_chars,
    expand_tilde,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Configuration for cross-harness shared knowledge storage and consolidation (`[knowledge]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeConfig {
    /// Enable cross-harness shared knowledge injection and extraction (default: `true`).
    #[serde(default = "default_knowledge_enabled")]
    pub enabled: bool,
    /// Directory storing shared Markdown knowledge files (default: `"~/.local/share/kura/knowledge"`).
    #[serde(default = "default_knowledge_dir")]
    pub dir: String,
    /// Maximum characters injected into agent prompts from shared knowledge (default: `8000`).
    #[serde(default = "default_knowledge_inject_max_chars")]
    pub inject_max_chars: usize,
    /// Automatically extract knowledge entries from completed agent runs (default: `true`).
    #[serde(default = "default_knowledge_auto_extract")]
    pub auto_extract: bool,
    /// Enable periodic background consolidation of inbox entries (default: `true`).
    #[serde(default = "default_knowledge_consolidate_enabled")]
    pub consolidate_enabled: bool,
    /// Interval in seconds between automatic consolidation runs (default: `86400`).
    #[serde(default = "default_knowledge_consolidate_interval_secs")]
    pub consolidate_interval_secs: u64,
    /// Minimum pending inbox entries required before automatic consolidation runs (default: `3`).
    #[serde(default = "default_knowledge_consolidate_min_entries")]
    pub consolidate_min_entries: usize,
    /// Optional model override for consolidation runs (falls back to the active harness's `parent_model`).
    #[serde(default)]
    pub model: Option<String>,
    /// Optional effort override for consolidation runs (falls back to the active harness's `parent_effort`).
    #[serde(default)]
    pub effort: Option<String>,
}

impl Default for KnowledgeConfig {
    fn default() -> Self {
        Self {
            enabled: default_knowledge_enabled(),
            dir: default_knowledge_dir(),
            inject_max_chars: default_knowledge_inject_max_chars(),
            auto_extract: default_knowledge_auto_extract(),
            consolidate_enabled: default_knowledge_consolidate_enabled(),
            consolidate_interval_secs: default_knowledge_consolidate_interval_secs(),
            consolidate_min_entries: default_knowledge_consolidate_min_entries(),
            model: None,
            effort: None,
        }
    }
}

impl KnowledgeConfig {
    /// Effective model for knowledge consolidation, falling back to `fallback_parent_model` when unset or blank.
    pub fn effective_model<'a>(&'a self, fallback_parent_model: &'a str) -> &'a str {
        self.model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_parent_model)
    }

    /// Effective effort for knowledge consolidation, falling back to `fallback_parent_effort` when unset or blank.
    pub fn effective_effort(&self, fallback_parent_effort: Option<&str>) -> Option<String> {
        normalize_effort(&self.effort).or_else(|| {
            fallback_parent_effort
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
    }

    /// Resolved filesystem directory path for knowledge storage (`~/` expanded).
    /// Falls back to the default knowledge directory when `dir` is blank.
    pub fn resolved_dir(&self) -> PathBuf {
        let trimmed = self.dir.trim();
        if trimmed.is_empty() {
            expand_tilde(&default_knowledge_dir())
        } else {
            expand_tilde(trimmed)
        }
    }
}
