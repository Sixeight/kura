use crate::model::{AgentBackend, RepoId, Repository};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KuraConfig {
    /// CLI that runs parent and worker agents: `claude-code` (default) or `grok-build`
    #[serde(default)]
    pub backend: AgentBackend,
    #[serde(default)]
    pub linear: LinearConfig,
    #[serde(default)]
    pub claude: ClaudeConfig,
    #[serde(default)]
    pub grok: GrokConfig,
    #[serde(default)]
    pub storage: StorageConfig,
    #[serde(default)]
    pub repos: Vec<RepoConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinearConfig {
    /// Linear API key directly (optional; prefer `api_key_env`)
    pub api_key: Option<String>,
    /// Environment variable name holding the Linear API key (default: LINEAR_API_KEY)
    #[serde(default = "default_linear_env")]
    pub api_key_env: String,
    /// Optional Linear label filter (e.g. "kura") to scope synced parent issues
    pub label: Option<String>,
    /// Auto-sync interval in seconds (0 disables periodic auto-sync)
    #[serde(default = "default_sync_interval")]
    pub sync_interval_secs: u64,
}

impl Default for LinearConfig {
    fn default() -> Self {
        Self {
            api_key: None,
            api_key_env: default_linear_env(),
            label: None,
            sync_interval_secs: default_sync_interval(),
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaudeConfig {
    #[serde(default = "default_claude_bin")]
    pub binary: String,
    #[serde(default = "default_parent_model")]
    pub parent_model: String,
    #[serde(default = "default_worker_model")]
    pub worker_model: String,
    #[serde(default = "default_permission_mode")]
    pub permission_mode: String,
    #[serde(default = "default_max_workers")]
    pub max_concurrent_workers: usize,
}

impl Default for ClaudeConfig {
    fn default() -> Self {
        Self {
            binary: default_claude_bin(),
            parent_model: default_parent_model(),
            worker_model: default_worker_model(),
            permission_mode: default_permission_mode(),
            max_concurrent_workers: default_max_workers(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrokConfig {
    #[serde(default = "default_grok_bin")]
    pub binary: String,
    #[serde(default = "default_grok_parent_model")]
    pub parent_model: String,
    #[serde(default = "default_grok_worker_model")]
    pub worker_model: String,
    #[serde(default = "default_permission_mode")]
    pub permission_mode: String,
}

impl Default for GrokConfig {
    fn default() -> Self {
        Self {
            binary: default_grok_bin(),
            parent_model: default_grok_parent_model(),
            worker_model: default_grok_worker_model(),
            permission_mode: default_permission_mode(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RepoConfig {
    pub id: String,
    pub name: String,
    pub path: String,
    #[serde(default = "default_branch")]
    pub default_branch: String,
    pub linear_team: String,
    /// Optional Linear label (e.g. "repo:api") to route sub-issues to this repository
    pub linear_label: Option<String>,
}

impl RepoConfig {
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
        if cfg.backend == AgentBackend::Simulated {
            anyhow::bail!(
                "Unsupported backend in {}: use \"claude-code\" or \"grok-build\"",
                path.display()
            );
        }
        Ok(cfg)
    }

    pub fn agent_binary(&self) -> &str {
        match self.backend {
            AgentBackend::GrokBuild => &self.grok.binary,
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude.binary,
        }
    }

    pub fn parent_model(&self) -> &str {
        match self.backend {
            AgentBackend::GrokBuild => &self.grok.parent_model,
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude.parent_model,
        }
    }

    pub fn worker_model(&self) -> &str {
        match self.backend {
            AgentBackend::GrokBuild => &self.grok.worker_model,
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude.worker_model,
        }
    }

    pub fn permission_mode(&self) -> &str {
        match self.backend {
            AgentBackend::GrokBuild => &self.grok.permission_mode,
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude.permission_mode,
        }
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

    pub fn daemon_log_path(&self) -> PathBuf {
        expand_tilde(&self.storage.daemon_log_path)
    }

    pub fn repositories(&self) -> Vec<Repository> {
        self.repos.iter().map(RepoConfig::to_repository).collect()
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

# Agent CLI for parent and worker sessions: "claude-code" or "grok-build"
backend = "claude-code"

[linear]
# Set your Linear API key via `export LINEAR_API_KEY="lin_api_..."`
api_key_env = "LINEAR_API_KEY"
# Optional: restrict synced parent issues to those having this label
# label = "kura"
sync_interval_secs = 60

[claude]
binary = "claude"
# Parent orchestrator runs one-shot with --restricted to conserve rate limits
parent_model = "sonnet"
worker_model = "opus"
permission_mode = "acceptEdits"
max_concurrent_workers = 3

# Used when backend = "grok-build". Headless Grok refuses tool calls that need approval,
# so workers that run shell commands need permission_mode = "bypassPermissions".
[grok]
binary = "grok"
parent_model = "grok-4.7-build-fast"
worker_model = "grok-4.7"
permission_mode = "acceptEdits"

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
linear_team = "ENG"
# linear_label = "repo:{detected_id}"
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

fn default_grok_bin() -> String {
    "grok".into()
}

fn default_grok_parent_model() -> String {
    "grok-4.7-build-fast".into()
}

fn default_grok_worker_model() -> String {
    "grok-4.7".into()
}

fn default_parent_model() -> String {
    "sonnet".into()
}

fn default_worker_model() -> String {
    "opus".into()
}

fn default_permission_mode() -> String {
    "acceptEdits".into()
}

fn default_max_workers() -> usize {
    3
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::AgentBackend;

    #[test]
    fn defaults_to_claude_code_settings() {
        let cfg: KuraConfig = toml::from_str("").unwrap();
        assert_eq!(cfg.backend, AgentBackend::ClaudeCode);
        assert_eq!(cfg.agent_binary(), "claude");
        assert_eq!(cfg.parent_model(), "sonnet");
        assert_eq!(cfg.worker_model(), "opus");
        assert_eq!(cfg.permission_mode(), "acceptEdits");
    }

    #[test]
    fn grok_build_backend_reads_grok_section() {
        let cfg: KuraConfig = toml::from_str(
            r#"
backend = "grok-build"

[claude]
worker_model = "opus"

[grok]
binary = "/opt/grok"
worker_model = "grok-4.6"
permission_mode = "bypassPermissions"
"#,
        )
        .unwrap();
        assert_eq!(cfg.backend, AgentBackend::GrokBuild);
        assert_eq!(cfg.agent_binary(), "/opt/grok");
        assert_eq!(cfg.parent_model(), "grok-4.7-build-fast");
        assert_eq!(cfg.worker_model(), "grok-4.6");
        assert_eq!(cfg.permission_mode(), "bypassPermissions");
    }

    #[test]
    fn rejects_simulated_backend() {
        let dir = std::env::temp_dir().join(format!("kura-cfg-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        fs::write(&path, "backend = \"Simulated\"\n").unwrap();
        assert!(KuraConfig::load(&path).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn starter_config_parses() {
        let dir = std::env::temp_dir().join(format!("kura-starter-{}", std::process::id()));
        let path = dir.join("config.toml");
        KuraConfig::write_starter_config(&path, &dir).unwrap();
        let cfg = KuraConfig::load(&path).unwrap();
        assert_eq!(cfg.backend, AgentBackend::ClaudeCode);
        assert_eq!(cfg.grok.binary, "grok");
        fs::remove_dir_all(&dir).unwrap();
    }
}
