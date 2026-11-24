use super::{
    default_antigravity_bin, default_antigravity_parent_model, default_antigravity_worker_model,
    default_claude_bin, default_codex_bin, default_codex_parent_model, default_codex_sandbox,
    default_codex_worker_model, default_grok_bin, default_grok_parent_model,
    default_grok_worker_model, default_parent_effort, default_parent_max_decisions,
    default_parent_model, default_permission_mode, default_worker_model,
};
use crate::model::AgentBackend;
use serde::{Deserialize, Serialize};

/// Purpose / role for which kura launches an agent session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HarnessPurpose {
    Parent,
    Planner,
    Worker,
    Review,
    Conflict,
    PrDraft,
    Heartbeat,
}

impl HarnessPurpose {
    pub const ALL: [Self; 7] = [
        Self::Parent,
        Self::Planner,
        Self::Worker,
        Self::Review,
        Self::Conflict,
        Self::PrDraft,
        Self::Heartbeat,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Parent => "parent",
            Self::Planner => "planner",
            Self::Worker => "worker",
            Self::Review => "review",
            Self::Conflict => "conflict",
            Self::PrDraft => "pr_draft",
            Self::Heartbeat => "heartbeat",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Parent => "Parent (Orchestrator)",
            Self::Planner => "Planner (Decomposition & Spec)",
            Self::Worker => "Worker (Sub Issue Coding)",
            Self::Review => "Review (Automated Code Review)",
            Self::Conflict => "Conflict (Merge Resolution)",
            Self::PrDraft => "PR Draft (Title & Body)",
            Self::Heartbeat => "Heartbeat (Supervisor)",
        }
    }
}

/// Role-based agent override under `[agents.<role>]`.
/// Any unset field falls back to defaults / parent-or-worker role inheritance.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRoleConfig {
    /// Optional harness override for this role (inherits top-level `harness`; `conflict` inherits `worker` first).
    #[serde(default)]
    pub harness: Option<AgentBackend>,
    /// Optional model override for this role.
    #[serde(default)]
    pub model: Option<String>,
    /// Optional reasoning/effort level override for this role.
    #[serde(default)]
    pub effort: Option<String>,
}

impl AgentRoleConfig {
    pub fn is_empty(&self) -> bool {
        self.harness.is_none() && self.model.is_none() && self.effort.is_none()
    }
}

/// Unified role-based agent configuration (`[agents.<role>]`).
/// Replaces scattered per-harness model/effort overrides and `[harnesses]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsConfig {
    #[serde(default)]
    pub parent: AgentRoleConfig,
    #[serde(default)]
    pub planner: AgentRoleConfig,
    #[serde(default)]
    pub worker: AgentRoleConfig,
    #[serde(default)]
    pub review: AgentRoleConfig,
    #[serde(default)]
    pub conflict: AgentRoleConfig,
    #[serde(default)]
    pub pr_draft: AgentRoleConfig,
    #[serde(default, alias = "supervisor")]
    pub heartbeat: AgentRoleConfig,
}

impl AgentsConfig {
    pub fn get(&self, purpose: HarnessPurpose) -> &AgentRoleConfig {
        match purpose {
            HarnessPurpose::Parent => &self.parent,
            HarnessPurpose::Planner => &self.planner,
            HarnessPurpose::Worker => &self.worker,
            HarnessPurpose::Review => &self.review,
            HarnessPurpose::Conflict => &self.conflict,
            HarnessPurpose::PrDraft => &self.pr_draft,
            HarnessPurpose::Heartbeat => &self.heartbeat,
        }
    }

    pub fn get_mut(&mut self, purpose: HarnessPurpose) -> &mut AgentRoleConfig {
        match purpose {
            HarnessPurpose::Parent => &mut self.parent,
            HarnessPurpose::Planner => &mut self.planner,
            HarnessPurpose::Worker => &mut self.worker,
            HarnessPurpose::Review => &mut self.review,
            HarnessPurpose::Conflict => &mut self.conflict,
            HarnessPurpose::PrDraft => &mut self.pr_draft,
            HarnessPurpose::Heartbeat => &mut self.heartbeat,
        }
    }

    pub fn is_empty(&self) -> bool {
        HarnessPurpose::ALL
            .into_iter()
            .all(|p| self.get(p).is_empty())
    }
}

/// Resolved launch settings for a single agent role (`HarnessPurpose`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRoleSettings {
    pub backend: AgentBackend,
    pub model: String,
    pub effort: Option<String>,
    pub permission_mode: String,
}

/// Legacy per-purpose harness overrides under `[harnesses]`.
/// Prefer `[agents.<role>].harness`; kept for backward compatibility with existing `config.toml` files.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessesConfig {
    #[serde(default)]
    pub parent: Option<AgentBackend>,
    #[serde(default)]
    pub planner: Option<AgentBackend>,
    #[serde(default)]
    pub worker: Option<AgentBackend>,
    #[serde(default)]
    pub review: Option<AgentBackend>,
    #[serde(default)]
    pub conflict: Option<AgentBackend>,
    #[serde(default)]
    pub pr_draft: Option<AgentBackend>,
    #[serde(default)]
    pub heartbeat: Option<AgentBackend>,
}

impl HarnessesConfig {
    pub fn get(&self, purpose: HarnessPurpose) -> Option<AgentBackend> {
        match purpose {
            HarnessPurpose::Parent => self.parent,
            HarnessPurpose::Planner => self.planner,
            HarnessPurpose::Worker => self.worker,
            HarnessPurpose::Review => self.review,
            HarnessPurpose::Conflict => self.conflict,
            HarnessPurpose::PrDraft => self.pr_draft,
            HarnessPurpose::Heartbeat => self.heartbeat,
        }
    }

    pub fn set(&mut self, purpose: HarnessPurpose, val: Option<AgentBackend>) {
        match purpose {
            HarnessPurpose::Parent => self.parent = val,
            HarnessPurpose::Planner => self.planner = val,
            HarnessPurpose::Worker => self.worker = val,
            HarnessPurpose::Review => self.review = val,
            HarnessPurpose::Conflict => self.conflict = val,
            HarnessPurpose::PrDraft => self.pr_draft = val,
            HarnessPurpose::Heartbeat => self.heartbeat = val,
        }
    }
}

/// Optional per-repository per-purpose harness overrides under `[repos.harnesses]`.
/// `Heartbeat` is global Supervisor-only and therefore excluded.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoHarnessesConfig {
    #[serde(default)]
    pub parent: Option<AgentBackend>,
    #[serde(default)]
    pub planner: Option<AgentBackend>,
    #[serde(default)]
    pub worker: Option<AgentBackend>,
    #[serde(default)]
    pub review: Option<AgentBackend>,
    #[serde(default)]
    pub conflict: Option<AgentBackend>,
    #[serde(default)]
    pub pr_draft: Option<AgentBackend>,
}

impl RepoHarnessesConfig {
    pub fn get(&self, purpose: HarnessPurpose) -> Option<AgentBackend> {
        match purpose {
            HarnessPurpose::Parent => self.parent,
            HarnessPurpose::Planner => self.planner,
            HarnessPurpose::Worker => self.worker,
            HarnessPurpose::Review => self.review,
            HarnessPurpose::Conflict => self.conflict,
            HarnessPurpose::PrDraft => self.pr_draft,
            HarnessPurpose::Heartbeat => None,
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaudeConfig {
    #[serde(default = "default_claude_bin")]
    pub binary: String,
    #[serde(default = "default_parent_model")]
    pub parent_model: String,
    /// Optional stronger model for task decomposition / sub-issue planning wakes.
    /// Falls back to `worker_model` when unset.
    #[serde(default)]
    pub planner_model: Option<String>,
    #[serde(default = "default_worker_model")]
    pub worker_model: String,
    /// Optional model override for Review Agent runs (defaults to `worker_model`).
    #[serde(default)]
    pub review_model: Option<String>,
    /// Optional model override for merge conflict resolution runs (defaults to `worker_model`).
    #[serde(default)]
    pub conflict_model: Option<String>,
    /// Optional model override for PR draft runs (defaults to `parent_model`).
    #[serde(default)]
    pub pr_draft_model: Option<String>,
    #[serde(default = "default_permission_mode")]
    pub permission_mode: String,
    /// Legacy location for top-level `max_concurrent_workers`; used as fallback when top-level is unset.
    #[serde(default)]
    pub max_concurrent_workers: Option<usize>,
    /// Effort level passed to `--effort` for Parent Orchestrator runs (default: "low").
    /// Set to "" to use Claude CLI's default.
    #[serde(default = "default_parent_effort")]
    pub parent_effort: Option<String>,
    /// Optional effort level passed to `--effort` for task decomposition / planning wakes.
    /// Falls back to `worker_effort` when unset.
    #[serde(default)]
    pub planner_effort: Option<String>,
    /// Optional effort level passed to `--effort` for Sub Workers (e.g. "medium", "high").
    #[serde(default)]
    pub worker_effort: Option<String>,
    /// Optional effort level passed to `--effort` for Review Agent runs (defaults to `worker_effort`).
    #[serde(default)]
    pub review_effort: Option<String>,
    /// Optional effort level passed to `--effort` for merge conflict resolution runs (defaults to "low").
    #[serde(default)]
    pub conflict_effort: Option<String>,
    /// Optional effort level passed to `--effort` for PR draft runs (defaults to `parent_effort`).
    #[serde(default)]
    pub pr_draft_effort: Option<String>,
    /// Optional per-run USD budget cap passed to `--max-budget-usd` for Sub Workers.
    #[serde(default)]
    pub worker_max_budget_usd: Option<f64>,
    /// Maximum number of recent `Recorded Decisions` injected into parent/worker prompts (0 = unlimited).
    #[serde(default = "default_parent_max_decisions")]
    pub parent_max_decisions: usize,
    /// nono profile for this harness; overrides `[sandbox] profile`.
    #[serde(default)]
    pub sandbox_profile: Option<String>,
}

impl Default for ClaudeConfig {
    fn default() -> Self {
        Self {
            binary: default_claude_bin(),
            parent_model: default_parent_model(),
            planner_model: None,
            worker_model: default_worker_model(),
            review_model: None,
            conflict_model: None,
            pr_draft_model: None,
            permission_mode: default_permission_mode(),
            max_concurrent_workers: None,
            parent_effort: default_parent_effort(),
            planner_effort: None,
            worker_effort: None,
            review_effort: None,
            conflict_effort: None,
            pr_draft_effort: None,
            worker_max_budget_usd: None,
            parent_max_decisions: default_parent_max_decisions(),
            sandbox_profile: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntigravityConfig {
    #[serde(default = "default_antigravity_bin")]
    pub binary: String,
    /// Empty uses the CLI's default model.
    #[serde(default = "default_antigravity_parent_model")]
    pub parent_model: String,
    /// Optional stronger model for task decomposition / sub-issue planning wakes.
    /// Falls back to `worker_model` when unset.
    #[serde(default)]
    pub planner_model: Option<String>,
    /// Empty uses the CLI's default model.
    #[serde(default = "default_antigravity_worker_model")]
    pub worker_model: String,
    /// Optional model override for Review Agent runs (defaults to `worker_model`).
    #[serde(default)]
    pub review_model: Option<String>,
    /// Optional model override for merge conflict resolution runs (defaults to `worker_model`).
    #[serde(default)]
    pub conflict_model: Option<String>,
    /// Optional model override for PR draft runs (defaults to `parent_model`).
    #[serde(default)]
    pub pr_draft_model: Option<String>,
    /// Optional effort level passed to `--effort` for Parent Orchestrator runs.
    #[serde(default)]
    pub parent_effort: Option<String>,
    /// Optional effort level passed to `--effort` for planning wakes (defaults to `worker_effort`).
    #[serde(default)]
    pub planner_effort: Option<String>,
    /// Optional effort level passed to `--effort` for Sub Workers (e.g. "low", "medium", "high", "xhigh", "max").
    #[serde(default)]
    pub worker_effort: Option<String>,
    /// Optional effort level passed to `--effort` for Review Agent runs (defaults to `worker_effort`).
    #[serde(default)]
    pub review_effort: Option<String>,
    /// Optional effort level passed to `--effort` for merge conflict resolution runs (defaults to "low").
    #[serde(default)]
    pub conflict_effort: Option<String>,
    /// Optional effort level passed to `--effort` for PR draft runs (defaults to `parent_effort`).
    #[serde(default)]
    pub pr_draft_effort: Option<String>,
    /// Passed to `--mode` for Sub Workers (`accept-edits`, `auto`, `plan`); empty uses the CLI default.
    #[serde(default)]
    pub mode: String,
    /// Passes `--dangerously-skip-permissions` to Sub Workers so headless runs can execute commands.
    #[serde(default)]
    pub dangerously_skip_permissions: bool,
    /// nono profile for this harness; overrides `[sandbox] profile`.
    #[serde(default)]
    pub sandbox_profile: Option<String>,
}

impl Default for AntigravityConfig {
    fn default() -> Self {
        Self {
            binary: default_antigravity_bin(),
            parent_model: default_antigravity_parent_model(),
            planner_model: None,
            worker_model: default_antigravity_worker_model(),
            review_model: None,
            conflict_model: None,
            pr_draft_model: None,
            parent_effort: None,
            planner_effort: None,
            worker_effort: None,
            review_effort: None,
            conflict_effort: None,
            pr_draft_effort: None,
            mode: String::new(),
            dangerously_skip_permissions: false,
            sandbox_profile: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexConfig {
    #[serde(default = "default_codex_bin")]
    pub binary: String,
    /// Empty uses the model from `~/.codex/config.toml`.
    #[serde(default = "default_codex_parent_model")]
    pub parent_model: String,
    /// Optional stronger model for task decomposition / sub-issue planning wakes.
    /// Falls back to `worker_model` when unset.
    #[serde(default)]
    pub planner_model: Option<String>,
    /// Empty uses the model from `~/.codex/config.toml`.
    #[serde(default = "default_codex_worker_model")]
    pub worker_model: String,
    /// Optional model override for Review Agent runs (defaults to `worker_model`).
    #[serde(default)]
    pub review_model: Option<String>,
    /// Optional model override for merge conflict resolution runs (defaults to `worker_model`).
    #[serde(default)]
    pub conflict_model: Option<String>,
    /// Optional model override for PR draft runs (defaults to `parent_model`).
    #[serde(default)]
    pub pr_draft_model: Option<String>,
    /// Optional reasoning effort passed as `-c model_reasoning_effort="..."` for Parent Orchestrator runs.
    #[serde(default)]
    pub parent_effort: Option<String>,
    /// Optional reasoning effort for planning wakes (defaults to `worker_effort`).
    #[serde(default)]
    pub planner_effort: Option<String>,
    /// Optional reasoning effort passed as `-c model_reasoning_effort="..."` for Sub Workers.
    #[serde(default)]
    pub worker_effort: Option<String>,
    /// Optional reasoning effort for Review Agent runs (defaults to `worker_effort`).
    #[serde(default)]
    pub review_effort: Option<String>,
    /// Optional reasoning effort for merge conflict resolution runs (defaults to "low").
    #[serde(default)]
    pub conflict_effort: Option<String>,
    /// Optional reasoning effort for PR draft runs (defaults to `parent_effort`).
    #[serde(default)]
    pub pr_draft_effort: Option<String>,
    /// Codex `sandbox_mode` for Sub Workers (`read-only`, `workspace-write`, `danger-full-access`).
    /// Parents always run `read-only`.
    #[serde(default = "default_codex_sandbox")]
    pub sandbox: String,
    /// nono profile for this harness; overrides `[sandbox] profile`.
    #[serde(default)]
    pub sandbox_profile: Option<String>,
}

impl Default for CodexConfig {
    fn default() -> Self {
        Self {
            binary: default_codex_bin(),
            parent_model: default_codex_parent_model(),
            planner_model: None,
            worker_model: default_codex_worker_model(),
            review_model: None,
            conflict_model: None,
            pr_draft_model: None,
            parent_effort: None,
            planner_effort: None,
            worker_effort: None,
            review_effort: None,
            conflict_effort: None,
            pr_draft_effort: None,
            sandbox: default_codex_sandbox(),
            sandbox_profile: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrokConfig {
    #[serde(default = "default_grok_bin")]
    pub binary: String,
    #[serde(default = "default_grok_parent_model")]
    pub parent_model: String,
    /// Optional stronger model for task decomposition / sub-issue planning wakes.
    /// Falls back to `worker_model` when unset.
    #[serde(default)]
    pub planner_model: Option<String>,
    #[serde(default = "default_grok_worker_model")]
    pub worker_model: String,
    /// Optional model override for Review Agent runs (defaults to `worker_model`).
    #[serde(default)]
    pub review_model: Option<String>,
    /// Optional model override for merge conflict resolution runs (defaults to `worker_model`).
    #[serde(default)]
    pub conflict_model: Option<String>,
    /// Optional model override for PR draft runs (defaults to `parent_model`).
    #[serde(default)]
    pub pr_draft_model: Option<String>,
    /// Optional reasoning effort passed to `--effort` for Parent Orchestrator runs.
    #[serde(default)]
    pub parent_effort: Option<String>,
    /// Optional reasoning effort for planning wakes (defaults to `worker_effort`).
    #[serde(default)]
    pub planner_effort: Option<String>,
    /// Optional reasoning effort passed to `--effort` for Sub Workers.
    #[serde(default)]
    pub worker_effort: Option<String>,
    /// Optional reasoning effort for Review Agent runs (defaults to `worker_effort`).
    #[serde(default)]
    pub review_effort: Option<String>,
    /// Optional reasoning effort for merge conflict resolution runs (defaults to "low").
    #[serde(default)]
    pub conflict_effort: Option<String>,
    /// Optional reasoning effort for PR draft runs (defaults to `parent_effort`).
    #[serde(default)]
    pub pr_draft_effort: Option<String>,
    #[serde(default = "default_permission_mode")]
    pub permission_mode: String,
    /// nono profile for this harness; overrides `[sandbox] profile`.
    #[serde(default)]
    pub sandbox_profile: Option<String>,
}

impl Default for GrokConfig {
    fn default() -> Self {
        Self {
            binary: default_grok_bin(),
            parent_model: default_grok_parent_model(),
            planner_model: None,
            worker_model: default_grok_worker_model(),
            review_model: None,
            conflict_model: None,
            pr_draft_model: None,
            parent_effort: None,
            planner_effort: None,
            worker_effort: None,
            review_effort: None,
            conflict_effort: None,
            pr_draft_effort: None,
            permission_mode: default_permission_mode(),
            sandbox_profile: None,
        }
    }
}

/// Launch settings of the harness selected by `KuraConfig::harness`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSettings {
    pub backend: AgentBackend,
    pub parent_model: String,
    pub planner_model: String,
    pub worker_model: String,
    pub review_model: String,
    pub conflict_model: String,
    pub pr_draft_model: String,
    pub parent_effort: Option<String>,
    pub planner_effort: Option<String>,
    pub worker_effort: Option<String>,
    pub review_effort: Option<String>,
    pub conflict_effort: Option<String>,
    pub pr_draft_effort: Option<String>,
    pub permission_mode: String,
}

pub(super) fn normalize_effort(effort: &Option<String>) -> Option<String> {
    effort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
