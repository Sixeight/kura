use super::HarnessPurpose;
use crate::model::AgentBackend;
use serde::{Deserialize, Serialize};

/// Per-role skill assignments (`[skills]` globally and `[repos.skills]` per repository).
///
/// Each field accepts a skill name with or without a leading `/` or `$`
/// (e.g. `"my-skill"`, `"/my-skill"`, `"plugin:my-skill"`).
/// In `[repos.skills]`, an explicit empty string (`Some("")`) disables inheriting
/// the global `[skills]` entry (and for `planner`, disables falling back to `parent`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillsConfig {
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub planner: Option<String>,
    #[serde(default)]
    pub worker: Option<String>,
    #[serde(default)]
    pub review: Option<String>,
    #[serde(default)]
    pub conflict: Option<String>,
    #[serde(default)]
    pub pr_draft: Option<String>,
}

impl SkillsConfig {
    /// Returns `true` when all fields are unset (`None`).
    /// An explicit empty string (`Some("")`) is NOT empty because it disables inheritance.
    pub fn is_empty(&self) -> bool {
        self.parent.is_none()
            && self.planner.is_none()
            && self.worker.is_none()
            && self.review.is_none()
            && self.conflict.is_none()
            && self.pr_draft.is_none()
    }

    pub fn get(&self, purpose: HarnessPurpose) -> Option<&str> {
        match purpose {
            HarnessPurpose::Parent => self.parent.as_deref(),
            HarnessPurpose::Planner => self.planner.as_deref(),
            HarnessPurpose::Worker => self.worker.as_deref(),
            HarnessPurpose::Review => self.review.as_deref(),
            HarnessPurpose::Conflict => self.conflict.as_deref(),
            HarnessPurpose::PrDraft => self.pr_draft.as_deref(),
            HarnessPurpose::Heartbeat => None,
        }
    }

    pub fn get_mut(&mut self, purpose: HarnessPurpose) -> Option<&mut Option<String>> {
        match purpose {
            HarnessPurpose::Parent => Some(&mut self.parent),
            HarnessPurpose::Planner => Some(&mut self.planner),
            HarnessPurpose::Worker => Some(&mut self.worker),
            HarnessPurpose::Review => Some(&mut self.review),
            HarnessPurpose::Conflict => Some(&mut self.conflict),
            HarnessPurpose::PrDraft => Some(&mut self.pr_draft),
            HarnessPurpose::Heartbeat => None,
        }
    }

    pub fn has_override_for(&self, purpose: HarnessPurpose) -> bool {
        self.get(purpose).is_some()
    }
}

/// Normalizes a configured skill name by trimming whitespace and stripping a single leading `/` or `$`.
/// Returns `None` when empty (which disables any inherited skill).
pub fn normalize_skill_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let stripped = trimmed
        .strip_prefix('/')
        .or_else(|| trimmed.strip_prefix('$'))
        .unwrap_or(trimmed)
        .trim();
    (!stripped.is_empty()).then(|| stripped.to_string())
}

/// Formats a fresh prompt for Claude Code so the configured skill is invoked directly via `/<skill>`.
pub fn format_claude_skill_prompt(prompt: &str, skill: &str) -> String {
    let Some(name) = normalize_skill_name(skill) else {
        return prompt.to_string();
    };
    let slash_cmd = format!("/{name}");
    if prompt.trim_start().starts_with(&slash_cmd) {
        return prompt.to_string();
    }
    if prompt.trim().is_empty() {
        slash_cmd
    } else {
        format!("{slash_cmd} {prompt}")
    }
}

/// Formats a fresh prompt for Codex so the configured skill is triggered via `$<skill>`.
pub fn format_codex_skill_prompt(prompt: &str, skill: &str) -> String {
    let Some(name) = normalize_skill_name(skill) else {
        return prompt.to_string();
    };
    let trigger = format!("${name}");
    if prompt.trim_start().starts_with(&trigger) {
        return prompt.to_string();
    }
    format!("Use the {trigger} skill to handle this task.\n\n{prompt}")
}

/// Formats a fresh prompt for harnesses without a dedicated prefix trigger (Antigravity, Grok Build).
pub fn format_generic_skill_prompt(prompt: &str, skill: &str) -> String {
    let Some(name) = normalize_skill_name(skill) else {
        return prompt.to_string();
    };
    format!(
        "Use the `{name}` skill (invoke `/{name}` or read its `SKILL.md` if available) to handle this task.\n\n{prompt}"
    )
}

/// Appends role-aware skill guidance to a built-in system prompt so the agent follows the
/// configured repository/role skill while still honoring kura's output schema and protocol.
pub fn append_skill_instructions(
    mut base: String,
    skill: Option<&str>,
    purpose: HarnessPurpose,
    backend: AgentBackend,
) -> String {
    let Some(name) = skill.and_then(normalize_skill_name) else {
        return base;
    };

    let invocation = match backend {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => format!("`/{name}` (skill `{name}`)"),
        AgentBackend::Codex => format!("`${name}` (skill `{name}`)"),
        AgentBackend::Antigravity | AgentBackend::GrokBuild => {
            format!("`{name}` (or `/{name}` / its `SKILL.md`)")
        }
    };

    let role_guidance = match purpose {
        HarnessPurpose::Parent | HarnessPurpose::Planner => format!(
            "This repository is configured to use {invocation} for this role. \
             Follow the skill's workflow and conventions while inspecting, planning, or \
             orchestrating this issue. You must still respect read-only constraints, use \
             kura MCP tools where appropriate, and return valid JSON matching the required \
             output schema."
        ),
        HarnessPurpose::Worker => format!(
            "This repository is configured to use {invocation} as the primary workflow for \
             implementing tasks. Follow the skill's instructions end-to-end. You must still \
             honor kura's attention protocol (output the attention JSON markers and stop \
             if human judgment is genuinely required) and leave your worktree changes cleanly \
             committed before finishing."
        ),
        HarnessPurpose::Review => format!(
            "This repository is configured to use {invocation} for automated code review. \
             Follow the skill's review checklist and conventions strictly in read-only mode, \
             and return valid JSON matching the required review schema."
        ),
        HarnessPurpose::Conflict => format!(
            "This repository is configured to use {invocation} for merge conflict resolution. \
             Follow the skill's workflow to resolve conflicts cleanly, verify build/tests, \
             and commit cleanly."
        ),
        HarnessPurpose::PrDraft => format!(
            "This repository is configured to use {invocation} for drafting Pull Requests. \
             Follow the skill's PR title/body conventions and return valid JSON matching the \
             required PR draft schema."
        ),
        HarnessPurpose::Heartbeat => return base,
    };

    base.push_str("\n\nSkill Workflow:\n");
    base.push_str(&role_guidance);
    base
}
