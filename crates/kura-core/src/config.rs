use crate::model::{AgentBackend, HarnessWorkerDefaults, RepoId, Repository};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KuraConfig {
    /// Agent CLI that runs parent and worker sessions (`"claude-code"`, `"antigravity"`, `"codex"`, or `"grok-build"`).
    #[serde(default)]
    pub harness: AgentBackend,
    /// Maximum number of Sub Workers running concurrently across all repositories (default: 3).
    /// Takes precedence over the legacy `[claude].max_concurrent_workers` if both are set.
    #[serde(default)]
    pub max_concurrent_workers: Option<usize>,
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
    pub repos: Vec<RepoConfig>,
}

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewMode {
    /// Use GitHub PR if the repo has a GitHub remote and `gh` is authenticated, otherwise local review.
    #[default]
    Auto,
    /// Always use GitHub Pull Requests.
    GithubPr,
    /// Always use local review (diff + merge into default_branch).
    Local,
}

impl ReviewMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::GithubPr => "github_pr",
            Self::Local => "local",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrCreationMode {
    /// Safe default: user manually triggers PR creation from TUI (`P`).
    #[default]
    Manual,
    /// Automatically push and open a Draft PR when a Sub Worker finishes cleanly.
    AutoDraft,
    /// Automatically push and open a Ready PR when a Sub Worker finishes cleanly.
    Auto,
}

impl PrCreationMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::AutoDraft => "auto_draft",
            Self::Auto => "auto",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalMergeStrategy {
    #[default]
    Merge,
    Squash,
    FfOnly,
}

impl LocalMergeStrategy {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Squash => "squash",
            Self::FfOnly => "ff_only",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewConfig {
    #[serde(default)]
    pub mode: ReviewMode,
    #[serde(default)]
    pub pr_creation: PrCreationMode,
    #[serde(default)]
    pub local_merge_strategy: LocalMergeStrategy,
    #[serde(default = "default_cleanup_worktree")]
    pub cleanup_worktree_on_approve: bool,
    /// Automatically launch a Review Agent when a task transitions to `InReview`.
    #[serde(default = "default_auto_review")]
    pub auto_review: bool,
    /// Maximum number of automatic worker fix rounds triggered by Review Agent feedback (0 = report only).
    #[serde(default = "default_max_auto_fix_rounds")]
    pub max_auto_fix_rounds: u32,
    /// Optional external command for local review (e.g. `rui --local`, `lazygit`).
    /// Placeholders: `{worktree}`, `{repo}`, `{base}`, `{branch}`, `{issue_key}`.
    pub viewer_command: Option<String>,
    /// Optional external command for GitHub PR review (e.g. `rui {pr_url}`).
    /// Placeholders: `{pr_url}`, `{worktree}`, `{repo}`, `{base}`, `{branch}`, `{issue_key}`.
    pub pr_viewer_command: Option<String>,
}

impl Default for ReviewConfig {
    fn default() -> Self {
        Self {
            mode: ReviewMode::default(),
            pr_creation: PrCreationMode::default(),
            local_merge_strategy: LocalMergeStrategy::default(),
            cleanup_worktree_on_approve: default_cleanup_worktree(),
            auto_review: default_auto_review(),
            max_auto_fix_rounds: default_max_auto_fix_rounds(),
            viewer_command: None,
            pr_viewer_command: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxBackendKind {
    /// Run Claude Code directly.
    #[default]
    None,
    /// Wrap with `nono run` (Linux / macOS).
    Nono,
    /// Wrap with Agent Safehouse `safehouse` (macOS only).
    Safehouse,
}

impl SandboxBackendKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Nono => "nono",
            Self::Safehouse => "safehouse",
        }
    }
}

/// Sandbox tool that wraps every agent process kura launches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxConfig {
    #[serde(default)]
    pub backend: SandboxBackendKind,
    /// Sandbox tool binary (default: `nono` / `safehouse`).
    pub binary: Option<String>,
    /// nono profile name or path passed to `--profile`.
    pub profile: Option<String>,
    /// Extra read-write directories besides the agent's working directory.
    #[serde(default)]
    pub allow_dirs: Vec<String>,
    /// Extra arguments inserted before `--` in the sandbox command.
    #[serde(default)]
    pub extra_args: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearWorkspaceConfig {
    /// Linear API key directly (optional; prefer `api_key_env`)
    pub api_key: Option<String>,
    /// Environment variable name holding the Linear API key
    pub api_key_env: Option<String>,
    /// Optional Linear label filter override for this workspace.
    /// Unset (`None`) inherits `[linear].label`; empty string (`""`) disables the label filter.
    pub label: Option<String>,
    /// Optional Linear assignee filter override for this workspace.
    /// Unset (`None`) inherits `[linear].assignee`; empty list (`[]`) or `""` disables the filter.
    #[serde(default, deserialize_with = "deserialize_opt_string_or_vec")]
    pub assignee: Option<Vec<String>>,
}

impl LinearWorkspaceConfig {
    pub fn resolve_api_key(&self) -> Option<String> {
        if let Some(k) = &self.api_key
            && !k.trim().is_empty()
        {
            return Some(k.trim().to_string());
        }
        let env_name = self
            .api_key_env
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())?;
        std::env::var(env_name)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }
}

/// Effective Linear connection and filter settings for a single workspace (`None` = default `[linear]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLinearWorkspace {
    pub name: Option<String>,
    pub api_key: Option<String>,
    pub api_key_env: Option<String>,
    pub label: Option<String>,
    pub assignee: Vec<String>,
    /// True when a repository references a workspace name not present in `[linear.workspaces]`.
    pub undefined: bool,
}

impl ResolvedLinearWorkspace {
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or("default")
    }

    pub fn normalized_label(&self) -> Option<&str> {
        self.label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn normalized_assignees(&self) -> Vec<&str> {
        self.assignee
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn assignee_filter_display(&self) -> Option<String> {
        let assignees = self.normalized_assignees();
        if assignees.is_empty() {
            None
        } else {
            Some(assignees.join(", "))
        }
    }

    pub fn api_key_hint(&self) -> String {
        if let Some(name) = &self.name {
            if self.undefined {
                return format!(
                    "Linear workspace '{name}' is not defined in [linear.workspaces] in config.toml"
                );
            }
            if let Some(env_name) = self
                .api_key_env
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return format!(
                    "Export {env_name} or set linear.workspaces.{name}.api_key in config.toml"
                );
            }
            return format!(
                "Set linear.workspaces.{name}.api_key_env or linear.workspaces.{name}.api_key in config.toml"
            );
        }
        let env_name = self.api_key_env.as_deref().unwrap_or("LINEAR_API_KEY");
        format!("Export {env_name} or set linear.api_key in config.toml")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearConfig {
    /// Linear API key directly (optional; prefer `api_key_env`)
    pub api_key: Option<String>,
    /// Environment variable name holding the Linear API key (default: LINEAR_API_KEY)
    #[serde(default = "default_linear_env")]
    pub api_key_env: String,
    /// Optional Linear label filter (e.g. "kura") to scope synced parent issues
    pub label: Option<String>,
    /// Optional Linear assignee filter to scope synced parent issues.
    /// Accepts a single value or a list of values: `"me"` (API key viewer),
    /// email address, display name, or full name.
    #[serde(default, deserialize_with = "deserialize_string_or_vec")]
    pub assignee: Vec<String>,
    /// Auto-sync interval in seconds (0 disables periodic auto-sync)
    #[serde(default = "default_sync_interval")]
    pub sync_interval_secs: u64,
    /// Named Linear workspaces (`[linear.workspaces.<name>]`), referenced by `[[repos]] linear_workspace`.
    #[serde(default)]
    pub workspaces: BTreeMap<String, LinearWorkspaceConfig>,
}

impl Default for LinearConfig {
    fn default() -> Self {
        Self {
            api_key: None,
            api_key_env: default_linear_env(),
            label: None,
            assignee: Vec::new(),
            sync_interval_secs: default_sync_interval(),
            workspaces: BTreeMap::new(),
        }
    }
}

impl LinearConfig {
    pub fn resolve_api_key(&self) -> Option<String> {
        if let Some(k) = &self.api_key
            && !k.trim().is_empty()
        {
            return Some(k.trim().to_string());
        }
        std::env::var(&self.api_key_env)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    pub fn resolve_workspace(&self, name: Option<&str>) -> ResolvedLinearWorkspace {
        let Some(ws_name) = name.map(str::trim).filter(|s| !s.is_empty()) else {
            return ResolvedLinearWorkspace {
                name: None,
                api_key: self.resolve_api_key(),
                api_key_env: Some(self.api_key_env.clone()),
                label: self.label.clone(),
                assignee: self.assignee.clone(),
                undefined: false,
            };
        };

        match self.workspaces.get(ws_name) {
            Some(ws) => ResolvedLinearWorkspace {
                name: Some(ws_name.to_string()),
                api_key: ws.resolve_api_key(),
                api_key_env: ws.api_key_env.clone(),
                label: match &ws.label {
                    Some(l) => Some(l.clone()),
                    None => self.label.clone(),
                },
                assignee: match &ws.assignee {
                    Some(a) => a.clone(),
                    None => self.assignee.clone(),
                },
                undefined: false,
            },
            None => ResolvedLinearWorkspace {
                name: Some(ws_name.to_string()),
                api_key: None,
                api_key_env: None,
                label: self.label.clone(),
                assignee: self.assignee.clone(),
                undefined: true,
            },
        }
    }

    pub fn normalized_assignees(&self) -> Vec<&str> {
        self.assignee
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn assignee_filter_display(&self) -> Option<String> {
        let assignees = self.normalized_assignees();
        if assignees.is_empty() {
            None
        } else {
            Some(assignees.join(", "))
        }
    }
}

fn deserialize_opt_string_or_vec<'de, D>(
    deserializer: D,
) -> std::result::Result<Option<Vec<String>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct OptStringOrVec;

    impl<'de> serde::de::Visitor<'de> for OptStringOrVec {
        type Value = Option<Vec<String>>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("null, a string, or a list of strings")
        }

        fn visit_none<E>(self) -> std::result::Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(None)
        }

        fn visit_unit<E>(self) -> std::result::Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(None)
        }

        fn visit_str<E>(self, value: &str) -> std::result::Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(Some(vec![value.to_string()]))
        }

        fn visit_string<E>(self, value: String) -> std::result::Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(Some(vec![value]))
        }

        fn visit_seq<A>(self, mut seq: A) -> std::result::Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            let mut values = Vec::new();
            while let Some(item) = seq.next_element::<String>()? {
                values.push(item);
            }
            Ok(Some(values))
        }
    }

    deserializer.deserialize_any(OptStringOrVec)
}

fn deserialize_string_or_vec<'de, D>(deserializer: D) -> std::result::Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct StringOrVec;

    impl<'de> serde::de::Visitor<'de> for StringOrVec {
        type Value = Vec<String>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a string or a list of strings")
        }

        fn visit_str<E>(self, value: &str) -> std::result::Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(vec![value.to_string()])
        }

        fn visit_string<E>(self, value: String) -> std::result::Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            Ok(vec![value])
        }

        fn visit_seq<A>(self, mut seq: A) -> std::result::Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            let mut values = Vec::new();
            while let Some(item) = seq.next_element::<String>()? {
                values.push(item);
            }
            Ok(values)
        }
    }

    deserializer.deserialize_any(StringOrVec)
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
    #[serde(default = "default_permission_mode")]
    pub permission_mode: String,
    /// Legacy location for top-level `max_concurrent_workers`; used as fallback when top-level is unset.
    #[serde(default)]
    pub max_concurrent_workers: Option<usize>,
    /// Effort level passed to `--effort` for Parent Orchestrator & PR draft one-shot runs (default: "low").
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
            permission_mode: default_permission_mode(),
            max_concurrent_workers: None,
            parent_effort: default_parent_effort(),
            planner_effort: None,
            worker_effort: None,
            review_effort: None,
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
    /// Optional effort level passed to `--effort` for Sub Workers (e.g. "low", "medium", "high", "xhigh", "max").
    #[serde(default)]
    pub worker_effort: Option<String>,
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
            worker_effort: None,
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
    /// Optional reasoning effort passed as `-c model_reasoning_effort="..."` for Sub Workers.
    #[serde(default)]
    pub worker_effort: Option<String>,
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
            worker_effort: None,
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
    /// Optional reasoning effort passed to `--effort` for Sub Workers.
    #[serde(default)]
    pub worker_effort: Option<String>,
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
            worker_effort: None,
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
    pub parent_effort: Option<String>,
    pub planner_effort: Option<String>,
    pub worker_effort: Option<String>,
    pub review_effort: Option<String>,
    pub permission_mode: String,
}

fn normalize_effort(effort: &Option<String>) -> Option<String> {
    effort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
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
}

impl RepoConfig {
    pub fn effective_review_mode(&self, global: ReviewMode) -> ReviewMode {
        self.review_mode.unwrap_or(global)
    }

    pub fn normalized_linear_workspace(&self) -> Option<&str> {
        self.linear_workspace
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn to_repository(&self) -> Repository {
        Repository {
            id: RepoId(self.id.clone()),
            name: self.name.clone(),
            local_path: expand_tilde(&self.path).to_string_lossy().to_string(),
            default_branch: self.default_branch.clone(),
            linear_team: self.linear_team.clone(),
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

    pub fn agent_settings_for(&self, harness: AgentBackend) -> AgentSettings {
        fn resolve_review_model(override_model: &Option<String>, fallback: &str) -> String {
            override_model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| fallback.to_string())
        }
        match harness {
            AgentBackend::Antigravity => {
                let worker_effort = normalize_effort(&self.antigravity.worker_effort);
                AgentSettings {
                    backend: AgentBackend::Antigravity,
                    parent_model: self.antigravity.parent_model.clone(),
                    planner_model: self
                        .antigravity
                        .planner_model
                        .clone()
                        .unwrap_or_else(|| self.antigravity.worker_model.clone()),
                    worker_model: self.antigravity.worker_model.clone(),
                    review_model: resolve_review_model(
                        &self.antigravity.review_model,
                        &self.antigravity.worker_model,
                    ),
                    parent_effort: None,
                    planner_effort: None,
                    worker_effort,
                    review_effort: None,
                    permission_mode: self.antigravity.mode.clone(),
                }
            }
            AgentBackend::Codex => {
                let worker_effort = normalize_effort(&self.codex.worker_effort);
                AgentSettings {
                    backend: AgentBackend::Codex,
                    parent_model: self.codex.parent_model.clone(),
                    planner_model: self
                        .codex
                        .planner_model
                        .clone()
                        .unwrap_or_else(|| self.codex.worker_model.clone()),
                    worker_model: self.codex.worker_model.clone(),
                    review_model: resolve_review_model(
                        &self.codex.review_model,
                        &self.codex.worker_model,
                    ),
                    parent_effort: None,
                    planner_effort: None,
                    worker_effort,
                    review_effort: None,
                    permission_mode: self.codex.sandbox.clone(),
                }
            }
            AgentBackend::GrokBuild => {
                let worker_effort = normalize_effort(&self.grok.worker_effort);
                AgentSettings {
                    backend: AgentBackend::GrokBuild,
                    parent_model: self.grok.parent_model.clone(),
                    planner_model: self
                        .grok
                        .planner_model
                        .clone()
                        .unwrap_or_else(|| self.grok.worker_model.clone()),
                    worker_model: self.grok.worker_model.clone(),
                    review_model: resolve_review_model(
                        &self.grok.review_model,
                        &self.grok.worker_model,
                    ),
                    parent_effort: None,
                    planner_effort: None,
                    worker_effort,
                    review_effort: None,
                    permission_mode: self.grok.permission_mode.clone(),
                }
            }
            AgentBackend::ClaudeCode | AgentBackend::Simulated => {
                let worker_effort = normalize_effort(&self.claude.worker_effort);
                let planner_effort =
                    normalize_effort(&self.claude.planner_effort).or_else(|| worker_effort.clone());
                let review_effort =
                    normalize_effort(&self.claude.review_effort).or_else(|| worker_effort.clone());
                AgentSettings {
                    backend: AgentBackend::ClaudeCode,
                    parent_model: self.claude.parent_model.clone(),
                    planner_model: self
                        .claude
                        .planner_model
                        .clone()
                        .unwrap_or_else(|| self.claude.worker_model.clone()),
                    worker_model: self.claude.worker_model.clone(),
                    review_model: resolve_review_model(
                        &self.claude.review_model,
                        &self.claude.worker_model,
                    ),
                    parent_effort: normalize_effort(&self.claude.parent_effort),
                    planner_effort,
                    worker_effort,
                    review_effort,
                    permission_mode: self.claude.permission_mode.clone(),
                }
            }
        }
    }

    pub fn worker_defaults(&self) -> Vec<HarnessWorkerDefaults> {
        AgentBackend::LIVE_HARNESSES
            .into_iter()
            .map(|harness| {
                let s = self.agent_settings_for(harness);
                HarnessWorkerDefaults {
                    harness,
                    model: s.worker_model,
                    effort: s.worker_effort,
                }
            })
            .collect()
    }

    /// `[sandbox]` with the current harness's `sandbox_profile`, if set, as the profile.
    pub fn harness_sandbox(&self) -> SandboxConfig {
        self.harness_sandbox_for(self.harness)
    }

    /// `[sandbox]` with `harness`'s `sandbox_profile`, if set, as the profile.
    pub fn harness_sandbox_for(&self, harness: AgentBackend) -> SandboxConfig {
        let harness_profile = match harness {
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude.sandbox_profile,
            AgentBackend::Antigravity => &self.antigravity.sandbox_profile,
            AgentBackend::Codex => &self.codex.sandbox_profile,
            AgentBackend::GrokBuild => &self.grok.sandbox_profile,
        };
        let mut sandbox = self.sandbox.clone();
        if let Some(profile) = harness_profile {
            sandbox.profile = Some(profile.clone());
        }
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

    pub fn repositories(&self) -> Vec<Repository> {
        self.repos.iter().map(RepoConfig::to_repository).collect()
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
        if self.claude.binary != new_config.claude.binary {
            restart_notes.push("claude.binary");
        }
        if self.antigravity.binary != new_config.antigravity.binary
            || self.antigravity.dangerously_skip_permissions
                != new_config.antigravity.dangerously_skip_permissions
        {
            restart_notes.push("antigravity");
        }
        if self.codex.binary != new_config.codex.binary {
            restart_notes.push("codex.binary");
        }
        if self.grok.binary != new_config.grok.binary {
            restart_notes.push("grok.binary");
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

        let agent_lang_changed =
            existing_cfg.is_none_or(|c| c.agent_language != self.agent_language);
        if let Some(lang) = self.agent_language.as_deref() {
            doc["agent_language"] = value(lang);
        } else if agent_lang_changed {
            doc.remove("agent_language");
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
        }

        // [claude]
        if doc.contains_key("claude") || self.claude != ClaudeConfig::default() {
            let t = ensure_table(doc, "claude");
            t["binary"] = value(self.claude.binary.as_str());
            t["parent_model"] = value(self.claude.parent_model.as_str());
            t["worker_model"] = value(self.claude.worker_model.as_str());
            t["permission_mode"] = value(self.claude.permission_mode.as_str());
            if self.max_concurrent_workers.is_some() {
                t.remove("max_concurrent_workers");
            } else if let Some(n) = self.claude.max_concurrent_workers {
                t["max_concurrent_workers"] = value(n as i64);
            }
            set_opt_string(t, "parent_effort", &self.claude.parent_effort);
            set_opt_string(t, "worker_effort", &self.claude.worker_effort);
            match self.claude.worker_max_budget_usd {
                Some(b) => {
                    t["worker_max_budget_usd"] = value(b);
                }
                None => {
                    t.remove("worker_max_budget_usd");
                }
            }
            t["parent_max_decisions"] = value(self.claude.parent_max_decisions as i64);
            set_opt_string(t, "sandbox_profile", &self.claude.sandbox_profile);
        }

        // [antigravity]
        if doc.contains_key("antigravity") || self.antigravity != AntigravityConfig::default() {
            let t = ensure_table(doc, "antigravity");
            t["binary"] = value(self.antigravity.binary.as_str());
            t["parent_model"] = value(self.antigravity.parent_model.as_str());
            t["worker_model"] = value(self.antigravity.worker_model.as_str());
            t["mode"] = value(self.antigravity.mode.as_str());
            t["dangerously_skip_permissions"] =
                value(self.antigravity.dangerously_skip_permissions);
            set_opt_string(t, "sandbox_profile", &self.antigravity.sandbox_profile);
        }

        // [codex]
        if doc.contains_key("codex") || self.codex != CodexConfig::default() {
            let t = ensure_table(doc, "codex");
            t["binary"] = value(self.codex.binary.as_str());
            t["parent_model"] = value(self.codex.parent_model.as_str());
            t["worker_model"] = value(self.codex.worker_model.as_str());
            t["sandbox"] = value(self.codex.sandbox.as_str());
            set_opt_string(t, "sandbox_profile", &self.codex.sandbox_profile);
        }

        // [grok]
        if doc.contains_key("grok") || self.grok != GrokConfig::default() {
            let t = ensure_table(doc, "grok");
            t["binary"] = value(self.grok.binary.as_str());
            t["parent_model"] = value(self.grok.parent_model.as_str());
            t["worker_model"] = value(self.grok.worker_model.as_str());
            t["permission_mode"] = value(self.grok.permission_mode.as_str());
            set_opt_string(t, "sandbox_profile", &self.grok.sandbox_profile);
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
            t["pr_creation"] = value(self.review.pr_creation.label());
            t["local_merge_strategy"] = value(self.review.local_merge_strategy.label());
            t["cleanup_worktree_on_approve"] = value(self.review.cleanup_worktree_on_approve);
            set_opt_string(t, "viewer_command", &self.review.viewer_command);
            set_opt_string(t, "pr_viewer_command", &self.review.pr_viewer_command);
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

# Agent CLI for parent and worker sessions: "claude-code" (default), "antigravity", "codex", or "grok-build"
# harness = "codex"
# Maximum number of Sub Workers running concurrently across all repositories
max_concurrent_workers = 3
# Language for agent messages, reports, and attention requests (defaults to `[ui] language`)
# agent_language = "ja"

[linear]
# Set your Linear API key via `export LINEAR_API_KEY="lin_api_..."`
api_key_env = "LINEAR_API_KEY"
# Optional: restrict synced parent issues to those having this label
# label = "kura"
# Optional: restrict synced parent issues to specific assignee(s): "me", email, display name, or name
# assignee = "me"
sync_interval_secs = 60

# Optional: define additional Linear workspaces (referenced by `[[repos]] linear_workspace`)
# [linear.workspaces.work]
# api_key_env = "LINEAR_WORK_API_KEY"
# label = "kura"       # optional override (inherits [linear].label if unset; "" disables)
# assignee = "me"      # optional override (inherits [linear].assignee if unset; [] disables)

[claude]
binary = "claude"
# Parent orchestrator runs one-shot with --restricted to conserve rate limits
parent_model = "sonnet"
# Optional stronger model for task decomposition into Sub Issues (defaults to worker_model)
# planner_model = "opus"
worker_model = "opus"
# review_model = "opus"       # optional model override for Review Agent (defaults to worker_model)
permission_mode = "acceptEdits"
parent_effort = "low"
# planner_effort = "high"
# worker_effort = "high"
# review_effort = "medium"
# worker_max_budget_usd = 5.0
parent_max_decisions = 20

# Used when harness = "antigravity". Set a model to "" to use the CLI default.
# [antigravity]
# binary = "antigravity"
# parent_model = "gemini-4-neon-medium"
# planner_model = "gemini-4-neon-high"
# worker_model = "gemini-4-neon-high"
# mode = ""  # empty uses the CLI default; headless "accept-edits" denies shell commands
# dangerously_skip_permissions = false

# Used when harness = "codex". Set a model to "" to use ~/.codex/config.toml.
# `workspace-write` cannot commit inside a git worktree; use "danger-full-access" to allow it.
# [codex]
# binary = "codex"
# parent_model = "gpt-6.2-sol"
# planner_model = "gpt-6.2-astra"
# worker_model = "gpt-6.2-astra"
# sandbox = "workspace-write"

# Used when harness = "grok-build". Headless Grok refuses tool calls that need approval,
# so workers whose shell commands your Grok rules do not allow need "bypassPermissions".
# [grok]
# binary = "grok"
# parent_model = "grok-4.7-build-fast"
# planner_model = "grok-4.7"
# worker_model = "grok-4.7"
# permission_mode = "acceptEdits"

[storage]
db_path = "~/.local/share/kura/kura.db"
worktree_root = "~/.local/share/kura/worktrees"

[review]
# "auto" (GitHub PR if origin is GitHub & gh is authenticated, else local) | "github_pr" | "local"
mode = "auto"
# "manual" (default, press P in TUI) | "auto_draft" | "auto"
pr_creation = "manual"
# Local approve strategy: "merge" | "squash" | "ff_only"
local_merge_strategy = "merge"
cleanup_worktree_on_approve = true
# Automatically run a Review Agent when a task moves to In Review
auto_review = true
# Max automatic worker fix rounds on Review Agent feedback (0 = report only)
max_auto_fix_rounds = 2
# Optional external viewer commands (defaults: `git diff | $PAGER` and `gh pr view --web`):
# viewer_command = "rui --local"       # or "lazygit", "git diff {{base}}...HEAD | delta"
# pr_viewer_command = "rui {{pr_url}}"

[ui]
# Show Backlog issues in Tree and Board by default (toggle anytime with `b`)
show_backlog = true
# UI display language: "en" (default) | "ja" (also used as the default for `agent_language`)
language = "en"

[sandbox]
# Wrap the agent CLI in a sandbox tool: "none" | "nono" | "safehouse" (macOS only)
backend = "none"
# profile = "claude"          # nono only: --profile; `sandbox_profile` in a harness section overrides it
# allow_dirs = ["~/.cache"]   # extra read-write directories
# extra_args = []             # inserted before `--`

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

fn default_linear_env() -> String {
    "LINEAR_API_KEY".into()
}

fn default_sync_interval() -> u64 {
    60
}

fn default_claude_bin() -> String {
    "claude".into()
}

fn default_parent_model() -> String {
    "sonnet".into()
}

fn default_worker_model() -> String {
    "opus".into()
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

fn default_permission_mode() -> String {
    "acceptEdits".into()
}

fn default_max_workers() -> usize {
    3
}

fn default_parent_effort() -> Option<String> {
    Some("low".into())
}

fn default_parent_max_decisions() -> usize {
    20
}

fn default_antigravity_bin() -> String {
    "antigravity".into()
}

fn default_antigravity_parent_model() -> String {
    "gemini-4-neon-medium".into()
}

fn default_antigravity_worker_model() -> String {
    "gemini-4-neon-high".into()
}

fn default_codex_bin() -> String {
    "codex".into()
}

fn default_codex_parent_model() -> String {
    "gpt-6.2-sol".into()
}

fn default_codex_worker_model() -> String {
    "gpt-6.2-astra".into()
}

fn default_codex_sandbox() -> String {
    "workspace-write".into()
}

fn default_grok_bin() -> String {
    "grok".into()
}

fn default_grok_parent_model() -> String {
    "grok-4.7-build-fast".into()
}

fn default_grok_worker_model() -> String {
    "grok-4.7".into()
}

fn default_db_path() -> String {
    "~/.local/share/kura/kura.db".into()
}

fn default_worktree_root() -> String {
    "~/.local/share/kura/worktrees".into()
}

fn default_socket_path() -> String {
    "~/.local/share/kura/kura.sock".into()
}

fn default_daemon_log_path() -> String {
    "~/.local/share/kura/daemon.log".into()
}

fn default_branch() -> String {
    "main".into()
}

fn default_cleanup_worktree() -> bool {
    true
}

fn default_auto_review() -> bool {
    true
}

fn default_max_auto_fix_rounds() -> u32 {
    2
}

fn default_show_backlog() -> bool {
    true
}

fn default_ui_language() -> String {
    "en".into()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AgentBackend;

    #[test]
    fn harness_defaults_to_claude_code() {
        let explicit: KuraConfig = toml::from_str(r#"harness = "claude-code""#).unwrap();
        assert_eq!(explicit.harness, AgentBackend::ClaudeCode);
        let cfg: KuraConfig = toml::from_str("").unwrap();
        assert_eq!(cfg.harness, AgentBackend::ClaudeCode);
        let s = cfg.agent_settings();
        assert_eq!(s.backend, AgentBackend::ClaudeCode);
        assert_eq!(s.parent_model, "sonnet");
        assert_eq!(s.worker_model, "opus");
        assert_eq!(s.permission_mode, "acceptEdits");
        assert_eq!(cfg.claude.parent_effort.as_deref(), Some("low"));
        assert_eq!(cfg.claude.worker_effort, None);
        assert_eq!(cfg.claude.worker_max_budget_usd, None);
        assert_eq!(cfg.claude.parent_max_decisions, 20);
    }

    #[test]
    fn sandbox_profile_follows_the_harness() {
        let mut cfg: KuraConfig = toml::from_str(
            r#"
[sandbox]
backend = "nono"
profile = "shared"
allow_dirs = ["~/.cache"]

[claude]
sandbox_profile = "claude"

[antigravity]
sandbox_profile = "antigravity"

[grok]
sandbox_profile = "grok"
"#,
        )
        .unwrap();
        for (harness, profile) in [
            (AgentBackend::ClaudeCode, "claude"),
            (AgentBackend::Antigravity, "antigravity"),
            (AgentBackend::GrokBuild, "grok"),
            // No `[codex] sandbox_profile`, so `[sandbox] profile` applies.
            (AgentBackend::Codex, "shared"),
        ] {
            cfg.harness = harness;
            let sandbox = cfg.harness_sandbox();
            assert_eq!(sandbox.profile.as_deref(), Some(profile), "{harness:?}");
            assert_eq!(sandbox.backend, SandboxBackendKind::Nono);
            assert_eq!(sandbox.allow_dirs, ["~/.cache"]);
        }
    }

    #[test]
    fn claude_budget_and_effort_options_parse_from_toml() {
        let cfg: KuraConfig = toml::from_str(
            r#"
[claude]
parent_effort = "medium"
worker_effort = "high"
worker_max_budget_usd = 7.5
parent_max_decisions = 12
"#,
        )
        .unwrap();
        assert_eq!(cfg.claude.parent_effort.as_deref(), Some("medium"));
        assert_eq!(cfg.claude.worker_effort.as_deref(), Some("high"));
        assert_eq!(cfg.claude.worker_max_budget_usd, Some(7.5));
        assert_eq!(cfg.claude.parent_max_decisions, 12);
    }

    #[test]
    fn antigravity_harness_uses_antigravity_settings() {
        let defaults: KuraConfig = toml::from_str(r#"harness = "antigravity""#).unwrap();
        assert_eq!(defaults.harness, AgentBackend::Antigravity);
        assert_eq!(defaults.antigravity.binary, "antigravity");
        assert!(!defaults.antigravity.dangerously_skip_permissions);
        let ds = defaults.agent_settings();
        assert_eq!(ds.backend, AgentBackend::Antigravity);
        assert_eq!(ds.parent_model, "gemini-4-neon-medium");
        assert_eq!(ds.worker_model, "gemini-4-neon-high");
        // Headless `accept-edits` denies shell commands, so the default leaves the CLI's own mode.
        assert_eq!(ds.permission_mode, "");

        let cfg: KuraConfig = toml::from_str(
            r#"
harness = "antigravity"

[antigravity]
parent_model = ""
worker_model = "gemini-4-neon-xhigh"
dangerously_skip_permissions = true
"#,
        )
        .unwrap();
        assert!(cfg.antigravity.dangerously_skip_permissions);
        let s = cfg.agent_settings();
        assert_eq!(s.parent_model, "");
        assert_eq!(s.worker_model, "gemini-4-neon-xhigh");
    }

    #[test]
    fn codex_harness_uses_codex_settings() {
        let defaults: KuraConfig = toml::from_str(r#"harness = "codex""#).unwrap();
        assert_eq!(defaults.harness, AgentBackend::Codex);
        assert_eq!(defaults.codex.binary, "codex");
        let ds = defaults.agent_settings();
        assert_eq!(ds.backend, AgentBackend::Codex);
        assert_eq!(ds.parent_model, "gpt-6.2-sol");
        assert_eq!(ds.worker_model, "gpt-6.2-astra");
        assert_eq!(ds.permission_mode, "workspace-write");

        let cfg: KuraConfig = toml::from_str(
            r#"
harness = "codex"

[codex]
parent_model = ""
worker_model = "gpt-6.2-sol"
"#,
        )
        .unwrap();
        let s = cfg.agent_settings();
        assert_eq!(s.parent_model, "");
        assert_eq!(s.worker_model, "gpt-6.2-sol");
    }

    #[test]
    fn starter_config_lists_default_models_for_codex_and_antigravity() {
        let dir = std::env::temp_dir().join(format!("kura-starter-cfg-{}", std::process::id()));
        let path = dir.join("config.toml");
        KuraConfig::write_starter_config(&path, Path::new("/tmp/example-repo")).unwrap();
        let content = fs::read_to_string(&path).unwrap();
        let _ = fs::remove_dir_all(&dir);

        assert!(content.contains(r#"# parent_model = "gemini-4-neon-medium""#));
        assert!(content.contains(r#"# worker_model = "gemini-4-neon-high""#));
        assert!(content.contains(r#"# parent_model = "gpt-6.2-sol""#));
        assert!(content.contains(r#"# worker_model = "gpt-6.2-astra""#));

        // Top-level `max_concurrent_workers` must appear before the first `[section]`.
        let max_workers_pos = content.find("max_concurrent_workers = 3").unwrap();
        let first_section_pos = content.find("[linear]").unwrap();
        assert!(max_workers_pos < first_section_pos);
        let parsed: KuraConfig = toml::from_str(&content).unwrap();
        assert_eq!(parsed.max_concurrent_workers, Some(3));
        assert_eq!(parsed.claude.max_concurrent_workers, None);
        assert_eq!(parsed.max_concurrent_workers(), 3);
        assert!(parsed.ui.show_backlog);
        assert_eq!(parsed.ui.language, "en");
        assert_eq!(parsed.agent_language, None);
        assert_eq!(parsed.effective_agent_language(), "en");
        let agent_lang_pos = content.find("# agent_language =").unwrap();
        assert!(agent_lang_pos < first_section_pos);
        assert!(content.contains(r#"# assignee = "me""#));
        assert!(parsed.linear.assignee.is_empty());
    }

    #[test]
    fn max_concurrent_workers_prefers_top_level_and_falls_back_to_claude_section() {
        let default_cfg: KuraConfig = toml::from_str("").unwrap();
        assert_eq!(default_cfg.max_concurrent_workers(), 3);

        let top_level: KuraConfig = toml::from_str(
            r#"
harness = "codex"
max_concurrent_workers = 5
"#,
        )
        .unwrap();
        assert_eq!(top_level.max_concurrent_workers(), 5);

        let legacy: KuraConfig = toml::from_str(
            r#"
harness = "antigravity"

[claude]
max_concurrent_workers = 2
"#,
        )
        .unwrap();
        assert_eq!(legacy.max_concurrent_workers(), 2);

        let both: KuraConfig = toml::from_str(
            r#"
max_concurrent_workers = 4

[claude]
max_concurrent_workers = 1
"#,
        )
        .unwrap();
        assert_eq!(both.max_concurrent_workers(), 4);
    }

    #[test]
    fn grok_build_harness_reads_grok_section() {
        let cfg: KuraConfig = toml::from_str(
            r#"
harness = "grok-build"

[claude]
worker_model = "opus"

[grok]
binary = "/opt/grok"
worker_model = "grok-4.6"
permission_mode = "bypassPermissions"
"#,
        )
        .unwrap();
        assert_eq!(cfg.grok.binary, "/opt/grok");
        assert_eq!(
            cfg.agent_settings(),
            AgentSettings {
                backend: AgentBackend::GrokBuild,
                parent_model: "grok-4.7-build-fast".into(),
                planner_model: "grok-4.6".into(),
                worker_model: "grok-4.6".into(),
                review_model: "grok-4.6".into(),
                parent_effort: None,
                planner_effort: None,
                worker_effort: None,
                review_effort: None,
                permission_mode: "bypassPermissions".into(),
            }
        );
    }

    #[test]
    fn planner_model_and_effort_fall_back_to_worker_and_support_overrides() {
        let defaults: KuraConfig = toml::from_str("").unwrap();
        let ds = defaults.agent_settings();
        assert_eq!(ds.parent_model, "sonnet");
        assert_eq!(ds.planner_model, "opus");
        assert_eq!(ds.worker_model, "opus");
        assert_eq!(ds.planner_effort, None);

        let fallback_effort: KuraConfig = toml::from_str(
            r#"
[claude]
worker_model = "opus"
worker_effort = "high"
"#,
        )
        .unwrap();
        let fs = fallback_effort.agent_settings();
        assert_eq!(fs.planner_model, "opus");
        assert_eq!(fs.planner_effort.as_deref(), Some("high"));

        let overridden: KuraConfig = toml::from_str(
            r#"
[claude]
parent_model = "sonnet"
planner_model = "opus-4-6"
worker_model = "sonnet"
planner_effort = "max"
worker_effort = "medium"
"#,
        )
        .unwrap();
        let os = overridden.agent_settings();
        assert_eq!(os.parent_model, "sonnet");
        assert_eq!(os.planner_model, "opus-4-6");
        assert_eq!(os.worker_model, "sonnet");
        assert_eq!(os.planner_effort.as_deref(), Some("max"));
        assert_eq!(os.worker_effort.as_deref(), Some("medium"));

        let codex_override: KuraConfig = toml::from_str(
            r#"
harness = "codex"

[codex]
parent_model = "gpt-6.2-sol"
planner_model = "gpt-6.2-pro"
worker_model = "gpt-6.2-astra"
"#,
        )
        .unwrap();
        let cs = codex_override.agent_settings();
        assert_eq!(cs.planner_model, "gpt-6.2-pro");
        assert_eq!(cs.worker_model, "gpt-6.2-astra");
    }

    #[test]
    fn persisted_backend_names_are_unchanged() {
        // Sessions store `backend` as JSON in SQLite; the config aliases must not change it.
        assert_eq!(
            serde_json::to_string(&AgentBackend::ClaudeCode).unwrap(),
            "\"ClaudeCode\""
        );
        assert_eq!(
            serde_json::from_str::<AgentBackend>("\"ClaudeCode\"").unwrap(),
            AgentBackend::ClaudeCode
        );
        assert_eq!(
            serde_json::from_str::<AgentBackend>("\"Codex\"").unwrap(),
            AgentBackend::Codex
        );
    }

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

    #[test]
    fn linear_assignee_parses_unset_single_and_list_from_toml() {
        let unset: KuraConfig = toml::from_str("").unwrap();
        assert!(unset.linear.assignee.is_empty());
        assert!(unset.linear.normalized_assignees().is_empty());
        assert_eq!(unset.linear.assignee_filter_display(), None);

        let single: KuraConfig = toml::from_str(
            r#"
[linear]
assignee = "me"
"#,
        )
        .unwrap();
        assert_eq!(single.linear.assignee, vec!["me"]);
        assert_eq!(single.linear.normalized_assignees(), vec!["me"]);
        assert_eq!(
            single.linear.assignee_filter_display().as_deref(),
            Some("me")
        );

        let list: KuraConfig = toml::from_str(
            r#"
[linear]
assignee = [" me ", "", "alice@example.com", "  "]
"#,
        )
        .unwrap();
        assert_eq!(
            list.linear.normalized_assignees(),
            vec!["me", "alice@example.com"]
        );
        assert_eq!(
            list.linear.assignee_filter_display().as_deref(),
            Some("me, alice@example.com")
        );
    }

    #[test]
    fn review_agent_config_defaults_and_overrides() {
        let default_cfg: KuraConfig = toml::from_str("").unwrap();
        assert!(default_cfg.review.auto_review);
        assert_eq!(default_cfg.review.max_auto_fix_rounds, 2);
        let default_settings = default_cfg.agent_settings();
        assert_eq!(default_settings.review_model, "opus");
        assert_eq!(default_settings.review_effort, None);

        let custom: KuraConfig = toml::from_str(
            r#"
[claude]
worker_model = "opus"
review_model = "sonnet"
review_effort = "high"

[review]
auto_review = false
max_auto_fix_rounds = 4
"#,
        )
        .unwrap();
        assert!(!custom.review.auto_review);
        assert_eq!(custom.review.max_auto_fix_rounds, 4);
        let custom_settings = custom.agent_settings();
        assert_eq!(custom_settings.review_model, "sonnet");
        assert_eq!(custom_settings.review_effort.as_deref(), Some("high"));
    }

    #[cfg(unix)]
    #[test]
    fn save_preserving_comments_keeps_file_mode() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!(
            "kura-save-cfg-mode-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "max_concurrent_workers = 3\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

        let mut cfg = KuraConfig::load(&path).unwrap();
        cfg.max_concurrent_workers = Some(5);
        cfg.save_preserving_comments(&path).unwrap();

        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);

        let fresh = dir.join("fresh.toml");
        cfg.save_preserving_comments(&fresh).unwrap();
        let mode = fs::metadata(&fresh).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[test]
    fn save_preserving_comments_roundtrips_and_keeps_comments() {
        let dir = std::env::temp_dir().join(format!(
            "kura-save-cfg-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");

        let original = r#"# Top-level user comment
max_concurrent_workers = 3

[linear]
# Keep this comment
api_key_env = "LINEAR_API_KEY"
label = "kura"
sync_interval_secs = 60

[review]
mode = "auto"
pr_creation = "manual"
local_merge_strategy = "merge"
cleanup_worktree_on_approve = true

[ui]
show_backlog = true

[[repos]]
id = "app"
name = "my-app"
path = "/tmp/my-app"
default_branch = "main"
linear_team = "ENG"
"#;
        fs::write(&path, original).unwrap();

        let mut cfg = KuraConfig::load(&path).unwrap();
        cfg.harness = AgentBackend::Codex;
        cfg.max_concurrent_workers = Some(5);
        cfg.linear.label = Some("team-a".into());
        cfg.linear.assignee = vec!["me".into(), "alice@example.com".into()];
        cfg.review.pr_creation = PrCreationMode::AutoDraft;
        cfg.ui.show_backlog = false;
        cfg.codex.worker_model = "gpt-6.2-sol".into();

        cfg.save_preserving_comments(&path).unwrap();

        let written = fs::read_to_string(&path).unwrap();
        assert!(written.contains("# Top-level user comment"));
        assert!(written.contains("# Keep this comment"));
        assert!(written.contains("[codex]"));
        assert!(!written.contains("[grok]"));

        let reloaded = KuraConfig::load(&path).unwrap();
        assert_eq!(reloaded, cfg);

        // Now add a repository and verify [[repos]] round-trips
        cfg.repos.push(RepoConfig {
            id: "api".into(),
            name: "my-api".into(),
            path: "/tmp/my-api".into(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "API".into(),
            linear_label: Some("repo:api".into()),
            review_mode: Some(ReviewMode::Local),
        });
        cfg.save_preserving_comments(&path).unwrap();
        let reloaded2 = KuraConfig::load(&path).unwrap();
        assert_eq!(reloaded2, cfg);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restart_required_changes_flags_only_restart_bound_fields() {
        let base = KuraConfig::default();
        let mut hot = base.clone();
        hot.max_concurrent_workers = Some(6);
        hot.linear.sync_interval_secs = 30;
        hot.review.mode = ReviewMode::Local;
        hot.ui.show_backlog = false;
        assert!(base.restart_required_changes(&hot).is_empty());

        let mut needs_restart = base.clone();
        needs_restart.claude.binary = "/custom/claude".into();
        needs_restart.storage.socket_path = "/tmp/other.sock".into();
        let notes = base.restart_required_changes(&needs_restart);
        assert!(notes.contains(&"claude.binary"));
        assert!(notes.contains(&"storage.socket_path"));
    }

    #[test]
    fn linear_workspaces_parse_inherit_override_and_group_repos() {
        let cfg: KuraConfig = toml::from_str(
            r#"
[linear]
api_key = "lin_default"
label = "kura"
assignee = "me"

[linear.workspaces.work]
api_key = "lin_work"
label = "ship"
assignee = ["alice@example.com", "bob"]

[linear.workspaces.oss]
api_key = "lin_oss"
label = ""
assignee = []

[linear.workspaces.inherit_filters]
api_key = "lin_inherit"

[linear.workspaces.missing_key]
api_key_env = "KURA_TEST_UNSET_WORKSPACE_KEY"

[[repos]]
id = "personal"
name = "personal"
path = "/tmp/personal"
linear_team = "SIX"

[[repos]]
id = "work-api"
name = "work-api"
path = "/tmp/work-api"
linear_workspace = "work"
linear_team = "ENG"
linear_label = "repo:api"

[[repos]]
id = "work-web"
name = "work-web"
path = "/tmp/work-web"
linear_workspace = "work"
linear_team = "ENG"
linear_label = "repo:web"

[[repos]]
id = "oss-repo"
name = "oss-repo"
path = "/tmp/oss"
linear_workspace = "oss"
linear_team = "OSS"

[[repos]]
id = "inherit-repo"
name = "inherit-repo"
path = "/tmp/inherit"
linear_workspace = "inherit_filters"
linear_team = "INH"

[[repos]]
id = "broken-repo"
name = "broken-repo"
path = "/tmp/broken"
linear_workspace = "does-not-exist"
linear_team = "ERR"
"#,
        )
        .unwrap();

        let groups = cfg.linear_workspace_groups();
        let names: Vec<&str> = groups.iter().map(|(ws, _)| ws.display_name()).collect();
        // Default workspace comes first, followed by named workspaces alphabetically.
        assert_eq!(
            names,
            vec![
                "default",
                "does-not-exist",
                "inherit_filters",
                "oss",
                "work"
            ]
        );

        let default_ws = &groups[0].0;
        assert_eq!(default_ws.api_key.as_deref(), Some("lin_default"));
        assert_eq!(default_ws.normalized_label(), Some("kura"));
        assert_eq!(default_ws.normalized_assignees(), vec!["me"]);
        assert!(!default_ws.undefined);

        let undefined_ws = &groups[1].0;
        assert!(undefined_ws.undefined);
        assert_eq!(undefined_ws.api_key, None);
        assert!(undefined_ws.api_key_hint().contains("does-not-exist"));

        let inherit_ws = &groups[2].0;
        assert_eq!(inherit_ws.api_key.as_deref(), Some("lin_inherit"));
        assert_eq!(inherit_ws.normalized_label(), Some("kura"));
        assert_eq!(inherit_ws.normalized_assignees(), vec!["me"]);

        let oss_ws = &groups[3].0;
        assert_eq!(oss_ws.api_key.as_deref(), Some("lin_oss"));
        assert_eq!(oss_ws.normalized_label(), None);
        assert!(oss_ws.normalized_assignees().is_empty());

        let (work_ws, work_repos) = &groups[4];
        assert_eq!(work_ws.api_key.as_deref(), Some("lin_work"));
        assert_eq!(work_ws.normalized_label(), Some("ship"));
        assert_eq!(
            work_ws.normalized_assignees(),
            vec!["alice@example.com", "bob"]
        );
        let work_repo_ids: Vec<&str> = work_repos.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(work_repo_ids, vec!["work-api", "work-web"]);

        // Named workspace without an API key does NOT inherit `[linear].api_key`.
        let missing = cfg.linear.resolve_workspace(Some("missing_key"));
        assert!(!missing.undefined);
        assert_eq!(missing.api_key, None);
        assert!(
            missing
                .api_key_hint()
                .contains("KURA_TEST_UNSET_WORKSPACE_KEY")
        );

        // `repos_in_linear_workspace` scopes strictly to that workspace.
        let default_repos = cfg.repos_in_linear_workspace(None);
        assert_eq!(default_repos.len(), 1);
        assert_eq!(default_repos[0].id, "personal");
        assert_eq!(cfg.repos_in_linear_workspace(Some("work")).len(), 2);
    }
}
