mod agents;
mod heartbeat;
mod knowledge;
mod linear;
mod prompts;
mod review;
mod sandbox;
mod skills;
mod ui;

#[cfg(test)]
mod tests;

pub use agents::{
    AgentRoleConfig, AgentSettings, AgentsConfig, AntigravityConfig, ClaudeConfig, CodexConfig,
    GrokConfig, HarnessPurpose, HarnessesConfig, RepoHarnessesConfig, ResolvedRoleSettings,
};
pub use heartbeat::HeartbeatConfig;
pub use knowledge::KnowledgeConfig;
pub use linear::{
    LinearCommentsConfig, LinearConfig, LinearWorkspaceConfig, ResolvedLinearWorkspace,
};
pub use prompts::{
    PromptRole, PromptsConfig, append_custom_instructions, resolve_prompt_file_path,
};
pub use review::{LocalMergeStrategy, PrCreationMode, ReviewConfig, ReviewMode, ReviewOwner};
pub use sandbox::{HyperlightConfig, SandboxBackendKind, SandboxConfig};
pub use skills::{
    SkillsConfig, append_skill_instructions, format_claude_skill_prompt, format_codex_skill_prompt,
    format_generic_skill_prompt, normalize_skill_name,
};
pub use ui::{Language, UiConfig, format_language_for_prompt};

use crate::model::{AgentBackend, HarnessWorkerDefaults, RepoId, Repository};
use agents::normalize_effort;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KuraConfig {
    /// Default agent CLI for all roles (`"claude-code"`, `"antigravity"`, `"codex"`, or `"grok-build"`).
    #[serde(default)]
    pub harness: AgentBackend,
    /// Unified role-based agent overrides (`[agents.<role>]`: `harness`, `model`, `effort`).
    #[serde(default)]
    pub agents: AgentsConfig,
    /// Legacy per-purpose harness overrides (`[harnesses]`); prefer `[agents.<role>].harness`.
    #[serde(default)]
    pub harnesses: HarnessesConfig,
    /// Maximum number of Sub Workers running concurrently across all repositories (default: 3).
    /// Takes precedence over the legacy `[claude].max_concurrent_workers` if both are set.
    #[serde(default)]
    pub max_concurrent_workers: Option<usize>,
    /// Maximum number of recent `Recorded Decisions` injected into parent/worker/review prompts (0 = unlimited, default: 20).
    /// Takes precedence over the legacy `[claude].parent_max_decisions` if both are set.
    #[serde(default)]
    pub parent_max_decisions: Option<usize>,
    /// Run a lightweight one-shot assessment phase before escalating PR comments, worker
    /// questions, or worker failures to a human Attention Request (default: `true`).
    #[serde(default = "default_assess_before_human")]
    pub assess_before_human: bool,
    /// Language for agent messages, reports, and attention requests (e.g. `"ja"`, `"en"`, `"Japanese"`).
    /// Defaults to `[ui] language` when unset or blank.
    #[serde(default)]
    pub agent_language: Option<String>,
    #[serde(default)]
    pub linear: LinearConfig,
    #[serde(default)]
    pub claude: ClaudeConfig,
    #[serde(default)]
    pub antigravity: AntigravityConfig,
    #[serde(default)]
    pub codex: CodexConfig,
    #[serde(default)]
    pub grok: GrokConfig,
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub review: ReviewConfig,
    #[serde(default)]
    pub ui: UiConfig,
    #[serde(default)]
    pub sandbox: SandboxConfig,
    #[serde(default)]
    pub heartbeat: HeartbeatConfig,
    #[serde(default)]
    pub knowledge: KnowledgeConfig,
    /// Global custom system prompt instructions for Parent Orchestrator and Sub-Issue Worker (`[prompts]`).
    #[serde(default)]
    pub prompts: PromptsConfig,
    /// Global default per-role skills (`[skills]`).
    #[serde(default)]
    pub skills: SkillsConfig,
    #[serde(default)]
    pub repos: Vec<RepoConfig>,
}

impl Default for KuraConfig {
    fn default() -> Self {
        Self {
            harness: AgentBackend::default(),
            agents: AgentsConfig::default(),
            harnesses: HarnessesConfig::default(),
            max_concurrent_workers: None,
            parent_max_decisions: None,
            assess_before_human: default_assess_before_human(),
            agent_language: None,
            linear: LinearConfig::default(),
            claude: ClaudeConfig::default(),
            antigravity: AntigravityConfig::default(),
            codex: CodexConfig::default(),
            grok: GrokConfig::default(),
            storage: StorageConfig::default(),
            review: ReviewConfig::default(),
            ui: UiConfig::default(),
            sandbox: SandboxConfig::default(),
            heartbeat: HeartbeatConfig::default(),
            knowledge: KnowledgeConfig::default(),
            prompts: PromptsConfig::default(),
            skills: SkillsConfig::default(),
            repos: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageConfig {
    #[serde(default = "default_db_path")]
    pub db_path: String,
    #[serde(default = "default_worktree_root")]
    pub worktree_root: String,
    #[serde(default = "default_socket_path")]
    pub socket_path: String,
    #[serde(default = "default_daemon_log_path")]
    pub daemon_log_path: String,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            db_path: default_db_path(),
            worktree_root: default_worktree_root(),
            socket_path: default_socket_path(),
            daemon_log_path: default_daemon_log_path(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoConfig {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default = "default_branch")]
    pub default_branch: String,
    /// Optional Linear workspace name defined under `[linear.workspaces.<name>]`.
    /// When unset, uses the default `[linear]` configuration.
    #[serde(default)]
    pub linear_workspace: Option<String>,
    pub linear_team: String,
    /// Optional Linear label (e.g. "repo:api") to route sub-issues to this repository
    pub linear_label: Option<String>,
    /// Optional per-repository review mode override ("auto" | "github_pr" | "local")
    #[serde(default)]
    pub review_mode: Option<ReviewMode>,
    /// Optional per-repository review owner override ("self" | "team")
    #[serde(default)]
    pub review_owner: Option<ReviewOwner>,
    /// Optional per-repository PR creation mode override ("manual" | "auto_draft" | "auto")
    #[serde(default)]
    pub pr_creation: Option<PrCreationMode>,
    /// Optional per-repository automatic AI review override
    #[serde(default)]
    pub auto_review: Option<bool>,
    /// Optional per-repository default harness override.
    #[serde(default)]
    pub harness: Option<AgentBackend>,
    /// Optional per-repository per-purpose harness overrides (`[repos.harnesses]`).
    #[serde(default)]
    pub harnesses: RepoHarnessesConfig,
    /// Optional per-repository custom prompt overrides (`[repos.prompts]`).
    #[serde(default)]
    pub prompts: PromptsConfig,
    /// Optional per-repository per-role skill overrides (`[repos.skills]`).
    #[serde(default)]
    pub skills: SkillsConfig,
}

impl Default for RepoConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            path: String::new(),
            default_branch: default_branch(),
            linear_workspace: None,
            linear_team: String::new(),
            linear_label: None,
            review_mode: None,
            review_owner: None,
            pr_creation: None,
            auto_review: None,
            harness: None,
            harnesses: RepoHarnessesConfig::default(),
            prompts: PromptsConfig::default(),
            skills: SkillsConfig::default(),
        }
    }
}

impl RepoConfig {
    pub fn effective_review_mode(&self, global: ReviewMode) -> ReviewMode {
        self.review_mode.unwrap_or(global)
    }

    pub fn effective_review_owner(&self, global: ReviewOwner) -> ReviewOwner {
        self.review_owner.unwrap_or(global)
    }

    pub fn effective_pr_creation(&self, global: PrCreationMode) -> PrCreationMode {
        self.pr_creation.unwrap_or(global)
    }

    pub fn effective_auto_review(&self, global: bool) -> bool {
        self.auto_review.unwrap_or(global)
    }

    /// Effective harness for `purpose` in this repository, falling back to `global`.
    pub fn harness_for(&self, purpose: HarnessPurpose, global: &KuraConfig) -> AgentBackend {
        match purpose {
            HarnessPurpose::Heartbeat => global.harness_for(HarnessPurpose::Heartbeat),
            HarnessPurpose::Conflict => self
                .harnesses
                .conflict
                .or(self.harnesses.worker)
                .or(self.harness)
                .unwrap_or_else(|| global.harness_for(HarnessPurpose::Conflict)),
            _ => self
                .harnesses
                .get(purpose)
                .or(self.harness)
                .unwrap_or_else(|| global.harness_for(purpose)),
        }
    }

    pub fn normalized_linear_workspace(&self) -> Option<&str> {
        self.linear_workspace
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn to_repository(&self) -> Repository {
        self.to_repository_with_review_owner(ReviewOwner::default())
    }

    pub fn to_repository_with_review_owner(&self, global_review_owner: ReviewOwner) -> Repository {
        Repository {
            id: RepoId(self.id.clone()),
            name: self.name.clone(),
            local_path: expand_tilde(&self.path).to_string_lossy().to_string(),
            default_branch: self.default_branch.clone(),
            linear_team: self.linear_team.clone(),
            review_owner: self.effective_review_owner(global_review_owner),
        }
    }
}

impl KuraConfig {
    pub fn default_config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("kura")
            .join("config.toml")
    }

    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("Failed to read config file: {}", path.display()))?;
        let cfg: Self = toml::from_str(&raw)
            .with_context(|| format!("Failed to parse TOML config: {}", path.display()))?;
        Ok(cfg)
    }

    /// Maximum number of Sub Workers allowed to run concurrently across all repositories.
    /// Prefers top-level `max_concurrent_workers`, falling back to legacy `[claude].max_concurrent_workers`, then `3`.
    pub fn max_concurrent_workers(&self) -> usize {
        self.max_concurrent_workers
            .or(self.claude.max_concurrent_workers)
            .unwrap_or_else(default_max_workers)
    }

    /// Maximum number of recent `Recorded Decisions` injected into prompts (`0` = unlimited).
    /// Prefers top-level `parent_max_decisions`, falling back to legacy `[claude].parent_max_decisions` (default `20`).
    pub fn parent_max_decisions(&self) -> usize {
        self.parent_max_decisions
            .unwrap_or(self.claude.parent_max_decisions)
    }

    /// Configured UI language, falling back to `"en"` when blank.
    pub fn effective_ui_language(&self) -> &str {
        let trimmed = self.ui.language.trim();
        if trimmed.is_empty() { "en" } else { trimmed }
    }

    /// Effective language for agent prompts: `agent_language` when set and non-blank, otherwise `[ui] language`.
    pub fn effective_agent_language(&self) -> &str {
        self.agent_language
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.effective_ui_language())
    }

    pub fn agent_settings(&self) -> AgentSettings {
        self.agent_settings_for(self.harness)
    }

    /// Explicit harness override configured for `purpose` via `[agents.<role>].harness` or legacy `[harnesses].<role>`.
    pub fn explicit_role_harness(&self, purpose: HarnessPurpose) -> Option<AgentBackend> {
        self.agents
            .get(purpose)
            .harness
            .or_else(|| self.harnesses.get(purpose))
    }

    /// Effective harness for `purpose`.
    /// Checks `[agents.<role>].harness`, then legacy `[harnesses].<role>`.
    /// `Conflict` falls back to `Worker`'s override before top-level `harness`;
    /// all other purposes fall back directly to top-level `harness`.
    pub fn harness_for(&self, purpose: HarnessPurpose) -> AgentBackend {
        match purpose {
            HarnessPurpose::Conflict => self
                .explicit_role_harness(HarnessPurpose::Conflict)
                .or_else(|| self.explicit_role_harness(HarnessPurpose::Worker))
                .unwrap_or(self.harness),
            _ => self.explicit_role_harness(purpose).unwrap_or(self.harness),
        }
    }

    /// True if `backend` is the top-level default harness or is assigned to any role or repository.
    pub fn is_harness_in_use(&self, backend: AgentBackend) -> bool {
        let norm = |b: AgentBackend| match b {
            AgentBackend::Simulated => AgentBackend::ClaudeCode,
            other => other,
        };
        let normalized = norm(backend);
        norm(self.harness) == normalized
            || HarnessPurpose::ALL
                .into_iter()
                .any(|p| norm(self.harness_for(p)) == normalized)
            || self.repos.iter().any(|r| {
                r.harness.is_some_and(|h| norm(h) == normalized)
                    || [
                        r.harnesses.parent,
                        r.harnesses.planner,
                        r.harnesses.worker,
                        r.harnesses.review,
                        r.harnesses.conflict,
                        r.harnesses.pr_draft,
                    ]
                    .into_iter()
                    .flatten()
                    .any(|h| norm(h) == normalized)
            })
    }

    /// CLI permission/sandbox mode string for `backend`.
    pub fn permission_mode_for(&self, backend: AgentBackend) -> &str {
        match backend {
            AgentBackend::Antigravity => &self.antigravity.mode,
            AgentBackend::Codex => &self.codex.sandbox,
            AgentBackend::GrokBuild => &self.grok.permission_mode,
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude.permission_mode,
        }
    }

    fn legacy_parent_model(&self, backend: AgentBackend) -> &str {
        match backend {
            AgentBackend::Antigravity => &self.antigravity.parent_model,
            AgentBackend::Codex => &self.codex.parent_model,
            AgentBackend::GrokBuild => &self.grok.parent_model,
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude.parent_model,
        }
    }

    fn legacy_worker_model(&self, backend: AgentBackend) -> &str {
        match backend {
            AgentBackend::Antigravity => &self.antigravity.worker_model,
            AgentBackend::Codex => &self.codex.worker_model,
            AgentBackend::GrokBuild => &self.grok.worker_model,
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude.worker_model,
        }
    }

    fn legacy_optional_model(
        &self,
        backend: AgentBackend,
        purpose: HarnessPurpose,
    ) -> &Option<String> {
        match (backend, purpose) {
            (AgentBackend::Antigravity, HarnessPurpose::Planner) => &self.antigravity.planner_model,
            (AgentBackend::Antigravity, HarnessPurpose::Review) => &self.antigravity.review_model,
            (AgentBackend::Antigravity, HarnessPurpose::Conflict) => {
                &self.antigravity.conflict_model
            }
            (AgentBackend::Antigravity, HarnessPurpose::PrDraft) => {
                &self.antigravity.pr_draft_model
            }
            (AgentBackend::Codex, HarnessPurpose::Planner) => &self.codex.planner_model,
            (AgentBackend::Codex, HarnessPurpose::Review) => &self.codex.review_model,
            (AgentBackend::Codex, HarnessPurpose::Conflict) => &self.codex.conflict_model,
            (AgentBackend::Codex, HarnessPurpose::PrDraft) => &self.codex.pr_draft_model,
            (AgentBackend::GrokBuild, HarnessPurpose::Planner) => &self.grok.planner_model,
            (AgentBackend::GrokBuild, HarnessPurpose::Review) => &self.grok.review_model,
            (AgentBackend::GrokBuild, HarnessPurpose::Conflict) => &self.grok.conflict_model,
            (AgentBackend::GrokBuild, HarnessPurpose::PrDraft) => &self.grok.pr_draft_model,
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Planner) => {
                &self.claude.planner_model
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Review) => {
                &self.claude.review_model
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Conflict) => {
                &self.claude.conflict_model
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::PrDraft) => {
                &self.claude.pr_draft_model
            }
            _ => &None,
        }
    }

    fn legacy_effort(&self, backend: AgentBackend, purpose: HarnessPurpose) -> &Option<String> {
        match (backend, purpose) {
            (AgentBackend::Antigravity, HarnessPurpose::Parent) => &self.antigravity.parent_effort,
            (AgentBackend::Antigravity, HarnessPurpose::Planner) => {
                &self.antigravity.planner_effort
            }
            (AgentBackend::Antigravity, HarnessPurpose::Worker) => &self.antigravity.worker_effort,
            (AgentBackend::Antigravity, HarnessPurpose::Review) => &self.antigravity.review_effort,
            (AgentBackend::Antigravity, HarnessPurpose::Conflict) => {
                &self.antigravity.conflict_effort
            }
            (AgentBackend::Antigravity, HarnessPurpose::PrDraft) => {
                &self.antigravity.pr_draft_effort
            }
            (AgentBackend::Codex, HarnessPurpose::Parent) => &self.codex.parent_effort,
            (AgentBackend::Codex, HarnessPurpose::Planner) => &self.codex.planner_effort,
            (AgentBackend::Codex, HarnessPurpose::Worker) => &self.codex.worker_effort,
            (AgentBackend::Codex, HarnessPurpose::Review) => &self.codex.review_effort,
            (AgentBackend::Codex, HarnessPurpose::Conflict) => &self.codex.conflict_effort,
            (AgentBackend::Codex, HarnessPurpose::PrDraft) => &self.codex.pr_draft_effort,
            (AgentBackend::GrokBuild, HarnessPurpose::Parent) => &self.grok.parent_effort,
            (AgentBackend::GrokBuild, HarnessPurpose::Planner) => &self.grok.planner_effort,
            (AgentBackend::GrokBuild, HarnessPurpose::Worker) => &self.grok.worker_effort,
            (AgentBackend::GrokBuild, HarnessPurpose::Review) => &self.grok.review_effort,
            (AgentBackend::GrokBuild, HarnessPurpose::Conflict) => &self.grok.conflict_effort,
            (AgentBackend::GrokBuild, HarnessPurpose::PrDraft) => &self.grok.pr_draft_effort,
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Parent) => {
                &self.claude.parent_effort
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Planner) => {
                &self.claude.planner_effort
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Worker) => {
                &self.claude.worker_effort
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Review) => {
                &self.claude.review_effort
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Conflict) => {
                &self.claude.conflict_effort
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::PrDraft) => {
                &self.claude.pr_draft_effort
            }
            (_, HarnessPurpose::Heartbeat) => &self.heartbeat.effort,
        }
    }

    /// True if `purpose` has an explicit model override (either in `[agents.<role>].model` or in the
    /// legacy table for `backend`).
    pub fn has_explicit_role_model(&self, purpose: HarnessPurpose, backend: AgentBackend) -> bool {
        let non_empty = |opt: &Option<String>| opt.as_deref().is_some_and(|s| !s.trim().is_empty());
        if non_empty(&self.agents.get(purpose).model) {
            return true;
        }
        match purpose {
            HarnessPurpose::Parent => {
                self.legacy_parent_model(backend) != default_parent_model_for(backend)
            }
            HarnessPurpose::Worker => {
                self.legacy_worker_model(backend) != default_worker_model_for(backend)
            }
            HarnessPurpose::Heartbeat => non_empty(&self.heartbeat.model),
            _ => non_empty(self.legacy_optional_model(backend, purpose)),
        }
    }

    /// Explicit model override for `purpose` (preferring `[agents.<role>].model`, then customized legacy field).
    pub fn explicit_role_model(&self, purpose: HarnessPurpose) -> Option<String> {
        let trim_non_empty = |opt: &Option<String>| {
            opt.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        if let Some(m) = trim_non_empty(&self.agents.get(purpose).model) {
            return Some(m);
        }
        let backend = self.harness_for(purpose);
        match purpose {
            HarnessPurpose::Parent => {
                let raw = self.legacy_parent_model(backend);
                (raw != default_parent_model_for(backend)).then(|| raw.to_string())
            }
            HarnessPurpose::Worker => {
                let raw = self.legacy_worker_model(backend);
                (raw != default_worker_model_for(backend)).then(|| raw.to_string())
            }
            HarnessPurpose::Heartbeat => trim_non_empty(&self.heartbeat.model),
            _ => trim_non_empty(self.legacy_optional_model(backend, purpose)),
        }
    }

    /// Explicit effort override for `purpose` (preferring `[agents.<role>].effort`, then customized legacy field).
    pub fn explicit_role_effort(&self, purpose: HarnessPurpose) -> Option<String> {
        if let Some(e) = normalize_effort(&self.agents.get(purpose).effort) {
            return Some(e);
        }
        let backend = self.harness_for(purpose);
        match purpose {
            HarnessPurpose::Parent => {
                if self.agents.parent.effort.is_some() {
                    return None;
                }
                let raw = self.legacy_effort(backend, HarnessPurpose::Parent);
                let default_eff = default_parent_effort_for(backend);
                if raw.as_deref() == default_eff {
                    None
                } else {
                    normalize_effort(raw)
                }
            }
            HarnessPurpose::Heartbeat => normalize_effort(&self.heartbeat.effort),
            _ => normalize_effort(self.legacy_effort(backend, purpose)),
        }
    }

    /// Clear any legacy per-harness or `[heartbeat]` model override for `purpose` on `backend`,
    /// resetting it back to its built-in default so `[agents.<role>].model` is the single source of truth.
    pub fn clear_legacy_role_model(&mut self, purpose: HarnessPurpose, backend: AgentBackend) {
        match (backend, purpose) {
            (_, HarnessPurpose::Heartbeat) => self.heartbeat.model = None,
            (AgentBackend::Antigravity, HarnessPurpose::Parent) => {
                self.antigravity.parent_model = default_antigravity_parent_model();
            }
            (AgentBackend::Antigravity, HarnessPurpose::Worker) => {
                self.antigravity.worker_model = default_antigravity_worker_model();
            }
            (AgentBackend::Antigravity, HarnessPurpose::Planner) => {
                self.antigravity.planner_model = None;
            }
            (AgentBackend::Antigravity, HarnessPurpose::Review) => {
                self.antigravity.review_model = None;
            }
            (AgentBackend::Antigravity, HarnessPurpose::Conflict) => {
                self.antigravity.conflict_model = None;
            }
            (AgentBackend::Antigravity, HarnessPurpose::PrDraft) => {
                self.antigravity.pr_draft_model = None;
            }
            (AgentBackend::Codex, HarnessPurpose::Parent) => {
                self.codex.parent_model = default_codex_parent_model();
            }
            (AgentBackend::Codex, HarnessPurpose::Worker) => {
                self.codex.worker_model = default_codex_worker_model();
            }
            (AgentBackend::Codex, HarnessPurpose::Planner) => self.codex.planner_model = None,
            (AgentBackend::Codex, HarnessPurpose::Review) => self.codex.review_model = None,
            (AgentBackend::Codex, HarnessPurpose::Conflict) => self.codex.conflict_model = None,
            (AgentBackend::Codex, HarnessPurpose::PrDraft) => self.codex.pr_draft_model = None,
            (AgentBackend::GrokBuild, HarnessPurpose::Parent) => {
                self.grok.parent_model = default_grok_parent_model();
            }
            (AgentBackend::GrokBuild, HarnessPurpose::Worker) => {
                self.grok.worker_model = default_grok_worker_model();
            }
            (AgentBackend::GrokBuild, HarnessPurpose::Planner) => self.grok.planner_model = None,
            (AgentBackend::GrokBuild, HarnessPurpose::Review) => self.grok.review_model = None,
            (AgentBackend::GrokBuild, HarnessPurpose::Conflict) => self.grok.conflict_model = None,
            (AgentBackend::GrokBuild, HarnessPurpose::PrDraft) => self.grok.pr_draft_model = None,
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Parent) => {
                self.claude.parent_model = default_parent_model();
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Worker) => {
                self.claude.worker_model = default_worker_model();
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Planner) => {
                self.claude.planner_model = None;
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Review) => {
                self.claude.review_model = None;
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Conflict) => {
                self.claude.conflict_model = None;
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::PrDraft) => {
                self.claude.pr_draft_model = None;
            }
        }
    }

    /// Clear any legacy per-harness or `[heartbeat]` effort override for `purpose` on `backend`,
    /// resetting it back to its built-in default so `[agents.<role>].effort` is the single source of truth.
    pub fn clear_legacy_role_effort(&mut self, purpose: HarnessPurpose, backend: AgentBackend) {
        match (backend, purpose) {
            (_, HarnessPurpose::Heartbeat) => self.heartbeat.effort = None,
            (AgentBackend::Antigravity, HarnessPurpose::Parent) => {
                self.antigravity.parent_effort = None;
            }
            (AgentBackend::Antigravity, HarnessPurpose::Planner) => {
                self.antigravity.planner_effort = None;
            }
            (AgentBackend::Antigravity, HarnessPurpose::Worker) => {
                self.antigravity.worker_effort = None;
            }
            (AgentBackend::Antigravity, HarnessPurpose::Review) => {
                self.antigravity.review_effort = None;
            }
            (AgentBackend::Antigravity, HarnessPurpose::Conflict) => {
                self.antigravity.conflict_effort = None;
            }
            (AgentBackend::Antigravity, HarnessPurpose::PrDraft) => {
                self.antigravity.pr_draft_effort = None;
            }
            (AgentBackend::Codex, HarnessPurpose::Parent) => self.codex.parent_effort = None,
            (AgentBackend::Codex, HarnessPurpose::Planner) => self.codex.planner_effort = None,
            (AgentBackend::Codex, HarnessPurpose::Worker) => self.codex.worker_effort = None,
            (AgentBackend::Codex, HarnessPurpose::Review) => self.codex.review_effort = None,
            (AgentBackend::Codex, HarnessPurpose::Conflict) => self.codex.conflict_effort = None,
            (AgentBackend::Codex, HarnessPurpose::PrDraft) => self.codex.pr_draft_effort = None,
            (AgentBackend::GrokBuild, HarnessPurpose::Parent) => self.grok.parent_effort = None,
            (AgentBackend::GrokBuild, HarnessPurpose::Planner) => self.grok.planner_effort = None,
            (AgentBackend::GrokBuild, HarnessPurpose::Worker) => self.grok.worker_effort = None,
            (AgentBackend::GrokBuild, HarnessPurpose::Review) => self.grok.review_effort = None,
            (AgentBackend::GrokBuild, HarnessPurpose::Conflict) => self.grok.conflict_effort = None,
            (AgentBackend::GrokBuild, HarnessPurpose::PrDraft) => self.grok.pr_draft_effort = None,
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Parent) => {
                self.claude.parent_effort = default_parent_effort();
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Planner) => {
                self.claude.planner_effort = None;
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Worker) => {
                self.claude.worker_effort = None;
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Review) => {
                self.claude.review_effort = None;
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::Conflict) => {
                self.claude.conflict_effort = None;
            }
            (AgentBackend::ClaudeCode | AgentBackend::Simulated, HarnessPurpose::PrDraft) => {
                self.claude.pr_draft_effort = None;
            }
        }
    }

    fn resolve_role_model(&self, purpose: HarnessPurpose, backend: AgentBackend) -> String {
        let trim_non_empty = |opt: &Option<String>| {
            opt.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };

        if let Some(m) = trim_non_empty(&self.agents.get(purpose).model) {
            return m;
        }

        match purpose {
            HarnessPurpose::Parent => self.legacy_parent_model(backend).to_string(),
            HarnessPurpose::Worker => self.legacy_worker_model(backend).to_string(),
            HarnessPurpose::Planner | HarnessPurpose::Review | HarnessPurpose::Conflict => {
                if let Some(m) = trim_non_empty(self.legacy_optional_model(backend, purpose)) {
                    return m;
                }
                if self.harness_for(HarnessPurpose::Worker) == backend
                    && let Some(m) = trim_non_empty(&self.agents.worker.model)
                {
                    return m;
                }
                self.legacy_worker_model(backend).to_string()
            }
            HarnessPurpose::PrDraft => {
                if let Some(m) = trim_non_empty(self.legacy_optional_model(backend, purpose)) {
                    return m;
                }
                if self.harness_for(HarnessPurpose::Parent) == backend
                    && let Some(m) = trim_non_empty(&self.agents.parent.model)
                {
                    return m;
                }
                self.legacy_parent_model(backend).to_string()
            }
            HarnessPurpose::Heartbeat => {
                if let Some(m) = trim_non_empty(&self.heartbeat.model) {
                    return m;
                }
                if self.harness_for(HarnessPurpose::Parent) == backend
                    && let Some(m) = trim_non_empty(&self.agents.parent.model)
                {
                    return m;
                }
                self.legacy_parent_model(backend).to_string()
            }
        }
    }

    fn resolve_role_effort(
        &self,
        purpose: HarnessPurpose,
        backend: AgentBackend,
    ) -> Option<String> {
        if let Some(e) = normalize_effort(&self.agents.get(purpose).effort) {
            return Some(e);
        }

        match purpose {
            HarnessPurpose::Parent => {
                if self.agents.parent.effort.is_some() {
                    return None;
                }
                normalize_effort(self.legacy_effort(backend, HarnessPurpose::Parent))
            }
            HarnessPurpose::Worker => {
                normalize_effort(self.legacy_effort(backend, HarnessPurpose::Worker))
            }
            HarnessPurpose::Planner | HarnessPurpose::Review => {
                if let Some(e) = normalize_effort(self.legacy_effort(backend, purpose)) {
                    return Some(e);
                }
                if self.harness_for(HarnessPurpose::Worker) == backend
                    && let Some(e) = normalize_effort(&self.agents.worker.effort)
                {
                    return Some(e);
                }
                normalize_effort(self.legacy_effort(backend, HarnessPurpose::Worker))
            }
            HarnessPurpose::Conflict => {
                normalize_effort(self.legacy_effort(backend, HarnessPurpose::Conflict))
                    .or_else(|| Some("low".to_string()))
            }
            HarnessPurpose::PrDraft => {
                if let Some(e) =
                    normalize_effort(self.legacy_effort(backend, HarnessPurpose::PrDraft))
                {
                    return Some(e);
                }
                if self.harness_for(HarnessPurpose::Parent) == backend {
                    return self.resolve_role_effort(HarnessPurpose::Parent, backend);
                }
                normalize_effort(self.legacy_effort(backend, HarnessPurpose::Parent))
            }
            HarnessPurpose::Heartbeat => {
                if let Some(e) = normalize_effort(&self.heartbeat.effort) {
                    return Some(e);
                }
                if self.harness_for(HarnessPurpose::Parent) == backend {
                    return self.resolve_role_effort(HarnessPurpose::Parent, backend);
                }
                normalize_effort(self.legacy_effort(backend, HarnessPurpose::Parent))
            }
        }
    }

    /// Resolve effective `(backend, model, effort, permission_mode)` for `purpose`.
    /// Prefers `[agents.<role>]`, then legacy `[harnesses]` / `[<backend>]` / `[heartbeat]`,
    /// then role inheritance (only across matching backends) and built-in defaults.
    pub fn resolved_role(&self, purpose: HarnessPurpose) -> ResolvedRoleSettings {
        let backend = self.harness_for(purpose);
        let normalized_backend = match backend {
            AgentBackend::Simulated => AgentBackend::ClaudeCode,
            other => other,
        };
        let permission_mode = self.permission_mode_for(normalized_backend).to_string();
        let model = self.resolve_role_model(purpose, normalized_backend);
        let effort = self.resolve_role_effort(purpose, normalized_backend);
        ResolvedRoleSettings {
            backend: normalized_backend,
            model,
            effort,
            permission_mode,
        }
    }

    /// Resolve effective `(backend, model, effort, permission_mode)` for `purpose` in `repo_id`.
    /// When the repository overrides the harness to a different CLI than the global role harness,
    /// avoids leaking a global role model/effort meant for a different CLI.
    pub fn resolved_role_for_repo(
        &self,
        repo_id: &RepoId,
        purpose: HarnessPurpose,
    ) -> ResolvedRoleSettings {
        let repo_backend = self.harness_for_repo(repo_id, purpose);
        let global_backend = self.harness_for(purpose);
        if repo_backend == global_backend {
            return self.resolved_role(purpose);
        }
        let s = self.agent_settings_for(repo_backend);
        let (model, effort) = match purpose {
            HarnessPurpose::Parent | HarnessPurpose::Heartbeat => (s.parent_model, s.parent_effort),
            HarnessPurpose::Planner => (s.planner_model, s.planner_effort),
            HarnessPurpose::Worker => (s.worker_model, s.worker_effort),
            HarnessPurpose::Review => (s.review_model, s.review_effort),
            HarnessPurpose::Conflict => (s.conflict_model, s.conflict_effort),
            HarnessPurpose::PrDraft => (s.pr_draft_model, s.pr_draft_effort),
        };
        ResolvedRoleSettings {
            backend: s.backend,
            model,
            effort,
            permission_mode: s.permission_mode,
        }
    }

    /// Launch settings for the harness resolved for `purpose`, with `[agents.<role>]` applied.
    pub fn agent_settings_for_purpose(&self, purpose: HarnessPurpose) -> AgentSettings {
        let resolved = self.resolved_role(purpose);
        let mut settings = self.agent_settings_for(resolved.backend);
        match purpose {
            HarnessPurpose::Parent => {
                settings.parent_model = resolved.model;
                settings.parent_effort = resolved.effort;
            }
            HarnessPurpose::Planner => {
                settings.planner_model = resolved.model;
                settings.planner_effort = resolved.effort;
            }
            HarnessPurpose::Worker => {
                settings.worker_model = resolved.model;
                settings.worker_effort = resolved.effort;
            }
            HarnessPurpose::Review => {
                settings.review_model = resolved.model;
                settings.review_effort = resolved.effort;
            }
            HarnessPurpose::Conflict => {
                settings.conflict_model = resolved.model;
                settings.conflict_effort = resolved.effort;
            }
            HarnessPurpose::PrDraft => {
                settings.pr_draft_model = resolved.model;
                settings.pr_draft_effort = resolved.effort;
            }
            HarnessPurpose::Heartbeat => {
                settings.parent_model = resolved.model;
                settings.parent_effort = resolved.effort;
            }
        }
        settings
    }

    /// Effective harness for `purpose` in `repo_id`.
    /// `Heartbeat` always uses the global Supervisor harness.
    pub fn harness_for_repo(&self, repo_id: &RepoId, purpose: HarnessPurpose) -> AgentBackend {
        if purpose == HarnessPurpose::Heartbeat {
            return self.harness_for(HarnessPurpose::Heartbeat);
        }
        let Some(repo) = self.repos.iter().find(|r| r.id == repo_id.0) else {
            return self.harness_for(purpose);
        };
        repo.harness_for(purpose, self)
    }

    /// Launch settings for the harness resolved for `repo_id` and `purpose`.
    pub fn agent_settings_for_repo_purpose(
        &self,
        repo_id: &RepoId,
        purpose: HarnessPurpose,
    ) -> AgentSettings {
        let resolved = self.resolved_role_for_repo(repo_id, purpose);
        let mut settings = self.agent_settings_for(resolved.backend);
        match purpose {
            HarnessPurpose::Parent | HarnessPurpose::Heartbeat => {
                settings.parent_model = resolved.model;
                settings.parent_effort = resolved.effort;
            }
            HarnessPurpose::Planner => {
                settings.planner_model = resolved.model;
                settings.planner_effort = resolved.effort;
            }
            HarnessPurpose::Worker => {
                settings.worker_model = resolved.model;
                settings.worker_effort = resolved.effort;
            }
            HarnessPurpose::Review => {
                settings.review_model = resolved.model;
                settings.review_effort = resolved.effort;
            }
            HarnessPurpose::Conflict => {
                settings.conflict_model = resolved.model;
                settings.conflict_effort = resolved.effort;
            }
            HarnessPurpose::PrDraft => {
                settings.pr_draft_model = resolved.model;
                settings.pr_draft_effort = resolved.effort;
            }
        }
        settings
    }

    pub fn agent_settings_for(&self, harness: AgentBackend) -> AgentSettings {
        fn resolve_model(override_model: &Option<String>, fallback: &str) -> String {
            override_model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| fallback.to_string())
        }

        #[allow(clippy::too_many_arguments)]
        fn build_settings(
            backend: AgentBackend,
            parent_model: &str,
            planner_model: &Option<String>,
            worker_model: &str,
            review_model: &Option<String>,
            conflict_model: &Option<String>,
            pr_draft_model: &Option<String>,
            parent_effort: &Option<String>,
            planner_effort: &Option<String>,
            worker_effort: &Option<String>,
            review_effort: &Option<String>,
            conflict_effort: &Option<String>,
            pr_draft_effort: &Option<String>,
            permission_mode: &str,
        ) -> AgentSettings {
            let resolved_parent_effort = normalize_effort(parent_effort);
            let resolved_worker_effort = normalize_effort(worker_effort);
            let resolved_planner_effort =
                normalize_effort(planner_effort).or_else(|| resolved_worker_effort.clone());
            let resolved_review_effort =
                normalize_effort(review_effort).or_else(|| resolved_worker_effort.clone());
            let resolved_conflict_effort =
                normalize_effort(conflict_effort).or_else(|| Some("low".to_string()));
            let resolved_pr_draft_effort =
                normalize_effort(pr_draft_effort).or_else(|| resolved_parent_effort.clone());
            AgentSettings {
                backend,
                parent_model: parent_model.to_string(),
                planner_model: resolve_model(planner_model, worker_model),
                worker_model: worker_model.to_string(),
                review_model: resolve_model(review_model, worker_model),
                conflict_model: resolve_model(conflict_model, worker_model),
                pr_draft_model: resolve_model(pr_draft_model, parent_model),
                parent_effort: resolved_parent_effort,
                planner_effort: resolved_planner_effort,
                worker_effort: resolved_worker_effort,
                review_effort: resolved_review_effort,
                conflict_effort: resolved_conflict_effort,
                pr_draft_effort: resolved_pr_draft_effort,
                permission_mode: permission_mode.to_string(),
            }
        }

        match harness {
            AgentBackend::Antigravity => build_settings(
                AgentBackend::Antigravity,
                &self.antigravity.parent_model,
                &self.antigravity.planner_model,
                &self.antigravity.worker_model,
                &self.antigravity.review_model,
                &self.antigravity.conflict_model,
                &self.antigravity.pr_draft_model,
                &self.antigravity.parent_effort,
                &self.antigravity.planner_effort,
                &self.antigravity.worker_effort,
                &self.antigravity.review_effort,
                &self.antigravity.conflict_effort,
                &self.antigravity.pr_draft_effort,
                &self.antigravity.mode,
            ),
            AgentBackend::Codex => build_settings(
                AgentBackend::Codex,
                &self.codex.parent_model,
                &self.codex.planner_model,
                &self.codex.worker_model,
                &self.codex.review_model,
                &self.codex.conflict_model,
                &self.codex.pr_draft_model,
                &self.codex.parent_effort,
                &self.codex.planner_effort,
                &self.codex.worker_effort,
                &self.codex.review_effort,
                &self.codex.conflict_effort,
                &self.codex.pr_draft_effort,
                &self.codex.sandbox,
            ),
            AgentBackend::GrokBuild => build_settings(
                AgentBackend::GrokBuild,
                &self.grok.parent_model,
                &self.grok.planner_model,
                &self.grok.worker_model,
                &self.grok.review_model,
                &self.grok.conflict_model,
                &self.grok.pr_draft_model,
                &self.grok.parent_effort,
                &self.grok.planner_effort,
                &self.grok.worker_effort,
                &self.grok.review_effort,
                &self.grok.conflict_effort,
                &self.grok.pr_draft_effort,
                &self.grok.permission_mode,
            ),
            AgentBackend::ClaudeCode | AgentBackend::Simulated => build_settings(
                AgentBackend::ClaudeCode,
                &self.claude.parent_model,
                &self.claude.planner_model,
                &self.claude.worker_model,
                &self.claude.review_model,
                &self.claude.conflict_model,
                &self.claude.pr_draft_model,
                &self.claude.parent_effort,
                &self.claude.planner_effort,
                &self.claude.worker_effort,
                &self.claude.review_effort,
                &self.claude.conflict_effort,
                &self.claude.pr_draft_effort,
                &self.claude.permission_mode,
            ),
        }
    }

    pub fn worker_defaults(&self) -> Vec<HarnessWorkerDefaults> {
        let worker_role = self.resolved_role(HarnessPurpose::Worker);
        AgentBackend::LIVE_HARNESSES
            .into_iter()
            .map(|harness| {
                if harness == worker_role.backend {
                    HarnessWorkerDefaults {
                        harness,
                        model: worker_role.model.clone(),
                        effort: worker_role.effort.clone(),
                    }
                } else {
                    let s = self.agent_settings_for(harness);
                    HarnessWorkerDefaults {
                        harness,
                        model: s.worker_model,
                        effort: s.worker_effort,
                    }
                }
            })
            .collect()
    }

    /// `[sandbox]` with the current harness's effective `sandbox_profile` (normalized, with
    /// fallback to `[sandbox].profile` and `~/` expansion).
    pub fn harness_sandbox(&self) -> SandboxConfig {
        self.harness_sandbox_for(self.harness)
    }

    /// Resolves the effective sandbox profile for `harness`:
    /// uses the harness-specific `sandbox_profile` when non-blank, otherwise falls back to
    /// `[sandbox].profile`. Trims whitespace, treats blank values as `None`, and expands `~/`
    /// for path-like profiles while keeping simple profile names unchanged.
    pub fn effective_sandbox_profile_for(&self, harness: AgentBackend) -> Option<String> {
        let harness_profile = match harness {
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude.sandbox_profile,
            AgentBackend::Antigravity => &self.antigravity.sandbox_profile,
            AgentBackend::Codex => &self.codex.sandbox_profile,
            AgentBackend::GrokBuild => &self.grok.sandbox_profile,
        };
        normalize_sandbox_profile(harness_profile.as_deref())
            .or_else(|| normalize_sandbox_profile(self.sandbox.profile.as_deref()))
    }

    /// `[sandbox]` with `harness`'s effective `sandbox_profile` (normalized, with fallback to
    /// `[sandbox].profile` and `~/` expansion).
    pub fn harness_sandbox_for(&self, harness: AgentBackend) -> SandboxConfig {
        let mut sandbox = self.sandbox.clone();
        sandbox.profile = self.effective_sandbox_profile_for(harness);
        sandbox
    }

    pub fn db_path(&self) -> PathBuf {
        expand_tilde(&self.storage.db_path)
    }

    pub fn worktree_root(&self) -> PathBuf {
        expand_tilde(&self.storage.worktree_root)
    }

    pub fn socket_path(&self) -> PathBuf {
        expand_tilde(&self.storage.socket_path)
    }

    pub fn default_socket_path() -> PathBuf {
        expand_tilde(&default_socket_path())
    }

    pub fn daemon_log_path(&self) -> PathBuf {
        expand_tilde(&self.storage.daemon_log_path)
    }

    pub fn knowledge_dir(&self) -> PathBuf {
        self.knowledge.resolved_dir()
    }

    /// Resolve effective custom prompt instructions for `role` and `repo_id`.
    /// Repository-level `[repos.prompts]` overrides global `[prompts]` independently per role.
    pub fn resolve_custom_prompt(
        &self,
        repo_id: &RepoId,
        role: PromptRole,
        config_dir: Option<&Path>,
    ) -> Result<Option<String>> {
        if let Some(repo) = self.repos.iter().find(|r| r.id == repo_id.0)
            && repo.prompts.has_override_for(role)
        {
            let repo_dir = expand_tilde(&repo.path);
            return repo.prompts.resolve_role(role, &repo_dir);
        }

        let default_config_path;
        let global_base_dir = match config_dir {
            Some(dir) => dir,
            None => {
                default_config_path = Self::default_config_path();
                default_config_path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."))
            }
        };
        self.prompts.resolve_role(role, global_base_dir)
    }

    pub fn review_owner_for_repo(&self, repo_id: &RepoId) -> ReviewOwner {
        self.repos
            .iter()
            .find(|r| r.id == repo_id.0)
            .map(|r| r.effective_review_owner(self.review.owner))
            .unwrap_or(self.review.owner)
    }

    /// Effective PR creation mode for `repo_id`, falling back to global `[review].pr_creation`.
    pub fn effective_pr_creation(&self, repo_id: &RepoId) -> PrCreationMode {
        self.repos
            .iter()
            .find(|r| r.id == repo_id.0)
            .map(|r| r.effective_pr_creation(self.review.pr_creation))
            .unwrap_or(self.review.pr_creation)
    }

    /// Effective automatic AI review toggle for `repo_id`, falling back to global `[review].auto_review`.
    pub fn effective_auto_review(&self, repo_id: &RepoId) -> bool {
        self.repos
            .iter()
            .find(|r| r.id == repo_id.0)
            .map(|r| r.effective_auto_review(self.review.auto_review))
            .unwrap_or(self.review.auto_review)
    }

    /// Resolve the effective skill name for `purpose` in `repo_id`.
    ///
    /// Precedence:
    /// - Repository `[repos.skills].<role>` overrides global `[skills].<role>` independently per role
    ///   (an explicit empty string `""` disables inheritance).
    /// - `Planner` falls back to `Parent` within the same scope (`repo.skills.planner` ->
    ///   `repo.skills.parent` -> `global.skills.planner` -> `global.skills.parent`).
    /// - `Heartbeat` is global Supervisor-only and always returns `None`.
    pub fn resolve_skill(&self, repo_id: &RepoId, purpose: HarnessPurpose) -> Option<String> {
        if purpose == HarnessPurpose::Heartbeat {
            return None;
        }
        let repo_skills = self
            .repos
            .iter()
            .find(|r| r.id == repo_id.0)
            .map(|r| &r.skills);

        match purpose {
            HarnessPurpose::Planner => {
                if let Some(skills) = repo_skills {
                    if let Some(raw) = skills.planner.as_deref() {
                        return normalize_skill_name(raw);
                    }
                    if let Some(raw) = skills.parent.as_deref() {
                        return normalize_skill_name(raw);
                    }
                }
                if let Some(raw) = self.skills.planner.as_deref() {
                    return normalize_skill_name(raw);
                }
                self.skills.parent.as_deref().and_then(normalize_skill_name)
            }
            _ => {
                if let Some(raw) = repo_skills.and_then(|s| s.get(purpose)) {
                    return normalize_skill_name(raw);
                }
                self.skills.get(purpose).and_then(normalize_skill_name)
            }
        }
    }

    /// Returns all effective per-role skills resolved for `repo_id` (excluding `Heartbeat`).
    pub fn effective_repo_skills(&self, repo_id: &RepoId) -> Vec<(HarnessPurpose, String)> {
        const REPO_ROLES: [HarnessPurpose; 6] = [
            HarnessPurpose::Parent,
            HarnessPurpose::Planner,
            HarnessPurpose::Worker,
            HarnessPurpose::Review,
            HarnessPurpose::Conflict,
            HarnessPurpose::PrDraft,
        ];
        REPO_ROLES
            .into_iter()
            .filter_map(|purpose| self.resolve_skill(repo_id, purpose).map(|s| (purpose, s)))
            .collect()
    }

    pub fn repositories(&self) -> Vec<Repository> {
        let global = self.review.owner;
        self.repos
            .iter()
            .map(|r| r.to_repository_with_review_owner(global))
            .collect()
    }

    /// Return config field names whose changes require restarting the running daemon to take effect.
    pub fn restart_required_changes(&self, new_config: &KuraConfig) -> Vec<&'static str> {
        let mut restart_notes = Vec::new();
        if self.storage.db_path != new_config.storage.db_path {
            restart_notes.push("storage.db_path");
        }
        if self.storage.socket_path != new_config.storage.socket_path {
            restart_notes.push("storage.socket_path");
        }
        if self.storage.daemon_log_path != new_config.storage.daemon_log_path {
            restart_notes.push("storage.daemon_log_path");
        }
        restart_notes
    }

    /// Save this config to `path`, preserving existing comments and formatting where possible.
    /// Validates that the rendered TOML round-trips cleanly before atomically replacing `path`.
    pub fn save_preserving_comments(&self, path: &Path) -> Result<()> {
        let existing_raw = if path.exists() {
            fs::read_to_string(path)
                .with_context(|| format!("Failed to read config file: {}", path.display()))?
        } else {
            String::new()
        };

        let existing_cfg = toml::from_str::<KuraConfig>(&existing_raw).ok();
        let mut doc = existing_raw
            .parse::<toml_edit::DocumentMut>()
            .with_context(|| format!("Failed to parse TOML config: {}", path.display()))?;

        self.apply_to_toml_doc(&mut doc, existing_cfg.as_ref());

        let rendered = doc.to_string();
        toml::from_str::<KuraConfig>(&rendered)
            .context("Internal error: generated config TOML failed validation")?;

        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let tmp_name = format!(
            ".{}.tmp.{}.{}",
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("config.toml"),
            std::process::id(),
            nonce
        );
        let tmp_path = path.with_file_name(tmp_name);
        // The config may hold `api_key`, so keep the original mode (0600 for new files).
        let original_permissions = fs::metadata(path).ok().map(|m| m.permissions());
        if let Err(e) = write_private_file(&tmp_path, rendered.as_bytes(), original_permissions) {
            let _ = fs::remove_file(&tmp_path);
            return Err(e).with_context(|| {
                format!("Failed to write temporary config: {}", tmp_path.display())
            });
        }
        if let Err(e) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(e)
                .with_context(|| format!("Failed to replace config file: {}", path.display()));
        }
        Ok(())
    }

    fn apply_to_toml_doc(
        &self,
        doc: &mut toml_edit::DocumentMut,
        existing_cfg: Option<&KuraConfig>,
    ) {
        use toml_edit::{Array, ArrayOfTables, Item, Table, value};

        fn ensure_table<'a>(doc: &'a mut toml_edit::DocumentMut, name: &str) -> &'a mut Table {
            if !doc.contains_key(name) || !doc[name].is_table() {
                doc[name] = Item::Table(Table::new());
            }
            doc[name].as_table_mut().expect("table inserted")
        }

        fn set_opt_string(table: &mut Table, key: &str, val: &Option<String>) {
            match val.as_deref() {
                Some(s) => {
                    table[key] = value(s);
                }
                None => {
                    table.remove(key);
                }
            }
        }

        fn set_opt_harness(table: &mut Table, key: &str, val: Option<AgentBackend>) {
            match val {
                Some(b) => {
                    table[key] = value(b.label());
                }
                None => {
                    table.remove(key);
                }
            }
        }

        fn set_string_vec(table: &mut Table, key: &str, vals: &[String], remove_if_empty: bool) {
            if vals.is_empty() && remove_if_empty {
                table.remove(key);
                return;
            }
            let mut arr = Array::new();
            for item in vals {
                arr.push(item.as_str());
            }
            table[key] = value(arr);
        }

        // Top-level keys
        let harness_changed = existing_cfg.is_none_or(|c| c.harness != self.harness);
        if doc.contains_key("harness") || harness_changed || self.harness != AgentBackend::default()
        {
            doc["harness"] = value(self.harness.label());
        }

        let max_workers_changed =
            existing_cfg.is_none_or(|c| c.max_concurrent_workers != self.max_concurrent_workers);
        if let Some(n) = self.max_concurrent_workers {
            doc["max_concurrent_workers"] = value(n as i64);
            if let Some(claude) = doc.get_mut("claude").and_then(Item::as_table_mut) {
                claude.remove("max_concurrent_workers");
            }
        } else if max_workers_changed {
            doc.remove("max_concurrent_workers");
        }

        let max_decisions_changed =
            existing_cfg.is_none_or(|c| c.parent_max_decisions != self.parent_max_decisions);
        if let Some(n) = self.parent_max_decisions {
            doc["parent_max_decisions"] = value(n as i64);
            if let Some(claude) = doc.get_mut("claude").and_then(Item::as_table_mut) {
                claude.remove("parent_max_decisions");
            }
        } else if max_decisions_changed {
            doc.remove("parent_max_decisions");
        }

        let assess_changed =
            existing_cfg.is_none_or(|c| c.assess_before_human != self.assess_before_human);
        if doc.contains_key("assess_before_human")
            || assess_changed
            || self.assess_before_human != default_assess_before_human()
        {
            doc["assess_before_human"] = value(self.assess_before_human);
        }

        let agent_lang_changed =
            existing_cfg.is_none_or(|c| c.agent_language != self.agent_language);
        if let Some(lang) = self.agent_language.as_deref() {
            doc["agent_language"] = value(lang);
        } else if agent_lang_changed {
            doc.remove("agent_language");
        }

        // [agents.<role>] (canonical role-based configuration)
        if doc.contains_key("agents") || !self.agents.is_empty() {
            if !doc.contains_key("agents") || !doc["agents"].is_table() {
                let mut t = Table::new();
                t.set_implicit(true);
                doc["agents"] = Item::Table(t);
            }
            if let Some(agents_tbl) = doc["agents"].as_table_mut() {
                for purpose in HarnessPurpose::ALL {
                    let key = purpose.key();
                    let role = self.agents.get(purpose);
                    if role.is_empty() {
                        agents_tbl.remove(key);
                    } else {
                        if !agents_tbl.get(key).is_some_and(Item::is_table) {
                            let mut sub = Table::new();
                            sub.set_implicit(false);
                            agents_tbl[key] = Item::Table(sub);
                        }
                        if let Some(sub) = agents_tbl[key].as_table_mut() {
                            match role.harness {
                                Some(b) => {
                                    sub["harness"] = value(b.label());
                                }
                                None => {
                                    sub.remove("harness");
                                }
                            }
                            set_opt_string(sub, "model", &role.model);
                            set_opt_string(sub, "effort", &role.effort);
                        }
                    }
                }
                if agents_tbl.is_empty() && self.agents.is_empty() {
                    doc.remove("agents");
                }
            }
        }

        // [harnesses] (legacy; preserved when present/non-default, cleaned when superseded by [agents])
        if doc.contains_key("harnesses") || self.harnesses != HarnessesConfig::default() {
            let t = ensure_table(doc, "harnesses");
            let set_legacy_harness =
                |table: &mut Table, key: &str, val: Option<AgentBackend>, superseded: bool| {
                    if superseded {
                        table.remove(key);
                    } else {
                        set_opt_harness(table, key, val);
                    }
                };
            set_legacy_harness(
                t,
                "parent",
                self.harnesses.parent,
                self.agents.parent.harness.is_some(),
            );
            set_legacy_harness(
                t,
                "planner",
                self.harnesses.planner,
                self.agents.planner.harness.is_some(),
            );
            set_legacy_harness(
                t,
                "worker",
                self.harnesses.worker,
                self.agents.worker.harness.is_some(),
            );
            set_legacy_harness(
                t,
                "review",
                self.harnesses.review,
                self.agents.review.harness.is_some(),
            );
            set_legacy_harness(
                t,
                "conflict",
                self.harnesses.conflict,
                self.agents.conflict.harness.is_some(),
            );
            set_legacy_harness(
                t,
                "pr_draft",
                self.harnesses.pr_draft,
                self.agents.pr_draft.harness.is_some(),
            );
            set_legacy_harness(
                t,
                "heartbeat",
                self.harnesses.heartbeat,
                self.agents.heartbeat.harness.is_some(),
            );
            if t.is_empty() {
                doc.remove("harnesses");
            }
        }

        // [linear]
        if doc.contains_key("linear") || self.linear != LinearConfig::default() {
            let t = ensure_table(doc, "linear");
            set_opt_string(t, "api_key", &self.linear.api_key);
            t["api_key_env"] = value(self.linear.api_key_env.as_str());
            set_opt_string(t, "label", &self.linear.label);
            let assignees = self.linear.normalized_assignees();
            if assignees.is_empty() {
                t.remove("assignee");
            } else if assignees.len() == 1 && t.get("assignee").is_some_and(|i| i.is_str()) {
                t["assignee"] = value(assignees[0]);
            } else {
                let owned: Vec<String> = assignees.into_iter().map(str::to_string).collect();
                set_string_vec(t, "assignee", &owned, true);
            }
            t["sync_interval_secs"] = value(self.linear.sync_interval_secs as i64);
            t["auto_start_in_progress"] = value(self.linear.auto_start_in_progress);

            // [linear.comments]
            let comments = &self.linear.comments;
            if t.contains_key("comments") || *comments != LinearCommentsConfig::default() {
                if !t.get("comments").is_some_and(Item::is_table) {
                    let mut sub = Table::new();
                    sub.set_implicit(false);
                    t["comments"] = Item::Table(sub);
                }
                if let Some(sub) = t["comments"].as_table_mut() {
                    sub["enabled"] = value(comments.enabled);
                    sub["on_worker_completed"] = value(comments.on_worker_completed);
                    sub["on_pr_created"] = value(comments.on_pr_created);
                    sub["on_review_completed"] = value(comments.on_review_completed);
                    sub["on_approved"] = value(comments.on_approved);
                }
            }

            // [linear.workspaces.<name>]
            let workspaces_changed =
                existing_cfg.is_none_or(|c| c.linear.workspaces != self.linear.workspaces);
            if workspaces_changed {
                if self.linear.workspaces.is_empty() {
                    t.remove("workspaces");
                } else {
                    if !t.get("workspaces").is_some_and(Item::is_table) {
                        let mut ws_tbl = Table::new();
                        ws_tbl.set_implicit(true);
                        t["workspaces"] = Item::Table(ws_tbl);
                    }
                    if let Some(ws_tbl) = t["workspaces"].as_table_mut() {
                        let stale: Vec<String> = ws_tbl
                            .iter()
                            .map(|(k, _)| k.to_string())
                            .filter(|k| !self.linear.workspaces.contains_key(k))
                            .collect();
                        for k in stale {
                            ws_tbl.remove(&k);
                        }
                        for (ws_name, ws) in &self.linear.workspaces {
                            if !ws_tbl.get(ws_name).is_some_and(Item::is_table) {
                                let mut sub = Table::new();
                                sub.set_implicit(false);
                                ws_tbl[ws_name] = Item::Table(sub);
                            }
                            if let Some(sub) = ws_tbl[ws_name].as_table_mut() {
                                set_opt_string(sub, "api_key", &ws.api_key);
                                set_opt_string(sub, "api_key_env", &ws.api_key_env);
                                set_opt_string(sub, "label", &ws.label);
                                match &ws.assignee {
                                    None => {
                                        sub.remove("assignee");
                                    }
                                    Some(vals) => {
                                        let mut arr = Array::new();
                                        for item in vals {
                                            arr.push(item.as_str());
                                        }
                                        sub["assignee"] = value(arr);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Helper for legacy model/effort fields: write only when customized or already present
        // in the document (so fresh configs stay lean under [agents.*] without bloat).
        fn set_legacy_string(table: &mut Table, key: &str, val: &str, default_val: &str) {
            if val != default_val {
                table[key] = value(val);
            } else if table.contains_key(key) {
                table.remove(key);
            }
        }
        fn set_legacy_opt_string(
            table: &mut Table,
            key: &str,
            val: &Option<String>,
            default_val: Option<&str>,
        ) {
            if val.as_deref() == default_val {
                table.remove(key);
            } else {
                set_opt_string(table, key, val);
            }
        }

        // [claude]
        if doc.contains_key("claude") || self.claude != ClaudeConfig::default() {
            let t = ensure_table(doc, "claude");
            t["binary"] = value(self.claude.binary.as_str());
            t["permission_mode"] = value(self.claude.permission_mode.as_str());
            match self.claude.worker_max_budget_usd {
                Some(b) => {
                    t["worker_max_budget_usd"] = value(b);
                }
                None => {
                    t.remove("worker_max_budget_usd");
                }
            }
            set_opt_string(t, "sandbox_profile", &self.claude.sandbox_profile);

            // Legacy fields (only persisted when explicitly customized & not superseded)
            set_legacy_string(
                t,
                "parent_model",
                &self.claude.parent_model,
                &default_parent_model(),
            );
            set_opt_string(t, "planner_model", &self.claude.planner_model);
            set_legacy_string(
                t,
                "worker_model",
                &self.claude.worker_model,
                &default_worker_model(),
            );
            set_opt_string(t, "review_model", &self.claude.review_model);
            set_opt_string(t, "conflict_model", &self.claude.conflict_model);
            set_opt_string(t, "pr_draft_model", &self.claude.pr_draft_model);
            if self.max_concurrent_workers.is_some() {
                t.remove("max_concurrent_workers");
            } else if let Some(n) = self.claude.max_concurrent_workers {
                t["max_concurrent_workers"] = value(n as i64);
            }
            set_legacy_opt_string(
                t,
                "parent_effort",
                &self.claude.parent_effort,
                default_parent_effort().as_deref(),
            );
            set_opt_string(t, "planner_effort", &self.claude.planner_effort);
            set_opt_string(t, "worker_effort", &self.claude.worker_effort);
            set_opt_string(t, "review_effort", &self.claude.review_effort);
            set_opt_string(t, "conflict_effort", &self.claude.conflict_effort);
            set_opt_string(t, "pr_draft_effort", &self.claude.pr_draft_effort);
            if self.parent_max_decisions.is_some() {
                t.remove("parent_max_decisions");
            } else if self.claude.parent_max_decisions != default_parent_max_decisions()
                || t.contains_key("parent_max_decisions")
            {
                t["parent_max_decisions"] = value(self.claude.parent_max_decisions as i64);
            }
        }

        // [antigravity]
        if doc.contains_key("antigravity") || self.antigravity != AntigravityConfig::default() {
            let t = ensure_table(doc, "antigravity");
            t["binary"] = value(self.antigravity.binary.as_str());
            t["mode"] = value(self.antigravity.mode.as_str());
            t["dangerously_skip_permissions"] =
                value(self.antigravity.dangerously_skip_permissions);
            set_opt_string(t, "sandbox_profile", &self.antigravity.sandbox_profile);

            // Legacy model/effort fields
            set_legacy_string(
                t,
                "parent_model",
                &self.antigravity.parent_model,
                &default_antigravity_parent_model(),
            );
            set_opt_string(t, "planner_model", &self.antigravity.planner_model);
            set_legacy_string(
                t,
                "worker_model",
                &self.antigravity.worker_model,
                &default_antigravity_worker_model(),
            );
            set_opt_string(t, "review_model", &self.antigravity.review_model);
            set_opt_string(t, "conflict_model", &self.antigravity.conflict_model);
            set_opt_string(t, "pr_draft_model", &self.antigravity.pr_draft_model);
            set_opt_string(t, "parent_effort", &self.antigravity.parent_effort);
            set_opt_string(t, "planner_effort", &self.antigravity.planner_effort);
            set_opt_string(t, "worker_effort", &self.antigravity.worker_effort);
            set_opt_string(t, "review_effort", &self.antigravity.review_effort);
            set_opt_string(t, "conflict_effort", &self.antigravity.conflict_effort);
            set_opt_string(t, "pr_draft_effort", &self.antigravity.pr_draft_effort);
        }

        // [codex]
        if doc.contains_key("codex") || self.codex != CodexConfig::default() {
            let t = ensure_table(doc, "codex");
            t["binary"] = value(self.codex.binary.as_str());
            t["sandbox"] = value(self.codex.sandbox.as_str());
            set_opt_string(t, "sandbox_profile", &self.codex.sandbox_profile);

            // Legacy model/effort fields
            set_legacy_string(
                t,
                "parent_model",
                &self.codex.parent_model,
                &default_codex_parent_model(),
            );
            set_opt_string(t, "planner_model", &self.codex.planner_model);
            set_legacy_string(
                t,
                "worker_model",
                &self.codex.worker_model,
                &default_codex_worker_model(),
            );
            set_opt_string(t, "review_model", &self.codex.review_model);
            set_opt_string(t, "conflict_model", &self.codex.conflict_model);
            set_opt_string(t, "pr_draft_model", &self.codex.pr_draft_model);
            set_opt_string(t, "parent_effort", &self.codex.parent_effort);
            set_opt_string(t, "planner_effort", &self.codex.planner_effort);
            set_opt_string(t, "worker_effort", &self.codex.worker_effort);
            set_opt_string(t, "review_effort", &self.codex.review_effort);
            set_opt_string(t, "conflict_effort", &self.codex.conflict_effort);
            set_opt_string(t, "pr_draft_effort", &self.codex.pr_draft_effort);
        }

        // [grok]
        if doc.contains_key("grok") || self.grok != GrokConfig::default() {
            let t = ensure_table(doc, "grok");
            t["binary"] = value(self.grok.binary.as_str());
            t["permission_mode"] = value(self.grok.permission_mode.as_str());
            set_opt_string(t, "sandbox_profile", &self.grok.sandbox_profile);

            // Legacy model/effort fields
            set_legacy_string(
                t,
                "parent_model",
                &self.grok.parent_model,
                &default_grok_parent_model(),
            );
            set_opt_string(t, "planner_model", &self.grok.planner_model);
            set_legacy_string(
                t,
                "worker_model",
                &self.grok.worker_model,
                &default_grok_worker_model(),
            );
            set_opt_string(t, "review_model", &self.grok.review_model);
            set_opt_string(t, "conflict_model", &self.grok.conflict_model);
            set_opt_string(t, "pr_draft_model", &self.grok.pr_draft_model);
            set_opt_string(t, "parent_effort", &self.grok.parent_effort);
            set_opt_string(t, "planner_effort", &self.grok.planner_effort);
            set_opt_string(t, "worker_effort", &self.grok.worker_effort);
            set_opt_string(t, "review_effort", &self.grok.review_effort);
            set_opt_string(t, "conflict_effort", &self.grok.conflict_effort);
            set_opt_string(t, "pr_draft_effort", &self.grok.pr_draft_effort);
        }

        // [storage]
        if doc.contains_key("storage") || self.storage != StorageConfig::default() {
            let t = ensure_table(doc, "storage");
            t["db_path"] = value(self.storage.db_path.as_str());
            t["worktree_root"] = value(self.storage.worktree_root.as_str());
            if t.contains_key("socket_path") || self.storage.socket_path != default_socket_path() {
                t["socket_path"] = value(self.storage.socket_path.as_str());
            }
            if t.contains_key("daemon_log_path")
                || self.storage.daemon_log_path != default_daemon_log_path()
            {
                t["daemon_log_path"] = value(self.storage.daemon_log_path.as_str());
            }
        }

        // [review]
        if doc.contains_key("review") || self.review != ReviewConfig::default() {
            let t = ensure_table(doc, "review");
            t["mode"] = value(self.review.mode.label());
            if t.contains_key("owner") || self.review.owner != ReviewOwner::default() {
                t["owner"] = value(self.review.owner.label());
            }
            t["pr_creation"] = value(self.review.pr_creation.label());
            t["local_merge_strategy"] = value(self.review.local_merge_strategy.label());
            t["cleanup_worktree_on_approve"] = value(self.review.cleanup_worktree_on_approve);
            if t.contains_key("auto_review") || self.review.auto_review != default_auto_review() {
                t["auto_review"] = value(self.review.auto_review);
            }
            if t.contains_key("max_auto_fix_rounds")
                || self.review.max_auto_fix_rounds != default_max_auto_fix_rounds()
            {
                t["max_auto_fix_rounds"] = value(self.review.max_auto_fix_rounds as i64);
            }
            set_opt_string(t, "viewer_command", &self.review.viewer_command);
            set_opt_string(t, "pr_viewer_command", &self.review.pr_viewer_command);
            if t.contains_key("rui_enabled") || self.review.rui_enabled != default_rui_enabled() {
                t["rui_enabled"] = value(self.review.rui_enabled);
            }
            set_opt_string(t, "rui_socket_path", &self.review.rui_socket_path);
            if t.contains_key("pr_poll_interval_secs")
                || self.review.pr_poll_interval_secs != default_pr_poll_interval_secs()
            {
                t["pr_poll_interval_secs"] = value(self.review.pr_poll_interval_secs as i64);
            }
        }

        // [ui]
        if doc.contains_key("ui") || self.ui != UiConfig::default() {
            let t = ensure_table(doc, "ui");
            t["show_backlog"] = value(self.ui.show_backlog);
            if t.contains_key("language") || self.ui.language != default_ui_language() {
                t["language"] = value(self.ui.language.as_str());
            }
        }

        // [sandbox]
        if doc.contains_key("sandbox") || self.sandbox != SandboxConfig::default() {
            let t = ensure_table(doc, "sandbox");
            t["backend"] = value(self.sandbox.backend.label());
            set_opt_string(t, "binary", &self.sandbox.binary);
            set_opt_string(t, "profile", &self.sandbox.profile);
            set_string_vec(t, "allow_dirs", &self.sandbox.allow_dirs, true);
            set_string_vec(t, "extra_args", &self.sandbox.extra_args, true);

            let hl = &self.sandbox.hyperlight;
            if t.contains_key("hyperlight") || *hl != HyperlightConfig::default() {
                if !t.get("hyperlight").is_some_and(Item::is_table) {
                    let mut sub = Table::new();
                    sub.set_implicit(false);
                    t["hyperlight"] = Item::Table(sub);
                }
                if let Some(sub) = t["hyperlight"].as_table_mut() {
                    set_opt_string(sub, "runtime", &hl.runtime);
                    set_opt_string(sub, "initrd", &hl.initrd);
                    set_opt_string(sub, "snapshot", &hl.snapshot);
                    if sub.contains_key("network") || hl.network {
                        sub["network"] = value(hl.network);
                    }
                    set_string_vec(sub, "net_allow", &hl.net_allow, true);
                    set_opt_string(sub, "scratch_mb", &hl.scratch_mb);
                    set_opt_string(sub, "guest_workdir", &hl.guest_workdir);
                    set_string_vec(sub, "env_passthrough", &hl.env_passthrough, true);
                }
            }
        }

        // [heartbeat]
        if doc.contains_key("heartbeat") || self.heartbeat != HeartbeatConfig::default() {
            let t = ensure_table(doc, "heartbeat");
            t["enabled"] = value(self.heartbeat.enabled);
            t["interval_secs"] = value(self.heartbeat.interval_secs as i64);
            // Legacy model/effort overrides: omit when superseded by `[agents.heartbeat]`
            if self.agents.heartbeat.model.is_some() {
                t.remove("model");
            } else {
                set_opt_string(t, "model", &self.heartbeat.model);
            }
            if self.agents.heartbeat.effort.is_some() {
                t.remove("effort");
            } else {
                set_opt_string(t, "effort", &self.heartbeat.effort);
            }
            t["skip_when_idle"] = value(self.heartbeat.skip_when_idle);
            t["auto_start_todo"] = value(self.heartbeat.auto_start_todo);
            t["max_history"] = value(self.heartbeat.max_history as i64);
        }

        // [knowledge]
        if doc.contains_key("knowledge") || self.knowledge != KnowledgeConfig::default() {
            let t = ensure_table(doc, "knowledge");
            t["enabled"] = value(self.knowledge.enabled);
            t["dir"] = value(self.knowledge.dir.as_str());
            t["inject_max_chars"] = value(self.knowledge.inject_max_chars as i64);
            t["auto_extract"] = value(self.knowledge.auto_extract);
            t["consolidate_enabled"] = value(self.knowledge.consolidate_enabled);
            t["consolidate_interval_secs"] = value(self.knowledge.consolidate_interval_secs as i64);
            t["consolidate_min_entries"] = value(self.knowledge.consolidate_min_entries as i64);
            set_opt_string(t, "model", &self.knowledge.model);
            set_opt_string(t, "effort", &self.knowledge.effort);
        }

        // [prompts]
        if doc.contains_key("prompts") || !self.prompts.is_empty() {
            let t = ensure_table(doc, "prompts");
            set_opt_string(t, "parent", &self.prompts.parent);
            set_opt_string(t, "parent_file", &self.prompts.parent_file);
            set_opt_string(t, "worker", &self.prompts.worker);
            set_opt_string(t, "worker_file", &self.prompts.worker_file);
            if t.is_empty() && self.prompts.is_empty() {
                doc.remove("prompts");
            }
        }

        // [skills]
        if doc.contains_key("skills") || !self.skills.is_empty() {
            let t = ensure_table(doc, "skills");
            set_opt_string(t, "parent", &self.skills.parent);
            set_opt_string(t, "planner", &self.skills.planner);
            set_opt_string(t, "worker", &self.skills.worker);
            set_opt_string(t, "review", &self.skills.review);
            set_opt_string(t, "conflict", &self.skills.conflict);
            set_opt_string(t, "pr_draft", &self.skills.pr_draft);
            if t.is_empty() && self.skills.is_empty() {
                doc.remove("skills");
            }
        }

        // [[repos]]
        let repos_changed = existing_cfg.is_none_or(|c| c.repos != self.repos);
        if repos_changed {
            if self.repos.is_empty() {
                doc.remove("repos");
            } else {
                let mut arr = ArrayOfTables::new();
                for repo in &self.repos {
                    let mut t = Table::new();
                    t["id"] = value(repo.id.as_str());
                    t["name"] = value(repo.name.as_str());
                    t["path"] = value(repo.path.as_str());
                    t["default_branch"] = value(repo.default_branch.as_str());
                    set_opt_string(&mut t, "linear_workspace", &repo.linear_workspace);
                    t["linear_team"] = value(repo.linear_team.as_str());
                    set_opt_string(&mut t, "linear_label", &repo.linear_label);
                    match repo.review_mode {
                        Some(mode) => {
                            t["review_mode"] = value(mode.label());
                        }
                        None => {
                            t.remove("review_mode");
                        }
                    }
                    match repo.review_owner {
                        Some(owner) => {
                            t["review_owner"] = value(owner.label());
                        }
                        None => {
                            t.remove("review_owner");
                        }
                    }
                    match repo.pr_creation {
                        Some(mode) => {
                            t["pr_creation"] = value(mode.label());
                        }
                        None => {
                            t.remove("pr_creation");
                        }
                    }
                    match repo.auto_review {
                        Some(enabled) => {
                            t["auto_review"] = value(enabled);
                        }
                        None => {
                            t.remove("auto_review");
                        }
                    }
                    set_opt_harness(&mut t, "harness", repo.harness);
                    if !repo.harnesses.is_empty() {
                        let mut sub = Table::new();
                        sub.set_implicit(false);
                        set_opt_harness(&mut sub, "parent", repo.harnesses.parent);
                        set_opt_harness(&mut sub, "planner", repo.harnesses.planner);
                        set_opt_harness(&mut sub, "worker", repo.harnesses.worker);
                        set_opt_harness(&mut sub, "review", repo.harnesses.review);
                        set_opt_harness(&mut sub, "conflict", repo.harnesses.conflict);
                        set_opt_harness(&mut sub, "pr_draft", repo.harnesses.pr_draft);
                        t["harnesses"] = Item::Table(sub);
                    }
                    if !repo.prompts.is_empty() {
                        let mut sub = Table::new();
                        sub.set_implicit(false);
                        set_opt_string(&mut sub, "parent", &repo.prompts.parent);
                        set_opt_string(&mut sub, "parent_file", &repo.prompts.parent_file);
                        set_opt_string(&mut sub, "worker", &repo.prompts.worker);
                        set_opt_string(&mut sub, "worker_file", &repo.prompts.worker_file);
                        t["prompts"] = Item::Table(sub);
                    }
                    if !repo.skills.is_empty() {
                        let mut sub = Table::new();
                        sub.set_implicit(false);
                        set_opt_string(&mut sub, "parent", &repo.skills.parent);
                        set_opt_string(&mut sub, "planner", &repo.skills.planner);
                        set_opt_string(&mut sub, "worker", &repo.skills.worker);
                        set_opt_string(&mut sub, "review", &repo.skills.review);
                        set_opt_string(&mut sub, "conflict", &repo.skills.conflict);
                        set_opt_string(&mut sub, "pr_draft", &repo.skills.pr_draft);
                        t["skills"] = Item::Table(sub);
                    }
                    arr.push(t);
                }
                doc["repos"] = Item::ArrayOfTables(arr);
            }
        }
    }

    /// Groups configured repositories by their target Linear workspace (`None` = default `[linear]`,
    /// `Some(name)` = `[linear.workspaces.<name>]`), ordered deterministically (`default` first,
    /// then named workspaces alphabetically).
    pub fn linear_workspace_groups(&self) -> Vec<(ResolvedLinearWorkspace, Vec<RepoConfig>)> {
        let mut grouped: BTreeMap<Option<String>, Vec<RepoConfig>> = BTreeMap::new();
        for repo in &self.repos {
            let key = repo.normalized_linear_workspace().map(str::to_string);
            grouped.entry(key).or_default().push(repo.clone());
        }
        grouped
            .into_iter()
            .map(|(ws_name, repos)| (self.linear.resolve_workspace(ws_name.as_deref()), repos))
            .collect()
    }

    /// Resolves all Linear workspaces referenced by `repos` (or the default `[linear]` workspace
    /// when `repos` is empty).
    pub fn resolve_linear_workspaces(&self) -> Vec<ResolvedLinearWorkspace> {
        if self.repos.is_empty() {
            return vec![self.linear.resolve_workspace(None)];
        }
        self.linear_workspace_groups()
            .into_iter()
            .map(|(ws, _)| ws)
            .collect()
    }

    /// Resolves the Linear workspace configuration for a specific repository.
    pub fn linear_workspace_for_repo(&self, repo_id: &RepoId) -> ResolvedLinearWorkspace {
        let ws_name = self
            .repos
            .iter()
            .find(|r| r.id == repo_id.0)
            .and_then(RepoConfig::normalized_linear_workspace);
        self.linear.resolve_workspace(ws_name)
    }

    /// Returns all repositories belonging to the specified Linear workspace (`None` = default).
    pub fn repos_in_linear_workspace(&self, workspace: Option<&str>) -> Vec<RepoConfig> {
        let target = workspace.map(str::trim).filter(|s| !s.is_empty());
        self.repos
            .iter()
            .filter(|r| r.normalized_linear_workspace() == target)
            .cloned()
            .collect()
    }

    /// Generate a starter `config.toml`, auto-detecting the current working directory if it is a git repo.
    pub fn write_starter_config(path: &Path, cwd: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let detected_name = cwd
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("my-repo")
            .to_string();
        let detected_id = detected_name
            .to_lowercase()
            .replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        let detected_path = cwd.to_string_lossy();

        let template = format!(
            r#"# kura control center configuration

# Default agent CLI for all roles: "claude-code" (default), "antigravity", "codex", or "grok-build"
# harness = "claude-code"
# Maximum number of Sub Workers running concurrently across all repositories
max_concurrent_workers = 3
# Maximum number of recent Recorded Decisions injected into prompts (0 = unlimited)
# parent_max_decisions = 20
# Assess PR comments, worker questions, and worker failures before escalating to a human (default: true)
# assess_before_human = true
# Language for agent messages, reports, and attention requests (defaults to `[ui] language`)
# agent_language = "ja"

[ui]
# Show Backlog issues in Tree and Board by default (toggle anytime with `b`)
show_backlog = true
# UI display language: "en" (default) | "ja" (also used as the default for `agent_language`)
language = "en"

# Optional: role-based agent overrides (`harness`, `model`, `effort`).
# Unset fields inherit the default `harness` and each CLI's built-in role defaults.
# Built-in defaults (parent / worker):
#   claude-code: sonnet / opus  (parent effort: low)
#   antigravity: gemini-4-neon-medium / gemini-4-neon-high
#   codex:       gpt-6.2-sol / gpt-6.2-astra
#   grok-build:  grok-4.7-build-fast / grok-4.7
#
# [agents.parent]
# harness = "claude-code"
# model = "sonnet"
# effort = "low"
#
# [agents.planner]
# harness = "claude-code"
# model = "opus"
# effort = "high"
#
# [agents.worker]
# harness = "codex"
# model = "gpt-6.2-astra"
# effort = "high"
#
# [agents.review]
# harness = "claude-code"
# model = "opus"
# effort = "medium"
#
# [agents.conflict]
# harness = "codex"        # defaults to worker harness
# model = "gpt-6.2-astra"  # defaults to worker model
# effort = "low"           # defaults to "low"
#
# [agents.pr_draft]
# harness = "claude-code"
# model = "sonnet"         # defaults to parent model
# effort = "low"           # defaults to parent effort
#
# [agents.heartbeat]
# harness = "claude-code"
# model = "sonnet"         # defaults to parent model
# effort = "low"           # defaults to parent effort

# Per-CLI runtime settings (binary, permissions, budget, sandbox profile)
[claude]
binary = "claude"
permission_mode = "acceptEdits"
# worker_max_budget_usd = 5.0
# sandbox_profile = "claude"

# [antigravity]
# binary = "antigravity"
# mode = ""  # empty uses CLI default; headless "accept-edits" denies shell commands
# dangerously_skip_permissions = false
# sandbox_profile = "antigravity"

# [codex]
# binary = "codex"
# `workspace-write` cannot commit inside a git worktree; use "danger-full-access" to allow it.
# sandbox = "workspace-write"
# sandbox_profile = "codex"

# [grok]
# binary = "grok"
# Headless Grok refuses tool calls that need approval; use "bypassPermissions" if needed.
# permission_mode = "acceptEdits"
# sandbox_profile = "grok"

[review]
# "auto" (GitHub PR if origin is GitHub & gh is authenticated, else local) | "github_pr" | "local"
mode = "auto"
# Who reviews deliverables: "self" (default, operator reviews) | "team" (teammates review opened PR)
# owner = "self"
# "manual" (default, press P in TUI) | "auto_draft" | "auto"
pr_creation = "manual"
# Local approve strategy: "merge" | "squash" | "ff_only"
local_merge_strategy = "merge"
cleanup_worktree_on_approve = true
# Automatically run a Review Agent when a task moves to In Review
auto_review = true
# Max automatic worker fix rounds on Review Agent feedback (0 = report only)
max_auto_fix_rounds = 2
# GitHub PR status/review polling interval in seconds (0 disables polling)
# pr_poll_interval_secs = 60
# Optional external viewer commands (defaults: `git diff | $PAGER` and `gh pr view --web`):
# viewer_command = "rui --local"       # or "lazygit", "git diff {{base}}...HEAD | delta"
# pr_viewer_command = "rui {{pr_url}}"
# Integrate with a running `rui` instance via its `control.sock` (default: true)
# rui_enabled = true
# rui_socket_path = "~/.cache/rui/owner_repo/control.sock"

[heartbeat]
# Enable periodic Supervisor heartbeat runs across all repositories
# (configure Supervisor harness/model/effort under `[agents.heartbeat]`)
enabled = false
interval_secs = 300
# Skip automatic heartbeat when no parent, worker, or inbox item is active
skip_when_idle = true
# Allow Supervisor heartbeat to auto-start Ready (Todo) issues when worker slots are available
auto_start_todo = false
max_history = 20

[knowledge]
# Enable cross-harness shared knowledge injection and extraction
enabled = true
dir = "~/.local/share/kura/knowledge"
inject_max_chars = 8000
auto_extract = true
consolidate_enabled = true
consolidate_interval_secs = 86400
consolidate_min_entries = 3
# model = "sonnet"            # optional override (defaults to the active harness's parent_model)
# effort = "low"              # optional override (defaults to the active harness's parent_effort)

[linear]
# Set your Linear API key via `export LINEAR_API_KEY="lin_api_..."`
api_key_env = "LINEAR_API_KEY"
# Optional: restrict synced parent issues to those having this label
# label = "kura"
# Optional: restrict synced parent issues to specific assignee(s): "me", email, display name, or name
# assignee = "me"
sync_interval_secs = 60
# Automatically start issues when moved to In Progress in Linear (default: false)
auto_start_in_progress = false

# Optional: control automatic lifecycle summary comments posted to Linear issues
# [linear.comments]
# enabled = true
# on_worker_completed = true
# on_pr_created = true
# on_review_completed = true
# on_approved = true

# Optional: define additional Linear workspaces (referenced by `[[repos]] linear_workspace`)
# [linear.workspaces.work]
# api_key_env = "LINEAR_WORK_API_KEY"
# label = "kura"       # optional override (inherits [linear].label if unset; "" disables)
# assignee = "me"      # optional override (inherits [linear].assignee if unset; [] disables)

[sandbox]
# Wrap the agent CLI in a sandbox tool: "none" | "nono" | "safehouse" (macOS only) | "hyperlight" (hluk micro-VM)
backend = "none"
# profile = "claude"          # nono only: --profile; `sandbox_profile` in a CLI section overrides it
# allow_dirs = ["~/.cache"]   # extra read-write directories
# extra_args = []             # inserted before `--`
#
# Options for backend = "hyperlight" (hyperlight-unikraft `hluk` CLI):
# [sandbox.hyperlight]
# runtime = "bash"            # optional --runtime
# initrd = "~/.local/share/kura/vm/rootfs.cpio"   # optional --initrd
# snapshot = "~/.local/share/kura/vm/snapshot"    # optional `hluk snapshot run <snapshot>`
# network = true              # enable outbound --net (default: false)
# net_allow = []              # restrict outbound access via --net-allow (implies network)
# scratch_mb = "512"          # optional --scratch-mb (e.g. "512" or "max")
# guest_workdir = "/workspace" # optional guest mount point for working_dir (default: same as host path)
# env_passthrough = ["ANTHROPIC_API_KEY"]         # host env vars forwarded via --env

# Optional: append custom instructions to built-in Parent / Worker system prompts.
# Relative `*_file` paths resolve against this config file's directory; `~/` expands to home.
# [prompts]
# parent = "Prefer small, focused sub-issues."
# parent_file = "~/.config/kura/parent.md"
# worker = "Always run unit tests before committing."
# worker_file = "~/.config/kura/worker.md"

# Optional: global default skills per agent role (Claude Code invokes `/<skill>`,
# Codex triggers `$<skill>`, other harnesses receive explicit skill instructions).
# [skills]
# parent = "orchestrate"
# planner = "plan-issue"
# worker = "implement-issue"
# review = "review-pr"
# conflict = "resolve-conflict"
# pr_draft = "draft-pr"

[storage]
db_path = "~/.local/share/kura/kura.db"
worktree_root = "~/.local/share/kura/worktrees"

# Add one [[repos]] block per local repository managed by kura.
# Sub-issues are routed by `linear_label` first, then `linear_team`.
[[repos]]
id = "{detected_id}"
name = "{detected_name}"
path = "{detected_path}"
default_branch = "main"
# linear_workspace = "work"  # optional; defaults to [linear]
linear_team = "ENG"
# linear_label = "repo:{detected_id}"
# review_mode = "auto"
# review_owner = "team"      # optional override: "self" | "team"
# pr_creation = "manual"
# auto_review = true
# harness = "codex"
# [repos.harnesses]
# review = "claude-code"
# pr_draft = "claude-code"
# Optional: override global `[prompts]` per role for this repo (use "" to disable global).
# Relative `*_file` paths resolve against the repository root.
# [repos.prompts]
# parent = "..."
# parent_file = ".kura/parent-prompt.md"
# worker = "..."
# worker_file = ".kura/worker-prompt.md"
# Optional: override global `[skills]` per role for this repo (use "" to disable global).
# [repos.skills]
# parent = "..."
# planner = "..."
# worker = "..."
# review = "..."
# conflict = "..."
# pr_draft = "..."
"#
        );

        fs::write(path, template)
            .with_context(|| format!("Failed to write starter config to {}", path.display()))?;
        Ok(())
    }
}

pub fn expand_tilde(path: &str) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    PathBuf::from(path)
}

/// Normalizes an optional sandbox profile string:
/// trims whitespace, treats blank values as `None`, and expands a leading `~/`
/// for path-like profiles while keeping simple profile names unchanged.
pub fn normalize_sandbox_profile(profile: Option<&str>) -> Option<String> {
    let trimmed = profile.map(str::trim).filter(|s| !s.is_empty())?;
    if trimmed.contains('/') || trimmed.contains('\\') {
        Some(expand_tilde(trimmed).to_string_lossy().into_owned())
    } else {
        Some(trimmed.to_string())
    }
}

pub(super) fn default_linear_env() -> String {
    "LINEAR_API_KEY".into()
}

pub(super) fn default_sync_interval() -> u64 {
    60
}

pub(super) fn default_claude_bin() -> String {
    "claude".into()
}

pub(super) fn default_parent_model() -> String {
    "sonnet".into()
}

pub(super) fn default_worker_model() -> String {
    "opus".into()
}

pub(super) fn default_permission_mode() -> String {
    "acceptEdits".into()
}

pub(super) fn default_max_workers() -> usize {
    3
}

pub(super) fn default_parent_effort() -> Option<String> {
    Some("low".into())
}

pub(super) fn default_parent_max_decisions() -> usize {
    20
}

pub(super) fn default_antigravity_bin() -> String {
    "antigravity".into()
}

pub(super) fn default_antigravity_parent_model() -> String {
    "gemini-4-neon-medium".into()
}

pub(super) fn default_antigravity_worker_model() -> String {
    "gemini-4-neon-high".into()
}

pub(super) fn default_codex_bin() -> String {
    "codex".into()
}

pub(super) fn default_codex_parent_model() -> String {
    "gpt-6.2-sol".into()
}

pub(super) fn default_codex_worker_model() -> String {
    "gpt-6.2-astra".into()
}

pub(super) fn default_codex_sandbox() -> String {
    "workspace-write".into()
}

pub(super) fn default_grok_bin() -> String {
    "grok".into()
}

pub(super) fn default_grok_parent_model() -> String {
    "grok-4.7-build-fast".into()
}

pub(super) fn default_grok_worker_model() -> String {
    "grok-4.7".into()
}

pub fn default_parent_model_for(backend: AgentBackend) -> &'static str {
    match backend {
        AgentBackend::Antigravity => "gemini-4-neon-medium",
        AgentBackend::Codex => "gpt-6.2-sol",
        AgentBackend::GrokBuild => "grok-4.7-build-fast",
        AgentBackend::ClaudeCode | AgentBackend::Simulated => "sonnet",
    }
}

pub fn default_worker_model_for(backend: AgentBackend) -> &'static str {
    match backend {
        AgentBackend::Antigravity => "gemini-4-neon-high",
        AgentBackend::Codex => "gpt-6.2-astra",
        AgentBackend::GrokBuild => "grok-4.7",
        AgentBackend::ClaudeCode | AgentBackend::Simulated => "opus",
    }
}

pub fn default_parent_effort_for(backend: AgentBackend) -> Option<&'static str> {
    match backend {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => Some("low"),
        AgentBackend::Antigravity | AgentBackend::Codex | AgentBackend::GrokBuild => None,
    }
}

pub(super) fn default_db_path() -> String {
    "~/.local/share/kura/kura.db".into()
}

pub(super) fn default_worktree_root() -> String {
    "~/.local/share/kura/worktrees".into()
}

pub(super) fn default_socket_path() -> String {
    "~/.local/share/kura/kura.sock".into()
}

pub(super) fn default_daemon_log_path() -> String {
    "~/.local/share/kura/daemon.log".into()
}

pub(super) fn default_branch() -> String {
    "main".into()
}

pub(super) fn default_cleanup_worktree() -> bool {
    true
}

pub(super) fn default_auto_review() -> bool {
    true
}

pub(super) fn default_assess_before_human() -> bool {
    true
}

pub(super) fn default_max_auto_fix_rounds() -> u32 {
    2
}

pub(super) fn default_rui_enabled() -> bool {
    true
}

pub(super) fn default_pr_poll_interval_secs() -> u64 {
    60
}

pub(super) fn default_show_backlog() -> bool {
    true
}

pub(super) fn default_ui_language() -> String {
    "en".into()
}

pub(super) fn default_heartbeat_interval_secs() -> u64 {
    300
}

pub(super) fn default_heartbeat_skip_when_idle() -> bool {
    true
}

pub(super) fn default_heartbeat_max_history() -> usize {
    20
}

pub(super) fn default_knowledge_enabled() -> bool {
    true
}

pub(super) fn default_knowledge_dir() -> String {
    "~/.local/share/kura/knowledge".into()
}

pub(super) fn default_knowledge_inject_max_chars() -> usize {
    8000
}

pub(super) fn default_knowledge_auto_extract() -> bool {
    true
}

pub(super) fn default_knowledge_consolidate_enabled() -> bool {
    true
}

pub(super) fn default_knowledge_consolidate_interval_secs() -> u64 {
    86400
}

pub(super) fn default_knowledge_consolidate_min_entries() -> usize {
    3
}

/// Create `path` exclusively (never following a pre-existing file or symlink) with mode 0600,
/// write `contents`, then apply `permissions` when given.
fn write_private_file(
    path: &Path,
    contents: &[u8],
    permissions: Option<fs::Permissions>,
) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(contents)?;
    if let Some(permissions) = permissions {
        file.set_permissions(permissions)?;
    }
    Ok(())
}
