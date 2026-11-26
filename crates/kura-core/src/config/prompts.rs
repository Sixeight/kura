use super::expand_tilde;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Roles that support custom system prompt instructions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptRole {
    Parent,
    Worker,
}

impl PromptRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Parent => "parent",
            Self::Worker => "worker",
        }
    }
}

/// Custom prompt instructions for Parent Orchestrator and Sub-Issue Worker.
/// Used for both global `[prompts]` and per-repository `[repos.prompts]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptsConfig {
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub parent_file: Option<String>,
    #[serde(default)]
    pub worker: Option<String>,
    #[serde(default)]
    pub worker_file: Option<String>,
}

impl PromptsConfig {
    /// Returns `true` when all fields are unset (`None`).
    /// An explicit empty string (`Some("")`) is NOT empty because it disables global inheritance.
    pub fn is_empty(&self) -> bool {
        self.parent.is_none()
            && self.parent_file.is_none()
            && self.worker.is_none()
            && self.worker_file.is_none()
    }

    pub fn role_fields(&self, role: PromptRole) -> (Option<&str>, Option<&str>) {
        match role {
            PromptRole::Parent => (self.parent.as_deref(), self.parent_file.as_deref()),
            PromptRole::Worker => (self.worker.as_deref(), self.worker_file.as_deref()),
        }
    }

    pub fn has_override_for(&self, role: PromptRole) -> bool {
        let (inline, file) = self.role_fields(role);
        inline.is_some() || file.is_some()
    }

    pub fn resolve_role(&self, role: PromptRole, base_dir: &Path) -> Result<Option<String>> {
        let (inline, file) = self.role_fields(role);
        let mut parts: Vec<String> = Vec::new();

        if let Some(raw_path) = file.map(str::trim).filter(|s| !s.is_empty()) {
            let resolved_path = resolve_prompt_file_path(raw_path, base_dir);
            let content = fs::read_to_string(&resolved_path).with_context(|| {
                format!(
                    "Failed to read custom {} prompt file: {}",
                    role.label(),
                    resolved_path.display()
                )
            })?;
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
        }

        if let Some(text) = inline.map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(text.to_string());
        }

        if parts.is_empty() {
            Ok(None)
        } else {
            Ok(Some(parts.join("\n\n")))
        }
    }
}

pub fn resolve_prompt_file_path(raw: &str, base_dir: &Path) -> PathBuf {
    let expanded = expand_tilde(raw.trim());
    if expanded.is_absolute() {
        expanded
    } else {
        base_dir.join(expanded)
    }
}

pub fn append_custom_instructions(mut base: String, custom: Option<&str>) -> String {
    if let Some(text) = custom.map(str::trim).filter(|s| !s.is_empty()) {
        base.push_str("\n\nAdditional Instructions:\n");
        base.push_str(text);
    }
    base
}
