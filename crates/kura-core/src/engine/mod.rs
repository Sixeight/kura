mod assessment;
mod external;
mod heartbeat;
mod knowledge;
mod linear_sync;
mod mcp;
mod parent;
mod review;
mod supervisor_mcp;
mod tick;
mod worker;

#[cfg(test)]
mod tests;

use crate::antigravity_runner::AntigravityRunner;
use crate::claude_runner::{
    ATTENTION_END_MARKER, ATTENTION_START_MARKER, AttentionPayload, ClaudeCodeRunner,
    HEARTBEAT_DECISION_SCHEMA, HeartbeatDecisionOutput, InboxPriorityDraft, PARENT_DECISION_SCHEMA,
    PR_DRAFT_SCHEMA, ParentDecisionOutput, PrDraftOutput, REVIEW_DECISION_SCHEMA,
    ReviewDecisionOutput, SubIssueDraft, extract_attention_payload,
};
use crate::codex_runner::CodexRunner;
use crate::command::Command;
use crate::config::{
    HarnessPurpose, KuraConfig, PrCreationMode, PromptRole, RepoConfig, ReviewMode,
    append_custom_instructions, append_skill_instructions, format_language_for_prompt,
};
use crate::linear::{
    CreateParentIssueInput, CreateSubIssueInput, LinearClient, LinearUpdatedIssue, UpdateIssueInput,
};
use crate::linear_comment::{
    ApprovalMergeMethod, CommentPostJob, CommentPostResult, CommentPusher,
    DEFAULT_MAX_FINAL_REPORT_CHARS, LinearCommentEvent, format_approved_comment,
    format_pr_created_comment, format_review_completed_comment, format_worker_completed_comment,
};
use crate::linear_status::{
    ExplicitLinearState, LinearIssueStates, StateChange, StatusPushJob, StatusPushResult,
    StatusPushRollback, StatusPusher, classify_linear_state, default_state_name_for_status,
    demo_workflow_states, is_pushed_to_linear, resolve_workflow_state_choice,
};
use crate::mcp::{
    build_parent_mcp_config_json, build_supervisor_mcp_config_json, resolve_current_exe_for_mcp,
};
use crate::model::*;
use crate::pr_poll::{
    GhPrFeedbackKind, GhPrSnapshot, GhPrState, PR_FEEDBACK_APPROVE_OPTION,
    PR_FEEDBACK_IGNORE_OPTION, find_matching_open_pr, format_pr_feedback_attention_context,
    format_pr_feedback_for_worker, is_pr_feedback_ignore_answer, list_open_github_prs,
    poll_github_pr,
};
use crate::review::{
    DEFAULT_MAX_DIFF_BYTES, EffectiveReviewMode, PrDraftContext, collect_issue_diff,
    collect_pr_draft_context, collect_review_summary, create_github_pr_with_content,
    detect_github_remote, detect_merge_conflicts_against_base, ensure_linear_url_in_body,
    ensure_worktree_committed, merge_github_pr, merge_local_branch, push_branch,
    remove_worktree_and_branch, resolve_base_ref, resolve_effective_review_mode,
};
use crate::runner::{AgentLaunchSpec, AgentRunner, RunnerEvent};
use crate::sqlite_store::SqliteStore;
use crate::store::{InMemoryStore, StateStore};
use crate::worktree::ensure_worktree;
use anyhow::{Context, Result, bail};
use chrono::Utc;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

use assessment::PendingHumanAssessmentEntry;
pub use assessment::{HUMAN_ASSESSMENT_SCHEMA, HumanAssessmentOutput};
pub use knowledge::{
    KNOWLEDGE_CONSOLIDATION_SCHEMA, KnowledgeConsolidationOutput, RepoKnowledgeOutput,
};

enum WorkerResumePrompt {
    AttentionAnswer {
        session_id: SessionId,
        external_session_id: String,
        answer: String,
    },
    ContinueWork {
        session_id: SessionId,
        external_session_id: String,
        reason: String,
    },
    ReviewFeedback {
        session_id: SessionId,
        external_session_id: String,
        feedback: String,
    },
    ResolveConflicts {
        session_id: SessionId,
        external_session_id: String,
        base_ref: String,
        conflict_files: Vec<String>,
        has_pr: bool,
        operator_note: Option<String>,
    },
    ResolveConflictsFresh {
        reuse_session_id: Option<SessionId>,
        base_ref: String,
        conflict_files: Vec<String>,
        has_pr: bool,
        operator_note: Option<String>,
    },
    ParentMessage {
        session_id: SessionId,
        external_session_id: String,
        message: String,
    },
    RestartInWorktree {
        session_id: SessionId,
    },
}

pub(super) struct PrPollIssueResult {
    pub issue_id: IssueId,
    pub repo_id: RepoId,
    pub issue_key: String,
    pub pr_url: String,
    pub result: Result<GhPrSnapshot, String>,
}

pub(super) struct DiscoveredPr {
    pub issue_id: IssueId,
    pub repo_id: RepoId,
    pub issue_key: String,
    pub pr_url: String,
}

enum ReviewJobResult {
    PrCreated {
        issue_id: IssueId,
        repo_id: RepoId,
        issue_key: String,
        result: Result<String, String>,
    },
    BranchPushed {
        issue_id: IssueId,
        repo_id: RepoId,
        issue_key: String,
        result: Result<(), String>,
    },
    PrMerged {
        issue_id: IssueId,
        repo_id: RepoId,
        issue_key: String,
        worktree_path: Option<String>,
        branch_name: Option<String>,
        result: Result<(), String>,
    },
    LiveWorktreeSummary {
        issue_id: IssueId,
        summary: ReviewSummary,
    },
    PrPollCompleted {
        results: Vec<PrPollIssueResult>,
        discovered: Vec<DiscoveredPr>,
    },
}

struct PendingPrDraft {
    issue_id: IssueId,
    repo_id: RepoId,
    issue_key: String,
    worktree_path: PathBuf,
    default_branch: String,
    branch_name: String,
    draft: bool,
    linear_url: String,
}

struct ConfigWatcher {
    path: PathBuf,
    last_raw: String,
    last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ParentWakeMode {
    /// Routine orchestration wake (progress check, sub-issue completion, operator message).
    /// Uses the lightweight `parent_model` / `parent_effort`.
    Standard,
    /// Initial start of a childless parent issue: inspect the codebase and decide whether
    /// to implement directly or split into Sub Issues and execute them.
    /// Uses the stronger `planner_model` / `planner_effort`.
    AutoPlan,
    /// Explicit operator request to split the parent issue into Sub Issues and execute them.
    /// Uses the stronger `planner_model` / `planner_effort`.
    ForcePlan,
    /// Explicit operator request to refine the specification of a Backlog/Ready parent issue
    /// without starting any implementation worker until approved.
    /// Uses the stronger `planner_model` / `planner_effort`.
    RefineSpec,
}

impl ParentWakeMode {
    fn uses_planner_model(self) -> bool {
        matches!(self, Self::AutoPlan | Self::ForcePlan | Self::RefineSpec)
    }

    fn harness_purpose(self) -> HarnessPurpose {
        if self.uses_planner_model() {
            HarnessPurpose::Planner
        } else {
            HarnessPurpose::Parent
        }
    }
}

fn parent_system_prompt(backend: AgentBackend, agent_language: &str) -> String {
    let lang = format_language_for_prompt(agent_language);
    let lang_rule = format!(
        "Write all human-facing output (`summary`, `plan`, `decisions_to_record`, `reply`, and `attention_request` fields) in {lang}."
    );
    match backend {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => format!(
            "You are kura's stateless Parent Orchestrator. \
             You have read-only codebase tools (`Read`, `Grep`, `Glob`) across the configured \
             repositories and active worktrees, plus `mcp__kura__*` tools to inspect worker \
             logs/diffs, control child workers (dispatch, message/wake, pause, resume, request \
             changes, discard worktree, create PR), and read/create/update/comment on \
             this Linear parent issue and its sub-issues. \
             Use your tools when inspecting code, creating/editing Linear sub-issues, or \
             messaging/managing child workers improves accuracy. Workers already dispatched or \
             messaged via MCP tools do not need to be duplicated in `dispatch_sub_keys`, and \
             sub-issues already created via `kura_linear_create_sub_issue` must not be duplicated \
             in `sub_issues_to_create`. \
             Make concise, concrete decisions, answer operator messages directly in the `reply` \
             field, and raise an `attention_request` only when human judgment is genuinely \
             required. {lang_rule}"
        ),
        AgentBackend::Codex | AgentBackend::Antigravity => format!(
            "You are kura's stateless Parent Orchestrator. \
             You have read-only codebase access across the configured repositories and active \
             worktrees, plus the `kura` MCP server tools (`kura_get_context`, \
             `kura_get_worker_logs`, `kura_get_issue_diff`, `kura_dispatch_worker`, \
             `kura_message_worker`, `kura_pause_worker`, `kura_resume_worker`, \
             `kura_request_changes`, `kura_discard_worktree`, `kura_create_pr`, \
             `kura_linear_*`) to inspect worker logs/diffs, control child \
             workers, and read/create/update/comment on this Linear parent issue and its \
             sub-issues. \
             Use your tools when inspecting code, creating/editing Linear sub-issues, or \
             messaging/managing child workers improves accuracy. Workers already dispatched or \
             messaged via MCP tools do not need to be duplicated in `dispatch_sub_keys`, and \
             sub-issues already created via `kura_linear_create_sub_issue` must not be duplicated \
             in `sub_issues_to_create`. \
             Make concise, concrete decisions, answer operator messages directly in the `reply` \
             field, and raise an `attention_request` only when human judgment is genuinely \
             required. {lang_rule}"
        ),
        AgentBackend::GrokBuild => format!(
            "You are kura's stateless Parent Orchestrator. \
             You have read-only access to the repository in your working directory and act by \
             returning the structured `ParentDecisionOutput` JSON (`summary`, `plan`, \
             `decisions_to_record`, `dispatch_sub_keys`, `sub_issues_to_create`, `all_done`, \
             `reply`, `attention_request`). \
             Make concise, concrete decisions, answer operator messages directly in the `reply` \
             field, and raise an `attention_request` only when human judgment is genuinely \
             required. {lang_rule}"
        ),
    }
}

fn worker_system_prompt(issue_key: &str, agent_language: &str) -> String {
    let lang = format_language_for_prompt(agent_language);
    format!(
        "You are a kura Sub-Issue Worker operating inside an isolated git worktree for {issue_key}. \
         Implement the issue cleanly, verify tests, and BEFORE FINISHING commit all your \
         changes cleanly on your worktree branch with descriptive commit messages. \
         If you hit an ambiguity, breaking schema change, or product decision requiring human \
         input, DO NOT guess: output a single JSON object wrapped between \
         {ATTENTION_START_MARKER} and {ATTENTION_END_MARKER} with fields \
         severity (\"blocker\"|\"approval\"|\"decision\"), title, question, context, options (string[]), \
         and stop immediately so the operator can reply via kura. \
         Write all messages, final reports, and attention request text \
         (title, question, context, options) in {lang}."
    )
}

fn build_runner(config: &KuraConfig) -> Result<Box<dyn AgentRunner>> {
    build_runner_for_backend(config, config.harness)
}

fn build_runner_for_backend(
    config: &KuraConfig,
    backend: AgentBackend,
) -> Result<Box<dyn AgentRunner>> {
    let sandbox = config.harness_sandbox_for(backend);
    Ok(match backend {
        AgentBackend::ClaudeCode => {
            Box::new(ClaudeCodeRunner::new(&config.claude.binary).sandboxed(sandbox))
        }
        AgentBackend::Antigravity => Box::new(
            AntigravityRunner::new(
                &config.antigravity.binary,
                config.antigravity.dangerously_skip_permissions,
            )
            .sandboxed(sandbox),
        ),
        AgentBackend::Codex => Box::new(CodexRunner::new(&config.codex.binary).sandboxed(sandbox)),
        AgentBackend::GrokBuild => {
            Box::new(ClaudeCodeRunner::grok_build(&config.grok.binary).sandboxed(sandbox))
        }
        AgentBackend::Simulated => bail!("harness \"Simulated\" is only available in demo mode"),
    })
}

fn runner_config_changed(old: &KuraConfig, new: &KuraConfig, backend: AgentBackend) -> bool {
    if old.harness_sandbox_for(backend) != new.harness_sandbox_for(backend) {
        return true;
    }
    match backend {
        AgentBackend::ClaudeCode => old.claude.binary != new.claude.binary,
        AgentBackend::Antigravity => {
            old.antigravity.binary != new.antigravity.binary
                || old.antigravity.dangerously_skip_permissions
                    != new.antigravity.dangerously_skip_permissions
        }
        AgentBackend::Codex => old.codex.binary != new.codex.binary,
        AgentBackend::GrokBuild => old.grok.binary != new.grok.binary,
        AgentBackend::Simulated => false,
    }
}

type RunnerFactory = Box<dyn Fn(&KuraConfig, AgentBackend) -> Result<Box<dyn AgentRunner>> + Send>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct WorkerOverride {
    harness: AgentBackend,
    model: String,
    effort: Option<String>,
}

enum EngineRunners {
    /// Production live mode: lazily instantiates one real runner per `AgentBackend`
    /// using the current `KuraConfig` (binary, sandbox profile, etc.), and tracks
    /// which runner instance owns each active `SessionId`.
    ///
    /// When config hot-reloads change a backend's runner settings, its entry is
    /// detached from `active` so future launches build a fresh runner while any
    /// in-flight sessions keep draining events and receiving `stop()` on their
    /// original runner until they finish.
    Dynamic {
        active: HashMap<AgentBackend, u64>,
        runners: HashMap<u64, Box<dyn AgentRunner>>,
        session_runners: HashMap<SessionId, u64>,
        next_runner_id: u64,
        builder: RunnerFactory,
    },
    /// Test mode (`live_with_backends`): routes every launch/stop/drain through the injected mock.
    Fixed(Box<dyn AgentRunner>),
}

impl EngineRunners {
    fn dynamic(initial_backend: AgentBackend, initial_runner: Box<dyn AgentRunner>) -> Self {
        Self::dynamic_with_builder(
            initial_backend,
            initial_runner,
            Box::new(build_runner_for_backend),
        )
    }

    fn dynamic_with_builder(
        initial_backend: AgentBackend,
        initial_runner: Box<dyn AgentRunner>,
        builder: RunnerFactory,
    ) -> Self {
        let mut active = HashMap::new();
        active.insert(initial_backend, 1);
        let mut runners = HashMap::new();
        runners.insert(1, initial_runner);
        Self::Dynamic {
            active,
            runners,
            session_runners: HashMap::new(),
            next_runner_id: 2,
            builder,
        }
    }

    fn reload_config(&mut self, old: &KuraConfig, new: &KuraConfig) {
        let Self::Dynamic {
            active,
            runners,
            session_runners,
            ..
        } = self
        else {
            return;
        };
        let mut invalidated = false;
        for backend in AgentBackend::LIVE_HARNESSES {
            if runner_config_changed(old, new, backend) && active.remove(&backend).is_some() {
                invalidated = true;
            }
        }
        if invalidated {
            Self::prune_retired_runners(active, runners, session_runners);
        }
    }

    fn prune_retired_runners(
        active: &HashMap<AgentBackend, u64>,
        runners: &mut HashMap<u64, Box<dyn AgentRunner>>,
        session_runners: &HashMap<SessionId, u64>,
    ) {
        let active_ids: HashSet<u64> = active.values().copied().collect();
        let busy_ids: HashSet<u64> = session_runners.values().copied().collect();
        runners.retain(|id, _| active_ids.contains(id) || busy_ids.contains(id));
    }

    fn launch(
        &mut self,
        backend: AgentBackend,
        config: &KuraConfig,
        spec: &AgentLaunchSpec,
    ) -> Result<()> {
        match self {
            Self::Fixed(runner) => {
                runner.launch(spec)?;
                Ok(())
            }
            Self::Dynamic {
                active,
                runners,
                session_runners,
                next_runner_id,
                builder,
            } => {
                let runner_id = match active.get(&backend).copied() {
                    Some(id) => id,
                    None => {
                        let built = builder(config, backend)?;
                        let id = *next_runner_id;
                        *next_runner_id = next_runner_id.saturating_add(1);
                        runners.insert(id, built);
                        active.insert(backend, id);
                        id
                    }
                };
                let runner = runners.get(&runner_id).expect("runner inserted above");
                runner.launch(spec)?;
                session_runners.insert(spec.session_id.clone(), runner_id);
                Ok(())
            }
        }
    }

    fn stop(&self, session_id: &SessionId) {
        match self {
            Self::Fixed(runner) => {
                let _ = runner.stop(session_id);
            }
            Self::Dynamic {
                runners,
                session_runners,
                ..
            } => {
                if let Some(runner_id) = session_runners.get(session_id)
                    && let Some(runner) = runners.get(runner_id)
                {
                    let _ = runner.stop(session_id);
                    return;
                }
                for runner in runners.values() {
                    let _ = runner.stop(session_id);
                }
            }
        }
    }

    fn drain_events(&mut self) -> Vec<RunnerEvent> {
        match self {
            Self::Fixed(runner) => runner.drain_events(),
            Self::Dynamic {
                active,
                runners,
                session_runners,
                ..
            } => {
                let mut ids: Vec<u64> = runners.keys().copied().collect();
                ids.sort_unstable();
                let mut events = Vec::new();
                for id in ids {
                    if let Some(runner) = runners.get(&id) {
                        events.extend(runner.drain_events());
                    }
                }
                for ev in &events {
                    if let RunnerEvent::Finished { session_id, .. } = ev {
                        session_runners.remove(session_id);
                    }
                }
                Self::prune_retired_runners(active, runners, session_runners);
                events
            }
        }
    }
}

#[derive(Clone, Default)]
struct LinearClients {
    by_workspace: BTreeMap<Option<String>, LinearClient>,
}

impl LinearClients {
    fn from_config(config: &KuraConfig) -> Self {
        let mut by_workspace = BTreeMap::new();
        for ws in config.resolve_linear_workspaces() {
            if ws.undefined {
                continue;
            }
            if let Some(key) = ws.api_key
                && let Ok(client) = LinearClient::new(key)
            {
                by_workspace.insert(ws.name, client);
            }
        }
        Self { by_workspace }
    }

    fn is_empty(&self) -> bool {
        self.by_workspace.is_empty()
    }

    fn get(&self, workspace: Option<&str>) -> Option<&LinearClient> {
        let key = workspace
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        self.by_workspace.get(&key)
    }

    fn for_repo(&self, config: &KuraConfig, repo_id: &RepoId) -> Option<&LinearClient> {
        let ws = config
            .repos
            .iter()
            .find(|r| r.id == repo_id.0)
            .and_then(RepoConfig::normalized_linear_workspace);
        self.get(ws)
    }
}

struct LinearSyncOutcome {
    issues: Vec<Issue>,
    synced_repo_ids: HashSet<RepoId>,
    errors: Vec<String>,
}

enum EngineMode {
    Demo,
    Live {
        config: Box<KuraConfig>,
        config_watcher: Option<Box<ConfigWatcher>>,
        runners: Box<EngineRunners>,
        linear: LinearClients,
        sync_rx: mpsc::Receiver<LinearSyncOutcome>,
        sync_tx: mpsc::Sender<LinearSyncOutcome>,
        sync_in_flight: bool,
        sync_pending_after_inflight: bool,
        review_rx: mpsc::Receiver<ReviewJobResult>,
        review_tx: mpsc::Sender<ReviewJobResult>,
        pr_poll_in_flight: bool,
        pending_pr_drafts: HashMap<SessionId, PendingPrDraft>,
    },
}

/// kura 側の状態遷移を Linear に反映するための状態。
struct LinearStatusSync {
    /// 直前に判定した時点の各 issue の状態。kura 側の遷移だけを検出するため。
    baseline: HashMap<IssueId, IssueStatus>,
    /// Live モードだけが持つ。
    pusher: Option<StatusPusher>,
}

pub struct IssueDiffJob {
    issue: Issue,
    worktree_path: PathBuf,
    repo_path: PathBuf,
    default_branch: String,
    configured_mode: ReviewMode,
}

impl IssueDiffJob {
    pub fn run(self) -> Result<IssueDiff> {
        collect_issue_diff(
            &self.issue,
            &self.worktree_path,
            &self.repo_path,
            &self.default_branch,
            self.configured_mode,
            DEFAULT_MAX_DIFF_BYTES,
        )
    }
}

pub enum PreparedIssueDiff {
    Ready(Box<IssueDiff>),
    Collect(Box<IssueDiffJob>),
}

pub struct LinearStatesJob {
    client: LinearClient,
    issue_id: IssueId,
}

impl LinearStatesJob {
    pub fn run(self) -> Result<LinearIssueStates> {
        self.client.fetch_issue_workflow_states(&self.issue_id.0)
    }
}

pub enum PreparedLinearStates {
    Ready(Box<LinearIssueStates>),
    Fetch(Box<LinearStatesJob>),
}

const MAX_CONFLICT_SAME_REASON_FAILURES: u32 = 2;

#[derive(Debug, Clone)]
struct ConflictResolutionContext {
    base_ref: String,
    conflict_files: Vec<String>,
    has_pr: bool,
    consecutive_same_reason_failures: u32,
    last_failure_reason: Option<String>,
}

impl ConflictResolutionContext {
    fn new(base_ref: String, conflict_files: Vec<String>, has_pr: bool) -> Self {
        Self {
            base_ref,
            conflict_files,
            has_pr,
            consecutive_same_reason_failures: 0,
            last_failure_reason: None,
        }
    }

    fn record_failure(&mut self, reason: &str) -> u32 {
        let normalized = reason.trim();
        if self.last_failure_reason.as_deref() == Some(normalized) {
            self.consecutive_same_reason_failures =
                self.consecutive_same_reason_failures.saturating_add(1);
        } else {
            self.consecutive_same_reason_failures = 1;
            self.last_failure_reason = Some(normalized.to_string());
        }
        self.consecutive_same_reason_failures
    }

    fn is_retry_blocked(&self) -> bool {
        self.consecutive_same_reason_failures >= MAX_CONFLICT_SAME_REASON_FAILURES
    }
}

/// UI から完全に独立したコアオーケストレーションエンジン。
/// Demo モード（UX 検証用）と Live モード（SQLite + Linear GraphQL + Claude Code CLI）の両方を統一的に扱う。
pub struct KuraEngine {
    store: Box<dyn StateStore>,
    state: StateSnapshot,
    /// Monotonically incremented whenever persistent state mutates (not on idle ticks).
    state_version: u64,
    mode: EngineMode,
    next_seq: u64,
    linear_status: Box<LinearStatusSync>,
    linear_comment_pusher: Option<CommentPusher>,
    /// Parents that were awake when one of their sub-issues moved to In Progress in Linear;
    /// they are woken again once the current one-shot run finishes.
    parents_to_rewake: Vec<IssueId>,
    /// Instructions for queued worker dispatches, keyed by the `Queued` session.
    /// Kept in memory only: after a restart the queued worker starts without them.
    queued_worker_notes: HashMap<SessionId, String>,
    /// Active conflict-resolution state per issue so failures/pauses preserve merge instructions
    /// and stop retrying loops on repeated identical errors.
    active_conflict_resolutions: HashMap<IssueId, ConflictResolutionContext>,
    /// Optional runtime override for Sub Worker harness, model, and effort (never writes `config.toml`).
    worker_override: Option<WorkerOverride>,
    /// Trigger reason recorded when the currently running Supervisor heartbeat session was launched.
    active_heartbeat_reason: Option<String>,
    /// Issues auto-started during the current Supervisor heartbeat run (used to reserve worker slots
    /// until their SubWorker sessions are actually spawned/queued).
    active_heartbeat_auto_started: HashSet<IssueId>,
    /// Inbox scopes snapshotted when the currently running knowledge consolidation session was launched.
    active_knowledge_inboxes: Vec<crate::knowledge::KnowledgeScope>,
    /// In-flight one-shot pre-human assessment sessions keyed by assessment `SessionId`.
    pending_human_assessments: HashMap<SessionId, PendingHumanAssessmentEntry>,
    /// Consecutive autonomous worker interventions (answering worker questions or auto-recovering
    /// worker failures) per issue, reset on worker completion or human intervention.
    assessment_auto_handle_counts: HashMap<IssueId, u32>,
}

impl KuraEngine {
    pub fn with_demo_data() -> Self {
        Self::demo_with_snapshot(crate::seed::demo_snapshot())
    }

    pub fn demo_with_snapshot(initial: StateSnapshot) -> Self {
        let store = Box::new(InMemoryStore::new(initial.clone()));
        let mut engine = Self {
            store,
            state: initial,
            state_version: 1,
            mode: EngineMode::Demo,
            next_seq: 100,
            linear_status: Box::new(LinearStatusSync {
                baseline: HashMap::new(),
                pusher: None,
            }),
            linear_comment_pusher: None,
            parents_to_rewake: Vec::new(),
            queued_worker_notes: HashMap::new(),
            active_conflict_resolutions: HashMap::new(),
            worker_override: None,
            active_heartbeat_reason: None,
            active_heartbeat_auto_started: HashSet::new(),
            active_knowledge_inboxes: Vec::new(),
            pending_human_assessments: HashMap::new(),
            assessment_auto_handle_counts: HashMap::new(),
        };
        engine.sync_worker_settings_snapshot();
        engine
    }

    pub fn live(config: KuraConfig) -> Result<Self> {
        let db_path = config.db_path();
        let store = SqliteStore::open(&db_path)?;
        let runner = build_runner(&config)?;
        let runners = EngineRunners::dynamic(config.harness, runner);
        Self::live_with_runners(config, None, Box::new(store), runners)
    }

    pub fn live_from_path(config_path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(config_path)
            .with_context(|| format!("Failed to read config file: {}", config_path.display()))?;
        let config: KuraConfig = toml::from_str(&raw)
            .with_context(|| format!("Failed to parse TOML config: {}", config_path.display()))?;
        let canonical = fs::canonicalize(config_path).unwrap_or_else(|_| config_path.to_path_buf());
        let db_path = config.db_path();
        let store = SqliteStore::open(&db_path)?;
        let runner = build_runner(&config)?;
        let runners = EngineRunners::dynamic(config.harness, runner);
        Self::live_with_runners(config, Some((canonical, raw)), Box::new(store), runners)
    }

    pub fn live_with_backends(
        config: KuraConfig,
        store: Box<dyn StateStore>,
        runner: Box<dyn AgentRunner>,
    ) -> Result<Self> {
        Self::live_with_backends_and_config_path(config, None, store, runner)
    }

    pub fn live_with_backends_and_config_path(
        config: KuraConfig,
        config_source: Option<(PathBuf, String)>,
        store: Box<dyn StateStore>,
        runner: Box<dyn AgentRunner>,
    ) -> Result<Self> {
        Self::live_with_runners(config, config_source, store, EngineRunners::Fixed(runner))
    }

    #[cfg(test)]
    pub(super) fn live_with_dynamic_runner_builder(
        config: KuraConfig,
        config_source: Option<(PathBuf, String)>,
        store: Box<dyn StateStore>,
        builder: RunnerFactory,
    ) -> Result<Self> {
        let initial_runner = builder(&config, config.harness)?;
        let runners = EngineRunners::dynamic_with_builder(config.harness, initial_runner, builder);
        Self::live_with_runners(config, config_source, store, runners)
    }

    #[cfg(test)]
    pub(super) fn dynamic_runner_count(&self) -> usize {
        match &self.mode {
            EngineMode::Live { runners, .. } => match runners.as_ref() {
                EngineRunners::Dynamic { runners, .. } => runners.len(),
                EngineRunners::Fixed(_) => 1,
            },
            EngineMode::Demo => 0,
        }
    }

    pub(super) fn resolve_custom_prompt(
        &self,
        repo_id: &RepoId,
        role: PromptRole,
    ) -> Result<Option<String>> {
        let EngineMode::Live {
            config,
            config_watcher,
            ..
        } = &self.mode
        else {
            return Ok(None);
        };
        let config_dir = config_watcher.as_ref().and_then(|w| {
            w.path.parent().map(|p| {
                if p.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    p
                }
            })
        });
        config.resolve_custom_prompt(repo_id, role, config_dir)
    }

    pub(super) fn resolve_skill(
        &self,
        repo_id: &RepoId,
        purpose: HarnessPurpose,
    ) -> Option<String> {
        let EngineMode::Live { config, .. } = &self.mode else {
            return None;
        };
        config.resolve_skill(repo_id, purpose)
    }

    pub(super) fn format_repo_skills_prompt_section(&self, repo_id: &RepoId) -> Option<String> {
        let EngineMode::Live { config, .. } = &self.mode else {
            return None;
        };
        let skills = config.effective_repo_skills(repo_id);
        if skills.is_empty() {
            return None;
        }
        let mut out = String::from(
            "Configured Repository Skills (kura automatically invokes these per role):\n",
        );
        for (purpose, skill) in skills {
            out.push_str(&format!("- {}: `{}`\n", purpose.key(), skill));
        }
        Some(out.trim_end().to_string())
    }

    fn live_with_runners(
        config: KuraConfig,
        config_source: Option<(PathBuf, String)>,
        mut store: Box<dyn StateStore>,
        runners: EngineRunners,
    ) -> Result<Self> {
        let mut state = store.load()?;
        state.repos = config.repositories();

        // Any managed session left `Running` from a previous crashed process is marked `Paused` on startup.
        // External sessions keep their live status if their process is still alive (reaped below otherwise).
        for sess in &mut state.sessions {
            if sess.status == SessionStatus::Running && sess.role != SessionRole::External {
                sess.status = SessionStatus::Paused;
            }
        }
        for ctx in &mut state.parent_contexts {
            if ctx.state == ParentState::Awake {
                ctx.state = ParentState::Sleeping;
            }
        }
        promote_idle_pr_issues_to_review_in_snapshot(&mut state);
        if state.heartbeat.state == HeartbeatState::Running {
            state.heartbeat.state = HeartbeatState::Idle;
        }
        state.heartbeat.enabled = config.heartbeat.enabled;
        state.heartbeat.interval_secs = config.heartbeat.interval_secs;
        if state.knowledge.state == KnowledgeState::Running {
            state.knowledge.state = KnowledgeState::Idle;
        }
        state.knowledge.enabled = config.knowledge.enabled && config.knowledge.consolidate_enabled;
        state.knowledge.interval_secs = config.knowledge.consolidate_interval_secs;
        state.knowledge.min_entries = config.knowledge.consolidate_min_entries;
        if !state.knowledge.enabled {
            state.knowledge.next_consolidation_at = None;
        } else if state.knowledge.interval_secs > 0
            && state.knowledge.next_consolidation_at.is_none()
        {
            let base = state
                .knowledge
                .last_consolidated_at
                .unwrap_or_else(Utc::now);
            state.knowledge.next_consolidation_at =
                Some(base + chrono::Duration::seconds(state.knowledge.interval_secs as i64));
        }
        if let Ok(count) = crate::knowledge::KnowledgeStore::from_config(&config.knowledge)
            .count_all_inbox_entries()
        {
            state.knowledge.pending_inbox_count = count;
        }

        let linear = LinearClients::from_config(&config);

        let config_watcher = config_source.map(|(path, last_raw)| {
            Box::new(ConfigWatcher {
                path,
                last_raw,
                last_error: None,
            })
        });

        let (sync_tx, sync_rx) = mpsc::channel();
        let (review_tx, review_rx) = mpsc::channel();
        store.save(&state)?;
        let linear_status_baseline = status_baseline(&state);

        let mut engine = Self {
            store,
            state,
            state_version: 1,
            mode: EngineMode::Live {
                config: Box::new(config),
                config_watcher,
                runners: Box::new(runners),
                linear,
                sync_rx,
                sync_tx,
                sync_in_flight: false,
                sync_pending_after_inflight: false,
                review_rx,
                review_tx,
                pr_poll_in_flight: false,
                pending_pr_drafts: HashMap::new(),
            },
            next_seq: Utc::now().timestamp_millis() as u64,
            linear_status: Box::new(LinearStatusSync {
                baseline: linear_status_baseline,
                pusher: Some(StatusPusher::spawn()),
            }),
            linear_comment_pusher: Some(CommentPusher::spawn()),
            parents_to_rewake: Vec::new(),
            queued_worker_notes: HashMap::new(),
            active_conflict_resolutions: HashMap::new(),
            worker_override: None,
            active_heartbeat_reason: None,
            active_heartbeat_auto_started: HashSet::new(),
            active_knowledge_inboxes: Vec::new(),
            pending_human_assessments: HashMap::new(),
            assessment_auto_handle_counts: HashMap::new(),
        };
        engine.sync_worker_settings_snapshot();
        if engine.reap_dead_external_sessions() {
            let _ = engine.persist_state();
        }

        // Trigger initial Linear sync automatically if API key is present
        if engine.has_linear_client() {
            let _ = engine.dispatch(Command::SyncLinear);
        }

        Ok(engine)
    }

    pub fn state_version(&self) -> u64 {
        self.state_version
    }

    pub(super) fn persist_state(&mut self) -> Result<()> {
        self.state_version = self.state_version.saturating_add(1);
        self.store.save(&self.state)
    }

    pub fn config_path(&self) -> Option<&Path> {
        match &self.mode {
            EngineMode::Live {
                config_watcher: Some(w),
                ..
            } => Some(w.path.as_path()),
            _ => None,
        }
    }

    pub fn is_demo(&self) -> bool {
        matches!(self.mode, EngineMode::Demo)
    }

    pub fn has_linear_client(&self) -> bool {
        match &self.mode {
            EngineMode::Live { linear, .. } => !linear.is_empty(),
            EngineMode::Demo => false,
        }
    }

    pub fn is_syncing(&self) -> bool {
        matches!(
            &self.mode,
            EngineMode::Live {
                sync_in_flight: true,
                ..
            }
        )
    }

    pub fn state(&self) -> &StateSnapshot {
        &self.state
    }

    /// Gracefully stop running agent processes and persist state (called on explicit `kura daemon stop`).
    pub fn shutdown_all_running(&mut self) {
        let running_ids: Vec<SessionId> = self
            .state
            .sessions
            .iter()
            .filter(|s| s.status == SessionStatus::Running)
            .map(|s| s.id.clone())
            .collect();

        if let EngineMode::Live { runners, .. } = &self.mode {
            for sid in &running_ids {
                runners.stop(sid);
            }
        }

        for sess in &mut self.state.sessions {
            if sess.status == SessionStatus::Running && sess.role != SessionRole::External {
                sess.status = SessionStatus::Paused;
            }
        }
        for ctx in &mut self.state.parent_contexts {
            if ctx.state == ParentState::Awake {
                ctx.state = ParentState::Sleeping;
            }
        }
        if self.state.heartbeat.state == HeartbeatState::Running {
            self.state.heartbeat.state = HeartbeatState::Idle;
        }
        if self.state.knowledge.state == KnowledgeState::Running {
            self.state.knowledge.state = KnowledgeState::Idle;
        }

        self.push_event(None, None, "Daemon stopped gracefully".into());
        let _ = self.persist_state();
    }

    pub(super) fn clear_review_muted_for_non_in_review(&mut self) {
        for issue in &mut self.state.issues {
            if issue.status != IssueStatus::InReview && issue.review_muted {
                issue.review_muted = false;
            }
        }
    }

    pub fn dispatch(&mut self, cmd: Command) -> Result<()> {
        let result = self.apply_command(cmd);
        self.clear_review_muted_for_non_in_review();
        self.push_status_changes_to_linear();
        let dirty = result?;
        if dirty {
            self.persist_state()?;
        }
        Ok(())
    }

    /// Returns `Ok(true)` when persistent state changed and should be saved.
    fn apply_command(&mut self, cmd: Command) -> Result<bool> {
        match cmd {
            Command::SyncLinear => {
                let reloaded = self.reload_config_if_changed();
                if !(reloaded && self.is_syncing()) {
                    self.trigger_linear_sync()?;
                }
                Ok(true)
            }
            Command::StartParentIssue { issue_id } => {
                self.start_parent_issue(&issue_id)?;
                Ok(true)
            }
            Command::DecomposeParentIssue { issue_id } => {
                self.decompose_parent_issue(&issue_id)?;
                Ok(true)
            }
            Command::RefineParentIssue { issue_id } => {
                self.refine_parent_issue(&issue_id)?;
                Ok(true)
            }
            Command::StartSubIssue { issue_id } => {
                self.start_sub_issue(&issue_id)?;
                Ok(true)
            }
            Command::WakeParent { issue_id, reason } => {
                self.wake_parent(&issue_id, reason)?;
                Ok(true)
            }
            Command::SendParentMessage { issue_id, message } => {
                self.send_parent_message(&issue_id, message)?;
                Ok(true)
            }
            Command::SendWorkerMessage { issue_id, message } => {
                self.send_worker_message(&issue_id, message)?;
                Ok(true)
            }
            Command::TogglePauseSession { session_id } => {
                self.toggle_pause_session(&session_id)?;
                Ok(true)
            }
            Command::ResolveAttention {
                attention_id,
                answer,
            } => {
                self.resolve_attention(&attention_id, answer)?;
                Ok(true)
            }
            Command::DismissAttention { attention_id } => {
                self.dismiss_attention(&attention_id)?;
                Ok(true)
            }
            Command::CreatePullRequest { issue_id, draft } => {
                self.create_pull_request(&issue_id, draft)?;
                Ok(true)
            }
            Command::RequestChanges { issue_id, feedback } => {
                self.request_changes(&issue_id, feedback)?;
                Ok(true)
            }
            Command::RunReview { issue_id } => {
                self.run_review(&issue_id)?;
                Ok(true)
            }
            Command::ResolveConflicts { issue_id } => {
                self.resolve_conflicts(&issue_id)?;
                Ok(true)
            }
            Command::ApproveIssue { issue_id } => {
                self.approve_issue(&issue_id)?;
                Ok(true)
            }
            Command::SetReviewMuted { issue_id, muted } => {
                self.set_review_muted(&issue_id, muted)?;
                Ok(true)
            }
            Command::MoveIssueToTodo { issue_id } => {
                self.move_issue_to_todo(&issue_id)?;
                Ok(true)
            }
            Command::SetLinearStatus {
                issue_id,
                state_name,
                state_id,
                state_type,
            } => {
                self.set_linear_status(&issue_id, state_name, state_id, state_type)?;
                Ok(true)
            }
            Command::DiscardWorktree { issue_id } => {
                self.discard_worktree(&issue_id)?;
                Ok(true)
            }
            Command::SetWorkerConfig {
                harness,
                model,
                effort,
            } => {
                self.set_worker_config(harness, model, effort)?;
                Ok(true)
            }
            Command::ResetWorkerConfig => {
                self.reset_worker_config();
                Ok(true)
            }
            Command::TriggerHeartbeat => {
                self.trigger_heartbeat()?;
                Ok(true)
            }
            Command::SetHeartbeatEnabled { enabled } => {
                self.set_heartbeat_enabled(enabled);
                Ok(true)
            }
            Command::TriggerKnowledgeConsolidation => {
                self.trigger_knowledge_consolidation()?;
                Ok(true)
            }
            Command::SetKnowledgeConsolidationEnabled { enabled } => {
                self.set_knowledge_consolidation_enabled(enabled);
                Ok(true)
            }
            Command::ReorderWorkerQueue { issue_ids } => {
                self.reorder_worker_queue(&issue_ids);
                Ok(true)
            }
            Command::ReportExternalHook(payload) => Ok(self.apply_external_hook(*payload)),
            Command::DismissExternalSession { session_id } => {
                self.dismiss_external_session(&session_id)?;
                Ok(true)
            }
            Command::Tick => Ok(self.tick()),
        }
    }

    fn effective_worker_settings(
        &self,
        repo_id: &RepoId,
    ) -> (AgentBackend, String, Option<String>, String, Option<f64>) {
        match &self.mode {
            EngineMode::Live { config, .. } => {
                if let Some(ov) = &self.worker_override {
                    let permission_mode = config.permission_mode_for(ov.harness).to_string();
                    let budget = (ov.harness == AgentBackend::ClaudeCode)
                        .then_some(config.claude.worker_max_budget_usd)
                        .flatten();
                    (
                        ov.harness,
                        ov.model.clone(),
                        ov.effort.clone(),
                        permission_mode,
                        budget,
                    )
                } else {
                    let role = config.resolved_role_for_repo(repo_id, HarnessPurpose::Worker);
                    let budget = (role.backend == AgentBackend::ClaudeCode)
                        .then_some(config.claude.worker_max_budget_usd)
                        .flatten();
                    (
                        role.backend,
                        role.model,
                        role.effort,
                        role.permission_mode,
                        budget,
                    )
                }
            }
            EngineMode::Demo => {
                if let Some(ov) = &self.worker_override {
                    (
                        ov.harness,
                        ov.model.clone(),
                        ov.effort.clone(),
                        "acceptEdits".into(),
                        None,
                    )
                } else {
                    (
                        AgentBackend::ClaudeCode,
                        "opus".into(),
                        None,
                        "acceptEdits".into(),
                        None,
                    )
                }
            }
        }
    }

    fn effective_conflict_settings(
        &self,
        repo_id: &RepoId,
    ) -> (AgentBackend, String, Option<String>, String, Option<f64>) {
        match &self.mode {
            EngineMode::Live { config, .. } => {
                let repo = config.repos.iter().find(|r| r.id == repo_id.0);
                let explicit_conflict = repo.and_then(|r| r.harnesses.conflict).or_else(|| {
                    let has_repo_worker_or_default =
                        repo.is_some_and(|r| r.harnesses.worker.is_some() || r.harness.is_some());
                    (!has_repo_worker_or_default)
                        .then(|| config.explicit_role_harness(HarnessPurpose::Conflict))
                        .flatten()
                });
                if explicit_conflict.is_none()
                    && let Some(ov) = &self.worker_override
                {
                    let base = config.agent_settings_for(ov.harness);
                    let conflict_model = config
                        .agents
                        .conflict
                        .model
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or_else(|| {
                            config
                                .has_explicit_role_model(HarnessPurpose::Conflict, ov.harness)
                                .then(|| base.conflict_model.clone())
                        })
                        .unwrap_or_else(|| ov.model.clone());
                    let conflict_effort = config
                        .agents
                        .conflict
                        .effort
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .or(base.conflict_effort);
                    let budget = (ov.harness == AgentBackend::ClaudeCode)
                        .then_some(config.claude.worker_max_budget_usd)
                        .flatten();
                    (
                        ov.harness,
                        conflict_model,
                        conflict_effort,
                        base.permission_mode,
                        budget,
                    )
                } else {
                    let role = config.resolved_role_for_repo(repo_id, HarnessPurpose::Conflict);
                    let budget = (role.backend == AgentBackend::ClaudeCode)
                        .then_some(config.claude.worker_max_budget_usd)
                        .flatten();
                    (
                        role.backend,
                        role.model,
                        role.effort,
                        role.permission_mode,
                        budget,
                    )
                }
            }
            EngineMode::Demo => {
                let (backend, model, _, permission_mode, budget) =
                    self.effective_worker_settings(repo_id);
                (backend, model, Some("low".into()), permission_mode, budget)
            }
        }
    }

    fn sync_worker_settings_snapshot(&mut self) {
        let (default_harness, default_model, default_effort, harness_defaults) = match &self.mode {
            EngineMode::Live { config, .. } => {
                let role = config.resolved_role(HarnessPurpose::Worker);
                (
                    role.backend,
                    role.model,
                    role.effort,
                    config.worker_defaults(),
                )
            }
            EngineMode::Demo => {
                let defaults = KuraConfig::default().worker_defaults();
                (AgentBackend::ClaudeCode, "opus".into(), None, defaults)
            }
        };

        let (harness, model, effort, overridden) = match &self.worker_override {
            Some(ov) => (ov.harness, ov.model.clone(), ov.effort.clone(), true),
            None => (default_harness, default_model, default_effort, false),
        };

        self.state.worker_settings = WorkerSettingsState {
            harness,
            model,
            effort,
            overridden,
            harness_defaults,
        };
    }

    pub(super) fn sync_heartbeat_config(&mut self) {
        if let EngineMode::Live { config, .. } = &self.mode {
            self.state.heartbeat.enabled = config.heartbeat.enabled;
            self.state.heartbeat.interval_secs = config.heartbeat.interval_secs;
            if !config.heartbeat.enabled {
                self.state.heartbeat.next_beat_at = None;
            }
        }
    }

    fn set_worker_config(
        &mut self,
        harness: AgentBackend,
        model: String,
        effort: Option<String>,
    ) -> Result<()> {
        if harness == AgentBackend::Simulated {
            bail!("harness \"Simulated\" cannot be selected");
        }
        let model = model.trim().to_string();
        let effort = effort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let (default_harness, default_model, default_effort) = match &self.mode {
            EngineMode::Live { config, .. } => {
                let role = config.resolved_role(HarnessPurpose::Worker);
                (role.backend, role.model, role.effort)
            }
            EngineMode::Demo => (AgentBackend::ClaudeCode, "opus".into(), None),
        };

        if harness == default_harness && model == default_model && effort == default_effort {
            self.worker_override = None;
        } else {
            self.worker_override = Some(WorkerOverride {
                harness,
                model,
                effort,
            });
        }

        self.sync_worker_settings_snapshot();
        let summary = self.state.worker_settings.compact_label();
        let msg = if self.state.worker_settings.overridden {
            format!("Switched worker settings to {summary} (runtime override)")
        } else {
            format!("Worker settings match config defaults ({summary})")
        };
        self.push_event(None, None, msg);
        Ok(())
    }

    fn reset_worker_config(&mut self) {
        self.worker_override = None;
        self.sync_worker_settings_snapshot();
        let summary = self.state.worker_settings.compact_label();
        self.push_event(
            None,
            None,
            format!("Reset worker settings to config defaults ({summary})"),
        );
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.next_seq += 1;
        format!("{prefix}-{}", self.next_seq)
    }

    fn push_event(&mut self, repo_id: Option<RepoId>, issue_key: Option<String>, message: String) {
        self.state.events.push(SystemEvent {
            timestamp: Utc::now(),
            repo_id,
            issue_key,
            message,
        });
        if self.state.events.len() > 100 {
            let drain_len = self.state.events.len() - 100;
            self.state.events.drain(0..drain_len);
        }
    }
}

const MAX_PARENT_MESSAGES: usize = 50;

fn slice_recent_decisions(decisions: &[String], max_decisions: usize) -> &[String] {
    if max_decisions == 0 || decisions.len() <= max_decisions {
        decisions
    } else {
        &decisions[decisions.len() - max_decisions..]
    }
}

fn status_baseline(state: &StateSnapshot) -> HashMap<IssueId, IssueStatus> {
    state
        .issues
        .iter()
        .map(|i| (i.id.clone(), i.status))
        .collect()
}

/// Move persisted `InProgress` leaf issues that already have a PR URL (and no active/queued
/// worker, running review, awake parent, or pending attention) into `InReview` on startup so
/// PR-backed work does not remain stuck in the Running column.
fn promote_idle_pr_issues_to_review_in_snapshot(state: &mut StateSnapshot) {
    let promote_ids: Vec<IssueId> = state
        .issues
        .iter()
        .filter(|issue| {
            issue.status == IssueStatus::InProgress
                && !state.is_issue_archived(issue)
                && !state.has_sub_issues(&issue.id)
                && issue
                    .pr_url
                    .as_deref()
                    .is_some_and(|u| !u.trim().is_empty())
                && !state.has_running_review(&issue.id)
                && state.pending_attention_for_issue(&issue.id).is_none()
                && !(issue.is_parent()
                    && state
                        .parent_context(&issue.id)
                        .is_some_and(|c| c.state == ParentState::Awake))
                && !state.sessions.iter().any(|s| {
                    s.issue_id == issue.id
                        && s.role == SessionRole::SubWorker
                        && matches!(
                            s.status,
                            SessionStatus::Queued
                                | SessionStatus::Running
                                | SessionStatus::WaitingHuman
                                | SessionStatus::Paused
                        )
                })
        })
        .map(|i| i.id.clone())
        .collect();

    for id in promote_ids {
        if let Some(issue) = state.issues.iter_mut().find(|i| i.id == id) {
            issue.status = IssueStatus::InReview;
        }
    }
}

fn trim_parent_messages(messages: &mut Vec<ParentMessage>) {
    if messages.len() > MAX_PARENT_MESSAGES {
        let drop_n = messages.len() - MAX_PARENT_MESSAGES;
        messages.drain(0..drop_n);
    }
}

fn insert_parent_reply(
    messages: &mut Vec<ParentMessage>,
    content: String,
    timestamp: chrono::DateTime<Utc>,
) {
    let reply = ParentMessage {
        sender: ParentMessageSender::Parent,
        content,
        timestamp,
        delivered: true,
    };
    if let Some(pos) = messages
        .iter()
        .position(|m| m.sender == ParentMessageSender::Operator && !m.delivered)
    {
        messages.insert(pos, reply);
    } else {
        messages.push(reply);
    }
    trim_parent_messages(messages);
}

fn build_conflict_resolution_prompt(
    issue_key: &str,
    base_ref: &str,
    conflict_files: &[String],
    has_pr: bool,
) -> String {
    let files_section = if conflict_files.is_empty() {
        String::new()
    } else {
        format!(
            "\n\nDetected conflicting file(s):\n- {}",
            conflict_files.join("\n- ")
        )
    };

    let pr_note = if has_pr {
        " Do NOT rebase or force-push published PR history."
    } else {
        ""
    };

    let (target_note, git_instructions) = if let Some(remote_branch) =
        base_ref.strip_prefix("origin/")
    {
        (
            format!(
                "Comparison target ref: remote-tracking branch `{base_ref}` (conflicts were detected against `{base_ref}`)."
            ),
            format!(
                "1. Fetch the latest base branch (`git fetch origin {remote_branch}`) and merge `{base_ref}` into your current worktree branch (`git merge {base_ref}`).{pr_note}"
            ),
        )
    } else {
        (
            format!(
                "Comparison target ref: local branch `{base_ref}` (NOT `origin/{base_ref}`). Do NOT check `origin/{base_ref}..HEAD` alone and assume there are no conflicts — you MUST merge local `{base_ref}`."
            ),
            format!(
                "1. Merge the latest local `{base_ref}` into your current worktree branch (`git merge {base_ref}`).{pr_note}"
            ),
        )
    };

    format!(
        "Merging your branch for {issue_key} into `{base_ref}` hit merge conflicts.\n\
         {target_note}{files_section}\n\n\
         Please resolve all conflicts cleanly inside this worktree:\n\
         {git_instructions}\n\
         2. Resolve every conflict carefully so both the latest `{base_ref}` changes and your {issue_key} changes are preserved correctly.\n\
         3. Run the project's build/tests to confirm everything compiles and passes.\n\
         4. Commit the resolved merge cleanly with no remaining conflict markers or uncommitted files."
    )
}

fn format_review_report(
    output: &ReviewDecisionOutput,
    verdict: ReviewVerdict,
    round: u32,
) -> String {
    let mut out = format!(
        "### AI Review (Round {round}) — {}\n\n{}\n",
        verdict.label(),
        output.summary.trim()
    );
    if !output.findings.is_empty() {
        out.push_str("\n#### Findings\n");
        for f in &output.findings {
            let loc = f
                .file
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(|p| format!(" `{p}`"))
                .unwrap_or_default();
            out.push_str(&format!("- **[{}]**{loc}: {}\n", f.severity, f.message));
        }
    }
    out
}

fn format_review_feedback(output: &ReviewDecisionOutput, round: u32) -> String {
    if let Some(fb) = output
        .feedback_for_worker
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return format!("Automated code review (round {round}) requested changes:\n\n{fb}");
    }
    let mut out = format!(
        "Automated code review (round {round}) requested changes:\n\n{}\n",
        output.summary.trim()
    );
    for f in &output.findings {
        let loc = f
            .file
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .map(|p| format!(" ({p})"))
            .unwrap_or_default();
        out.push_str(&format!("- [{}]{loc}: {}\n", f.severity, f.message));
    }
    out
}

fn truncate_preview(s: &str, max_chars: usize) -> String {
    let one_line = s.replace('\n', " ");
    let mut chars = one_line.chars();
    let truncated: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{truncated}…")
    } else {
        truncated
    }
}
