use super::{default_linear_env, default_sync_interval};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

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

fn default_true() -> bool {
    true
}

/// Settings for automatic lifecycle summary comments posted to Linear issues (`[linear.comments]`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearCommentsConfig {
    /// Master switch for automatic lifecycle comments on Linear issues (default: true).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Post a summary comment when a worker finishes implementation (default: true).
    #[serde(default = "default_true")]
    pub on_worker_completed: bool,
    /// Post a comment when a GitHub PR is created (default: true).
    #[serde(default = "default_true")]
    pub on_pr_created: bool,
    /// Post a summary comment when AI review completes (default: true).
    #[serde(default = "default_true")]
    pub on_review_completed: bool,
    /// Post a comment when an issue is approved / merged (default: true).
    #[serde(default = "default_true")]
    pub on_approved: bool,
}

impl Default for LinearCommentsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            on_worker_completed: true,
            on_pr_created: true,
            on_review_completed: true,
            on_approved: true,
        }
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
    /// Automatically start Idle parent issues or wake parent orchestrators when Linear sync
    /// observes an issue move to In Progress (default: false).
    #[serde(default)]
    pub auto_start_in_progress: bool,
    /// Named Linear workspaces (`[linear.workspaces.<name>]`), referenced by `[[repos]] linear_workspace`.
    #[serde(default)]
    pub workspaces: BTreeMap<String, LinearWorkspaceConfig>,
    /// Automatic lifecycle summary comments posted to Linear issues (`[linear.comments]`).
    #[serde(default)]
    pub comments: LinearCommentsConfig,
}

impl Default for LinearConfig {
    fn default() -> Self {
        Self {
            api_key: None,
            api_key_env: default_linear_env(),
            label: None,
            assignee: Vec::new(),
            sync_interval_secs: default_sync_interval(),
            auto_start_in_progress: false,
            workspaces: BTreeMap::new(),
            comments: LinearCommentsConfig::default(),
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
