use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RepoId(pub String);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Repository {
    pub id: RepoId,
    pub name: String,
    pub local_path: String,
    pub default_branch: String,
    pub linear_team: String,
    /// Effective review owner for this repository (`self` = operator reviews, `team` = teammates review PR).
    #[serde(default)]
    pub review_owner: crate::config::ReviewOwner,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IssueId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum IssueKind {
    Parent,
    Sub { parent_id: IssueId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IssueStatus {
    Backlog,
    Ready,
    InProgress,
    WaitingHuman,
    InReview,
    Done,
    Archived,
    Failed,
}

impl IssueStatus {
    pub fn is_archived(self) -> bool {
        matches!(self, Self::Archived)
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::Backlog => "Backlog",
            Self::Ready => "Ready",
            Self::InProgress => "Running",
            Self::WaitingHuman => "Needs Human",
            Self::InReview => "In Review",
            Self::Done => "Done",
            Self::Archived => "Archived",
            Self::Failed => "Failed",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Backlog => "○",
            Self::Ready => "◌",
            Self::InProgress => "●",
            Self::WaitingHuman => "!",
            Self::InReview => "◈",
            Self::Done => "✓",
            Self::Archived => "▪",
            Self::Failed => "✗",
        }
    }
}

/// Compact review metadata persisted on an Issue for fast status/TUI display.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewSummary {
    pub base_branch: String,
    pub commits_ahead: usize,
    pub files_changed: usize,
    pub insertions: usize,
    pub deletions: usize,
    pub has_uncommitted_changes: bool,
    pub commit_subjects: Vec<String>,
    #[serde(default)]
    pub conflict_files: Vec<String>,
}

impl ReviewSummary {
    /// True when the worktree was cleanly compared against a real base branch and has
    /// neither commits ahead nor uncommitted changes.
    pub fn has_no_changes(&self) -> bool {
        !self.base_branch.is_empty()
            && self.base_branch != "HEAD"
            && self.commits_ahead == 0
            && self.files_changed == 0
            && !self.has_uncommitted_changes
    }
}

/// Verdict returned by kura's automated Review Agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewVerdict {
    Approved,
    ChangesRequested,
}

impl ReviewVerdict {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Approved => "Approved",
            Self::ChangesRequested => "Changes Requested",
        }
    }
}

/// A single finding reported by the Review Agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewFinding {
    pub severity: String,
    #[serde(default)]
    pub file: Option<String>,
    pub message: String,
}

/// Persisted result of the latest Review Agent run for an Issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentReview {
    pub verdict: ReviewVerdict,
    pub summary: String,
    #[serde(default)]
    pub findings: Vec<ReviewFinding>,
    pub round: u32,
    pub reviewed_at: DateTime<Utc>,
    #[serde(default)]
    pub auto_fix_dispatched: bool,
    #[serde(default)]
    pub auto_fix_limit_reached: bool,
}

/// Per-file diff statistics returned on demand by `GetIssueDiff`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffFileStat {
    pub status: String,
    pub path: String,
    pub insertions: usize,
    pub deletions: usize,
}

/// Full diff payload fetched on demand when inspecting an issue's Diff tab.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IssueDiff {
    pub issue_id: IssueId,
    pub base_branch: String,
    pub branch_name: Option<String>,
    pub worktree_path: Option<String>,
    pub commits: Vec<String>,
    pub files: Vec<DiffFileStat>,
    pub total_insertions: usize,
    pub total_deletions: usize,
    pub has_uncommitted_changes: bool,
    pub unified_diff: String,
    pub truncated: bool,
    pub pr_url: Option<String>,
    pub github_pr_available: bool,
    #[serde(default)]
    pub conflict_files: Vec<String>,
}

/// Linear 上の state・priority・担当者・ラベル。kura の `IssueStatus` は作業中の状態を
/// 優先して Linear とずれるので、Linear 側の値は別に持って表示する。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinearFields {
    pub state_name: String,
    /// Linear の priority。0 = なし、1 = Urgent、2 = High、3 = Medium、4 = Low。
    pub priority: i32,
    pub assignee: Option<String>,
    pub labels: Vec<String>,
}

impl LinearFields {
    pub fn priority_label(&self) -> Option<&'static str> {
        match self.priority {
            1 => Some("Urgent"),
            2 => Some("High"),
            3 => Some("Medium"),
            4 => Some("Low"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Issue {
    pub id: IssueId,
    pub key: String,
    pub title: String,
    pub description: String,
    pub repo_id: RepoId,
    pub kind: IssueKind,
    pub status: IssueStatus,
    pub linear_url: String,
    pub branch_name: Option<String>,
    pub pr_url: Option<String>,
    #[serde(default)]
    pub review_summary: Option<ReviewSummary>,
    #[serde(default)]
    pub agent_review: Option<AgentReview>,
    #[serde(default)]
    pub linear_fields: Option<LinearFields>,
    #[serde(default)]
    pub review_muted: bool,
}

impl Issue {
    pub fn is_parent(&self) -> bool {
        matches!(self.kind, IssueKind::Parent)
    }

    pub fn is_archived(&self) -> bool {
        self.status.is_archived()
    }

    pub fn parent_id(&self) -> Option<&IssueId> {
        match &self.kind {
            IssueKind::Parent => None,
            IssueKind::Sub { parent_id } => Some(parent_id),
        }
    }

    pub fn has_pr(&self) -> bool {
        self.pr_url.as_deref().is_some_and(|u| !u.trim().is_empty())
    }

    /// True when a worktree review summary confirmed there are no code changes ahead of base
    /// and no PR exists for this issue.
    pub fn has_no_changes_for_pr(&self) -> bool {
        !self.has_pr()
            && self
                .review_summary
                .as_ref()
                .is_some_and(ReviewSummary::has_no_changes)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParentState {
    Idle,
    Sleeping,
    Awake,
    WaitingHuman,
    Completed,
}

impl ParentState {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Sleeping => "Sleeping (0 tok/s)",
            Self::Awake => "Awake (One-shot)",
            Self::WaitingHuman => "Waiting Human",
            Self::Completed => "Completed",
        }
    }

    pub fn short_badge(&self) -> &'static str {
        match self {
            Self::Idle => "IDLE",
            Self::Sleeping => "ZZZ",
            Self::Awake => "AWAKE",
            Self::WaitingHuman => "WAIT",
            Self::Completed => "DONE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParentMessageSender {
    Operator,
    Parent,
}

impl ParentMessageSender {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Operator => "You",
            Self::Parent => "Parent",
        }
    }
}

fn default_delivered() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParentMessage {
    pub sender: ParentMessageSender,
    pub content: String,
    pub timestamp: DateTime<Utc>,
    #[serde(default = "default_delivered")]
    pub delivered: bool,
}

/// 親エージェントが短命起動のたびに読み書きする構造化引き継ぎメモ。
/// 常駐させずイベント駆動で再起動するため、rate limit 消費を最小限に抑える。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParentContext {
    pub issue_id: IssueId,
    pub state: ParentState,
    pub summary: String,
    pub plan: Vec<String>,
    pub decisions: Vec<String>,
    #[serde(default)]
    pub messages: Vec<ParentMessage>,
    pub wake_count: u32,
    pub total_tokens: u64,
    pub last_woke_reason: Option<String>,
    pub last_woke_at: Option<DateTime<Utc>>,
    pub awake_ticks_remaining: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SessionId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionRole {
    ParentOrchestrator,
    SubWorker,
    Reviewer,
    Supervisor,
    Knowledge,
    External,
}

impl SessionRole {
    pub fn label(&self) -> &'static str {
        match self {
            Self::ParentOrchestrator => "Parent",
            Self::SubWorker => "Worker",
            Self::Reviewer => "Reviewer",
            Self::Supervisor => "Supervisor",
            Self::Knowledge => "Knowledge",
            Self::External => "External",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionStatus {
    Queued,
    Running,
    WaitingHuman,
    Paused,
    Completed,
    Failed,
}

impl SessionStatus {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Running => "Running",
            Self::WaitingHuman => "Waiting Human",
            Self::Paused => "Paused",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
        }
    }
}

/// Variant names are persisted in SQLite; the kebab-case aliases are for `harness` in config.toml.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AgentBackend {
    #[default]
    #[serde(alias = "claude-code")]
    ClaudeCode,
    #[serde(alias = "antigravity")]
    Antigravity,
    #[serde(alias = "codex")]
    Codex,
    #[serde(alias = "grok-build")]
    GrokBuild,
    Simulated,
}

impl AgentBackend {
    /// All selectable live harnesses in display order.
    pub const LIVE_HARNESSES: [Self; 4] = [
        Self::ClaudeCode,
        Self::Antigravity,
        Self::Codex,
        Self::GrokBuild,
    ];

    pub fn parse_harness_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "claude-code" | "claude" | "claudecode" => Some(Self::ClaudeCode),
            "antigravity" | "agy" => Some(Self::Antigravity),
            "codex" => Some(Self::Codex),
            "grok-build" | "grok" | "grokbuild" => Some(Self::GrokBuild),
            _ => None,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::GrokBuild => "grok-build",
            Self::Simulated => "claude-code (sim)",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Antigravity => "antigravity",
            Self::Codex => "codex",
            Self::GrokBuild => "grok-build",
            Self::Simulated => "sim",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LogLevel {
    Info,
    Tool,
    Warn,
    Decision,
    Success,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub timestamp: DateTime<Utc>,
    pub level: LogLevel,
    pub message: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TokenUsage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
    #[serde(default)]
    pub cost_usd: f64,
}

impl TokenUsage {
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens
            + self.output_tokens
            + self.cache_creation_input_tokens
            + self.cache_read_input_tokens
    }

    pub fn is_zero(&self) -> bool {
        self.total_tokens() == 0 && self.cost_usd == 0.0
    }

    pub fn add_assign(&mut self, other: &Self) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.cache_creation_input_tokens = self
            .cache_creation_input_tokens
            .saturating_add(other.cache_creation_input_tokens);
        self.cache_read_input_tokens = self
            .cache_read_input_tokens
            .saturating_add(other.cache_read_input_tokens);
        self.cost_usd += other.cost_usd;
    }

    /// Returns reported USD cost if present, or an approximate Claude API list-price estimate.
    pub fn estimated_cost_usd(&self, model: &str) -> f64 {
        if self.cost_usd > 0.0 {
            return self.cost_usd;
        }
        if self.total_tokens() == 0 {
            return 0.0;
        }
        let m = model.to_ascii_lowercase();
        let (in_rate, out_rate, cw_rate, cr_rate) = if m.contains("opus") {
            (15.0, 75.0, 18.75, 1.50)
        } else if m.contains("haiku") {
            (0.80, 4.0, 1.0, 0.08)
        } else {
            // Sonnet / default
            (3.0, 15.0, 3.75, 0.30)
        };
        (self.input_tokens as f64 * in_rate
            + self.output_tokens as f64 * out_rate
            + self.cache_creation_input_tokens as f64 * cw_rate
            + self.cache_read_input_tokens as f64 * cr_rate)
            / 1_000_000.0
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionPhase {
    #[default]
    Starting,
    Exploring,
    Implementing,
    Testing,
    Reviewing,
    WrappingUp,
}

impl SessionPhase {
    /// Coarse step index on the 4-stage pipeline:
    /// 0 = Explore, 1 = Implement, 2 = Test, 3 = Finish.
    pub fn step_index(self) -> usize {
        match self {
            Self::Starting | Self::Exploring => 0,
            Self::Implementing => 1,
            Self::Testing | Self::Reviewing => 2,
            Self::WrappingUp => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TodoStatus {
    #[default]
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoItem {
    pub content: String,
    pub status: TodoStatus,
    #[serde(default)]
    pub active_form: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMilestone {
    pub timestamp: DateTime<Utc>,
    pub phase: SessionPhase,
    pub label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SessionProgress {
    #[serde(default)]
    pub phase: SessionPhase,
    /// Human-readable intent / current work narrative from the agent (not raw tool names).
    #[serde(default)]
    pub current_summary: Option<String>,
    /// Latest warning or blocker note, if any.
    #[serde(default)]
    pub blocker_note: Option<String>,
    /// Structured checklist items from TodoWrite, when available.
    #[serde(default)]
    pub todos: Vec<TodoItem>,
    /// Chronological list of meaningful phase transitions and milestones.
    #[serde(default)]
    pub milestones: Vec<SessionMilestone>,
    /// Recent activity / velocity samples for sparkline rendering (up to 24 buckets).
    #[serde(default)]
    pub activity_history: Vec<u16>,
    /// Events accumulated in the current sampling window (flushed into `activity_history` on tick).
    #[serde(default)]
    pub window_events: u16,
}

impl SessionProgress {
    pub fn record_phase(
        &mut self,
        phase: SessionPhase,
        now: DateTime<Utc>,
        label: impl Into<String>,
    ) {
        if self.phase != phase || self.milestones.is_empty() {
            self.phase = phase;
            self.milestones.push(SessionMilestone {
                timestamp: now,
                phase,
                label: label.into(),
            });
            if self.milestones.len() > 24 {
                let drop_n = self.milestones.len() - 24;
                self.milestones.drain(0..drop_n);
            }
        }
    }

    pub fn push_activity_sample(&mut self) {
        let sample = self.window_events;
        self.window_events = 0;
        self.activity_history.push(sample);
        if self.activity_history.len() > 24 {
            let drop_n = self.activity_history.len() - 24;
            self.activity_history.drain(0..drop_n);
        }
    }

    pub fn todo_counts(&self) -> (usize, usize) {
        let done = self
            .todos
            .iter()
            .filter(|t| t.status == TodoStatus::Completed)
            .count();
        (done, self.todos.len())
    }

    pub fn active_todo_label(&self) -> Option<&str> {
        self.todos
            .iter()
            .find(|t| t.status == TodoStatus::InProgress)
            .map(|t| t.active_form.as_deref().unwrap_or(t.content.as_str()))
    }

    /// Infer a coarse execution phase from a tool/log line.
    pub fn infer_phase_from_log(level: LogLevel, message: &str) -> Option<SessionPhase> {
        if level == LogLevel::Success {
            return Some(SessionPhase::WrappingUp);
        }
        if level != LogLevel::Tool {
            return None;
        }
        let lower = message.to_ascii_lowercase();
        if lower.contains("git commit") || lower.contains("gh pr") || lower.contains("git push") {
            return Some(SessionPhase::WrappingUp);
        }
        if lower.contains("test")
            || lower.contains("pytest")
            || lower.contains("vitest")
            || lower.contains("jest")
            || lower.contains("clippy")
            || lower.contains("cargo check")
            || lower.contains("tsc")
            || lower.contains("eslint")
            || lower.contains("lint")
            || lower.contains("build")
        {
            return Some(SessionPhase::Testing);
        }
        if lower.starts_with("edit")
            || lower.starts_with("write")
            || lower.starts_with("notebookedit")
            || lower.starts_with("replace")
            || lower.contains("実装ファイルを更新")
        {
            return Some(SessionPhase::Implementing);
        }
        if lower.starts_with("read")
            || lower.starts_with("grep")
            || lower.starts_with("glob")
            || lower.starts_with("find")
            || lower.starts_with("websearch")
            || lower.starts_with("webfetch")
            || lower.starts_with("agent")
            || lower.starts_with("git diff")
            || lower.starts_with("git status")
            || lower.starts_with("git log")
        {
            return Some(SessionPhase::Exploring);
        }
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentSession {
    pub id: SessionId,
    pub issue_id: IssueId,
    pub repo_id: RepoId,
    pub role: SessionRole,
    pub status: SessionStatus,
    pub backend: AgentBackend,
    pub model: String,
    #[serde(default)]
    pub effort: Option<String>,
    pub external_session_id: Option<String>,
    pub worktree_path: Option<String>,
    pub progress_pct: u8,
    pub tokens_used: u64,
    #[serde(default)]
    pub token_usage: TokenUsage,
    pub started_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub logs: Vec<LogEntry>,
    /// The agent's closing message from its last successful run.
    #[serde(default)]
    pub final_report: Option<String>,
    /// Structured phase, intent summary, checklist, milestones, and activity sparkline.
    #[serde(default)]
    pub progress: SessionProgress,
}

impl AgentSession {
    pub fn is_external(&self) -> bool {
        self.role == SessionRole::External
    }

    pub fn display_model(&self) -> &str {
        let trimmed = self.model.trim();
        if trimmed.is_empty() {
            "default"
        } else {
            trimmed
        }
    }

    pub fn display_effort(&self) -> &str {
        self.effort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("-")
    }

    pub fn effective_total_tokens(&self) -> u64 {
        self.token_usage.total_tokens().max(self.tokens_used)
    }

    pub fn effective_cost_usd(&self) -> f64 {
        self.token_usage.estimated_cost_usd(&self.model)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AttentionId(pub String);

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AttentionSeverity {
    Blocker,
    Approval,
    Decision,
}

impl AttentionSeverity {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Blocker => "BLOCKER",
            Self::Approval => "APPROVAL",
            Self::Decision => "DECISION",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AttentionStatus {
    Pending,
    Resolved {
        answer: String,
        resolved_at: DateTime<Utc>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttentionRequest {
    pub id: AttentionId,
    pub issue_id: IssueId,
    pub session_id: SessionId,
    pub repo_id: RepoId,
    pub role: SessionRole,
    pub severity: AttentionSeverity,
    pub title: String,
    pub question: String,
    pub context: String,
    pub options: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub status: AttentionStatus,
}

impl AttentionRequest {
    pub fn is_pending(&self) -> bool {
        matches!(self.status, AttentionStatus::Pending)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemEvent {
    pub timestamp: DateTime<Utc>,
    pub repo_id: Option<RepoId>,
    pub issue_key: Option<String>,
    pub message: String,
}

/// Configured default Sub Worker model and effort for one harness (from `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessWorkerDefaults {
    pub harness: AgentBackend,
    pub model: String,
    #[serde(default)]
    pub effort: Option<String>,
}

/// Effective Sub Worker launch settings (config defaults merged with any runtime override).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerSettingsState {
    pub harness: AgentBackend,
    pub model: String,
    #[serde(default)]
    pub effort: Option<String>,
    /// True when a runtime override is active (differs from `config.toml` defaults).
    #[serde(default)]
    pub overridden: bool,
    /// Per-harness default worker settings from `config.toml`.
    #[serde(default)]
    pub harness_defaults: Vec<HarnessWorkerDefaults>,
}

impl Default for WorkerSettingsState {
    fn default() -> Self {
        Self {
            harness: AgentBackend::ClaudeCode,
            model: "opus".into(),
            effort: None,
            overridden: false,
            harness_defaults: Vec::new(),
        }
    }
}

impl WorkerSettingsState {
    pub fn display_model(&self) -> &str {
        let trimmed = self.model.trim();
        if trimmed.is_empty() {
            "default"
        } else {
            trimmed
        }
    }

    pub fn display_effort(&self) -> Option<&str> {
        self.effort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn compact_label(&self) -> String {
        let harness = self.harness.short_label();
        let model = self.display_model();
        match self.display_effort() {
            Some(effort) => format!("{harness}/{model} ({effort})"),
            None => format!("{harness}/{model}"),
        }
    }

    pub fn default_for(&self, harness: AgentBackend) -> Option<&HarnessWorkerDefaults> {
        self.harness_defaults.iter().find(|d| d.harness == harness)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeartbeatState {
    #[default]
    Idle,
    Running,
    Paused,
    Error,
}

impl HeartbeatState {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Running => "Running",
            Self::Paused => "Paused",
            Self::Error => "Error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatReport {
    pub timestamp: DateTime<Utc>,
    pub trigger_reason: String,
    pub summary: String,
    #[serde(default)]
    pub actions_taken: Vec<String>,
    #[serde(default)]
    pub tokens_used: u64,
    pub success: bool,
    #[serde(default)]
    pub error: Option<String>,
}

fn default_heartbeat_interval_secs() -> u64 {
    300
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatContext {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_heartbeat_interval_secs")]
    pub interval_secs: u64,
    #[serde(default)]
    pub state: HeartbeatState,
    #[serde(default)]
    pub beat_count: u32,
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub last_beat_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub next_beat_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_summary: Option<String>,
    #[serde(default)]
    pub decisions: Vec<String>,
    #[serde(default)]
    pub recent_reports: Vec<HeartbeatReport>,
}

impl Default for HeartbeatContext {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_secs: default_heartbeat_interval_secs(),
            state: HeartbeatState::Idle,
            beat_count: 0,
            total_tokens: 0,
            last_beat_at: None,
            next_beat_at: None,
            last_summary: None,
            decisions: Vec::new(),
            recent_reports: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KnowledgeState {
    #[default]
    Idle,
    Running,
    Error,
}

impl KnowledgeState {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Running => "Running",
            Self::Error => "Error",
        }
    }
}

fn default_knowledge_enabled() -> bool {
    true
}

fn default_knowledge_interval_secs() -> u64 {
    86_400
}

fn default_knowledge_min_entries() -> usize {
    3
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeContext {
    #[serde(default = "default_knowledge_enabled")]
    pub enabled: bool,
    #[serde(default = "default_knowledge_interval_secs")]
    pub interval_secs: u64,
    #[serde(default = "default_knowledge_min_entries")]
    pub min_entries: usize,
    #[serde(default)]
    pub state: KnowledgeState,
    #[serde(default)]
    pub consolidation_count: u32,
    #[serde(default)]
    pub total_tokens: u64,
    #[serde(default)]
    pub last_consolidated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub next_consolidation_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub latest_summary: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub pending_inbox_count: usize,
}

impl Default for KnowledgeContext {
    fn default() -> Self {
        Self {
            enabled: default_knowledge_enabled(),
            interval_secs: default_knowledge_interval_secs(),
            min_entries: default_knowledge_min_entries(),
            state: KnowledgeState::Idle,
            consolidation_count: 0,
            total_tokens: 0,
            last_consolidated_at: None,
            next_consolidation_at: None,
            latest_summary: None,
            last_error: None,
            pending_inbox_count: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InboxPriorityLevel {
    Critical,
    High,
    Medium,
    Low,
}

impl InboxPriorityLevel {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Critical => "CRITICAL",
            Self::High => "HIGH",
            Self::Medium => "MEDIUM",
            Self::Low => "LOW",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InboxTarget {
    Attention(AttentionId),
    Review(IssueId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxPriority {
    pub target: InboxTarget,
    pub rank: u32,
    pub level: InboxPriorityLevel,
    pub reason: String,
    pub updated_at: DateTime<Utc>,
}

/// Per-issue tracking state for GitHub PR polling to avoid duplicate notifications across ticks and restarts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrPollState {
    pub issue_id: IssueId,
    #[serde(default)]
    pub processed_event_ids: Vec<String>,
    #[serde(default)]
    pub closed_notified: bool,
}

/// Metadata linking a pending confirmation `AttentionRequest` to newly detected GitHub PR feedback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPrFeedbackAttention {
    pub attention_id: AttentionId,
    pub issue_id: IssueId,
    pub pr_url: String,
    #[serde(default)]
    pub event_ids: Vec<String>,
    pub formatted_feedback: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StateSnapshot {
    pub repos: Vec<Repository>,
    pub issues: Vec<Issue>,
    pub parent_contexts: Vec<ParentContext>,
    pub sessions: Vec<AgentSession>,
    pub attentions: Vec<AttentionRequest>,
    pub events: Vec<SystemEvent>,
    pub tick_count: u64,
    #[serde(default)]
    pub worker_settings: WorkerSettingsState,
    #[serde(default)]
    pub heartbeat: HeartbeatContext,
    #[serde(default)]
    pub knowledge: KnowledgeContext,
    #[serde(default)]
    pub inbox_priorities: Vec<InboxPriority>,
    #[serde(default)]
    pub pr_poll_states: Vec<PrPollState>,
    #[serde(default)]
    pub pending_pr_feedback_attentions: Vec<PendingPrFeedbackAttention>,
    #[serde(default)]
    pub external_session_meta: Vec<ExternalSessionMeta>,
}

/// Metadata specific to an externally launched agent session (e.g. a standalone `claude` CLI
/// reported via Claude Code hooks). Stored alongside `StateSnapshot.sessions` so existing
/// managed session structs stay minimal.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalSessionMeta {
    pub session_id: SessionId,
    /// Human-readable source identifier (e.g. `"claude-code"`).
    #[serde(default)]
    pub source: String,
    /// Working directory where the external agent is running.
    #[serde(default)]
    pub cwd: String,
    /// Git branch name observed for `cwd`, if inside a git repository.
    #[serde(default)]
    pub branch: Option<String>,
    /// Path to the external agent's transcript JSONL file, when available.
    #[serde(default)]
    pub transcript_path: Option<String>,
    /// OS process ID of the external agent process, used for liveness checks when `SessionEnd`
    /// is missed (e.g. terminal window closed abruptly).
    #[serde(default)]
    pub pid: Option<u32>,
    /// Rex terminal block ID (`REX_BLOCK`), if the external agent runs inside Rex.
    #[serde(default)]
    pub rex_block_id: Option<String>,
    /// Rex session ID resolved at hook time, if running inside Rex.
    #[serde(default)]
    pub rex_session_id: Option<String>,
    /// tmux pane ID (`TMUX_PANE`), if the external agent runs inside tmux.
    #[serde(default)]
    pub tmux_pane: Option<String>,
    /// Short summary of the latest operator prompt sent to the external agent.
    #[serde(default)]
    pub prompt_summary: Option<String>,
    /// True when the external session finished its last turn and is idle at the input prompt
    /// (distinguished from `WaitingHuman`, which means actively blocked on permission/question).
    #[serde(default)]
    pub idle: bool,
}

impl ExternalSessionMeta {
    /// Short display label derived from the working directory basename.
    pub fn dir_name(&self) -> &str {
        std::path::Path::new(&self.cwd)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("external")
    }
}

/// Lifecycle event reported by an external agent hook (e.g. Claude Code hooks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExternalHookEventKind {
    SessionStart,
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    PermissionRequest,
    Notification,
    Stop,
    SessionEnd,
}

/// Normalized payload sent from `kura hook <harness>` to the kura daemon over `kura.sock`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalHookPayload {
    pub backend: AgentBackend,
    pub external_session_id: String,
    pub event: ExternalHookEventKind,
    pub cwd: String,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub git_common_dir: Option<String>,
    #[serde(default)]
    pub transcript_path: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub prompt: Option<String>,
    #[serde(default)]
    pub tool_name: Option<String>,
    #[serde(default)]
    pub tool_summary: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub notification_type: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub rex_block_id: Option<String>,
    #[serde(default)]
    pub rex_session_id: Option<String>,
    #[serde(default)]
    pub tmux_pane: Option<String>,
    #[serde(default)]
    pub token_usage: Option<TokenUsage>,
}

impl StateSnapshot {
    pub fn repo_by_id(&self, id: &RepoId) -> Option<&Repository> {
        self.repos.iter().find(|r| &r.id == id)
    }

    pub fn issue_by_id(&self, id: &IssueId) -> Option<&Issue> {
        self.issues.iter().find(|i| &i.id == id)
    }

    pub fn is_issue_archived(&self, issue: &Issue) -> bool {
        issue.is_archived()
            || issue
                .parent_id()
                .and_then(|pid| self.issue_by_id(pid))
                .is_some_and(Issue::is_archived)
    }

    pub fn is_issue_id_archived(&self, id: &IssueId) -> bool {
        self.issue_by_id(id)
            .is_some_and(|issue| self.is_issue_archived(issue))
    }

    pub fn visible_parent_issues(&self, repo_filter: Option<&RepoId>) -> Vec<&Issue> {
        self.issues
            .iter()
            .filter(|issue| {
                if !issue.is_parent() || issue.is_archived() {
                    return false;
                }
                match repo_filter {
                    None => true,
                    Some(rf) => {
                        &issue.repo_id == rf
                            || self.issues.iter().any(|sub| {
                                !sub.is_archived()
                                    && sub.parent_id() == Some(&issue.id)
                                    && &sub.repo_id == rf
                            })
                    }
                }
            })
            .collect()
    }

    pub fn visible_sub_issues(
        &self,
        parent_id: &IssueId,
        repo_filter: Option<&RepoId>,
    ) -> Vec<&Issue> {
        if self.is_issue_id_archived(parent_id) {
            return Vec::new();
        }
        self.issues
            .iter()
            .filter(|issue| {
                !issue.is_archived()
                    && issue.parent_id() == Some(parent_id)
                    && repo_filter.is_none_or(|rf| &issue.repo_id == rf)
            })
            .collect()
    }

    pub fn parent_issues(&self, repo_filter: Option<&RepoId>) -> Vec<&Issue> {
        self.issues
            .iter()
            .filter(|issue| {
                if !issue.is_parent() {
                    return false;
                }
                match repo_filter {
                    None => true,
                    Some(rf) => {
                        &issue.repo_id == rf
                            || self
                                .issues
                                .iter()
                                .any(|sub| sub.parent_id() == Some(&issue.id) && &sub.repo_id == rf)
                    }
                }
            })
            .collect()
    }

    pub fn sub_issues(&self, parent_id: &IssueId, repo_filter: Option<&RepoId>) -> Vec<&Issue> {
        self.issues
            .iter()
            .filter(|issue| {
                issue.parent_id() == Some(parent_id)
                    && repo_filter.is_none_or(|rf| &issue.repo_id == rf)
            })
            .collect()
    }

    pub fn has_sub_issues(&self, parent_id: &IssueId) -> bool {
        self.issues.iter().any(|i| i.parent_id() == Some(parent_id))
    }

    pub fn latest_worker_session_for_issue(&self, issue_id: &IssueId) -> Option<&AgentSession> {
        self.sessions
            .iter()
            .rev()
            .find(|s| &s.issue_id == issue_id && s.role == SessionRole::SubWorker)
    }

    pub fn latest_review_session_for_issue(&self, issue_id: &IssueId) -> Option<&AgentSession> {
        self.sessions
            .iter()
            .rev()
            .find(|s| &s.issue_id == issue_id && s.role == SessionRole::Reviewer)
    }

    pub fn has_running_review(&self, issue_id: &IssueId) -> bool {
        self.sessions.iter().any(|s| {
            &s.issue_id == issue_id
                && s.role == SessionRole::Reviewer
                && s.status == SessionStatus::Running
        })
    }

    /// Effective status for human-facing review surfaces (Inbox, Board, notifications, Linear sync):
    /// an `InReview` issue whose AI Review Agent is still running is treated as `InProgress`
    /// until the AI review finishes.
    pub fn effective_human_status(&self, issue: &Issue) -> IssueStatus {
        if issue.status == IssueStatus::InReview && self.has_running_review(&issue.id) {
            IssueStatus::InProgress
        } else {
            issue.status
        }
    }

    pub fn parent_context(&self, parent_id: &IssueId) -> Option<&ParentContext> {
        self.parent_contexts
            .iter()
            .find(|ctx| &ctx.issue_id == parent_id)
    }

    pub fn sessions_for_issue(&self, issue_id: &IssueId) -> Vec<&AgentSession> {
        self.sessions
            .iter()
            .filter(|s| &s.issue_id == issue_id)
            .collect()
    }

    pub fn latest_session_for_issue(&self, issue_id: &IssueId) -> Option<&AgentSession> {
        self.sessions.iter().rev().find(|s| &s.issue_id == issue_id)
    }

    pub fn external_meta(&self, session_id: &SessionId) -> Option<&ExternalSessionMeta> {
        self.external_session_meta
            .iter()
            .find(|m| &m.session_id == session_id)
    }

    pub fn is_external_session_idle(&self, session: &AgentSession) -> bool {
        session.is_external()
            && session.status == SessionStatus::Paused
            && self.external_meta(&session.id).is_some_and(|m| m.idle)
    }

    pub fn latest_external_session_for_issue(&self, issue_id: &IssueId) -> Option<&AgentSession> {
        if issue_id.0.is_empty() {
            return None;
        }
        self.sessions
            .iter()
            .rev()
            .find(|s| &s.issue_id == issue_id && s.role == SessionRole::External)
    }

    pub fn active_external_session_for_issue(&self, issue_id: &IssueId) -> Option<&AgentSession> {
        if issue_id.0.is_empty() {
            return None;
        }
        self.sessions.iter().rev().find(|s| {
            &s.issue_id == issue_id
                && s.role == SessionRole::External
                && matches!(
                    s.status,
                    SessionStatus::Running | SessionStatus::WaitingHuman | SessionStatus::Paused
                )
        })
    }

    /// Display key for a session in tables/cards (Linear issue key, `SUPERVISOR`, or `EXT:<branch|dir>`).
    pub fn session_display_key(&self, session: &AgentSession) -> String {
        if let Some(issue) = self.issue_by_id(&session.issue_id) {
            return issue.key.clone();
        }
        if session.role == SessionRole::External {
            if let Some(meta) = self.external_meta(&session.id) {
                return format!("EXT:{}", meta.dir_name());
            }
            return "EXT".into();
        }
        if session.role == SessionRole::Supervisor || session.issue_id.0.is_empty() {
            return "SUPERVISOR".into();
        }
        "?".into()
    }

    /// Display repository name for a session, falling back to external directory name when unconfigured.
    pub fn session_display_repo(&self, session: &AgentSession) -> String {
        if let Some(repo) = self.repo_by_id(&session.repo_id) {
            return repo.name.clone();
        }
        if session.role == SessionRole::External {
            if let Some(meta) = self.external_meta(&session.id) {
                return meta.dir_name().to_string();
            }
            if let Some(stripped) = session.repo_id.0.strip_prefix("external:")
                && !stripped.is_empty()
            {
                return stripped.to_string();
            }
            return "external".into();
        }
        "?".into()
    }

    pub fn pending_attentions(&self, repo_filter: Option<&RepoId>) -> Vec<&AttentionRequest> {
        let mut items: Vec<&AttentionRequest> = self
            .attentions
            .iter()
            .filter(|a| {
                a.is_pending()
                    && !self.is_issue_id_archived(&a.issue_id)
                    && repo_filter.is_none_or(|rf| &a.repo_id == rf)
            })
            .collect();
        items.sort_by_key(|a| a.severity);
        items
    }

    pub fn pending_attention_for_issue(&self, issue_id: &IssueId) -> Option<&AttentionRequest> {
        if self.is_issue_id_archived(issue_id) {
            return None;
        }
        self.attentions
            .iter()
            .find(|a| a.is_pending() && &a.issue_id == issue_id)
    }

    pub fn repo_review_owner(&self, repo_id: &RepoId) -> crate::config::ReviewOwner {
        self.repo_by_id(repo_id)
            .map(|r| r.review_owner)
            .unwrap_or_default()
    }

    /// True when an `InReview` leaf issue belongs to a `Team`-reviewed repository and already has
    /// an open PR, meaning it is waiting on teammates rather than the operator's own review.
    pub fn is_awaiting_team_review(&self, issue: &Issue) -> bool {
        issue.status == IssueStatus::InReview
            && !self.has_sub_issues(&issue.id)
            && !self.has_running_review(&issue.id)
            && self.repo_review_owner(&issue.repo_id) == crate::config::ReviewOwner::Team
            && issue.has_pr()
    }

    /// True when an `InReview` leaf issue belongs to a `Team`-reviewed repository and still needs
    /// a Pull Request to be created so teammates can review it.
    pub fn is_awaiting_pr_for_team_review(&self, issue: &Issue) -> bool {
        issue.status == IssueStatus::InReview
            && !self.has_sub_issues(&issue.id)
            && !self.has_running_review(&issue.id)
            && self.repo_review_owner(&issue.repo_id) == crate::config::ReviewOwner::Team
            && !issue.has_pr()
            && !issue.has_no_changes_for_pr()
    }

    pub fn pending_reviews(&self, repo_filter: Option<&RepoId>) -> Vec<&Issue> {
        self.issues
            .iter()
            .filter(|issue| {
                issue.status == IssueStatus::InReview
                    && !issue.review_muted
                    && !self.is_awaiting_team_review(issue)
                    && !self.has_running_review(&issue.id)
                    && !self.is_issue_archived(issue)
                    && !self.has_sub_issues(&issue.id)
                    && self.pending_attention_for_issue(&issue.id).is_none()
                    && repo_filter.is_none_or(|rf| &issue.repo_id == rf)
            })
            .collect()
    }

    pub fn inbox_priority_for_attention(
        &self,
        attention_id: &AttentionId,
    ) -> Option<&InboxPriority> {
        self.inbox_priorities
            .iter()
            .find(|p| matches!(&p.target, InboxTarget::Attention(id) if id == attention_id))
    }

    pub fn inbox_priority_for_review(&self, issue_id: &IssueId) -> Option<&InboxPriority> {
        self.inbox_priorities
            .iter()
            .find(|p| matches!(&p.target, InboxTarget::Review(id) if id == issue_id))
    }

    pub fn parent_progress(&self, parent_id: &IssueId) -> (usize, usize) {
        let subs: Vec<&Issue> = self
            .issues
            .iter()
            .filter(|i| i.parent_id() == Some(parent_id))
            .collect();
        let done = subs
            .iter()
            .filter(|i| {
                matches!(
                    i.status,
                    IssueStatus::Done | IssueStatus::InReview | IssueStatus::Archived
                )
            })
            .count();
        (done, subs.len())
    }

    pub fn parent_repo_names(&self, parent_id: &IssueId) -> Vec<String> {
        let mut ids: Vec<&RepoId> = Vec::new();
        if let Some(parent) = self.issue_by_id(parent_id) {
            ids.push(&parent.repo_id);
        }
        for sub in self
            .issues
            .iter()
            .filter(|i| i.parent_id() == Some(parent_id))
        {
            if !ids.contains(&&sub.repo_id) {
                ids.push(&sub.repo_id);
            }
        }
        ids.into_iter()
            .filter_map(|id| self.repo_by_id(id).map(|r| r.name.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_issue(id: &str, key: &str, repo: &str, kind: IssueKind, status: IssueStatus) -> Issue {
        Issue {
            id: IssueId(id.into()),
            key: key.into(),
            title: format!("Title {key}"),
            description: String::new(),
            repo_id: RepoId(repo.into()),
            kind,
            status,
            linear_url: String::new(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        }
    }

    #[test]
    fn pending_reviews_includes_leaf_in_review_issues_and_excludes_containers_archived_and_blocked()
    {
        let parent = IssueId("p1".into());
        let archived_parent = IssueId("p2".into());
        let blocked_sub = IssueId("s-blocked".into());

        let snapshot = StateSnapshot {
            issues: vec![
                // Container parent in InReview -> excluded because it has sub-issues
                make_issue(
                    "p1",
                    "ENG-1",
                    "r1",
                    IssueKind::Parent,
                    IssueStatus::InReview,
                ),
                // Sub-issue in InReview -> included
                make_issue(
                    "s1",
                    "ENG-2",
                    "r1",
                    IssueKind::Sub {
                        parent_id: parent.clone(),
                    },
                    IssueStatus::InReview,
                ),
                // Sub-issue in InReview with pending attention -> excluded (already in inbox as attention)
                make_issue(
                    "s-blocked",
                    "ENG-3",
                    "r1",
                    IssueKind::Sub {
                        parent_id: parent.clone(),
                    },
                    IssueStatus::InReview,
                ),
                // Childless parent in InReview on another repo -> included
                make_issue(
                    "p-leaf",
                    "ENG-4",
                    "r2",
                    IssueKind::Parent,
                    IssueStatus::InReview,
                ),
                // Archived parent and its InReview child -> both excluded
                make_issue(
                    "p2",
                    "ENG-5",
                    "r1",
                    IssueKind::Parent,
                    IssueStatus::Archived,
                ),
                make_issue(
                    "s-arch-child",
                    "ENG-6",
                    "r1",
                    IssueKind::Sub {
                        parent_id: archived_parent,
                    },
                    IssueStatus::InReview,
                ),
                // Non-InReview leaf -> excluded
                make_issue(
                    "s-done",
                    "ENG-7",
                    "r1",
                    IssueKind::Sub { parent_id: parent },
                    IssueStatus::Done,
                ),
            ],
            attentions: vec![AttentionRequest {
                id: AttentionId("att-1".into()),
                issue_id: blocked_sub,
                session_id: SessionId("sess-1".into()),
                repo_id: RepoId("r1".into()),
                role: SessionRole::SubWorker,
                severity: AttentionSeverity::Decision,
                title: "Need input".into(),
                question: "Which?".into(),
                context: String::new(),
                options: vec!["A".into()],
                created_at: Utc::now(),
                status: AttentionStatus::Pending,
            }],
            ..Default::default()
        };

        let all_keys: Vec<&str> = snapshot
            .pending_reviews(None)
            .into_iter()
            .map(|i| i.key.as_str())
            .collect();
        assert_eq!(all_keys, vec!["ENG-2", "ENG-4"]);

        let r1_keys: Vec<&str> = snapshot
            .pending_reviews(Some(&RepoId("r1".into())))
            .into_iter()
            .map(|i| i.key.as_str())
            .collect();
        assert_eq!(r1_keys, vec!["ENG-2"]);

        let r2_keys: Vec<&str> = snapshot
            .pending_reviews(Some(&RepoId("r2".into())))
            .into_iter()
            .map(|i| i.key.as_str())
            .collect();
        assert_eq!(r2_keys, vec!["ENG-4"]);
    }

    #[test]
    fn pending_reviews_waits_until_running_ai_review_finishes() {
        let now = Utc::now();
        let mut snapshot = StateSnapshot {
            issues: vec![make_issue(
                "s1",
                "ENG-2",
                "r1",
                IssueKind::Parent,
                IssueStatus::InReview,
            )],
            sessions: vec![AgentSession {
                id: SessionId("rev-1".into()),
                issue_id: IssueId("s1".into()),
                repo_id: RepoId("r1".into()),
                role: SessionRole::Reviewer,
                status: SessionStatus::Running,
                backend: AgentBackend::ClaudeCode,
                model: "opus".into(),
                effort: None,
                external_session_id: None,
                worktree_path: None,
                progress_pct: 50,
                tokens_used: 0,
                token_usage: TokenUsage::default(),
                started_at: now,
                updated_at: now,
                logs: vec![],
                final_report: None,
                progress: SessionProgress::default(),
            }],
            ..Default::default()
        };

        assert_eq!(
            snapshot.effective_human_status(&snapshot.issues[0]),
            IssueStatus::InProgress
        );
        assert!(snapshot.pending_reviews(None).is_empty());

        snapshot.sessions[0].status = SessionStatus::Completed;
        assert_eq!(
            snapshot.effective_human_status(&snapshot.issues[0]),
            IssueStatus::InReview
        );
        assert_eq!(snapshot.pending_reviews(None).len(), 1);
    }

    #[test]
    fn pending_reviews_excludes_muted_issues() {
        let mut muted = make_issue(
            "s-muted",
            "ENG-10",
            "r1",
            IssueKind::Parent,
            IssueStatus::InReview,
        );
        muted.review_muted = true;
        let active = make_issue(
            "s-active",
            "ENG-11",
            "r1",
            IssueKind::Parent,
            IssueStatus::InReview,
        );

        let snapshot = StateSnapshot {
            issues: vec![muted, active],
            ..Default::default()
        };

        let keys: Vec<&str> = snapshot
            .pending_reviews(None)
            .into_iter()
            .map(|i| i.key.as_str())
            .collect();
        assert_eq!(keys, vec!["ENG-11"]);
    }

    #[test]
    fn supervisor_role_and_inbox_priority_helpers() {
        assert_eq!(SessionRole::Supervisor.label(), "Supervisor");
        assert_eq!(HeartbeatState::default(), HeartbeatState::Idle);
        assert_eq!(HeartbeatContext::default().interval_secs, 300);

        let now = Utc::now();
        let att_id = AttentionId("att-42".into());
        let review_id = IssueId("iss-99".into());
        let snapshot = StateSnapshot {
            inbox_priorities: vec![
                InboxPriority {
                    target: InboxTarget::Attention(att_id.clone()),
                    rank: 1,
                    level: InboxPriorityLevel::Critical,
                    reason: "Blocks release".into(),
                    updated_at: now,
                },
                InboxPriority {
                    target: InboxTarget::Review(review_id.clone()),
                    rank: 2,
                    level: InboxPriorityLevel::High,
                    reason: "Ready to merge".into(),
                    updated_at: now,
                },
            ],
            ..Default::default()
        };

        let att_prio = snapshot.inbox_priority_for_attention(&att_id).unwrap();
        assert_eq!(att_prio.rank, 1);
        assert_eq!(att_prio.level, InboxPriorityLevel::Critical);
        assert!(
            snapshot
                .inbox_priority_for_attention(&AttentionId("missing".into()))
                .is_none()
        );

        let rev_prio = snapshot.inbox_priority_for_review(&review_id).unwrap();
        assert_eq!(rev_prio.rank, 2);
        assert_eq!(rev_prio.level, InboxPriorityLevel::High);
        assert!(
            snapshot
                .inbox_priority_for_review(&IssueId("missing".into()))
                .is_none()
        );
    }

    #[test]
    fn knowledge_role_and_context_defaults() {
        assert_eq!(SessionRole::Knowledge.label(), "Knowledge");
        assert_eq!(KnowledgeState::default(), KnowledgeState::Idle);
        assert_eq!(KnowledgeState::Running.label(), "Running");
        assert_eq!(KnowledgeState::Error.label(), "Error");

        let ctx = KnowledgeContext::default();
        assert!(ctx.enabled);
        assert_eq!(ctx.interval_secs, 86_400);
        assert_eq!(ctx.min_entries, 3);
        assert_eq!(ctx.state, KnowledgeState::Idle);
        assert_eq!(ctx.consolidation_count, 0);
        assert_eq!(ctx.pending_inbox_count, 0);
    }
}
