mod agents;
mod heartbeat;
mod knowledge;
mod linear;
mod review;
mod sandbox;
mod ui;

#[cfg(test)]
mod tests;

pub use agents::{
    AgentSettings, AntigravityConfig, ClaudeConfig, CodexConfig, GrokConfig, HarnessPurpose,
    HarnessesConfig, RepoHarnessesConfig,
};
pub use heartbeat::HeartbeatConfig;
pub use knowledge::KnowledgeConfig;
pub use linear::{
    LinearCommentsConfig, LinearConfig, LinearWorkspaceConfig, ResolvedLinearWorkspace,
};
pub use review::{LocalMergeStrategy, PrCreationMode, ReviewConfig, ReviewMode};
pub use sandbox::{HyperlightConfig, SandboxBackendKind, SandboxConfig};
pub use ui::{Language, UiConfig, format_language_for_prompt};

use crate::model::{AgentBackend, HarnessWorkerDefaults, RepoId, Repository};
use agents::normalize_effort;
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
    /// Optional per-purpose harness overrides (`[harnesses]`).
    /// Unset purposes fall back to top-level `harness`.
    #[serde(default)]
    pub harnesses: HarnessesConfig,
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
    pub heartbeat: HeartbeatConfig,
    #[serde(default)]
    pub knowledge: KnowledgeConfig,
    #[serde(default)]
    pub repos: Vec<RepoConfig>,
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
    /// Optional per-repository default harness override.
    #[serde(default)]
    pub harness: Option<AgentBackend>,
    /// Optional per-repository per-purpose harness overrides (`[repos.harnesses]`).
    #[serde(default)]
    pub harnesses: RepoHarnessesConfig,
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
            harness: None,
            harnesses: RepoHarnessesConfig::default(),
        }
    }
}

impl RepoConfig {
    pub fn effective_review_mode(&self, global: ReviewMode) -> ReviewMode {
        self.review_mode.unwrap_or(global)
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

    /// Effective harness for `purpose`.
    /// `Conflict` falls back to `[harnesses].worker` before top-level `harness`;
    /// all other purposes fall back directly to top-level `harness`.
    pub fn harness_for(&self, purpose: HarnessPurpose) -> AgentBackend {
        match purpose {
            HarnessPurpose::Conflict => self
                .harnesses
                .conflict
                .or(self.harnesses.worker)
                .unwrap_or(self.harness),
            _ => self.harnesses.get(purpose).unwrap_or(self.harness),
        }
    }

    /// Launch settings for the harness resolved for `purpose`.
    pub fn agent_settings_for_purpose(&self, purpose: HarnessPurpose) -> AgentSettings {
        self.agent_settings_for(self.harness_for(purpose))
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
        self.agent_settings_for(self.harness_for_repo(repo_id, purpose))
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

        let agent_lang_changed =
            existing_cfg.is_none_or(|c| c.agent_language != self.agent_language);
        if let Some(lang) = self.agent_language.as_deref() {
            doc["agent_language"] = value(lang);
        } else if agent_lang_changed {
            doc.remove("agent_language");
        }

        // [harnesses]
        if doc.contains_key("harnesses") || self.harnesses != HarnessesConfig::default() {
            let t = ensure_table(doc, "harnesses");
            set_opt_harness(t, "parent", self.harnesses.parent);
            set_opt_harness(t, "planner", self.harnesses.planner);
            set_opt_harness(t, "worker", self.harnesses.worker);
            set_opt_harness(t, "review", self.harnesses.review);
            set_opt_harness(t, "conflict", self.harnesses.conflict);
            set_opt_harness(t, "pr_draft", self.harnesses.pr_draft);
            set_opt_harness(t, "heartbeat", self.harnesses.heartbeat);
            if t.is_empty() && self.harnesses == HarnessesConfig::default() {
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
        }

        // [claude]
        if doc.contains_key("claude") || self.claude != ClaudeConfig::default() {
            let t = ensure_table(doc, "claude");
            t["binary"] = value(self.claude.binary.as_str());
            t["parent_model"] = value(self.claude.parent_model.as_str());
            set_opt_string(t, "planner_model", &self.claude.planner_model);
            t["worker_model"] = value(self.claude.worker_model.as_str());
            set_opt_string(t, "review_model", &self.claude.review_model);
            set_opt_string(t, "conflict_model", &self.claude.conflict_model);
            set_opt_string(t, "pr_draft_model", &self.claude.pr_draft_model);
            t["permission_mode"] = value(self.claude.permission_mode.as_str());
            if self.max_concurrent_workers.is_some() {
                t.remove("max_concurrent_workers");
            } else if let Some(n) = self.claude.max_concurrent_workers {
                t["max_concurrent_workers"] = value(n as i64);
            }
            set_opt_string(t, "parent_effort", &self.claude.parent_effort);
            set_opt_string(t, "planner_effort", &self.claude.planner_effort);
            set_opt_string(t, "worker_effort", &self.claude.worker_effort);
            set_opt_string(t, "review_effort", &self.claude.review_effort);
            set_opt_string(t, "conflict_effort", &self.claude.conflict_effort);
            set_opt_string(t, "pr_draft_effort", &self.claude.pr_draft_effort);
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
            set_opt_string(t, "planner_model", &self.antigravity.planner_model);
            t["worker_model"] = value(self.antigravity.worker_model.as_str());
            set_opt_string(t, "review_model", &self.antigravity.review_model);
            set_opt_string(t, "conflict_model", &self.antigravity.conflict_model);
            set_opt_string(t, "pr_draft_model", &self.antigravity.pr_draft_model);
            set_opt_string(t, "parent_effort", &self.antigravity.parent_effort);
            set_opt_string(t, "planner_effort", &self.antigravity.planner_effort);
            set_opt_string(t, "worker_effort", &self.antigravity.worker_effort);
            set_opt_string(t, "review_effort", &self.antigravity.review_effort);
            set_opt_string(t, "conflict_effort", &self.antigravity.conflict_effort);
            set_opt_string(t, "pr_draft_effort", &self.antigravity.pr_draft_effort);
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
            set_opt_string(t, "planner_model", &self.codex.planner_model);
            t["worker_model"] = value(self.codex.worker_model.as_str());
            set_opt_string(t, "review_model", &self.codex.review_model);
            set_opt_string(t, "conflict_model", &self.codex.conflict_model);
            set_opt_string(t, "pr_draft_model", &self.codex.pr_draft_model);
            set_opt_string(t, "parent_effort", &self.codex.parent_effort);
            set_opt_string(t, "planner_effort", &self.codex.planner_effort);
            set_opt_string(t, "worker_effort", &self.codex.worker_effort);
            set_opt_string(t, "review_effort", &self.codex.review_effort);
            set_opt_string(t, "conflict_effort", &self.codex.conflict_effort);
            set_opt_string(t, "pr_draft_effort", &self.codex.pr_draft_effort);
            t["sandbox"] = value(self.codex.sandbox.as_str());
            set_opt_string(t, "sandbox_profile", &self.codex.sandbox_profile);
        }

        // [grok]
        if doc.contains_key("grok") || self.grok != GrokConfig::default() {
            let t = ensure_table(doc, "grok");
            t["binary"] = value(self.grok.binary.as_str());
            t["parent_model"] = value(self.grok.parent_model.as_str());
            set_opt_string(t, "planner_model", &self.grok.planner_model);
            t["worker_model"] = value(self.grok.worker_model.as_str());
            set_opt_string(t, "review_model", &self.grok.review_model);
            set_opt_string(t, "conflict_model", &self.grok.conflict_model);
            set_opt_string(t, "pr_draft_model", &self.grok.pr_draft_model);
            set_opt_string(t, "parent_effort", &self.grok.parent_effort);
            set_opt_string(t, "planner_effort", &self.grok.planner_effort);
            set_opt_string(t, "worker_effort", &self.grok.worker_effort);
            set_opt_string(t, "review_effort", &self.grok.review_effort);
            set_opt_string(t, "conflict_effort", &self.grok.conflict_effort);
            set_opt_string(t, "pr_draft_effort", &self.grok.pr_draft_effort);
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
            set_opt_string(t, "model", &self.heartbeat.model);
            set_opt_string(t, "effort", &self.heartbeat.effort);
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

# Optional: override the harness per purpose (unset purposes inherit top-level `harness`)
# [harnesses]
# parent = "claude-code"
# planner = "claude-code"
# worker = "codex"
# review = "claude-code"
# conflict = "codex"
# pr_draft = "claude-code"
# heartbeat = "claude-code"

[claude]
binary = "claude"
# Parent orchestrator runs one-shot with --restricted to conserve rate limits
parent_model = "sonnet"
# Optional stronger model for task decomposition into Sub Issues (defaults to worker_model)
# planner_model = "opus"
worker_model = "opus"
# review_model = "opus"       # optional model override for Review Agent (defaults to worker_model)
# conflict_model = "opus"     # optional model override for conflict resolution (defaults to worker_model)
# pr_draft_model = "sonnet"   # optional model override for PR drafting (defaults to parent_model)
permission_mode = "acceptEdits"
parent_effort = "low"
# planner_effort = "high"     # defaults to worker_effort
# worker_effort = "high"
# review_effort = "medium"    # defaults to worker_effort
# conflict_effort = "low"     # defaults to "low"
# pr_draft_effort = "low"     # defaults to parent_effort
# worker_max_budget_usd = 5.0
parent_max_decisions = 20

# Used when harness = "antigravity". Set a model to "" to use the CLI default.
# [antigravity]
# binary = "antigravity"
# parent_model = "gemini-4-neon-medium"
# planner_model = "gemini-4-neon-high"
# worker_model = "gemini-4-neon-high"
# review_model = "gemini-4-neon-high"
# conflict_model = "gemini-4-neon-high"
# pr_draft_model = "gemini-4-neon-medium"
# parent_effort = "low"
# planner_effort = "high"
# worker_effort = "high"
# review_effort = "medium"
# conflict_effort = "low"
# pr_draft_effort = "low"
# mode = ""  # empty uses the CLI default; headless "accept-edits" denies shell commands
# dangerously_skip_permissions = false

# Used when harness = "codex". Set a model to "" to use ~/.codex/config.toml.
# `workspace-write` cannot commit inside a git worktree; use "danger-full-access" to allow it.
# [codex]
# binary = "codex"
# parent_model = "gpt-6.2-sol"
# planner_model = "gpt-6.2-astra"
# worker_model = "gpt-6.2-astra"
# review_model = "gpt-6.2-astra"
# conflict_model = "gpt-6.2-astra"
# pr_draft_model = "gpt-6.2-sol"
# parent_effort = "low"
# planner_effort = "high"
# worker_effort = "high"
# review_effort = "medium"
# conflict_effort = "low"
# pr_draft_effort = "low"
# sandbox = "workspace-write"

# Used when harness = "grok-build". Headless Grok refuses tool calls that need approval,
# so workers whose shell commands your Grok rules do not allow need "bypassPermissions".
# [grok]
# binary = "grok"
# parent_model = "grok-4.7-build-fast"
# planner_model = "grok-4.7"
# worker_model = "grok-4.7"
# review_model = "grok-4.7"
# conflict_model = "grok-4.7"
# pr_draft_model = "grok-4.7-build-fast"
# parent_effort = "low"
# planner_effort = "high"
# worker_effort = "high"
# review_effort = "medium"
# conflict_effort = "low"
# pr_draft_effort = "low"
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
# Integrate with a running `rui` instance via its `control.sock` (default: true)
# rui_enabled = true
# rui_socket_path = "~/.cache/rui/owner_repo/control.sock"
# GitHub PR status/review polling interval in seconds (0 disables polling)
# pr_poll_interval_secs = 60

[ui]
# Show Backlog issues in Tree and Board by default (toggle anytime with `b`)
show_backlog = true
# UI display language: "en" (default) | "ja" (also used as the default for `agent_language`)
language = "en"

[sandbox]
# Wrap the agent CLI in a sandbox tool: "none" | "nono" | "safehouse" (macOS only) | "hyperlight" (hluk micro-VM)
backend = "none"
# profile = "claude"          # nono only: --profile; `sandbox_profile` in a harness section overrides it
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

[heartbeat]
# Enable periodic Supervisor heartbeat runs across all repositories
enabled = false
interval_secs = 300
# model = "sonnet"            # optional override (defaults to the active harness's parent_model)
# effort = "low"              # optional override (defaults to the active harness's parent_effort)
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
# harness = "codex"
# [repos.harnesses]
# review = "claude-code"
# pr_draft = "claude-code"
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
