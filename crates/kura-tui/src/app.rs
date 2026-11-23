use crate::backend::KuraBackend;
use crate::hyperlink::LinkMap;
use crate::i18n::Text;
use crate::mouse::HitMap;
use crate::notification::{
    Notification, NotificationTracker, expire_notifications, push_notifications,
};
use crate::settings::{SettingsPaneFocus, SettingsSection, SettingsState};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kura_core::{
    AgentBackend, AgentSession, AttentionId, Command, DEFAULT_MAX_DIFF_BYTES,
    HarnessWorkerDefaults, IssueDiff, IssueId, IssueStatus, KuraConfig, Language, ParentState,
    RepoId, ReviewConfig, ReviewMode, SessionId, SessionRole, SessionStatus, StateSnapshot,
    TokenUsage, UiConfig, WorkerSettingsState, binary_in_path, collect_issue_diff,
    detect_github_remote, detect_merge_conflicts,
};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;

struct ConflictCheckJob {
    issue_id: IssueId,
    worktree_path: Option<PathBuf>,
    repo_path: Option<PathBuf>,
    branch_name: Option<String>,
    base_branch: String,
    fallback_conflicts: Vec<String>,
    tick: u64,
}

struct ConflictCheckResult {
    issue_id: IssueId,
    conflicts: Vec<String>,
    tick: u64,
}

struct ConflictWorker {
    req_tx: mpsc::Sender<ConflictCheckJob>,
    res_rx: mpsc::Receiver<ConflictCheckResult>,
    in_flight: Option<IssueId>,
}

impl ConflictWorker {
    fn spawn() -> Self {
        let (req_tx, req_rx) = mpsc::channel::<ConflictCheckJob>();
        let (res_tx, res_rx) = mpsc::channel::<ConflictCheckResult>();
        thread::spawn(move || {
            while let Ok(mut job) = req_rx.recv() {
                // Coalesce rapid selection changes: only run git for the latest selected issue.
                while let Ok(newer) = req_rx.try_recv() {
                    job = newer;
                }
                let mut conflicts = Vec::new();
                if let Some(wt) = job.worktree_path.as_deref().filter(|p| p.exists()) {
                    conflicts = detect_merge_conflicts(wt, &job.base_branch, "HEAD");
                }
                if conflicts.is_empty()
                    && let (Some(repo), Some(branch)) =
                        (job.repo_path.as_deref(), job.branch_name.as_deref())
                {
                    conflicts = detect_merge_conflicts(repo, &job.base_branch, branch);
                }
                if conflicts.is_empty() && !job.fallback_conflicts.is_empty() {
                    conflicts = job.fallback_conflicts;
                }
                if res_tx
                    .send(ConflictCheckResult {
                        issue_id: job.issue_id,
                        conflicts,
                        tick: job.tick,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            req_tx,
            res_rx,
            in_flight: None,
        }
    }
}

struct DiffFetchJob {
    issue_id: IssueId,
    tick: u64,
}

struct DiffFetchResult {
    issue_id: IssueId,
    tick: u64,
    result: Result<IssueDiff, String>,
}

struct DiffWorker {
    req_tx: mpsc::Sender<DiffFetchJob>,
    res_rx: mpsc::Receiver<DiffFetchResult>,
    in_flight: Option<IssueId>,
}

impl DiffWorker {
    fn spawn(client: kura_core::IpcClient) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<DiffFetchJob>();
        let (res_tx, res_rx) = mpsc::channel::<DiffFetchResult>();
        thread::spawn(move || {
            while let Ok(mut job) = req_rx.recv() {
                // Coalesce rapid selection changes on the Diff tab.
                while let Ok(newer) = req_rx.try_recv() {
                    job = newer;
                }
                let result = client
                    .fetch_issue_diff(&job.issue_id)
                    .map_err(|e| format!("{e:#}"));
                if res_tx
                    .send(DiffFetchResult {
                        issue_id: job.issue_id,
                        tick: job.tick,
                        result,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Self {
            req_tx,
            res_rx,
            in_flight: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Tree,
    Inbox,
    Board,
    Usage,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageSortMode {
    Tokens,
    Cost,
    Sessions,
}

#[derive(Debug, Clone)]
pub struct IssueUsageRow {
    pub issue_id: IssueId,
    pub issue_key: String,
    pub title: String,
    pub repo_name: String,
    pub status: IssueStatus,
    pub total_tokens: u64,
    pub worker_tokens: u64,
    pub parent_tokens: u64,
    pub worker_sessions: usize,
    pub parent_sessions: usize,
    pub cost_usd: f64,
    pub usage: TokenUsage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    Overview,
    Logs,
    ParentMemo,
    Diff,
}

#[derive(Debug, Clone)]
pub enum TreeRow {
    Parent(IssueId),
    Sub(IssueId),
}

impl TreeRow {
    pub fn issue_id(&self) -> &IssueId {
        match self {
            Self::Parent(id) | Self::Sub(id) => id,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InboxItem {
    Attention(AttentionId),
    Review(IssueId),
}

/// Single-line UTF-8-safe text input state shared by modals.
#[derive(Debug, Clone, Default)]
pub struct TextInput {
    pub value: String,
    /// Character index (not byte index) within `value`.
    pub cursor: usize,
}

impl TextInput {
    pub fn new() -> Self {
        Self::default()
    }

    fn byte_idx(&self, char_idx: usize) -> usize {
        self.value
            .char_indices()
            .nth(char_idx)
            .map(|(idx, _)| idx)
            .unwrap_or(self.value.len())
    }

    pub fn char_len(&self) -> usize {
        self.value.chars().count()
    }

    pub fn split_at_cursor(&self) -> (&str, &str) {
        let b = self.byte_idx(self.cursor);
        (&self.value[..b], &self.value[b..])
    }

    pub fn insert_char(&mut self, c: char) {
        if c.is_control() {
            return;
        }
        let b = self.byte_idx(self.cursor);
        self.value.insert(b, c);
        self.cursor += 1;
    }

    pub fn insert_str(&mut self, s: &str) {
        for c in s.chars() {
            if c == '\r' || c == '\n' {
                self.insert_char(' ');
            } else if !c.is_control() {
                self.insert_char(c);
            }
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let prev = self.byte_idx(self.cursor - 1);
        let curr = self.byte_idx(self.cursor);
        self.value.replace_range(prev..curr, "");
        self.cursor -= 1;
    }

    pub fn delete(&mut self) {
        if self.cursor >= self.char_len() {
            return;
        }
        let curr = self.byte_idx(self.cursor);
        let next = self.byte_idx(self.cursor + 1);
        self.value.replace_range(curr..next, "");
    }

    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.char_len());
    }

    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    pub fn move_end(&mut self) {
        self.cursor = self.char_len();
    }

    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
    }

    pub fn delete_prev_word(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let chars: Vec<char> = self.value.chars().collect();
        let mut new_cursor = self.cursor;
        while new_cursor > 0 && chars[new_cursor - 1].is_whitespace() {
            new_cursor -= 1;
        }
        while new_cursor > 0 && !chars[new_cursor - 1].is_whitespace() {
            new_cursor -= 1;
        }
        let start = self.byte_idx(new_cursor);
        let end = self.byte_idx(self.cursor);
        self.value.replace_range(start..end, "");
        self.cursor = new_cursor;
    }

    /// Handle common single-line editing keys; returns `true` if handled.
    pub fn handle_edit_key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('a') => {
                    self.move_home();
                    return true;
                }
                KeyCode::Char('e') => {
                    self.move_end();
                    return true;
                }
                KeyCode::Char('u') => {
                    self.clear();
                    return true;
                }
                KeyCode::Char('w') => {
                    self.delete_prev_word();
                    return true;
                }
                _ => return false,
            }
        }

        match key.code {
            KeyCode::Backspace => {
                self.backspace();
                true
            }
            KeyCode::Delete => {
                self.delete();
                true
            }
            KeyCode::Left => {
                self.move_left();
                true
            }
            KeyCode::Right => {
                self.move_right();
                true
            }
            KeyCode::Home => {
                self.move_home();
                true
            }
            KeyCode::End => {
                self.move_end();
                true
            }
            KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::ALT) => {
                self.insert_char(c);
                true
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AttentionModal {
    pub attention_id: AttentionId,
    pub selected_option: usize,
    pub custom_mode: bool,
    pub custom_input: TextInput,
}

#[derive(Debug, Clone)]
pub struct ParentMessageModal {
    pub parent_id: IssueId,
    pub input: TextInput,
    /// Number of wrapped lines scrolled up from the bottom of the message history (0 = pinned to bottom).
    scroll_offset: Cell<u16>,
    /// Maximum valid `scroll_offset` observed during the most recent render (`None` before first render).
    max_scroll: Cell<Option<u16>>,
    /// Visible height of the message history viewport from the most recent render.
    viewport_height: Cell<u16>,
}

impl ParentMessageModal {
    pub fn new(parent_id: IssueId) -> Self {
        Self {
            parent_id,
            input: TextInput::new(),
            scroll_offset: Cell::new(0),
            max_scroll: Cell::new(None),
            viewport_height: Cell::new(0),
        }
    }

    pub fn scroll_offset(&self) -> u16 {
        self.scroll_offset.get()
    }

    pub fn reset_scroll(&self) {
        self.scroll_offset.set(0);
    }

    pub fn scroll_up(&self, lines: u16) {
        let next = self.scroll_offset.get().saturating_add(lines);
        let clamped = match self.max_scroll.get() {
            Some(max) => next.min(max),
            None => next,
        };
        self.scroll_offset.set(clamped);
    }

    pub fn scroll_down(&self, lines: u16) {
        let next = self.scroll_offset.get().saturating_sub(lines);
        self.scroll_offset.set(next);
    }

    pub fn page_step(&self) -> u16 {
        let h = self.viewport_height.get();
        if h == 0 { 5 } else { (h / 2).max(5) }
    }

    pub fn sync_scroll_metrics(&self, max_scroll: u16, viewport_height: u16) {
        self.max_scroll.set(Some(max_scroll));
        self.viewport_height.set(viewport_height);
        if self.scroll_offset.get() > max_scroll {
            self.scroll_offset.set(max_scroll);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerConfigField {
    Harness,
    Model,
    Effort,
}

impl WorkerConfigField {
    pub fn next(self) -> Self {
        match self {
            Self::Harness => Self::Model,
            Self::Model => Self::Effort,
            Self::Effort => Self::Harness,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Harness => Self::Effort,
            Self::Model => Self::Harness,
            Self::Effort => Self::Model,
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorkerConfigModal {
    pub field: WorkerConfigField,
    pub harness_idx: usize,
    pub model_input: TextInput,
    pub effort_options: Vec<Option<String>>,
    pub effort_idx: usize,
    pub harness_defaults: Vec<HarnessWorkerDefaults>,
}

impl WorkerConfigModal {
    pub fn from_state(settings: &WorkerSettingsState) -> Self {
        let harness_idx = AgentBackend::LIVE_HARNESSES
            .iter()
            .position(|&h| h == settings.harness)
            .unwrap_or(0);
        let mut model_input = TextInput::new();
        model_input.insert_str(&settings.model);

        let mut effort_options: Vec<Option<String>> = vec![
            None,
            Some("low".into()),
            Some("medium".into()),
            Some("high".into()),
            Some("xhigh".into()),
            Some("max".into()),
        ];
        let normalized_effort = settings
            .effort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let effort_idx = Self::resolve_effort_idx(&mut effort_options, &normalized_effort);

        Self {
            field: WorkerConfigField::Harness,
            harness_idx,
            model_input,
            effort_options,
            effort_idx,
            harness_defaults: settings.harness_defaults.clone(),
        }
    }

    fn resolve_effort_idx(options: &mut Vec<Option<String>>, target: &Option<String>) -> usize {
        if let Some(pos) = options.iter().position(|opt| opt == target) {
            return pos;
        }
        options.push(target.clone());
        options.len() - 1
    }

    pub fn selected_harness(&self) -> AgentBackend {
        AgentBackend::LIVE_HARNESSES
            .get(self.harness_idx)
            .copied()
            .unwrap_or(AgentBackend::ClaudeCode)
    }

    pub fn selected_effort(&self) -> Option<String> {
        self.effort_options.get(self.effort_idx).cloned().flatten()
    }

    pub fn select_harness(&mut self, idx: usize) {
        let len = AgentBackend::LIVE_HARNESSES.len();
        self.harness_idx = idx % len;
        let harness = self.selected_harness();
        if let Some(defaults) = self
            .harness_defaults
            .iter()
            .find(|d| d.harness == harness)
            .cloned()
        {
            self.model_input.clear();
            self.model_input.insert_str(&defaults.model);
            self.effort_idx = Self::resolve_effort_idx(&mut self.effort_options, &defaults.effort);
        }
    }
}

#[derive(Debug, Clone)]
pub enum ActiveModal {
    Attention(AttentionModal),
    ParentMessage(ParentMessageModal),
    WorkerConfig(WorkerConfigModal),
}

#[derive(Debug, Clone)]
pub enum ReviewModal {
    CreatePr {
        issue_id: IssueId,
        selected_option: usize, // 0 = Draft PR, 1 = Ready PR
    },
    Approve {
        issue_id: IssueId,
        selected_option: usize,
        /// True when the repo has a GitHub remote (or `github_pr` mode) but no PR exists yet.
        warn_no_pr_on_github: bool,
    },
    RequestChanges {
        issue_id: IssueId,
        feedback: String,
    },
    ResolveConflicts {
        issue_id: IssueId,
        base_branch: String,
        conflict_files: Vec<String>,
        trigger_error: Option<String>,
        selected_option: usize, // 0 = Ask worker to resolve, 1 = Cancel
    },
}

#[derive(Debug, Clone)]
pub struct ExternalViewerLaunch {
    pub working_dir: String,
    pub program: String,
    pub args: Vec<String>,
    pub label: String,
    /// True for interactive TTY tools (e.g. `rui`, `lazygit`, `less`) that need the terminal;
    /// false for background openers (e.g. browser `xdg-open` / `gh pr view --web`) that must not
    /// tear down the TUI alternate screen.
    pub interactive: bool,
    /// When true and `kura` is running inside Rex (`REX_SESSION`), open in a Rex floating pane
    /// instead of taking over `kura`'s terminal.
    pub prefer_rex_floating_pane: bool,
    /// Appended to the toast shown when an interactive launch exits (or opens in a floating pane).
    pub exit_note: Option<String>,
    /// Worker session that was paused for this attach and should be resumed automatically
    /// once the interactive session / floating pane exits (if still Paused).
    pub resume_session_on_exit: Option<SessionId>,
}

/// Contextual actions available for the currently selected view/item.
/// Used by the footer, Overview banner, Diff action bar, and modal guards so the UI
/// only advertises actions that can actually be performed right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AvailableActions {
    pub resolve_attention: bool,
    pub start_parent: bool,
    pub wake_parent: bool,
    pub message_parent: bool,
    /// `Some("pause")` when Running, `Some("resume")` when Paused.
    pub toggle_pause_label: Option<&'static str>,
    pub attach_worker: bool,
    pub fold_parent: bool,
    pub view_diff: bool,
    pub scroll_diff: bool,
    pub open_viewer: bool,
    pub create_pr: bool,
    pub request_changes: bool,
    pub resolve_conflicts: bool,
    pub approve: bool,
    pub move_to_todo: bool,
    pub has_pr: bool,
}

pub struct App {
    pub backend: KuraBackend,
    pub review_config: ReviewConfig,
    pub repo_review_modes: HashMap<RepoId, ReviewMode>,
    pub view: ViewMode,
    pub detail_tab: DetailTab,
    pub repo_filter: Option<RepoId>,
    pub tree_idx: usize,
    pub inbox_idx: usize,
    pub board_col: usize,
    pub board_row: usize,
    pub usage_idx: usize,
    pub usage_include_archived: bool,
    pub usage_sort: UsageSortMode,
    pub collapsed_parents: HashSet<IssueId>,
    /// Query that narrows Tree rows and Board cards; empty means no filter.
    pub search: TextInput,
    /// True while `/` search input has keyboard focus.
    pub search_editing: bool,
    /// False hides Backlog issues from Tree and Board. A Backlog parent stays while it has a
    /// non-Backlog Sub Issue.
    pub backlog_visible: bool,
    pub language: Language,
    pub show_help: bool,
    pub modal: Option<ActiveModal>,
    pub review_modal: Option<ReviewModal>,
    pub diff_scroll: u16,
    pub cached_diff: Option<IssueDiff>,
    pub diff_error: Option<(IssueId, String)>,
    pub diff_daemon_fallback: bool,
    diff_cache_tick: u64,
    /// Cached live merge-conflict probe for the currently selected reviewable issue.
    conflict_cache: Option<(IssueId, Vec<String>, u64)>,
    /// Cached `detect_github_remote` result per repository local path so rendering never spawns git.
    github_remote_cache: RefCell<HashMap<String, bool>>,
    /// Background worker for non-blocking merge-conflict checks on selection change.
    conflict_worker: Option<ConflictWorker>,
    /// Background worker for non-blocking daemon `GetIssueDiff` fetches.
    diff_worker: Option<DiffWorker>,
    pub pending_viewer: Option<ExternalViewerLaunch>,
    /// Set when the user presses `e` in Settings to open `config.toml` in `$EDITOR`.
    pub pending_config_editor: Option<PathBuf>,
    /// Interactive configuration editor state for the Settings view.
    pub settings: SettingsState,
    /// Background notifications from Rex floating panes that exited and should auto-resume a worker.
    attach_resume_tx: mpsc::Sender<(SessionId, String)>,
    attach_resume_rx: mpsc::Receiver<(SessionId, String)>,
    /// Configured CLI binaries per agent backend, used to attach to worker sessions interactively.
    pub agent_binaries: AgentBinaries,
    pub toast: Option<(String, u8)>,
    pub notifications: Vec<Notification>,
    notification_tracker: NotificationTracker,
    pub pending_g_ttl: u8,
    pub should_quit: bool,
    /// Click and wheel targets recorded by the last render.
    pub hit_map: HitMap,
    /// OSC 8 hyperlink spans recorded and resolved by the last render.
    pub link_map: LinkMap,
    /// First visible item of each list in the last render. Reusing it keeps rows from
    /// shifting under the pointer when a click moves the selection within the viewport.
    pub tree_scroll: Cell<usize>,
    pub inbox_scroll: Cell<usize>,
    /// (column, first visible card) of the active Board column.
    pub board_scroll: Cell<(usize, usize)>,
}

impl App {
    #[cfg(test)]
    pub fn new(engine: kura_core::KuraEngine) -> Self {
        Self::with_backend_and_config(
            KuraBackend::local(engine),
            ReviewConfig::default(),
            HashMap::new(),
            UiConfig::default(),
        )
    }

    pub fn with_backend_and_config(
        backend: KuraBackend,
        review_config: ReviewConfig,
        repo_review_modes: HashMap<RepoId, ReviewMode>,
        ui_config: UiConfig,
    ) -> Self {
        let (attach_resume_tx, attach_resume_rx) = mpsc::channel();
        let diff_worker = backend.ipc_client().map(DiffWorker::spawn);
        let conflict_worker = (!backend.is_demo()).then(ConflictWorker::spawn);
        Self {
            backend,
            review_config,
            repo_review_modes,
            view: ViewMode::Tree,
            detail_tab: DetailTab::Overview,
            repo_filter: None,
            tree_idx: 0,
            inbox_idx: 0,
            board_col: 0,
            board_row: 0,
            usage_idx: 0,
            usage_include_archived: true,
            usage_sort: UsageSortMode::Tokens,
            collapsed_parents: HashSet::new(),
            search: TextInput::new(),
            search_editing: false,
            backlog_visible: ui_config.show_backlog,
            language: ui_config.resolved_language(),
            show_help: false,
            modal: None,
            review_modal: None,
            diff_scroll: 0,
            cached_diff: None,
            diff_error: None,
            diff_daemon_fallback: false,
            diff_cache_tick: 0,
            conflict_cache: None,
            github_remote_cache: RefCell::new(HashMap::new()),
            conflict_worker,
            diff_worker,
            pending_viewer: None,
            pending_config_editor: None,
            settings: SettingsState::new(None, KuraConfig::default()),
            attach_resume_tx,
            attach_resume_rx,
            agent_binaries: AgentBinaries::default(),
            toast: None,
            notifications: Vec::new(),
            notification_tracker: NotificationTracker::default(),
            pending_g_ttl: 0,
            should_quit: false,
            hit_map: HitMap::default(),
            link_map: LinkMap::default(),
            tree_scroll: Cell::new(0),
            inbox_scroll: Cell::new(0),
            board_scroll: Cell::new((0, 0)),
        }
    }

    pub fn invalidate_diff_cache(&mut self) {
        self.cached_diff = None;
        self.diff_error = None;
        self.diff_daemon_fallback = false;
        self.conflict_cache = None;
        self.github_remote_cache.borrow_mut().clear();
        if let Some(worker) = self.conflict_worker.as_mut() {
            worker.in_flight = None;
        }
        if let Some(worker) = self.diff_worker.as_mut() {
            worker.in_flight = None;
        }
    }

    /// Refresh live merge-conflict detection for the currently selected reviewable issue
    /// at most once every ~3 seconds (12 ticks) or whenever selection changes, running
    /// git on a background thread so rendering and keypresses never stall.
    pub fn ensure_selected_conflicts_checked(&mut self) {
        if self.backend.is_demo() {
            return;
        }
        let Some(issue_id) = self.selected_issue_id() else {
            self.conflict_cache = None;
            return;
        };
        let state = self.state();
        let Some(issue) = state.issue_by_id(&issue_id) else {
            self.conflict_cache = None;
            return;
        };
        let is_checkable = !state.has_sub_issues(&issue.id)
            && !matches!(
                issue.status,
                IssueStatus::Done | IssueStatus::Archived | IssueStatus::InProgress
            )
            && (issue.status == IssueStatus::InReview
                || issue.branch_name.is_some()
                || issue.pr_url.is_some());
        if !is_checkable {
            if self
                .conflict_cache
                .as_ref()
                .is_some_and(|(id, _, _)| id == &issue_id)
            {
                self.conflict_cache = None;
            }
            return;
        }
        let current_tick = state.tick_count;
        let cache_fresh = self.conflict_cache.as_ref().is_some_and(|(id, _, tick)| {
            id == &issue_id && current_tick.saturating_sub(*tick) < 12
        });
        if cache_fresh {
            return;
        }
        if self
            .conflict_worker
            .as_ref()
            .is_some_and(|w| w.in_flight.as_ref() == Some(&issue_id))
        {
            return;
        }

        let repo = state.repo_by_id(&issue.repo_id);
        let base_branch = repo
            .map(|r| r.default_branch.clone())
            .unwrap_or_else(|| "main".into());
        let worktree_path = state
            .latest_worker_session_for_issue(&issue_id)
            .and_then(|s| s.worktree_path.as_deref())
            .map(PathBuf::from);
        let repo_path = repo.map(|r| PathBuf::from(&r.local_path));
        let branch_name = issue.branch_name.clone();
        let fallback_conflicts = self
            .cached_diff
            .as_ref()
            .filter(|d| d.issue_id == issue_id && !d.conflict_files.is_empty())
            .map(|d| d.conflict_files.clone())
            .or_else(|| {
                issue
                    .review_summary
                    .as_ref()
                    .filter(|s| !s.conflict_files.is_empty())
                    .map(|s| s.conflict_files.clone())
            })
            .unwrap_or_default();

        if let Some(worker) = self.conflict_worker.as_mut() {
            let job = ConflictCheckJob {
                issue_id: issue_id.clone(),
                worktree_path,
                repo_path,
                branch_name,
                base_branch,
                fallback_conflicts,
                tick: current_tick,
            };
            if worker.req_tx.send(job).is_ok() {
                worker.in_flight = Some(issue_id);
            }
        }
    }

    /// Return currently known merge-conflict files for `issue_id` without spawning git.
    pub fn conflicts_for_issue(&self, issue_id: &IssueId) -> Vec<String> {
        if let Some((id, files, _)) = &self.conflict_cache
            && id == issue_id
        {
            return files.clone();
        }
        if let Some(diff) = self
            .cached_diff
            .as_ref()
            .filter(|d| &d.issue_id == issue_id)
        {
            return diff.conflict_files.clone();
        }
        self.state()
            .issue_by_id(issue_id)
            .and_then(|i| i.review_summary.as_ref())
            .map(|s| s.conflict_files.clone())
            .unwrap_or_default()
    }

    fn is_github_pr_available_for_issue(&self, issue: &kura_core::Issue) -> bool {
        let mode = self
            .repo_review_modes
            .get(&issue.repo_id)
            .copied()
            .unwrap_or(self.review_config.mode);
        match mode {
            ReviewMode::Local => false,
            ReviewMode::GithubPr => true,
            ReviewMode::Auto => {
                if self.backend.is_demo() {
                    true
                } else {
                    let Some(repo) = self.state().repo_by_id(&issue.repo_id) else {
                        return false;
                    };
                    if let Some(&cached) = self.github_remote_cache.borrow().get(&repo.local_path) {
                        return cached;
                    }
                    let available = detect_github_remote(Path::new(&repo.local_path)).is_some();
                    self.github_remote_cache
                        .borrow_mut()
                        .insert(repo.local_path.clone(), available);
                    available
                }
            }
        }
    }

    /// Compute the exact set of actions currently available for the active view & selection.
    pub fn available_actions(&self) -> AvailableActions {
        let state = self.state();
        let mut actions = AvailableActions::default();

        if self.view == ViewMode::Inbox {
            match self.selected_inbox_item() {
                Some(InboxItem::Attention(_)) => {
                    actions.resolve_attention = true;
                    actions.message_parent = self.selected_parent_id().is_some();
                }
                Some(InboxItem::Review(issue_id)) => {
                    if let Some(issue) = state.issue_by_id(&issue_id) {
                        let worker_sess = state.latest_worker_session_for_issue(&issue_id);
                        let has_worktree_or_branch = issue.branch_name.is_some()
                            || issue.pr_url.is_some()
                            || worker_sess.and_then(|s| s.worktree_path.as_ref()).is_some();
                        let has_conflicts = !self.conflicts_for_issue(&issue_id).is_empty();

                        actions.has_pr = issue.pr_url.is_some();
                        actions.message_parent = self.selected_parent_id().is_some();
                        actions.attach_worker = worker_sess.is_some_and(|s| {
                            self.backend.is_demo()
                                || (s.external_session_id.is_some()
                                    && s.worktree_path
                                        .as_deref()
                                        .is_some_and(|p| Path::new(p).exists()))
                        });
                        actions.view_diff =
                            has_worktree_or_branch || issue.review_summary.is_some();
                        actions.open_viewer = issue.pr_url.is_some()
                            || if self.backend.is_demo() {
                                has_worktree_or_branch
                            } else {
                                worker_sess
                                    .and_then(|s| s.worktree_path.as_deref())
                                    .is_some_and(|p| Path::new(p).exists())
                            };
                        actions.create_pr = issue.pr_url.is_none()
                            && has_worktree_or_branch
                            && self.is_github_pr_available_for_issue(issue);
                        actions.request_changes = true;
                        actions.resolve_conflicts = has_conflicts;
                        actions.approve = !has_conflicts;
                    }
                }
                None => {}
            }
            return actions;
        }

        let Some(issue_id) = self.selected_issue_id() else {
            return actions;
        };
        let Some(issue) = state.issue_by_id(&issue_id) else {
            return actions;
        };

        let is_container = state.has_sub_issues(&issue.id);
        let is_leaf = !is_container;
        let is_terminal = matches!(issue.status, IssueStatus::Done | IssueStatus::Archived);
        let is_running = issue.status == IssueStatus::InProgress;
        let worker_sess = state.latest_worker_session_for_issue(&issue_id);
        let has_worktree_or_branch = issue.branch_name.is_some()
            || issue.pr_url.is_some()
            || worker_sess.and_then(|s| s.worktree_path.as_ref()).is_some();
        let has_conflicts = !self.conflicts_for_issue(&issue_id).is_empty();

        actions.has_pr = issue.pr_url.is_some();
        actions.move_to_todo = issue.status == IssueStatus::Backlog;
        actions.resolve_attention = state.pending_attention_for_issue(&issue_id).is_some();
        actions.fold_parent = self.view == ViewMode::Tree && is_container && !self.is_searching();

        if let Some(parent_id) = self.selected_parent_id() {
            actions.message_parent = true;
            let parent_status = state.issue_by_id(&parent_id).map(|i| i.status);
            let parent_state = state.parent_context(&parent_id).map(|c| c.state);
            let can_start_parent = matches!(
                parent_status,
                Some(IssueStatus::Ready | IssueStatus::Backlog)
            ) || matches!(parent_state, Some(ParentState::Idle) | None);
            let has_active_or_queued_worker = state.sessions.iter().any(|s| {
                s.issue_id == issue_id
                    && s.role == SessionRole::SubWorker
                    && matches!(
                        s.status,
                        SessionStatus::Queued
                            | SessionStatus::Running
                            | SessionStatus::WaitingHuman
                            | SessionStatus::Paused
                    )
            });
            let can_start_sub = !issue.is_parent()
                && !issue.is_archived()
                && !has_active_or_queued_worker
                && matches!(
                    issue.status,
                    IssueStatus::Ready | IssueStatus::Backlog | IssueStatus::InProgress
                );
            actions.start_parent = if issue.is_parent() {
                can_start_parent
            } else {
                can_start_sub
            };
            actions.wake_parent = !can_start_parent
                && matches!(
                    parent_state,
                    Some(ParentState::Sleeping | ParentState::WaitingHuman)
                );
        }

        let active_sess = worker_sess.or_else(|| state.latest_session_for_issue(&issue_id));
        let t = self.t();
        actions.toggle_pause_label = match active_sess.map(|s| s.status) {
            Some(SessionStatus::Running) => Some(t.action_pause()),
            Some(SessionStatus::Paused) => Some(t.action_resume()),
            _ => None,
        };

        if is_leaf {
            actions.attach_worker = worker_sess.is_some_and(|s| {
                self.backend.is_demo()
                    || (s.external_session_id.is_some()
                        && s.worktree_path
                            .as_deref()
                            .is_some_and(|p| Path::new(p).exists()))
            });

            actions.view_diff = self.view == ViewMode::Tree
                && self.detail_tab != DetailTab::Diff
                && (has_worktree_or_branch || issue.review_summary.is_some());

            actions.scroll_diff = self.view == ViewMode::Tree
                && self.detail_tab == DetailTab::Diff
                && self.cached_diff.as_ref().is_some_and(|d| {
                    d.issue_id == issue_id
                        && (!d.unified_diff.is_empty()
                            || !d.files.is_empty()
                            || !d.commits.is_empty())
                });

            actions.open_viewer = issue.pr_url.is_some()
                || if self.backend.is_demo() {
                    has_worktree_or_branch
                } else {
                    worker_sess
                        .and_then(|s| s.worktree_path.as_deref())
                        .is_some_and(|p| Path::new(p).exists())
                };

            if !is_terminal && !is_running {
                actions.create_pr = issue.pr_url.is_none()
                    && has_worktree_or_branch
                    && self.is_github_pr_available_for_issue(issue);

                actions.request_changes = issue.status == IssueStatus::InReview
                    || issue.status == IssueStatus::Failed
                    || has_worktree_or_branch
                    || worker_sess.is_some();

                actions.resolve_conflicts = has_conflicts;

                actions.approve = !has_conflicts
                    && (issue.status == IssueStatus::InReview || has_worktree_or_branch);
            }
        }

        actions
    }

    pub fn ensure_diff_loaded(&mut self) {
        if self.view != ViewMode::Tree || self.detail_tab != DetailTab::Diff {
            return;
        }
        let Some(issue_id) = self.selected_issue_id() else {
            self.cached_diff = None;
            self.diff_error = None;
            return;
        };
        let current_tick = self.state().tick_count;
        let cache_fresh = (self
            .cached_diff
            .as_ref()
            .is_some_and(|d| d.issue_id == issue_id)
            || self
                .diff_error
                .as_ref()
                .is_some_and(|(id, _)| id == &issue_id))
            && current_tick.saturating_sub(self.diff_cache_tick) < 8;
        if cache_fresh {
            return;
        }
        if let Some(worker) = self.diff_worker.as_mut() {
            if worker.in_flight.as_ref() == Some(&issue_id) {
                return;
            }
            if worker
                .req_tx
                .send(DiffFetchJob {
                    issue_id: issue_id.clone(),
                    tick: current_tick,
                })
                .is_ok()
            {
                worker.in_flight = Some(issue_id);
            }
            return;
        }
        match self.backend.fetch_issue_diff(&issue_id) {
            Ok(diff) => {
                self.cached_diff = Some(diff);
                self.diff_error = None;
                self.diff_daemon_fallback = false;
                self.diff_cache_tick = current_tick;
            }
            Err(err) => {
                let err_str = format!("{err:#}");
                // If connected to an older daemon that predates `GetIssueDiff`, compute locally
                // from the worktree path in StateSnapshot so the Diff tab still works immediately.
                if err_str.contains("Malformed IPC request")
                    && let Some(fallback) = self.compute_local_diff_fallback(&issue_id)
                {
                    self.cached_diff = Some(fallback);
                    self.diff_error = None;
                    self.diff_daemon_fallback = true;
                    self.diff_cache_tick = current_tick;
                    return;
                }
                self.cached_diff = None;
                self.diff_error = Some((issue_id, err_str));
                self.diff_daemon_fallback = false;
                self.diff_cache_tick = current_tick;
            }
        }
    }

    fn compute_local_diff_fallback(&self, issue_id: &IssueId) -> Option<IssueDiff> {
        let state = self.state();
        let issue = state.issue_by_id(issue_id)?;
        let repo = state.repo_by_id(&issue.repo_id);
        let default_branch = repo.map(|r| r.default_branch.as_str()).unwrap_or("main");
        let repo_path = repo
            .map(|r| Path::new(r.local_path.as_str()))
            .unwrap_or_else(|| Path::new("."));
        let mode = self
            .repo_review_modes
            .get(&issue.repo_id)
            .copied()
            .unwrap_or(self.review_config.mode);

        let wt_path = state.sessions.iter().rev().find_map(|s| {
            if &s.issue_id == issue_id {
                s.worktree_path.as_deref().map(Path::new)
            } else {
                None
            }
        });

        if let Some(wt) = wt_path.filter(|p| p.exists())
            && let Ok(diff) = collect_issue_diff(
                issue,
                wt,
                repo_path,
                default_branch,
                mode,
                DEFAULT_MAX_DIFF_BYTES,
            )
        {
            return Some(diff);
        }

        Some(IssueDiff {
            issue_id: issue.id.clone(),
            base_branch: default_branch.to_string(),
            branch_name: issue.branch_name.clone(),
            worktree_path: None,
            pr_url: issue.pr_url.clone(),
            github_pr_available: mode != ReviewMode::Local
                && detect_github_remote(repo_path).is_some(),
            ..Default::default()
        })
    }

    pub fn scroll_diff_down(&mut self) {
        if self.view == ViewMode::Tree && self.detail_tab == DetailTab::Diff {
            self.diff_scroll = self.diff_scroll.saturating_add(4);
        }
    }

    pub fn scroll_diff_up(&mut self) {
        if self.view == ViewMode::Tree && self.detail_tab == DetailTab::Diff {
            self.diff_scroll = self.diff_scroll.saturating_sub(4);
        }
    }

    pub fn t(&self) -> Text {
        Text::new(self.language)
    }

    pub fn state(&self) -> &StateSnapshot {
        self.backend.state()
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 16));
    }

    pub fn attach_resume_sender(&self) -> mpsc::Sender<(SessionId, String)> {
        self.attach_resume_tx.clone()
    }

    /// Resumes `session_id` only if it is currently `Paused`, returning `Ok(true)` when resumed.
    pub fn resume_session_if_paused(&mut self, session_id: &SessionId) -> Result<bool, String> {
        let is_paused = self
            .state()
            .sessions
            .iter()
            .any(|s| &s.id == session_id && s.status == SessionStatus::Paused);
        if !is_paused {
            return Ok(false);
        }
        self.backend
            .dispatch(Command::TogglePauseSession {
                session_id: session_id.clone(),
            })
            .map_err(|e| e.to_string())?;
        Ok(true)
    }

    fn drain_attach_resumes(&mut self) -> bool {
        let mut changed = false;
        while let Ok((session_id, label)) = self.attach_resume_rx.try_recv() {
            changed = true;
            match self.resume_session_if_paused(&session_id) {
                Ok(true) => self.set_toast(format!("Closed {label} — resumed worker")),
                Ok(false) => {}
                Err(e) => self.set_toast(format!("Failed to resume worker: {e}")),
            }
        }
        changed
    }

    fn drain_conflict_results(&mut self) -> bool {
        let mut latest: Option<ConflictCheckResult> = None;
        if let Some(worker) = self.conflict_worker.as_mut() {
            while let Ok(res) = worker.res_rx.try_recv() {
                if worker.in_flight.as_ref() == Some(&res.issue_id) {
                    worker.in_flight = None;
                }
                latest = Some(res);
            }
        }
        let Some(res) = latest else {
            return false;
        };
        let changed = self
            .conflict_cache
            .as_ref()
            .is_none_or(|(id, files, _)| id != &res.issue_id || files != &res.conflicts);
        self.conflict_cache = Some((res.issue_id, res.conflicts, res.tick));
        changed
    }

    fn drain_diff_results(&mut self) -> bool {
        let mut latest: Option<DiffFetchResult> = None;
        if let Some(worker) = self.diff_worker.as_mut() {
            while let Ok(res) = worker.res_rx.try_recv() {
                if worker.in_flight.as_ref() == Some(&res.issue_id) {
                    worker.in_flight = None;
                }
                latest = Some(res);
            }
        }
        let Some(res) = latest else {
            return false;
        };
        match res.result {
            Ok(diff) => {
                self.cached_diff = Some(diff);
                self.diff_error = None;
                self.diff_daemon_fallback = false;
                self.diff_cache_tick = res.tick;
            }
            Err(err_str) => {
                if err_str.contains("Malformed IPC request")
                    && let Some(fallback) = self.compute_local_diff_fallback(&res.issue_id)
                {
                    self.cached_diff = Some(fallback);
                    self.diff_error = None;
                    self.diff_daemon_fallback = true;
                    self.diff_cache_tick = res.tick;
                    return true;
                }
                self.cached_diff = None;
                self.diff_error = Some((res.issue_id, err_str));
                self.diff_daemon_fallback = false;
                self.diff_cache_tick = res.tick;
            }
        }
        true
    }

    /// Drains completed background daemon polls, conflict probes, diff fetches, and Rex attach
    /// resumes without blocking the UI thread. Returns `true` if a redraw is warranted.
    pub fn drain_async_updates(&mut self) -> bool {
        let state_changed = self.backend.drain_poll_results();
        let attach_changed = self.drain_attach_resumes();
        let conflict_changed = self.drain_conflict_results();
        let diff_changed = self.drain_diff_results();

        if state_changed {
            let text = self.t();
            let new = self
                .notification_tracker
                .observe_in(self.backend.state(), text);
            push_notifications(&mut self.notifications, new);
            self.clamp_selections();
        }

        state_changed || attach_changed || conflict_changed || diff_changed
    }

    /// Returns `true` when any background worker has an in-flight request whose completion should
    /// be picked up promptly by the event loop.
    pub fn has_async_work_in_flight(&self) -> bool {
        self.backend.has_poll_in_flight()
            || self
                .conflict_worker
                .as_ref()
                .is_some_and(|w| w.in_flight.is_some())
            || self
                .diff_worker
                .as_ref()
                .is_some_and(|w| w.in_flight.is_some())
    }

    /// Returns `true` when spinners or transient banners are visible on screen and need periodic redraws.
    pub fn has_active_animation(&self) -> bool {
        if self.backend.is_syncing() || self.toast.is_some() || !self.notifications.is_empty() {
            return true;
        }
        let state = self.state();
        state
            .parent_contexts
            .iter()
            .any(|c| c.state == ParentState::Awake)
            || state
                .sessions
                .iter()
                .any(|s| s.status == SessionStatus::Running)
    }

    /// Advances periodic timers and triggers a non-blocking daemon poll.
    /// Returns `true` if the frame should be redrawn.
    pub fn on_tick(&mut self) -> bool {
        let mut needs_draw = false;
        if self.pending_g_ttl > 0 {
            self.pending_g_ttl -= 1;
            needs_draw = true;
        }
        if let Some((_, ttl)) = &mut self.toast {
            if *ttl <= 1 {
                self.toast = None;
            } else {
                *ttl -= 1;
            }
            needs_draw = true;
        }
        let notif_before = self.notifications.len();
        expire_notifications(&mut self.notifications);
        if self.notifications.len() != notif_before {
            needs_draw = true;
        }

        let state_changed = self.backend.poll_tick();
        let attach_changed = self.drain_attach_resumes();
        let conflict_changed = self.drain_conflict_results();
        let diff_changed = self.drain_diff_results();

        if state_changed || self.backend.is_demo() {
            let text = self.t();
            let new = self
                .notification_tracker
                .observe_in(self.backend.state(), text);
            if !new.is_empty() {
                needs_draw = true;
            }
            push_notifications(&mut self.notifications, new);
            self.clamp_selections();
        }

        needs_draw
            || state_changed
            || attach_changed
            || conflict_changed
            || diff_changed
            || self.has_active_animation()
    }

    pub fn set_view(&mut self, view: ViewMode) {
        self.view = view;
        self.clamp_selections();
    }

    pub fn cycle_view(&mut self) {
        self.view = match self.view {
            ViewMode::Tree => ViewMode::Inbox,
            ViewMode::Inbox => ViewMode::Board,
            ViewMode::Board => ViewMode::Usage,
            ViewMode::Usage => ViewMode::Settings,
            ViewMode::Settings => ViewMode::Tree,
        };
        self.clamp_selections();
    }

    pub fn cycle_view_prev(&mut self) {
        self.view = match self.view {
            ViewMode::Tree => ViewMode::Settings,
            ViewMode::Inbox => ViewMode::Tree,
            ViewMode::Board => ViewMode::Inbox,
            ViewMode::Usage => ViewMode::Board,
            ViewMode::Settings => ViewMode::Usage,
        };
        self.clamp_selections();
    }

    pub fn set_config_context(&mut self, config_path: Option<PathBuf>, config: KuraConfig) {
        self.apply_config_to_tui(&config);
        self.settings = SettingsState::new(config_path, config);
    }

    pub fn apply_config_to_tui(&mut self, cfg: &KuraConfig) {
        self.review_config = cfg.review.clone();
        self.repo_review_modes = cfg
            .repos
            .iter()
            .filter_map(|r| r.review_mode.map(|m| (RepoId(r.id.clone()), m)))
            .collect();
        self.backlog_visible = cfg.ui.show_backlog;
        self.language = cfg.ui.resolved_language();
        self.agent_binaries = AgentBinaries::from_config(cfg);
        self.github_remote_cache.borrow_mut().clear();
    }

    pub fn save_settings(&mut self) {
        if self.settings.is_editing() && !self.settings.commit_edit() {
            return;
        }
        match self.settings.save_to_disk() {
            Ok(outcome) => {
                let applied = self.settings.saved.clone();
                self.apply_config_to_tui(&applied);
                if outcome.persisted_to_disk {
                    if outcome.restart_notes.is_empty() {
                        self.set_toast("Saved config.toml — daemon hot-reloads automatically");
                    } else {
                        self.set_toast(format!(
                            "Saved config.toml — restart daemon to apply: {}",
                            outcome.restart_notes.join(", ")
                        ));
                    }
                } else {
                    self.set_toast("Applied settings in-memory (demo mode)");
                }
            }
            Err(e) => {
                self.set_toast(format!("Failed to save config: {e:#}"));
            }
        }
    }

    pub fn discard_settings(&mut self) {
        if self.settings.is_dirty() || self.settings.is_editing() {
            self.settings.discard_changes();
            self.set_toast("Discarded unsaved config changes");
        } else if self.settings.config_path.is_some() {
            self.reload_config_from_disk();
        }
    }

    pub fn reload_config_from_disk(&mut self) {
        match self.settings.reload_from_disk() {
            Ok(true) => {
                let applied = self.settings.saved.clone();
                self.apply_config_to_tui(&applied);
                self.set_toast("Reloaded config.toml");
            }
            Ok(false) => {}
            Err(e) => {
                self.set_toast(format!("Failed to reload config: {e:#}"));
            }
        }
    }

    pub fn open_config_in_editor(&mut self) {
        let Some(path) = self.settings.config_path.clone() else {
            self.set_toast("Demo mode has no config.toml on disk");
            return;
        };
        if self.settings.is_dirty() {
            self.set_toast("Save (S) or discard (u) pending changes before opening $EDITOR");
            return;
        }
        self.pending_config_editor = Some(path);
    }

    pub fn handle_settings_edit_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.settings.cancel_edit();
            }
            KeyCode::Enter => {
                self.settings.commit_edit();
            }
            _ => {
                if let Some(edit) = self.settings.editing.as_mut()
                    && edit.input.handle_edit_key(key)
                {
                    edit.error = None;
                }
            }
        }
    }

    pub fn add_settings_repo(&mut self) {
        if self.view != ViewMode::Settings {
            return;
        }
        self.settings.add_repo();
        self.set_toast("Added new repository draft — press S to save");
    }

    pub fn delete_selected_settings_repo(&mut self) {
        if self.view != ViewMode::Settings
            || self.settings.current_section() != SettingsSection::Repositories
        {
            return;
        }
        if let Some(name) = self.settings.delete_selected_repo() {
            self.set_toast(format!("Removed repo `{name}` from draft — press S to save"));
        }
    }

    pub fn cycle_usage_sort(&mut self) {
        self.usage_sort = match self.usage_sort {
            UsageSortMode::Tokens => UsageSortMode::Cost,
            UsageSortMode::Cost => UsageSortMode::Sessions,
            UsageSortMode::Sessions => UsageSortMode::Tokens,
        };
        let msg = self.t().toast_usage_sort(self.usage_sort);
        self.set_toast(msg);
        self.clamp_selections();
    }

    pub fn toggle_usage_archived(&mut self) {
        self.usage_include_archived = !self.usage_include_archived;
        let msg = self.t().toast_usage_scope(self.usage_include_archived);
        self.set_toast(msg);
        self.clamp_selections();
    }

    pub fn usage_rows(&self) -> Vec<IssueUsageRow> {
        let state = self.state();
        let rf = self.repo_filter.as_ref();
        let mut by_issue: HashMap<IssueId, IssueUsageRow> = HashMap::new();

        for sess in &state.sessions {
            if let Some(f) = rf
                && &sess.repo_id != f
            {
                continue;
            }
            if !self.usage_include_archived && state.is_issue_id_archived(&sess.issue_id) {
                continue;
            }
            let (issue_key, title, status, repo_id) = match state.issue_by_id(&sess.issue_id) {
                Some(i) => (i.key.clone(), i.title.clone(), i.status, i.repo_id.clone()),
                None => (
                    sess.issue_id.0.clone(),
                    String::new(),
                    IssueStatus::Done,
                    sess.repo_id.clone(),
                ),
            };
            let repo_name = state
                .repo_by_id(&repo_id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| repo_id.0.clone());

            let entry = by_issue
                .entry(sess.issue_id.clone())
                .or_insert_with(|| IssueUsageRow {
                    issue_id: sess.issue_id.clone(),
                    issue_key,
                    title,
                    repo_name,
                    status,
                    total_tokens: 0,
                    worker_tokens: 0,
                    parent_tokens: 0,
                    worker_sessions: 0,
                    parent_sessions: 0,
                    cost_usd: 0.0,
                    usage: TokenUsage::default(),
                });

            let tok = sess.effective_total_tokens();
            entry.total_tokens = entry.total_tokens.saturating_add(tok);
            entry.cost_usd += sess.effective_cost_usd();
            entry.usage.add_assign(&sess.token_usage);
            match sess.role {
                SessionRole::SubWorker => {
                    entry.worker_tokens = entry.worker_tokens.saturating_add(tok);
                    entry.worker_sessions += 1;
                }
                SessionRole::ParentOrchestrator => {
                    entry.parent_tokens = entry.parent_tokens.saturating_add(tok);
                    entry.parent_sessions += 1;
                }
            }
        }

        // Also include parent contexts with recorded tokens (e.g. demo data) that have no session rows
        for ctx in &state.parent_contexts {
            if ctx.total_tokens == 0 {
                continue;
            }
            if !self.usage_include_archived && state.is_issue_id_archived(&ctx.issue_id) {
                continue;
            }
            let Some(issue) = state.issue_by_id(&ctx.issue_id) else {
                continue;
            };
            if let Some(f) = rf
                && &issue.repo_id != f
            {
                continue;
            }
            let repo_name = state
                .repo_by_id(&issue.repo_id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| issue.repo_id.0.clone());

            let entry = by_issue
                .entry(ctx.issue_id.clone())
                .or_insert_with(|| IssueUsageRow {
                    issue_id: ctx.issue_id.clone(),
                    issue_key: issue.key.clone(),
                    title: issue.title.clone(),
                    repo_name,
                    status: issue.status,
                    total_tokens: 0,
                    worker_tokens: 0,
                    parent_tokens: 0,
                    worker_sessions: 0,
                    parent_sessions: 0,
                    cost_usd: 0.0,
                    usage: TokenUsage::default(),
                });
            if entry.parent_sessions == 0 && entry.parent_tokens == 0 {
                entry.parent_tokens = ctx.total_tokens;
                entry.parent_sessions = ctx.wake_count as usize;
                entry.total_tokens = entry.total_tokens.saturating_add(ctx.total_tokens);
            }
        }

        let mut rows: Vec<IssueUsageRow> = by_issue.into_values().collect();
        match self.usage_sort {
            UsageSortMode::Tokens => rows.sort_by(|a, b| {
                b.total_tokens
                    .cmp(&a.total_tokens)
                    .then_with(|| a.issue_key.cmp(&b.issue_key))
            }),
            UsageSortMode::Cost => rows.sort_by(|a, b| {
                b.cost_usd
                    .total_cmp(&a.cost_usd)
                    .then_with(|| b.total_tokens.cmp(&a.total_tokens))
                    .then_with(|| a.issue_key.cmp(&b.issue_key))
            }),
            UsageSortMode::Sessions => rows.sort_by(|a, b| {
                (b.worker_sessions + b.parent_sessions)
                    .cmp(&(a.worker_sessions + a.parent_sessions))
                    .then_with(|| b.total_tokens.cmp(&a.total_tokens))
                    .then_with(|| a.issue_key.cmp(&b.issue_key))
            }),
        }
        rows
    }

    pub fn cycle_repo_filter(&mut self) {
        let repos = &self.state().repos;
        if repos.is_empty() {
            return;
        }
        self.repo_filter = match &self.repo_filter {
            None => Some(repos[0].id.clone()),
            Some(current) => {
                let pos = repos.iter().position(|r| &r.id == current);
                match pos {
                    Some(i) if i + 1 < repos.len() => Some(repos[i + 1].id.clone()),
                    _ => None,
                }
            }
        };
        let label = self.active_repo_filter_label();
        let msg = self.t().toast_repo_filter(&label);
        self.set_toast(msg);
        self.clamp_selections();
    }

    pub fn active_repo_filter_label(&self) -> String {
        match &self.repo_filter {
            None => self.t().all_repos().into(),
            Some(id) => self
                .state()
                .repo_by_id(id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| id.0.clone()),
        }
    }

    pub fn toggle_fold_selected_parent(&mut self) {
        if self.view != ViewMode::Tree {
            return;
        }
        let Some(parent_id) = self.selected_parent_id() else {
            return;
        };
        if !self.collapsed_parents.remove(&parent_id) {
            self.collapsed_parents.insert(parent_id.clone());
            // Keep selection on the collapsed parent row itself
            if let Some(pos) = self
                .tree_rows()
                .iter()
                .position(|r| matches!(r, TreeRow::Parent(id) if id == &parent_id))
            {
                self.tree_idx = pos;
            }
        }
        self.clamp_selections();
    }

    pub fn toggle_backlog_visible(&mut self) {
        self.backlog_visible = !self.backlog_visible;
        let t = self.t();
        self.set_toast(if self.backlog_visible {
            t.toast_backlog_shown()
        } else {
            t.toast_backlog_hidden()
        });
        self.clamp_selections();
    }

    pub fn move_selected_issue_to_todo(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id) else {
            return;
        };
        if issue.status != IssueStatus::Backlog {
            self.set_toast(t.toast_only_backlog_to_todo());
            return;
        }
        let key = issue.key.clone();
        match self.backend.dispatch(Command::MoveIssueToTodo { issue_id }) {
            Ok(()) => self.set_toast(t.toast_moved_to_todo(&key)),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn is_hidden_backlog(&self, issue: &kura_core::Issue) -> bool {
        !self.backlog_visible && issue.status == IssueStatus::Backlog
    }

    pub fn sync_linear(&mut self) {
        let t = self.t();
        match self.backend.dispatch(Command::SyncLinear) {
            Ok(()) => {
                if self.backend.is_demo() {
                    self.set_toast(t.toast_demo_linear_sync_skipped());
                } else {
                    self.set_toast(t.toast_syncing_linear());
                }
            }
            Err(e) => self.set_toast(format!("{e}")),
        }
    }

    pub fn is_searching(&self) -> bool {
        !self.search.value.trim().is_empty()
    }

    pub fn start_search(&mut self) {
        self.search_editing = true;
        self.search.move_end();
    }

    pub fn clear_search(&mut self) {
        self.search.clear();
        self.search_editing = false;
        self.clamp_selections();
    }

    pub fn handle_search_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.clear_search(),
            KeyCode::Enter => self.search_editing = false,
            KeyCode::Down => self.move_down(),
            KeyCode::Up => self.move_up(),
            _ => {
                if self.search.handle_edit_key(key) {
                    self.on_search_changed();
                }
            }
        }
    }

    fn on_search_changed(&mut self) {
        self.diff_scroll = 0;
        self.tree_idx = 0;
        self.board_row = 0;
        self.clamp_selections();
    }

    /// True when every whitespace-separated word of the query appears in the issue's key or
    /// title, ignoring case.
    fn issue_matches_search(&self, issue: &kura_core::Issue) -> bool {
        let key = issue.key.to_lowercase();
        let title = issue.title.to_lowercase();
        self.search
            .value
            .to_lowercase()
            .split_whitespace()
            .all(|word| key.contains(word) || title.contains(word))
    }

    /// Matches the issue itself or its parent, so searching a parent lists all of its tasks.
    fn issue_or_parent_matches_search(&self, issue: &kura_core::Issue) -> bool {
        self.issue_matches_search(issue)
            || issue
                .parent_id()
                .and_then(|pid| self.state().issue_by_id(pid))
                .is_some_and(|parent| self.issue_matches_search(parent))
    }

    pub fn tree_rows(&self) -> Vec<TreeRow> {
        let state = self.state();
        let rf = self.repo_filter.as_ref();
        let searching = self.is_searching();
        let mut rows = Vec::new();
        for parent in state.visible_parent_issues(rf) {
            let parent_hit = !searching || self.issue_matches_search(parent);
            let subs: Vec<_> = state
                .visible_sub_issues(&parent.id, rf)
                .into_iter()
                .filter(|sub| !self.is_hidden_backlog(sub))
                .filter(|sub| parent_hit || self.issue_matches_search(sub))
                .collect();
            if (!parent_hit || self.is_hidden_backlog(parent)) && subs.is_empty() {
                continue;
            }
            rows.push(TreeRow::Parent(parent.id.clone()));
            // Folding would hide the hits, so search results are always expanded.
            if searching || !self.collapsed_parents.contains(&parent.id) {
                rows.extend(subs.into_iter().map(|sub| TreeRow::Sub(sub.id.clone())));
            }
        }
        rows
    }

    pub fn board_columns(&self) -> [Vec<IssueId>; 4] {
        let state = self.state();
        let rf = self.repo_filter.as_ref();
        let mut cols: [Vec<IssueId>; 4] = Default::default();
        for issue in &state.issues {
            if state.is_issue_archived(issue) {
                continue;
            }
            if state.has_sub_issues(&issue.id) {
                continue;
            }
            if let Some(f) = rf
                && &issue.repo_id != f
            {
                continue;
            }
            if self.is_searching() && !self.issue_or_parent_matches_search(issue) {
                continue;
            }
            if self.is_hidden_backlog(issue) {
                continue;
            }
            let col_idx = match issue.status {
                IssueStatus::WaitingHuman | IssueStatus::Failed => 0,
                IssueStatus::Ready | IssueStatus::Backlog => 1,
                IssueStatus::InProgress => 2,
                IssueStatus::Done | IssueStatus::InReview => 3,
                IssueStatus::Archived => continue,
            };
            cols[col_idx].push(issue.id.clone());
        }
        cols
    }

    pub fn inbox_items(&self) -> Vec<InboxItem> {
        let state = self.state();
        let rf = self.repo_filter.as_ref();
        let mut items: Vec<InboxItem> = state
            .pending_attentions(rf)
            .into_iter()
            .map(|a| InboxItem::Attention(a.id.clone()))
            .collect();
        items.extend(
            state
                .pending_reviews(rf)
                .into_iter()
                .map(|i| InboxItem::Review(i.id.clone())),
        );
        items
    }

    pub fn selected_inbox_item(&self) -> Option<InboxItem> {
        self.inbox_items().get(self.inbox_idx).cloned()
    }

    pub fn selected_issue_id(&self) -> Option<IssueId> {
        match self.view {
            ViewMode::Tree => self
                .tree_rows()
                .get(self.tree_idx)
                .map(|r| r.issue_id().clone()),
            ViewMode::Inbox => self.selected_inbox_item().and_then(|item| match item {
                InboxItem::Attention(att_id) => self
                    .state()
                    .attentions
                    .iter()
                    .find(|a| a.id == att_id)
                    .map(|a| a.issue_id.clone()),
                InboxItem::Review(issue_id) => Some(issue_id),
            }),
            ViewMode::Board => {
                let cols = self.board_columns();
                cols.get(self.board_col)
                    .and_then(|c| c.get(self.board_row))
                    .cloned()
            }
            ViewMode::Usage => self
                .usage_rows()
                .get(self.usage_idx)
                .map(|r| r.issue_id.clone()),
            ViewMode::Settings => None,
        }
    }

    pub fn selected_parent_id(&self) -> Option<IssueId> {
        let id = self.selected_issue_id()?;
        let issue = self.state().issue_by_id(&id)?;
        if issue.is_parent() {
            Some(id)
        } else {
            issue.parent_id().cloned()
        }
    }

    pub(crate) fn clamp_selections(&mut self) {
        if let Some(rf) = &self.repo_filter
            && self.state().repo_by_id(rf).is_none()
        {
            self.repo_filter = None;
        }

        let tree_len = self.tree_rows().len();
        if tree_len == 0 {
            self.tree_idx = 0;
        } else if self.tree_idx >= tree_len {
            self.tree_idx = tree_len - 1;
        }

        let inbox_len = self.inbox_items().len();
        if inbox_len == 0 {
            self.inbox_idx = 0;
        } else if self.inbox_idx >= inbox_len {
            self.inbox_idx = inbox_len - 1;
        }

        let cols = self.board_columns();
        self.board_col = self.board_col.min(3);
        let col_len = cols[self.board_col].len();
        if col_len == 0 {
            self.board_row = 0;
        } else if self.board_row >= col_len {
            self.board_row = col_len - 1;
        }

        let usage_len = self.usage_rows().len();
        if usage_len == 0 {
            self.usage_idx = 0;
        } else if self.usage_idx >= usage_len {
            self.usage_idx = usage_len - 1;
        }
        self.settings.clamp();
    }

    pub fn move_down(&mut self) {
        self.diff_scroll = 0;
        match self.view {
            ViewMode::Tree => {
                let len = self.tree_rows().len();
                if len > 0 {
                    self.tree_idx = (self.tree_idx + 1).min(len - 1);
                }
            }
            ViewMode::Inbox => {
                let len = self.inbox_items().len();
                if len > 0 {
                    self.inbox_idx = (self.inbox_idx + 1).min(len - 1);
                }
            }
            ViewMode::Board => {
                let len = self.board_columns()[self.board_col].len();
                if len > 0 {
                    self.board_row = (self.board_row + 1).min(len - 1);
                }
            }
            ViewMode::Usage => {
                let len = self.usage_rows().len();
                if len > 0 {
                    self.usage_idx = (self.usage_idx + 1).min(len - 1);
                }
            }
            ViewMode::Settings => self.settings.move_down(),
        }
    }

    pub fn move_up(&mut self) {
        self.diff_scroll = 0;
        match self.view {
            ViewMode::Tree => self.tree_idx = self.tree_idx.saturating_sub(1),
            ViewMode::Inbox => self.inbox_idx = self.inbox_idx.saturating_sub(1),
            ViewMode::Board => self.board_row = self.board_row.saturating_sub(1),
            ViewMode::Usage => self.usage_idx = self.usage_idx.saturating_sub(1),
            ViewMode::Settings => self.settings.move_up(),
        }
    }

    pub fn move_top(&mut self) {
        self.diff_scroll = 0;
        match self.view {
            ViewMode::Tree => self.tree_idx = 0,
            ViewMode::Inbox => self.inbox_idx = 0,
            ViewMode::Board => self.board_row = 0,
            ViewMode::Usage => self.usage_idx = 0,
            ViewMode::Settings => self.settings.move_top(),
        }
    }

    pub fn move_bottom(&mut self) {
        self.diff_scroll = 0;
        match self.view {
            ViewMode::Tree => {
                let len = self.tree_rows().len();
                if len > 0 {
                    self.tree_idx = len - 1;
                }
            }
            ViewMode::Inbox => {
                let len = self.inbox_items().len();
                if len > 0 {
                    self.inbox_idx = len - 1;
                }
            }
            ViewMode::Board => {
                let len = self.board_columns()[self.board_col].len();
                if len > 0 {
                    self.board_row = len - 1;
                }
            }
            ViewMode::Usage => {
                let len = self.usage_rows().len();
                if len > 0 {
                    self.usage_idx = len - 1;
                }
            }
            ViewMode::Settings => self.settings.move_bottom(),
        }
    }

    pub fn move_half_page_down(&mut self) {
        self.diff_scroll = 0;
        const STEP: usize = 5;
        match self.view {
            ViewMode::Tree => {
                let len = self.tree_rows().len();
                if len > 0 {
                    self.tree_idx = (self.tree_idx + STEP).min(len - 1);
                }
            }
            ViewMode::Inbox => {
                let len = self.inbox_items().len();
                if len > 0 {
                    self.inbox_idx = (self.inbox_idx + STEP).min(len - 1);
                }
            }
            ViewMode::Board => {
                let len = self.board_columns()[self.board_col].len();
                if len > 0 {
                    self.board_row = (self.board_row + STEP).min(len - 1);
                }
            }
            ViewMode::Usage => {
                let len = self.usage_rows().len();
                if len > 0 {
                    self.usage_idx = (self.usage_idx + STEP).min(len - 1);
                }
            }
            ViewMode::Settings => {
                for _ in 0..STEP {
                    self.settings.move_down();
                }
            }
        }
    }

    pub fn move_half_page_up(&mut self) {
        self.diff_scroll = 0;
        const STEP: usize = 5;
        match self.view {
            ViewMode::Tree => self.tree_idx = self.tree_idx.saturating_sub(STEP),
            ViewMode::Inbox => self.inbox_idx = self.inbox_idx.saturating_sub(STEP),
            ViewMode::Board => self.board_row = self.board_row.saturating_sub(STEP),
            ViewMode::Usage => self.usage_idx = self.usage_idx.saturating_sub(STEP),
            ViewMode::Settings => {
                for _ in 0..STEP {
                    self.settings.move_up();
                }
            }
        }
    }

    pub fn move_next_parent(&mut self) {
        if self.view != ViewMode::Tree {
            return;
        }
        let rows = self.tree_rows();
        if let Some(next_idx) = rows
            .iter()
            .enumerate()
            .skip(self.tree_idx + 1)
            .find_map(|(i, r)| matches!(r, TreeRow::Parent(_)).then_some(i))
        {
            self.tree_idx = next_idx;
        }
    }

    pub fn move_prev_parent(&mut self) {
        if self.view != ViewMode::Tree || self.tree_idx == 0 {
            return;
        }
        let rows = self.tree_rows();
        if let Some(prev_idx) = rows[..self.tree_idx]
            .iter()
            .enumerate()
            .rev()
            .find_map(|(i, r)| matches!(r, TreeRow::Parent(_)).then_some(i))
        {
            self.tree_idx = prev_idx;
        }
    }

    pub fn move_left(&mut self) {
        match self.view {
            ViewMode::Board => {
                self.board_col = self.board_col.saturating_sub(1);
                self.clamp_selections();
            }
            ViewMode::Tree => {
                self.diff_scroll = 0;
                self.detail_tab = match self.detail_tab {
                    DetailTab::Overview => DetailTab::Diff,
                    DetailTab::Logs => DetailTab::Overview,
                    DetailTab::ParentMemo => DetailTab::Logs,
                    DetailTab::Diff => DetailTab::ParentMemo,
                };
            }
            ViewMode::Settings => self.settings.focus_sections(),
            ViewMode::Inbox | ViewMode::Usage => {}
        }
    }

    pub fn move_right(&mut self) {
        match self.view {
            ViewMode::Board => {
                self.board_col = (self.board_col + 1).min(3);
                self.clamp_selections();
            }
            ViewMode::Tree => {
                self.diff_scroll = 0;
                self.detail_tab = match self.detail_tab {
                    DetailTab::Overview => DetailTab::Logs,
                    DetailTab::Logs => DetailTab::ParentMemo,
                    DetailTab::ParentMemo => DetailTab::Diff,
                    DetailTab::Diff => DetailTab::Overview,
                };
            }
            ViewMode::Settings => {
                if self.settings.focus == SettingsPaneFocus::Sections {
                    self.settings.focus_fields();
                }
            }
            ViewMode::Inbox | ViewMode::Usage => {}
        }
    }

    pub fn start_selected_parent(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            self.set_toast(t.toast_select_issue_to_start());
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            self.set_toast(t.toast_select_issue_to_start());
            return;
        };

        if !issue.is_parent() {
            if issue.is_archived() {
                self.set_toast(format!("{} is archived", issue.key));
                return;
            }
            let has_active_or_queued_worker = self.state().sessions.iter().any(|s| {
                s.issue_id == issue_id
                    && s.role == SessionRole::SubWorker
                    && matches!(
                        s.status,
                        SessionStatus::Queued
                            | SessionStatus::Running
                            | SessionStatus::WaitingHuman
                            | SessionStatus::Paused
                    )
            });
            if has_active_or_queued_worker {
                self.set_toast(format!(
                    "{} already has an active or queued worker",
                    issue.key
                ));
                return;
            }
            if !matches!(
                issue.status,
                IssueStatus::Ready | IssueStatus::Backlog | IssueStatus::InProgress
            ) {
                self.set_toast(format!(
                    "{} is {} and cannot be started",
                    issue.key,
                    issue.status.label()
                ));
                return;
            }
            let parent_awake = issue.parent_id().is_some_and(|pid| {
                self.state()
                    .parent_context(pid)
                    .is_some_and(|c| c.state == ParentState::Awake)
            });
            let key = issue.key.clone();
            let is_demo = self.backend.is_demo();
            match self.backend.dispatch(Command::StartSubIssue { issue_id }) {
                Ok(()) => {
                    if parent_awake && !is_demo {
                        self.set_toast(format!(
                            "Started {key} — queued parent wake (currently awake)"
                        ));
                    } else {
                        self.set_toast(format!(
                            "Started {key} — waking Parent Orchestrator (one-shot)"
                        ));
                    }
                }
                Err(e) => self.set_toast(format!("Error: {e}")),
            }
            return;
        }

        let parent_id = issue_id;
        let status = Some(issue.status);
        let parent_state = self.state().parent_context(&parent_id).map(|c| c.state);
        let can_start = matches!(status, Some(IssueStatus::Ready | IssueStatus::Backlog))
            || matches!(parent_state, Some(kura_core::ParentState::Idle) | None);
        if !can_start {
            self.set_toast(t.toast_parent_already_started());
            return;
        }
        match self.backend.dispatch(Command::StartParentIssue {
            issue_id: parent_id,
        }) {
            Ok(()) => self.set_toast(t.toast_parent_started()),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn wake_selected_parent(&mut self) {
        let t = self.t();
        let Some(parent_id) = self.selected_parent_id() else {
            return;
        };
        let res = self.backend.dispatch(Command::WakeParent {
            issue_id: parent_id,
            reason: "Manual wake requested by operator".into(),
        });
        match res {
            Ok(()) => self.set_toast(t.toast_parent_woken()),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn decompose_selected_parent(&mut self) {
        let Some(parent_id) = self.selected_parent_id() else {
            return;
        };
        let key = self
            .state()
            .issue_by_id(&parent_id)
            .map(|i| i.key.clone())
            .unwrap_or_else(|| parent_id.0.clone());
        match self.backend.dispatch(Command::DecomposeParentIssue {
            issue_id: parent_id,
        }) {
            Ok(()) => self.set_toast(format!(
                "Decomposing {key} into Sub Issues with planner model..."
            )),
            Err(e) => self.set_toast(format!("Error: {e}")),
        }
    }

    pub fn toggle_pause_selected_session(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        // A parent without sub-issues has both an orchestrator and a worker; pause the worker.
        let sess_info = self
            .state()
            .latest_worker_session_for_issue(&issue_id)
            .or_else(|| self.state().latest_session_for_issue(&issue_id))
            .map(|s| (s.id.clone(), s.status));
        let Some((session_id, status)) = sess_info else {
            self.set_toast(t.toast_no_active_session());
            return;
        };
        if !matches!(status, SessionStatus::Running | SessionStatus::Paused) {
            self.set_toast(t.toast_only_running_or_paused());
            return;
        }
        if let Err(e) = self
            .backend
            .dispatch(Command::TogglePauseSession { session_id })
        {
            self.set_toast(t.toast_error(e));
        }
    }

    /// Opens the selected worker's agent session interactively,
    /// pausing the headless worker first if it is running.
    pub fn attach_selected_worker(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue_key) = self.state().issue_by_id(&issue_id).map(|i| i.key.clone()) else {
            return;
        };
        let Some(session) = self
            .state()
            .latest_worker_session_for_issue(&issue_id)
            .cloned()
        else {
            self.set_toast(t.toast_no_worker_to_attach(&issue_key));
            return;
        };
        if self.backend.is_demo() {
            let cmd = match session.backend {
                AgentBackend::Antigravity => {
                    format!("{} --conversation", self.agent_binaries.antigravity)
                }
                AgentBackend::Codex => format!("{} resume", self.agent_binaries.codex),
                AgentBackend::GrokBuild => format!("{} --resume", self.agent_binaries.grok),
                AgentBackend::ClaudeCode | AgentBackend::Simulated => {
                    format!("{} --resume", self.agent_binaries.claude)
                }
            };
            self.set_toast(t.toast_demo_attach_cmd(&cmd));
            return;
        }
        let plan = match plan_attach_with_text(&session, &issue_key, &self.agent_binaries, t) {
            Ok(plan) => plan,
            Err(msg) => {
                self.set_toast(msg);
                return;
            }
        };
        if plan.pause_first
            && let Err(e) = self.backend.dispatch(Command::TogglePauseSession {
                session_id: session.id.clone(),
            })
        {
            self.set_toast(t.toast_error(e));
            return;
        }
        self.pending_viewer = Some(plan.launch);
    }

    pub fn open_diff_for_selection(&mut self) {
        if self.view == ViewMode::Inbox
            && let Some(InboxItem::Review(issue_id)) = self.selected_inbox_item()
        {
            self.jump_to_issue_diff(&issue_id);
            return;
        }
        self.diff_scroll = 0;
        self.detail_tab = DetailTab::Diff;
    }

    pub fn jump_to_issue_diff(&mut self, issue_id: &IssueId) {
        if let Some(parent_id) = self
            .state()
            .issue_by_id(issue_id)
            .and_then(|i| i.parent_id())
            .cloned()
        {
            self.collapsed_parents.remove(&parent_id);
        }
        let mut pos = self
            .tree_rows()
            .iter()
            .position(|r| r.issue_id() == issue_id);
        if pos.is_none() && self.is_searching() {
            self.search.clear();
            self.search_editing = false;
            pos = self
                .tree_rows()
                .iter()
                .position(|r| r.issue_id() == issue_id);
        }
        self.view = ViewMode::Tree;
        if let Some(idx) = pos {
            self.tree_idx = idx;
        }
        self.diff_scroll = 0;
        self.detail_tab = DetailTab::Diff;
        self.clamp_selections();
    }

    pub fn open_attention_for_selection(&mut self) {
        if self.view == ViewMode::Inbox
            && let Some(InboxItem::Review(issue_id)) = self.selected_inbox_item()
        {
            self.jump_to_issue_diff(&issue_id);
            return;
        }

        let pending_id = match self.view {
            ViewMode::Inbox => match self.selected_inbox_item() {
                Some(InboxItem::Attention(att_id)) => Some(att_id),
                _ => None,
            },
            ViewMode::Tree | ViewMode::Board | ViewMode::Usage | ViewMode::Settings => {
                if let Some(issue_id) = self.selected_issue_id() {
                    self.state()
                        .pending_attention_for_issue(&issue_id)
                        .map(|a| a.id.clone())
                } else {
                    None
                }
            }
        };

        if let Some(attention_id) = pending_id {
            self.modal = Some(ActiveModal::Attention(AttentionModal {
                attention_id,
                selected_option: 0,
                custom_mode: false,
                custom_input: TextInput::new(),
            }));
            return;
        }

        // If on a Ready/Backlog/Idle parent and user pressed Enter, start it!
        if matches!(self.view, ViewMode::Tree | ViewMode::Board)
            && let Some(issue_id) = self.selected_issue_id()
            && let Some(issue) = self.state().issue_by_id(&issue_id)
            && issue.is_parent()
            && (matches!(issue.status, IssueStatus::Ready | IssueStatus::Backlog)
                || self
                    .state()
                    .parent_context(&issue_id)
                    .is_none_or(|c| c.state == ParentState::Idle))
        {
            self.start_selected_parent();
            return;
        }

        // Otherwise if there are any pending inbox items, prompt user to check Inbox
        let t = self.t();
        if !self.inbox_items().is_empty() {
            self.set_toast(t.toast_no_pending_decision_check_inbox());
        } else {
            self.set_toast(t.toast_no_pending_decisions_or_reviews());
        }
    }

    pub fn dismiss_attention_for_selection(&mut self) {
        let pending_id = match self.view {
            ViewMode::Inbox => match self.selected_inbox_item() {
                Some(InboxItem::Attention(att_id)) => Some(att_id),
                _ => None,
            },
            ViewMode::Tree | ViewMode::Board | ViewMode::Usage => {
                self.selected_issue_id().and_then(|issue_id| {
                    self.state()
                        .pending_attention_for_issue(&issue_id)
                        .map(|a| a.id.clone())
                })
            }
            ViewMode::Settings => None,
        };

        let Some(attention_id) = pending_id else {
            self.set_toast("No pending attention notification to dismiss");
            return;
        };

        match self
            .backend
            .dispatch(Command::DismissAttention { attention_id })
        {
            Ok(()) => {
                self.clamp_selections();
                self.set_toast("Attention dismissed");
            }
            Err(e) => self.set_toast(format!("Error: {e}")),
        }
    }

    pub fn open_parent_message_modal(&mut self) {
        let Some(parent_id) = self.selected_parent_id() else {
            let msg = self.t().toast_select_issue_to_message_parent();
            self.set_toast(msg);
            return;
        };
        self.modal = Some(ActiveModal::ParentMessage(ParentMessageModal::new(
            parent_id,
        )));
    }

    pub fn open_worker_config_modal(&mut self) {
        let modal = WorkerConfigModal::from_state(&self.backend.state().worker_settings);
        self.modal = Some(ActiveModal::WorkerConfig(modal));
    }

    /// True while a modal is capturing typed characters, so letter keys must not act as shortcuts.
    pub fn is_text_input_active(&self) -> bool {
        self.search_editing
            || self.settings.is_editing()
            || matches!(self.modal, Some(ActiveModal::ParentMessage(_)))
            || matches!(&self.modal, Some(ActiveModal::Attention(m)) if m.custom_mode)
            || matches!(&self.modal, Some(ActiveModal::WorkerConfig(m)) if m.field == WorkerConfigField::Model)
            || matches!(self.review_modal, Some(ReviewModal::RequestChanges { .. }))
    }

    pub fn handle_modal_key(&mut self, key: KeyEvent) {
        match self.modal {
            Some(ActiveModal::Attention(_)) => self.handle_attention_modal_key(key),
            Some(ActiveModal::ParentMessage(_)) => self.handle_parent_message_modal_key(key),
            Some(ActiveModal::WorkerConfig(_)) => self.handle_worker_config_modal_key(key),
            None => {}
        }
    }

    pub fn handle_paste(&mut self, text: &str) {
        match &mut self.modal {
            Some(ActiveModal::ParentMessage(modal)) => {
                modal.input.insert_str(text);
            }
            Some(ActiveModal::Attention(modal)) if modal.custom_mode => {
                modal.custom_input.insert_str(text);
            }
            Some(ActiveModal::WorkerConfig(modal)) if modal.field == WorkerConfigField::Model => {
                modal.model_input.insert_str(text);
            }
            _ if self.settings.is_editing() => {
                if let Some(edit) = self.settings.editing.as_mut() {
                    edit.input.insert_str(text);
                    edit.error = None;
                }
            }
            _ if self.search_editing => {
                self.search.insert_str(text);
                self.on_search_changed();
            }
            _ => {}
        }
    }

    fn handle_attention_modal_key(&mut self, key: KeyEvent) {
        let Some(ActiveModal::Attention(modal)) = &mut self.modal else {
            return;
        };

        let options = self
            .backend
            .state()
            .attentions
            .iter()
            .find(|a| a.id == modal.attention_id)
            .map(|a| a.options.clone())
            .unwrap_or_default();

        if modal.custom_mode {
            match key.code {
                KeyCode::Esc => {
                    modal.custom_mode = false;
                }
                KeyCode::Enter => {
                    let answer = modal.custom_input.value.trim().to_string();
                    if !answer.is_empty() {
                        let attention_id = modal.attention_id.clone();
                        self.modal = None;
                        let t = self.t();
                        match self.backend.dispatch(Command::ResolveAttention {
                            attention_id,
                            answer,
                        }) {
                            Ok(()) => self.set_toast(t.toast_decision_sent()),
                            Err(e) => self.set_toast(t.toast_error(e)),
                        }
                    }
                }
                _ => {
                    modal.custom_input.handle_edit_key(key);
                }
            }
            return;
        }

        match key.code {
            KeyCode::Esc => {
                self.modal = None;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if !options.is_empty() {
                    modal.selected_option = (modal.selected_option + 1).min(options.len() - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                modal.selected_option = modal.selected_option.saturating_sub(1);
            }
            KeyCode::Char('i') => {
                modal.custom_mode = true;
            }
            KeyCode::Char('x') => {
                let attention_id = modal.attention_id.clone();
                self.modal = None;
                match self
                    .backend
                    .dispatch(Command::DismissAttention { attention_id })
                {
                    Ok(()) => {
                        self.clamp_selections();
                        self.set_toast("Attention dismissed");
                    }
                    Err(e) => self.set_toast(format!("Error: {e}")),
                }
            }
            KeyCode::Char(c) if c.is_ascii_digit() && c != '0' => {
                let idx = (c as usize) - ('1' as usize);
                if let Some(ans) = options.get(idx).cloned() {
                    let attention_id = modal.attention_id.clone();
                    self.modal = None;
                    let t = self.t();
                    match self.backend.dispatch(Command::ResolveAttention {
                        attention_id,
                        answer: ans,
                    }) {
                        Ok(()) => self.set_toast(t.toast_decision_sent()),
                        Err(e) => self.set_toast(t.toast_error(e)),
                    }
                }
            }
            KeyCode::Enter => {
                if let Some(ans) = options.get(modal.selected_option).cloned() {
                    let attention_id = modal.attention_id.clone();
                    self.modal = None;
                    let t = self.t();
                    match self.backend.dispatch(Command::ResolveAttention {
                        attention_id,
                        answer: ans,
                    }) {
                        Ok(()) => self.set_toast(t.toast_decision_sent()),
                        Err(e) => self.set_toast(t.toast_error(e)),
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_parent_message_modal_key(&mut self, key: KeyEvent) {
        let Some(ActiveModal::ParentMessage(modal)) = &mut self.modal else {
            return;
        };

        if modal.input.handle_edit_key(key) {
            return;
        }

        match key.code {
            KeyCode::Esc => {
                self.modal = None;
            }
            KeyCode::Enter => {
                let message = modal.input.value.trim().to_string();
                if message.is_empty() {
                    return;
                }
                let parent_id = modal.parent_id.clone();
                let was_awake = self
                    .backend
                    .state()
                    .parent_context(&parent_id)
                    .is_some_and(|c| c.state == ParentState::Awake);
                let parent_key = self
                    .backend
                    .state()
                    .issue_by_id(&parent_id)
                    .map(|i| i.key.clone())
                    .unwrap_or_else(|| parent_id.0.clone());

                let t = self.t();
                match self.backend.dispatch(Command::SendParentMessage {
                    issue_id: parent_id,
                    message,
                }) {
                    Ok(()) => {
                        if let Some(ActiveModal::ParentMessage(m)) = &mut self.modal {
                            m.input.clear();
                            m.reset_scroll();
                        }
                        if was_awake && !self.backend.is_demo() {
                            self.set_toast(t.toast_parent_message_queued(&parent_key));
                        } else {
                            self.set_toast(t.toast_parent_message_sent(&parent_key));
                        }
                    }
                    Err(e) => self.set_toast(t.toast_error(e)),
                }
            }
            KeyCode::Up => modal.scroll_up(1),
            KeyCode::Down => modal.scroll_down(1),
            KeyCode::PageUp => modal.scroll_up(modal.page_step()),
            KeyCode::PageDown => modal.scroll_down(modal.page_step()),
            _ => {}
        }
    }

    fn handle_worker_config_modal_key(&mut self, key: KeyEvent) {
        let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal else {
            return;
        };

        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('r') {
            self.modal = None;
            match self.backend.dispatch(Command::ResetWorkerConfig) {
                Ok(()) => {
                    let label = self.backend.state().worker_settings.compact_label();
                    self.set_toast(format!("Worker reset to config defaults ({label})"));
                }
                Err(e) => self.set_toast(format!("Error: {e}")),
            }
            return;
        }

        match key.code {
            KeyCode::Esc => {
                self.modal = None;
                return;
            }
            KeyCode::Enter => {
                let harness = modal.selected_harness();
                let model = modal.model_input.value.trim().to_string();
                let effort = modal.selected_effort();
                self.modal = None;
                match self.backend.dispatch(Command::SetWorkerConfig {
                    harness,
                    model,
                    effort,
                }) {
                    Ok(()) => {
                        let settings = &self.backend.state().worker_settings;
                        let label = settings.compact_label();
                        if settings.overridden {
                            self.set_toast(format!("Worker override: {label}"));
                        } else {
                            self.set_toast(format!("Worker matches config defaults ({label})"));
                        }
                    }
                    Err(e) => self.set_toast(format!("Error: {e}")),
                }
                return;
            }
            KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => {
                modal.field = modal.field.prev();
                return;
            }
            KeyCode::BackTab | KeyCode::Up => {
                modal.field = modal.field.prev();
                return;
            }
            KeyCode::Tab | KeyCode::Down => {
                modal.field = modal.field.next();
                return;
            }
            _ => {}
        }

        match modal.field {
            WorkerConfigField::Harness => match key.code {
                KeyCode::Left | KeyCode::Char('h') => {
                    let len = AgentBackend::LIVE_HARNESSES.len();
                    let prev = (modal.harness_idx + len - 1) % len;
                    modal.select_harness(prev);
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                    let next = (modal.harness_idx + 1) % AgentBackend::LIVE_HARNESSES.len();
                    modal.select_harness(next);
                }
                KeyCode::Char('j') => modal.field = modal.field.next(),
                KeyCode::Char('k') => modal.field = modal.field.prev(),
                _ => {}
            },
            WorkerConfigField::Model => {
                modal.model_input.handle_edit_key(key);
            }
            WorkerConfigField::Effort => match key.code {
                KeyCode::Left | KeyCode::Char('h') => {
                    let len = modal.effort_options.len();
                    modal.effort_idx = (modal.effort_idx + len - 1) % len;
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                    modal.effort_idx = (modal.effort_idx + 1) % modal.effort_options.len();
                }
                KeyCode::Char('j') => modal.field = modal.field.next(),
                KeyCode::Char('k') => modal.field = modal.field.prev(),
                _ => {}
            },
        }
    }

    pub fn open_create_pr_modal(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_pr());
            return;
        }
        if matches!(issue.status, IssueStatus::Done | IssueStatus::Archived) {
            self.set_toast(t.toast_issue_already_status(&issue.key, issue.status));
            return;
        }
        if issue.status == IssueStatus::InProgress {
            self.set_toast(t.toast_wait_worker_before_pr());
            return;
        }
        if issue.pr_url.is_some() {
            self.set_toast(t.toast_pr_already_exists(&issue.key));
            return;
        }
        let has_branch = issue.branch_name.is_some()
            || self
                .state()
                .latest_worker_session_for_issue(&issue_id)
                .and_then(|s| s.worktree_path.as_ref())
                .is_some();
        if !has_branch {
            self.set_toast(t.toast_no_worktree_branch_yet(&issue.key));
            return;
        }
        if !self.is_github_pr_available_for_issue(&issue) {
            self.set_toast(t.toast_github_pr_not_configured(&issue.key));
            return;
        }
        self.review_modal = Some(ReviewModal::CreatePr {
            issue_id,
            selected_option: 0,
        });
    }

    pub fn open_approve_modal(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_approve());
            return;
        }
        if matches!(issue.status, IssueStatus::Done | IssueStatus::Archived) {
            self.set_toast(t.toast_issue_already_status(&issue.key, issue.status));
            return;
        }
        if issue.status == IssueStatus::InProgress {
            self.set_toast(t.toast_wait_worker_before_approve());
            return;
        }
        let has_work = issue.status == IssueStatus::InReview
            || issue.branch_name.is_some()
            || issue.pr_url.is_some()
            || self
                .state()
                .latest_worker_session_for_issue(&issue_id)
                .and_then(|s| s.worktree_path.as_ref())
                .is_some();
        if !has_work {
            self.set_toast(t.toast_no_changes_to_approve(&issue.key));
            return;
        }

        let (_, conflict_files) = self.detect_issue_conflicts(&issue_id);
        let tick = self.state().tick_count;
        if !self.backend.is_demo() {
            self.conflict_cache = Some((issue_id.clone(), conflict_files.clone(), tick));
        }
        if !conflict_files.is_empty() {
            let preview = if conflict_files.len() <= 2 {
                conflict_files.join(", ")
            } else {
                format!(
                    "{} {}",
                    conflict_files[..2].join(", "),
                    t.more_items(conflict_files.len() - 2)
                )
            };
            self.set_toast(t.toast_cannot_approve_conflict(&issue.key, &preview));
            return;
        }

        let warn_no_pr_on_github = if issue.pr_url.is_some() {
            false
        } else {
            self.is_github_pr_available_for_issue(&issue)
        };

        // Default to Cancel (index 2) when warning is shown so pressing Enter hastily never bypasses PR/CI
        let selected_option = if warn_no_pr_on_github { 2 } else { 0 };
        self.review_modal = Some(ReviewModal::Approve {
            issue_id,
            selected_option,
            warn_no_pr_on_github,
        });
    }

    pub fn open_request_changes_modal(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_changes());
            return;
        }
        if matches!(issue.status, IssueStatus::Done | IssueStatus::Archived) {
            self.set_toast(t.toast_issue_already_status(&issue.key, issue.status));
            return;
        }
        if issue.status == IssueStatus::InProgress {
            self.set_toast(t.toast_worker_already_running());
            return;
        }
        let has_work = issue.status == IssueStatus::InReview
            || issue.status == IssueStatus::Failed
            || issue.branch_name.is_some()
            || issue.pr_url.is_some()
            || self
                .state()
                .latest_worker_session_for_issue(&issue_id)
                .is_some();
        if !has_work {
            self.set_toast(t.toast_no_worker_or_changes(&issue.key));
            return;
        }
        self.review_modal = Some(ReviewModal::RequestChanges {
            issue_id,
            feedback: String::new(),
        });
    }

    pub fn open_resolve_conflicts_modal(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_conflicts());
            return;
        }
        if matches!(issue.status, IssueStatus::Done | IssueStatus::Archived) {
            self.set_toast(t.toast_issue_already_status(&issue.key, issue.status));
            return;
        }
        if issue.status == IssueStatus::InProgress {
            self.set_toast(t.toast_worker_already_running());
            return;
        }
        let has_work = issue.branch_name.is_some()
            || issue.pr_url.is_some()
            || self
                .state()
                .latest_worker_session_for_issue(&issue_id)
                .and_then(|s| s.worktree_path.as_ref())
                .is_some();
        if !has_work {
            self.set_toast(t.toast_no_branch_or_worktree(&issue.key));
            return;
        }
        let (base_branch, conflict_files) = self.detect_issue_conflicts(&issue_id);
        self.review_modal = Some(ReviewModal::ResolveConflicts {
            issue_id,
            base_branch,
            conflict_files,
            trigger_error: None,
            selected_option: 0,
        });
    }

    fn detect_issue_conflicts(&self, issue_id: &IssueId) -> (String, Vec<String>) {
        let state = self.state();
        let Some(issue) = state.issue_by_id(issue_id) else {
            return ("main".into(), Vec::new());
        };
        let repo = state.repo_by_id(&issue.repo_id);
        let base_branch = repo
            .map(|r| r.default_branch.clone())
            .unwrap_or_else(|| "main".into());

        if !self.backend.is_demo() {
            let wt_path = state
                .latest_worker_session_for_issue(issue_id)
                .and_then(|s| s.worktree_path.as_deref())
                .map(Path::new);
            if let Some(wt) = wt_path.filter(|p| p.exists()) {
                let detected = detect_merge_conflicts(wt, &base_branch, "HEAD");
                if !detected.is_empty() {
                    return (base_branch, detected);
                }
            }
            if let (Some(r), Some(branch)) = (repo, issue.branch_name.as_deref()) {
                let detected =
                    detect_merge_conflicts(Path::new(&r.local_path), &base_branch, branch);
                if !detected.is_empty() {
                    return (base_branch, detected);
                }
            }
        }

        if let Some(diff) = self
            .cached_diff
            .as_ref()
            .filter(|d| &d.issue_id == issue_id)
            && !diff.conflict_files.is_empty()
        {
            return (base_branch, diff.conflict_files.clone());
        }
        if let Some(summary) = &issue.review_summary
            && !summary.conflict_files.is_empty()
        {
            return (base_branch, summary.conflict_files.clone());
        }

        (base_branch, Vec::new())
    }

    pub fn open_url_in_browser(&mut self, url: &str, label: impl Into<String>) {
        let t = self.t();
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.backend.is_demo() {
            self.set_toast(t.toast_demo_open_url(trimmed));
            return;
        }
        let Some((program, args)) = browser_open_command(trimmed) else {
            self.set_toast(t.toast_no_browser_opener(trimmed));
            return;
        };
        self.pending_viewer = Some(ExternalViewerLaunch {
            working_dir: ".".into(),
            program,
            args,
            label: label.into(),
            interactive: false,
            prefer_rex_floating_pane: false,
            exit_note: None,
            resume_session_on_exit: None,
        });
    }

    pub fn open_selected_in_linear(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if issue.linear_url.trim().is_empty() {
            self.set_toast(t.toast_no_linear_url(&issue.key));
            return;
        }
        self.open_url_in_browser(&issue.linear_url, format!("{} in Linear", issue.key));
    }

    pub fn open_external_viewer(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_viewer());
            return;
        }

        let repo = self.state().repo_by_id(&issue.repo_id).cloned();
        let wt_path = self
            .state()
            .latest_worker_session_for_issue(&issue_id)
            .and_then(|s| s.worktree_path.clone());
        let base_branch = repo
            .as_ref()
            .map(|r| r.default_branch.clone())
            .unwrap_or_else(|| "main".into());
        let repo_path = repo
            .as_ref()
            .map(|r| r.local_path.clone())
            .unwrap_or_else(|| ".".into());
        let branch = issue.branch_name.clone().unwrap_or_default();

        if self.backend.is_demo() {
            if let Some(pr) = &issue.pr_url {
                let cmd = self
                    .review_config
                    .pr_viewer_command
                    .as_deref()
                    .unwrap_or("gh pr view --web");
                self.set_toast(t.toast_demo_open_pr_via(pr, cmd));
            } else {
                let cmd = self
                    .review_config
                    .viewer_command
                    .as_deref()
                    .unwrap_or("git diff | $PAGER");
                self.set_toast(t.toast_demo_open_worktree_via(cmd));
            }
            return;
        }

        // Case 1: PR exists -> configured pr_viewer_command -> fallback `gh pr view --web`
        if let Some(pr_url) = &issue.pr_url {
            let working_dir = wt_path
                .clone()
                .filter(|p| Path::new(p).exists())
                .unwrap_or_else(|| repo_path.clone());

            if let Some(tpl) = &self.review_config.pr_viewer_command {
                let cmd_str = expand_viewer_template(
                    tpl,
                    &working_dir,
                    &repo_path,
                    &base_branch,
                    &branch,
                    pr_url,
                    &issue.key,
                );
                self.pending_viewer = Some(ExternalViewerLaunch {
                    working_dir,
                    program: "sh".into(),
                    args: vec!["-c".into(), cmd_str],
                    label: format!("PR viewer ({})", issue.key),
                    interactive: true,
                    prefer_rex_floating_pane: false,
                    exit_note: None,
                    resume_session_on_exit: None,
                });
                return;
            }
            if let Some((prog, args)) = browser_open_command(pr_url) {
                self.pending_viewer = Some(ExternalViewerLaunch {
                    working_dir,
                    program: prog,
                    args,
                    label: format!("PR in browser ({})", issue.key),
                    interactive: false,
                    prefer_rex_floating_pane: false,
                    exit_note: None,
                    resume_session_on_exit: None,
                });
                return;
            }
            if binary_in_path("gh") {
                self.pending_viewer = Some(ExternalViewerLaunch {
                    working_dir,
                    program: "gh".into(),
                    args: vec!["pr".into(), "view".into(), "--web".into(), pr_url.clone()],
                    label: format!("PR in browser ({})", issue.key),
                    interactive: false,
                    prefer_rex_floating_pane: false,
                    exit_note: None,
                    resume_session_on_exit: None,
                });
                return;
            }
            self.set_toast(t.toast_no_browser_or_gh());
            return;
        }

        // Case 2: Local review (no PR yet) -> configured viewer_command -> fallback `git diff | $PAGER`
        let Some(working_dir) = wt_path.filter(|p| Path::new(p).exists()) else {
            self.set_toast(t.toast_no_active_worktree_on_disk(&issue.key));
            return;
        };

        if let Some(tpl) = &self.review_config.viewer_command {
            let cmd_str = expand_viewer_template(
                tpl,
                &working_dir,
                &repo_path,
                &base_branch,
                &branch,
                "",
                &issue.key,
            );
            self.pending_viewer = Some(ExternalViewerLaunch {
                working_dir,
                program: "sh".into(),
                args: vec!["-c".into(), cmd_str],
                label: format!("viewer ({})", issue.key),
                interactive: true,
                prefer_rex_floating_pane: false,
                exit_note: None,
                resume_session_on_exit: None,
            });
            return;
        }

        let quoted_base = shell_quote(&base_branch);
        let fallback_cmd =
            format!("git diff --color=always {quoted_base}...HEAD | ${{PAGER:-less -R}}");
        self.pending_viewer = Some(ExternalViewerLaunch {
            working_dir,
            program: "sh".into(),
            args: vec!["-c".into(), fallback_cmd],
            label: format!("git diff ({})", issue.key),
            interactive: true,
            prefer_rex_floating_pane: false,
            exit_note: None,
            resume_session_on_exit: None,
        });
    }

    pub fn handle_review_modal_key(&mut self, key: KeyEvent) {
        let Some(modal) = self.review_modal.clone() else {
            return;
        };

        match modal {
            ReviewModal::CreatePr {
                issue_id,
                selected_option,
            } => match key.code {
                KeyCode::Esc => self.review_modal = None,
                KeyCode::Char('j') | KeyCode::Down => {
                    self.review_modal = Some(ReviewModal::CreatePr {
                        issue_id,
                        selected_option: (selected_option + 1).min(1),
                    });
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.review_modal = Some(ReviewModal::CreatePr {
                        issue_id,
                        selected_option: selected_option.saturating_sub(1),
                    });
                }
                KeyCode::Char('1') => {
                    self.review_modal = None;
                    self.dispatch_create_pr(issue_id, true);
                }
                KeyCode::Char('2') => {
                    self.review_modal = None;
                    self.dispatch_create_pr(issue_id, false);
                }
                KeyCode::Enter => {
                    self.review_modal = None;
                    self.dispatch_create_pr(issue_id, selected_option == 0);
                }
                _ => {}
            },
            ReviewModal::Approve {
                issue_id,
                selected_option,
                warn_no_pr_on_github,
            } => {
                let max_idx = if warn_no_pr_on_github { 2 } else { 1 };
                match key.code {
                    KeyCode::Esc => self.review_modal = None,
                    KeyCode::Char('j') | KeyCode::Down => {
                        self.review_modal = Some(ReviewModal::Approve {
                            issue_id,
                            selected_option: (selected_option + 1).min(max_idx),
                            warn_no_pr_on_github,
                        });
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        self.review_modal = Some(ReviewModal::Approve {
                            issue_id,
                            selected_option: selected_option.saturating_sub(1),
                            warn_no_pr_on_github,
                        });
                    }
                    KeyCode::Char('1') => {
                        self.review_modal = None;
                        self.dispatch_approve(issue_id);
                    }
                    KeyCode::Char('2') => {
                        self.review_modal = None;
                        if warn_no_pr_on_github {
                            self.dispatch_create_pr(issue_id, true);
                        }
                    }
                    KeyCode::Char('3') if warn_no_pr_on_github => {
                        self.review_modal = None;
                    }
                    KeyCode::Enter => {
                        self.review_modal = None;
                        match (warn_no_pr_on_github, selected_option) {
                            (_, 0) => self.dispatch_approve(issue_id),
                            (true, 1) => self.dispatch_create_pr(issue_id, true),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            ReviewModal::RequestChanges {
                issue_id,
                mut feedback,
            } => match key.code {
                KeyCode::Esc => self.review_modal = None,
                KeyCode::Backspace => {
                    feedback.pop();
                    self.review_modal = Some(ReviewModal::RequestChanges { issue_id, feedback });
                }
                KeyCode::Enter => {
                    let trimmed = feedback.trim().to_string();
                    if !trimmed.is_empty() {
                        self.review_modal = None;
                        let t = self.t();
                        match self.backend.dispatch(Command::RequestChanges {
                            issue_id,
                            feedback: trimmed,
                        }) {
                            Ok(()) => {
                                self.invalidate_diff_cache();
                                self.clamp_selections();
                                self.set_toast(t.toast_review_feedback_sent());
                            }
                            Err(e) => self.set_toast(t.toast_error(e)),
                        }
                    }
                }
                KeyCode::Char(c) => {
                    feedback.push(c);
                    self.review_modal = Some(ReviewModal::RequestChanges { issue_id, feedback });
                }
                _ => {}
            },
            ReviewModal::ResolveConflicts {
                issue_id,
                base_branch,
                conflict_files,
                trigger_error,
                selected_option,
            } => match key.code {
                KeyCode::Esc => self.review_modal = None,
                KeyCode::Char('j') | KeyCode::Down => {
                    self.review_modal = Some(ReviewModal::ResolveConflicts {
                        issue_id,
                        base_branch,
                        conflict_files,
                        trigger_error,
                        selected_option: (selected_option + 1).min(1),
                    });
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.review_modal = Some(ReviewModal::ResolveConflicts {
                        issue_id,
                        base_branch,
                        conflict_files,
                        trigger_error,
                        selected_option: selected_option.saturating_sub(1),
                    });
                }
                KeyCode::Char('1') => {
                    self.review_modal = None;
                    self.dispatch_resolve_conflicts(issue_id);
                }
                KeyCode::Char('2') => {
                    self.review_modal = None;
                }
                KeyCode::Enter => {
                    self.review_modal = None;
                    if selected_option == 0 {
                        self.dispatch_resolve_conflicts(issue_id);
                    }
                }
                _ => {}
            },
        }
    }

    fn dispatch_create_pr(&mut self, issue_id: IssueId, draft: bool) {
        let t = self.t();
        match self
            .backend
            .dispatch(Command::CreatePullRequest { issue_id, draft })
        {
            Ok(()) => {
                self.invalidate_diff_cache();
                self.set_toast(t.toast_drafting_pr(draft));
            }
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    fn dispatch_approve(&mut self, issue_id: IssueId) {
        let t = self.t();
        match self.backend.dispatch(Command::ApproveIssue {
            issue_id: issue_id.clone(),
        }) {
            Ok(()) => {
                self.invalidate_diff_cache();
                self.clamp_selections();
                self.set_toast(t.toast_approved_merged());
            }
            Err(e) => {
                let err_str = format!("{e:#}");
                if err_str.contains("Merge conflict") {
                    self.invalidate_diff_cache();
                    let (base_branch, conflict_files) = self.detect_issue_conflicts(&issue_id);
                    self.review_modal = Some(ReviewModal::ResolveConflicts {
                        issue_id,
                        base_branch,
                        conflict_files,
                        trigger_error: Some(err_str),
                        selected_option: 0,
                    });
                } else {
                    self.set_toast(t.toast_error(e));
                }
            }
        }
    }

    fn dispatch_resolve_conflicts(&mut self, issue_id: IssueId) {
        let t = self.t();
        match self
            .backend
            .dispatch(Command::ResolveConflicts { issue_id })
        {
            Ok(()) => {
                self.invalidate_diff_cache();
                self.clamp_selections();
                self.set_toast(t.toast_conflict_resolution_requested());
            }
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }
}

fn expand_viewer_template(
    template: &str,
    worktree: &str,
    repo: &str,
    base: &str,
    branch: &str,
    pr_url: &str,
    issue_key: &str,
) -> String {
    template
        .replace("{worktree}", &shell_quote(worktree))
        .replace("{repo}", &shell_quote(repo))
        .replace("{base}", &shell_quote(base))
        .replace("{branch}", &shell_quote(branch))
        .replace("{pr_url}", &shell_quote(pr_url))
        .replace("{issue_key}", &shell_quote(issue_key))
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(not(target_os = "macos"))]
fn is_linux_openvt(path: &Path) -> bool {
    std::fs::canonicalize(path)
        .ok()
        .and_then(|p| p.file_name().map(|n| n == "openvt"))
        .unwrap_or(false)
}

fn browser_open_command(url: &str) -> Option<(String, Vec<String>)> {
    browser_open_command_in(url, std::env::var_os("PATH").as_deref())
}

fn browser_open_command_in(url: &str, path_var: Option<&OsStr>) -> Option<(String, Vec<String>)> {
    let path_var = path_var?;
    #[cfg(target_os = "macos")]
    {
        if std::env::split_paths(path_var).any(|dir| is_executable_file(&dir.join("open"))) {
            return Some(("open".into(), vec![url.to_string()]));
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Prefer a macOS-compatible `open` wrapper (e.g. forwarding from Rex/SSH to macOS)
        // over `xdg-open`, skipping `kbd`'s `openvt` symlink.
        if let Some(open_path) = std::env::split_paths(path_var)
            .map(|dir| dir.join("open"))
            .find(|p| is_executable_file(p) && !is_linux_openvt(p))
        {
            return Some((
                open_path.to_string_lossy().into_owned(),
                vec![url.to_string()],
            ));
        }
        if std::env::split_paths(path_var).any(|dir| is_executable_file(&dir.join("xdg-open"))) {
            return Some(("xdg-open".into(), vec![url.to_string()]));
        }
    }
    None
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Configured CLI binary paths for each supported agent backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentBinaries {
    pub claude: String,
    pub antigravity: String,
    pub codex: String,
    pub grok: String,
}

impl Default for AgentBinaries {
    fn default() -> Self {
        Self {
            claude: "claude".into(),
            antigravity: "antigravity".into(),
            codex: "codex".into(),
            grok: "grok".into(),
        }
    }
}

impl AgentBinaries {
    pub fn from_config(cfg: &KuraConfig) -> Self {
        Self {
            claude: cfg.claude.binary.clone(),
            antigravity: cfg.antigravity.binary.clone(),
            codex: cfg.codex.binary.clone(),
            grok: cfg.grok.binary.clone(),
        }
    }

    pub fn binary_for(&self, backend: AgentBackend) -> &str {
        match backend {
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude,
            AgentBackend::Antigravity => &self.antigravity,
            AgentBackend::Codex => &self.codex,
            AgentBackend::GrokBuild => &self.grok,
        }
    }
}

fn backend_display_name(backend: AgentBackend) -> &'static str {
    match backend {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => "Claude Code",
        AgentBackend::Antigravity => "Antigravity",
        AgentBackend::Codex => "Codex",
        AgentBackend::GrokBuild => "Grok Build",
    }
}

/// Interactive agent session launch for a worker session, plus whether the
/// headless worker must be paused first so two processes never drive one session.
#[derive(Debug)]
pub struct AttachPlan {
    pub pause_first: bool,
    pub launch: ExternalViewerLaunch,
}

#[cfg(test)]
#[cfg(test)]
pub fn plan_attach(
    session: &AgentSession,
    issue_key: &str,
    binaries: &AgentBinaries,
) -> Result<AttachPlan, String> {
    plan_attach_with_text(session, issue_key, binaries, Text::new(Language::En))
}

pub fn plan_attach_with_text(
    session: &AgentSession,
    issue_key: &str,
    binaries: &AgentBinaries,
    t: Text,
) -> Result<AttachPlan, String> {
    if session.backend == AgentBackend::Simulated {
        return Err(t.toast_cannot_attach_simulated(issue_key));
    }
    let backend_name = backend_display_name(session.backend);
    let Some(external_id) = session.external_session_id.clone() else {
        return Err(t.toast_no_agent_session_yet(issue_key, backend_name));
    };
    let Some(working_dir) = session
        .worktree_path
        .clone()
        .filter(|p| Path::new(p).exists())
    else {
        return Err(t.toast_worktree_missing(issue_key));
    };
    let program = binaries.binary_for(session.backend).to_string();
    let args = match session.backend {
        AgentBackend::ClaudeCode | AgentBackend::GrokBuild => vec!["--resume".into(), external_id],
        AgentBackend::Antigravity => vec!["--conversation".into(), external_id],
        AgentBackend::Codex => vec!["resume".into(), external_id],
        AgentBackend::Simulated => unreachable!("handled above"),
    };
    let pause_first = session.status == SessionStatus::Running;
    let resume_session_on_exit = pause_first.then(|| session.id.clone());
    let exit_note =
        (session.status == SessionStatus::Paused).then(|| t.attach_exit_note_paused().to_string());
    Ok(AttachPlan {
        pause_first,
        launch: ExternalViewerLaunch {
            working_dir,
            program,
            args,
            label: format!("{backend_name} session ({issue_key})"),
            interactive: true,
            prefer_rex_floating_pane: true,
            exit_note,
            resume_session_on_exit,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use kura_core::{SessionId, SessionRole};

    fn worker_with_backend(
        backend: AgentBackend,
        status: SessionStatus,
        ext: Option<&str>,
        wt: Option<String>,
    ) -> AgentSession {
        let now = Utc::now();
        AgentSession {
            id: SessionId("worker-1".into()),
            issue_id: IssueId("sub-1".into()),
            repo_id: RepoId("repo-1".into()),
            role: SessionRole::SubWorker,
            status,
            backend,
            model: "opus".into(),
            effort: None,
            external_session_id: ext.map(String::from),
            worktree_path: wt,
            progress_pct: 40,
            tokens_used: 0,
            token_usage: TokenUsage::default(),
            started_at: now,
            updated_at: now,
            logs: vec![],
            final_report: None,
        }
    }

    fn worker(status: SessionStatus, ext: Option<&str>, wt: Option<String>) -> AgentSession {
        worker_with_backend(AgentBackend::ClaudeCode, status, ext, wt)
    }

    fn custom_binaries() -> AgentBinaries {
        AgentBinaries {
            claude: "/opt/bin/claude".into(),
            antigravity: "/opt/bin/antigravity".into(),
            codex: "/opt/bin/codex".into(),
            grok: "/opt/bin/grok".into(),
        }
    }

    fn existing_dir() -> Option<String> {
        Some(std::env::temp_dir().to_string_lossy().to_string())
    }

    #[test]
    fn ticking_shows_a_notification_for_a_status_change_and_expires_it() {
        let mut app = App::new(kura_core::KuraEngine::with_demo_data());
        let mut shown = None;
        for _ in 0..200 {
            app.on_tick();
            if let Some(n) = app.notifications.first() {
                shown = Some(n.issue_key.clone());
                break;
            }
        }
        let key = shown.expect("demo engine produces a status change within 200 ticks");
        for _ in 0..crate::notification::NOTIFICATION_TTL {
            app.on_tick();
        }
        assert!(app.notifications.iter().all(|n| n.issue_key != key));
    }

    #[test]
    fn attach_to_running_worker_pauses_then_resumes_session_in_worktree() {
        let sess = worker(SessionStatus::Running, Some("ext-123"), existing_dir());
        let plan = plan_attach(&sess, "ENG-2", &custom_binaries()).unwrap();
        assert!(plan.pause_first);
        assert_eq!(plan.launch.resume_session_on_exit, Some(sess.id));
        assert_eq!(plan.launch.exit_note, None);
        assert_eq!(plan.launch.program, "/opt/bin/claude");
        assert_eq!(plan.launch.args, vec!["--resume", "ext-123"]);
        assert_eq!(plan.launch.label, "Claude Code session (ENG-2)");
        assert_eq!(Some(plan.launch.working_dir), existing_dir());
        assert!(plan.launch.interactive);
        assert!(plan.launch.prefer_rex_floating_pane);
    }

    #[test]
    fn attach_uses_backend_specific_binary_and_resume_args() {
        let bins = custom_binaries();

        let codex = worker_with_backend(
            AgentBackend::Codex,
            SessionStatus::Running,
            Some("019c-thread"),
            existing_dir(),
        );
        let plan = plan_attach(&codex, "ENG-3", &bins).unwrap();
        assert!(plan.pause_first);
        assert_eq!(plan.launch.program, "/opt/bin/codex");
        assert_eq!(plan.launch.args, vec!["resume", "019c-thread"]);
        assert_eq!(plan.launch.label, "Codex session (ENG-3)");

        let agy = worker_with_backend(
            AgentBackend::Antigravity,
            SessionStatus::Paused,
            Some("conv-456"),
            existing_dir(),
        );
        let plan = plan_attach(&agy, "ENG-4", &bins).unwrap();
        assert!(!plan.pause_first);
        assert_eq!(plan.launch.program, "/opt/bin/antigravity");
        assert_eq!(plan.launch.args, vec!["--conversation", "conv-456"]);
        assert_eq!(plan.launch.label, "Antigravity session (ENG-4)");

        let grok = worker_with_backend(
            AgentBackend::GrokBuild,
            SessionStatus::Completed,
            Some("grok-789"),
            existing_dir(),
        );
        let plan = plan_attach(&grok, "ENG-5", &bins).unwrap();
        assert!(!plan.pause_first);
        assert_eq!(plan.launch.program, "/opt/bin/grok");
        assert_eq!(plan.launch.args, vec!["--resume", "grok-789"]);
        assert_eq!(plan.launch.label, "Grok Build session (ENG-5)");

        let sim = worker_with_backend(
            AgentBackend::Simulated,
            SessionStatus::Running,
            Some("sim-1"),
            existing_dir(),
        );
        assert!(plan_attach(&sim, "ENG-6", &bins).is_err());
    }

    #[test]
    fn attach_to_stopped_worker_does_not_pause() {
        let bins = AgentBinaries::default();
        for status in [
            SessionStatus::Paused,
            SessionStatus::WaitingHuman,
            SessionStatus::Completed,
            SessionStatus::Failed,
        ] {
            let sess = worker(status, Some("ext-123"), existing_dir());
            let plan = plan_attach(&sess, "ENG-2", &bins).unwrap();
            assert!(!plan.pause_first, "{status:?}");
            assert_eq!(plan.launch.resume_session_on_exit, None, "{status:?}");
            assert_eq!(
                plan.launch.exit_note.is_some(),
                status == SessionStatus::Paused,
                "{status:?}"
            );
        }
    }

    #[test]
    fn on_tick_resumes_paused_worker_when_attach_exit_arrives_and_ignores_running() {
        let mut app = App::new(kura_core::KuraEngine::with_demo_data());
        let session_id = app
            .state()
            .sessions
            .iter()
            .find(|s| s.role == SessionRole::SubWorker && s.status == SessionStatus::Running)
            .expect("demo data has a running worker")
            .id
            .clone();

        // Pause the worker as attach_selected_worker would.
        app.backend
            .dispatch(Command::TogglePauseSession {
                session_id: session_id.clone(),
            })
            .unwrap();
        assert_eq!(
            app.state()
                .sessions
                .iter()
                .find(|s| s.id == session_id)
                .unwrap()
                .status,
            SessionStatus::Paused
        );

        let tx = app.attach_resume_sender();
        tx.send((session_id.clone(), "Codex session (CORE-103)".into()))
            .unwrap();
        app.on_tick();

        assert_eq!(
            app.state()
                .sessions
                .iter()
                .find(|s| s.id == session_id)
                .unwrap()
                .status,
            SessionStatus::Running
        );
        let (toast, _) = app.toast.clone().unwrap();
        assert!(toast.contains("resumed worker"), "{toast}");

        // A second exit notification when already Running must not toggle it back to Paused.
        tx.send((session_id.clone(), "Codex session (CORE-103)".into()))
            .unwrap();
        app.on_tick();
        assert_eq!(
            app.state()
                .sessions
                .iter()
                .find(|s| s.id == session_id)
                .unwrap()
                .status,
            SessionStatus::Running
        );
    }

    #[test]
    fn attach_refuses_without_session_id_or_worktree() {
        let bins = AgentBinaries::default();
        let no_ext = worker(SessionStatus::Running, None, existing_dir());
        assert!(plan_attach(&no_ext, "ENG-2", &bins).is_err());

        let no_wt = worker(SessionStatus::Running, Some("ext-123"), None);
        assert!(plan_attach(&no_wt, "ENG-2", &bins).is_err());

        let missing_wt = worker(
            SessionStatus::Running,
            Some("ext-123"),
            Some("/nonexistent/kura/worktree".into()),
        );
        assert!(plan_attach(&missing_wt, "ENG-2", &bins).is_err());
    }

    #[test]
    fn backlog_visibility_follows_ui_config_and_can_still_be_toggled() {
        let make_app = |show_backlog: bool| {
            App::with_backend_and_config(
                KuraBackend::local(kura_core::KuraEngine::with_demo_data()),
                ReviewConfig::default(),
                HashMap::new(),
                kura_core::UiConfig {
                    show_backlog,
                    ..UiConfig::default()
                },
            )
        };

        let shown = make_app(true);
        assert!(shown.backlog_visible);
        assert!(shown.tree_rows().iter().any(|r| {
            shown.state().issue_by_id(r.issue_id()).unwrap().status == IssueStatus::Backlog
        }));

        let mut hidden = make_app(false);
        assert!(!hidden.backlog_visible);
        // Backlog-only sub-issues are hidden while backlog_visible is false.
        assert!(hidden.tree_rows().iter().all(|r| {
            let issue = hidden.state().issue_by_id(r.issue_id()).unwrap();
            issue.status != IssueStatus::Backlog
                || hidden
                    .state()
                    .sub_issues(&issue.id, None)
                    .iter()
                    .any(|s| s.status != IssueStatus::Backlog)
        }));

        // Pressing `b` still toggles Backlog visibility back on at runtime.
        hidden.toggle_backlog_visible();
        assert!(hidden.backlog_visible);
        assert!(hidden.tree_rows().iter().any(|r| {
            let issue = hidden.state().issue_by_id(r.issue_id()).unwrap();
            issue.status == IssueStatus::Backlog && !issue.is_parent()
        }));
    }

    #[test]
    fn ui_language_config_sets_app_language_and_localizes_toasts() {
        let mut app = App::with_backend_and_config(
            KuraBackend::local(kura_core::KuraEngine::with_demo_data()),
            ReviewConfig::default(),
            HashMap::new(),
            kura_core::UiConfig {
                show_backlog: true,
                language: "ja".into(),
            },
        );
        assert_eq!(app.language, Language::Ja);
        assert_eq!(app.active_repo_filter_label(), "全リポジトリ");

        app.toggle_backlog_visible();
        assert_eq!(app.toast.as_ref().unwrap().0, "Backlog: 非表示");

        app.cycle_usage_sort();
        assert_eq!(app.toast.as_ref().unwrap().0, "使用量の並び順: コスト");
    }

    struct TempBinDir(std::path::PathBuf);

    impl TempBinDir {
        fn new(tag: &str) -> Self {
            use std::sync::atomic::{AtomicU64, Ordering};
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "kura-browser-open-{tag}-{}-{n}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn add_file(&self, name: &str, executable: bool) -> std::path::PathBuf {
            let file = self.0.join(name);
            std::fs::write(&file, "#!/bin/sh\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = if executable { 0o755 } else { 0o644 };
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            }
            file
        }
    }

    impl Drop for TempBinDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn browser_open_command_prefers_open_over_xdg_open_on_non_macos() {
        let dir = TempBinDir::new("prefer-open");
        let open_bin = dir.add_file("open", true);
        dir.add_file("xdg-open", true);

        let url = "https://linear.app/sixeight/issue/SIX-48";
        let (prog, args) = browser_open_command_in(url, Some(dir.0.as_os_str())).unwrap();
        assert_eq!(prog, open_bin.to_string_lossy());
        assert_eq!(args, vec![url]);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn browser_open_command_skips_openvt_symlink_and_falls_back_to_xdg_open() {
        let dir = TempBinDir::new("skip-openvt");
        let openvt = dir.add_file("openvt", true);
        std::os::unix::fs::symlink(&openvt, dir.0.join("open")).unwrap();
        dir.add_file("xdg-open", true);

        let url = "https://linear.app/sixeight/issue/SIX-48";
        let (prog, args) = browser_open_command_in(url, Some(dir.0.as_os_str())).unwrap();
        assert_eq!(prog, "xdg-open");
        assert_eq!(args, vec![url]);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn browser_open_command_finds_real_open_after_openvt_in_path() {
        let sys_dir = TempBinDir::new("sys-openvt");
        let openvt = sys_dir.add_file("openvt", true);
        std::os::unix::fs::symlink(&openvt, sys_dir.0.join("open")).unwrap();
        sys_dir.add_file("xdg-open", true);

        let user_dir = TempBinDir::new("user-open");
        let user_open = user_dir.add_file("open", true);

        let joined = std::env::join_paths([&sys_dir.0, &user_dir.0]).unwrap();
        let url = "https://linear.app/sixeight/issue/SIX-48";
        let (prog, args) = browser_open_command_in(url, Some(joined.as_os_str())).unwrap();
        assert_eq!(prog, user_open.to_string_lossy());
        assert_eq!(args, vec![url]);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn browser_open_command_falls_back_to_xdg_open_when_open_missing() {
        let dir = TempBinDir::new("only-xdg");
        dir.add_file("xdg-open", true);

        let url = "https://linear.app/sixeight/issue/SIX-48";
        let (prog, args) = browser_open_command_in(url, Some(dir.0.as_os_str())).unwrap();
        assert_eq!(prog, "xdg-open");
        assert_eq!(args, vec![url]);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn browser_open_command_ignores_non_executable_open() {
        let dir = TempBinDir::new("non-exec-open");
        dir.add_file("open", false);
        dir.add_file("xdg-open", true);

        let url = "https://linear.app/sixeight/issue/SIX-48";
        let (prog, args) = browser_open_command_in(url, Some(dir.0.as_os_str())).unwrap();
        assert_eq!(prog, "xdg-open");
        assert_eq!(args, vec![url]);
    }

    #[test]
    fn browser_open_command_returns_none_when_no_opener_in_path() {
        let dir = TempBinDir::new("empty");
        assert_eq!(
            browser_open_command_in(
                "https://linear.app/sixeight/issue/SIX-48",
                Some(dir.0.as_os_str())
            ),
            None
        );
        assert_eq!(
            browser_open_command_in("https://linear.app/sixeight/issue/SIX-48", None),
            None
        );
    }
}
