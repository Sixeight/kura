use super::{
    default_auto_review, default_cleanup_worktree, default_max_auto_fix_rounds,
    default_pr_poll_interval_secs, default_rui_enabled,
};
use serde::{Deserialize, Serialize};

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
pub enum ReviewOwner {
    /// Operator reviews deliverables themselves (solo / default).
    #[default]
    #[serde(rename = "self", alias = "self_review")]
    SelfReview,
    /// Teammates review deliverables on the opened PR; once a PR exists,
    /// the issue waits for team review instead of surfacing in the operator's review inbox.
    Team,
}

impl ReviewOwner {
    pub fn label(&self) -> &'static str {
        match self {
            Self::SelfReview => "self",
            Self::Team => "team",
        }
    }

    pub fn from_label(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "team" => Self::Team,
            _ => Self::SelfReview,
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
    /// Who performs human code review for deliverables (`"self"` = operator, `"team"` = teammates on PR).
    #[serde(default)]
    pub owner: ReviewOwner,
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
    /// Enable integration with a running `rui` instance via its `control.sock`.
    #[serde(default = "default_rui_enabled")]
    pub rui_enabled: bool,
    /// Optional explicit path to `rui`'s `control.sock` (supports `~`; auto-detected when omitted).
    #[serde(default)]
    pub rui_socket_path: Option<String>,
    /// Interval in seconds for polling GitHub PR status and review feedback (`0` disables polling).
    #[serde(default = "default_pr_poll_interval_secs")]
    pub pr_poll_interval_secs: u64,
}

impl Default for ReviewConfig {
    fn default() -> Self {
        Self {
            mode: ReviewMode::default(),
            owner: ReviewOwner::default(),
            pr_creation: PrCreationMode::default(),
            local_merge_strategy: LocalMergeStrategy::default(),
            cleanup_worktree_on_approve: default_cleanup_worktree(),
            auto_review: default_auto_review(),
            max_auto_fix_rounds: default_max_auto_fix_rounds(),
            viewer_command: None,
            pr_viewer_command: None,
            rui_enabled: default_rui_enabled(),
            rui_socket_path: None,
            pr_poll_interval_secs: default_pr_poll_interval_secs(),
        }
    }
}
