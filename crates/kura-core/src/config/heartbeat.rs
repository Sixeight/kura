use super::agents::normalize_effort;
use super::{
    default_heartbeat_interval_secs, default_heartbeat_max_history,
    default_heartbeat_skip_when_idle,
};
use serde::{Deserialize, Serialize};

/// Configuration for the top-level Supervisor heartbeat agent (`[heartbeat]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatConfig {
    /// Enable periodic automatic heartbeat runs (default: `false`).
    #[serde(default)]
    pub enabled: bool,
    /// Interval in seconds between automatic heartbeat runs (default: `300`).
    #[serde(default = "default_heartbeat_interval_secs")]
    pub interval_secs: u64,
    /// Optional model override for the Supervisor agent (falls back to the active harness's `parent_model`).
    #[serde(default)]
    pub model: Option<String>,
    /// Optional effort override for the Supervisor agent (falls back to the active harness's `parent_effort`).
    #[serde(default)]
    pub effort: Option<String>,
    /// Skip automatic heartbeat runs when there are no active parents, workers, or inbox items (default: `true`).
    #[serde(default = "default_heartbeat_skip_when_idle")]
    pub skip_when_idle: bool,
    /// Allow Supervisor heartbeat to auto-start Ready (Todo) issues when worker slots are available (default: `false`).
    #[serde(default)]
    pub auto_start_todo: bool,
    /// Maximum number of recent heartbeat reports retained in state (default: `20`).
    #[serde(default = "default_heartbeat_max_history")]
    pub max_history: usize,
}

impl Default for HeartbeatConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_secs: default_heartbeat_interval_secs(),
            model: None,
            effort: None,
            skip_when_idle: default_heartbeat_skip_when_idle(),
            auto_start_todo: false,
            max_history: default_heartbeat_max_history(),
        }
    }
}

impl HeartbeatConfig {
    /// Effective model for the Supervisor agent, falling back to `fallback_parent_model` when unset or blank.
    pub fn effective_model<'a>(&'a self, fallback_parent_model: &'a str) -> &'a str {
        self.model
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback_parent_model)
    }

    /// Effective effort for the Supervisor agent, falling back to `fallback_parent_effort` when unset or blank.
    pub fn effective_effort(&self, fallback_parent_effort: Option<&str>) -> Option<String> {
        normalize_effort(&self.effort).or_else(|| {
            fallback_parent_effort
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        })
    }
}
