mod actions;
mod attach;
mod modals;
mod navigation;
mod review;
mod settings;
mod shortcuts;
mod types;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub use attach::plan_attach;
pub use attach::{AgentBinaries, plan_attach_with_text};
pub use types::{
    ActionAccent, ActionCategory, ActionKind, ActionMenuItem, ActionMenuModal, ActiveModal,
    AttentionModal, AvailableActions, CompactInboxPane, CompactTimelineTab, DetailTab,
    ExternalViewerLaunch, FooterButton, HeartbeatModal, InboxItem, IssueUsageRow, KeyPrefix,
    LinearStatusModal, NotificationsModal, ParentMessageModal, ReviewMenuAction, ReviewModal,
    TextInput, TimelineSortMode, TreeRow, UsageSortMode, ViewMode, WhichKeyEntry, WorkerConfigField,
    WorkerConfigModal,
};

use crate::backend::KuraBackend;
use crate::hyperlink::LinkMap;
use crate::i18n::Text;
use crate::model_picker::{ModelCatalogCache, ModelPickerState};
use crate::mouse::HitMap;
use crate::notification::{
    Notification, NotificationRecord, NotificationTracker, expire_notifications,
    push_notifications, record_notifications,
};
use crate::settings::{SettingsPaneFocus, SettingsSection, SettingsState};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kura_core::{
    AgentBackend, AgentSession, AttentionId, Command, DEFAULT_MAX_DIFF_BYTES,
    HarnessWorkerDefaults, IssueDiff, IssueId, IssueStatus, KuraConfig, Language, ParentState,
    RepoId, ReviewConfig, ReviewMode, SessionId, SessionRole, SessionStatus, StateSnapshot,
    TokenUsage, UiConfig, WorkerSettingsState, collect_issue_diff, detect_github_remote,
    detect_merge_conflicts_against_base,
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
    generation: u64,
}

struct ConflictCheckResult {
    issue_id: IssueId,
    conflicts: Vec<String>,
    tick: u64,
    generation: u64,
}

struct ConflictWorker {
    req_tx: mpsc::Sender<ConflictCheckJob>,
    res_rx: mpsc::Receiver<ConflictCheckResult>,
    next_generation: u64,
    in_flight: Option<(IssueId, u64)>,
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
                    conflicts = detect_merge_conflicts_against_base(wt, &job.base_branch, "HEAD");
                }
                if conflicts.is_empty()
                    && let (Some(repo), Some(branch)) =
                        (job.repo_path.as_deref(), job.branch_name.as_deref())
                {
                    conflicts = detect_merge_conflicts_against_base(repo, &job.base_branch, branch);
                }
                if conflicts.is_empty() && !job.fallback_conflicts.is_empty() {
                    conflicts = job.fallback_conflicts;
                }
                if res_tx
                    .send(ConflictCheckResult {
                        issue_id: job.issue_id,
                        conflicts,
                        tick: job.tick,
                        generation: job.generation,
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
            next_generation: 0,
            in_flight: None,
        }
    }

    fn invalidate(&mut self) {
        self.next_generation = self.next_generation.wrapping_add(1);
        self.in_flight = None;
    }
}

struct DiffFetchJob {
    issue_id: IssueId,
    tick: u64,
    generation: u64,
}

struct DiffFetchResult {
    issue_id: IssueId,
    tick: u64,
    generation: u64,
    result: Result<IssueDiff, String>,
}

struct DiffWorker {
    req_tx: mpsc::Sender<DiffFetchJob>,
    res_rx: mpsc::Receiver<DiffFetchResult>,
    next_generation: u64,
    in_flight: Option<(IssueId, u64)>,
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
                        generation: job.generation,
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
            next_generation: 0,
            in_flight: None,
        }
    }

    fn invalidate(&mut self) {
        self.next_generation = self.next_generation.wrapping_add(1);
        self.in_flight = None;
    }
}

struct LinearStatesFetchJob {
    issue_id: IssueId,
    generation: u64,
}

struct LinearStatesFetchResult {
    issue_id: IssueId,
    generation: u64,
    result: Result<kura_core::LinearIssueStates, String>,
}

struct LinearStatesWorker {
    req_tx: mpsc::Sender<LinearStatesFetchJob>,
    res_rx: mpsc::Receiver<LinearStatesFetchResult>,
    next_generation: u64,
    in_flight: Option<(IssueId, u64)>,
}

impl LinearStatesWorker {
    fn spawn(client: kura_core::IpcClient) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<LinearStatesFetchJob>();
        let (res_tx, res_rx) = mpsc::channel::<LinearStatesFetchResult>();
        thread::spawn(move || {
            while let Ok(mut job) = req_rx.recv() {
                while let Ok(newer) = req_rx.try_recv() {
                    job = newer;
                }
                let result = client
                    .fetch_linear_states(&job.issue_id)
                    .map_err(|e| format!("{e:#}"));
                if res_tx
                    .send(LinearStatesFetchResult {
                        issue_id: job.issue_id,
                        generation: job.generation,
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
            next_generation: 0,
            in_flight: None,
        }
    }
}

pub struct App {
    pub backend: KuraBackend,
    pub review_config: ReviewConfig,
    pub repo_review_modes: HashMap<RepoId, ReviewMode>,
    pub view: ViewMode,
    pub detail_tab: DetailTab,
    pub repo_filter: Option<RepoId>,
    pub tree_idx: usize,
    selected_tree_issue_id: Option<IssueId>,
    synced_tree_idx: usize,
    pub inbox_idx: usize,
    pub board_col: usize,
    pub board_row: usize,
    pub usage_idx: usize,
    pub timeline_idx: usize,
    pub timeline_sort: TimelineSortMode,
    pub timeline_active_only: bool,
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
    /// When true, Tree Overview expands full diagnostic metadata (Linear fields, URL, model,
    /// token breakdown, worktree path, milestones, and sparkline). Toggled with `i`.
    pub show_detail_meta: bool,
    pub language: Language,
    pub show_help: bool,
    pub help_scroll: usize,
    /// Query that filters keybindings inside the Help modal; empty shows all bindings.
    pub help_search: TextInput,
    /// True while `/` search input inside the Help modal has keyboard focus.
    pub help_search_editing: bool,
    pub modal: Option<ActiveModal>,
    pub review_modal: Option<ReviewModal>,
    pub diff_scroll: u16,
    /// Maximum valid `diff_scroll` observed during the most recent render.
    pub diff_max_scroll: Cell<u16>,
    /// Scroll offset for the Overview detail tab.
    pub overview_scroll: Cell<u16>,
    pub overview_max_scroll: Cell<u16>,
    /// Scroll offset for the Parent Memo detail tab.
    pub memo_scroll: Cell<u16>,
    pub memo_max_scroll: Cell<u16>,
    /// Scroll offset for the Inbox detail pane.
    pub inbox_detail_scroll: Cell<u16>,
    pub inbox_detail_max_scroll: Cell<u16>,
    /// Scroll offset for scrollable overlays (Attention / Review modals on short screens).
    pub modal_scroll: Cell<u16>,
    pub modal_max_scroll: Cell<u16>,
    /// Number of wrapped lines scrolled up from the bottom of the Logs tab (0 = auto-tail LIVE).
    pub logs_scroll_from_bottom: Cell<u16>,
    /// Maximum valid `logs_scroll_from_bottom` observed during the most recent render.
    pub logs_max_scroll: Cell<u16>,
    /// Last rendered terminal width (`0` before first draw); drives responsive compact/mobile layout.
    pub viewport_width: Cell<u16>,
    /// In compact Tree view, whether the Issue Detail pane is currently shown instead of Tasks list.
    pub compact_tree_detail: bool,
    /// In compact Inbox view, which sub-pane is shown.
    pub compact_inbox_pane: CompactInboxPane,
    /// In compact Timeline view, which sub-tab is shown.
    pub compact_timeline_tab: CompactTimelineTab,
    /// In compact Usage view, whether Issue Detail is currently shown instead of Ranking list.
    pub compact_usage_detail: bool,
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
    /// Background worker for non-blocking daemon `GetLinearStates` fetches.
    linear_states_worker: Option<LinearStatesWorker>,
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
    /// Non-blocking cache of latest available models per agent harness.
    pub model_catalogs: ModelCatalogCache,
    pub toast: Option<(String, u8)>,
    pub notifications: Vec<Notification>,
    pub notification_history: Vec<NotificationRecord>,
    notification_tracker: NotificationTracker,
    pub pending_prefix: Option<KeyPrefix>,
    pub should_quit: bool,
    /// Click and wheel targets recorded by the last render.
    pub hit_map: HitMap,
    /// OSC 8 hyperlink spans recorded and resolved by the last render.
    pub link_map: LinkMap,
    /// First visible item of each list in the last render. Reusing it keeps rows from
    /// shifting under the pointer when a click moves the selection within the viewport.
    pub tree_scroll: Cell<usize>,
    pub timeline_scroll: Cell<usize>,
    pub inbox_scroll: Cell<usize>,
    pub usage_scroll: Cell<usize>,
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
        let linear_states_worker = backend.ipc_client().map(LinearStatesWorker::spawn);
        let conflict_worker = (!backend.is_demo()).then(ConflictWorker::spawn);
        let mut app = Self {
            backend,
            review_config,
            repo_review_modes,
            view: ViewMode::Tree,
            detail_tab: DetailTab::Overview,
            repo_filter: None,
            tree_idx: 0,
            selected_tree_issue_id: None,
            synced_tree_idx: 0,
            inbox_idx: 0,
            board_col: 0,
            board_row: 0,
            usage_idx: 0,
            timeline_idx: 0,
            timeline_sort: TimelineSortMode::Status,
            timeline_active_only: false,
            usage_include_archived: true,
            usage_sort: UsageSortMode::Tokens,
            collapsed_parents: HashSet::new(),
            search: TextInput::new(),
            search_editing: false,
            backlog_visible: ui_config.show_backlog,
            show_detail_meta: false,
            language: ui_config.resolved_language(),
            show_help: false,
            help_scroll: 0,
            help_search: TextInput::new(),
            help_search_editing: false,
            modal: None,
            review_modal: None,
            diff_scroll: 0,
            diff_max_scroll: Cell::new(0),
            overview_scroll: Cell::new(0),
            overview_max_scroll: Cell::new(0),
            memo_scroll: Cell::new(0),
            memo_max_scroll: Cell::new(0),
            inbox_detail_scroll: Cell::new(0),
            inbox_detail_max_scroll: Cell::new(0),
            modal_scroll: Cell::new(0),
            modal_max_scroll: Cell::new(0),
            logs_scroll_from_bottom: Cell::new(0),
            logs_max_scroll: Cell::new(0),
            viewport_width: Cell::new(0),
            compact_tree_detail: false,
            compact_inbox_pane: CompactInboxPane::List,
            compact_timeline_tab: CompactTimelineTab::Lanes,
            compact_usage_detail: false,
            cached_diff: None,
            diff_error: None,
            diff_daemon_fallback: false,
            diff_cache_tick: 0,
            conflict_cache: None,
            github_remote_cache: RefCell::new(HashMap::new()),
            conflict_worker,
            diff_worker,
            linear_states_worker,
            pending_viewer: None,
            pending_config_editor: None,
            settings: SettingsState::new(None, KuraConfig::default()),
            attach_resume_tx,
            attach_resume_rx,
            agent_binaries: AgentBinaries::default(),
            model_catalogs: ModelCatalogCache::new(!cfg!(test)),
            toast: None,
            notifications: Vec::new(),
            notification_history: Vec::new(),
            notification_tracker: NotificationTracker::default(),
            pending_prefix: None,
            should_quit: false,
            hit_map: HitMap::default(),
            link_map: LinkMap::default(),
            tree_scroll: Cell::new(0),
            timeline_scroll: Cell::new(0),
            inbox_scroll: Cell::new(0),
            usage_scroll: Cell::new(0),
            board_scroll: Cell::new((0, 0)),
        };
        app.sync_selected_tree_issue();
        app
    }

    pub(super) fn dispatch_command(&mut self, cmd: Command) -> anyhow::Result<()> {
        self.sync_selected_tree_issue_if_diverged();
        self.backend.dispatch(cmd)?;
        self.clamp_selections();
        Ok(())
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
                if worker
                    .in_flight
                    .as_ref()
                    .is_some_and(|(_, generation)| *generation == res.generation)
                {
                    worker.in_flight = None;
                    latest = Some(res);
                }
            }
        }
        let Some(res) = latest else {
            return false;
        };
        let changed = self
            .conflict_cache
            .as_ref()
            .is_none_or(|(id, files, _)| id != &res.issue_id || files != &res.conflicts);
        let issue_id = res.issue_id.clone();
        self.conflict_cache = Some((res.issue_id, res.conflicts, res.tick));
        let menu_updated = self.refresh_open_review_menu_for_issue(&issue_id);
        changed || menu_updated
    }

    pub(super) fn refresh_open_review_menu_for_issue(&mut self, target_issue_id: &IssueId) -> bool {
        let matches_open_menu = matches!(
            &self.review_modal,
            Some(ReviewModal::Menu { issue_id, .. }) if issue_id == target_issue_id
        );
        if !matches_open_menu {
            return false;
        }
        let updated_actions = self.review_menu_actions_for_issue(target_issue_id);
        if let Some(ReviewModal::Menu {
            actions,
            selected_option,
            ..
        }) = &mut self.review_modal
        {
            let changed = *actions != updated_actions;
            *actions = updated_actions;
            if actions.is_empty() {
                *selected_option = 0;
            } else if *selected_option >= actions.len() {
                *selected_option = actions.len() - 1;
            }
            return changed;
        }
        false
    }

    fn drain_diff_results(&mut self) -> bool {
        let mut latest: Option<DiffFetchResult> = None;
        if let Some(worker) = self.diff_worker.as_mut() {
            while let Ok(res) = worker.res_rx.try_recv() {
                if worker
                    .in_flight
                    .as_ref()
                    .is_some_and(|(_, generation)| *generation == res.generation)
                {
                    worker.in_flight = None;
                    latest = Some(res);
                }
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

    fn drain_linear_states_results(&mut self) -> bool {
        let mut latest: Option<LinearStatesFetchResult> = None;
        if let Some(worker) = self.linear_states_worker.as_mut() {
            while let Ok(res) = worker.res_rx.try_recv() {
                if worker
                    .in_flight
                    .as_ref()
                    .is_some_and(|(_, generation)| *generation == res.generation)
                {
                    worker.in_flight = None;
                    latest = Some(res);
                }
            }
        }
        let Some(res) = latest else {
            return false;
        };
        let Some(ActiveModal::LinearStatus(modal)) = self.modal.as_mut() else {
            return false;
        };
        if modal.issue_id != res.issue_id {
            return false;
        }
        modal.loading = false;
        match res.result {
            Ok(loaded) => {
                modal.current_state_id = loaded.current_state_id;
                modal.current_state_name = loaded.current_state_name;
                modal.states = loaded.states;
                modal.error = None;
                modal.select_current();
                modal.scroll.set(0);
            }
            Err(err) => {
                modal.error = Some(err);
            }
        }
        true
    }

    pub fn ensure_models_loaded(&mut self, backend: AgentBackend) {
        let binary = self.agent_binaries.binary_for(backend).to_string();
        self.model_catalogs.ensure_loaded(backend, &binary);
    }

    pub fn refresh_models(&mut self, backend: AgentBackend) {
        let binary = self.agent_binaries.binary_for(backend).to_string();
        self.model_catalogs.refresh(backend, &binary);
    }

    fn drain_model_catalog_results(&mut self) -> bool {
        let updated = self.model_catalogs.drain();
        if updated.is_empty() {
            return false;
        }
        // Re-sync any open Settings model picker or WorkerConfigModal whose backend just loaded.
        if let Some(edit) = self.settings.editing.as_mut()
            && let Some(picker) = edit.picker.as_mut()
            && !picker.filter_dirty
        {
            let catalog = self.model_catalogs.get(picker.backend);
            picker.sync_selection_to_value(&edit.input.value, catalog);
        }
        if let Some(ActiveModal::WorkerConfig(modal)) = self.modal.as_mut()
            && !modal.model_picker.filter_dirty
        {
            let catalog = self.model_catalogs.get(modal.model_picker.backend);
            modal
                .model_picker
                .sync_selection_to_value(&modal.model_input.value, catalog);
        }
        true
    }

    /// Drains completed background daemon polls, conflict probes, diff fetches, and Rex attach
    /// resumes without blocking the UI thread. Returns `true` if a redraw is warranted.
    pub fn drain_async_updates(&mut self) -> bool {
        self.sync_selected_tree_issue_if_diverged();
        let state_changed = self.backend.drain_poll_results();
        let attach_changed = self.drain_attach_resumes();
        let conflict_changed = self.drain_conflict_results();
        let diff_changed = self.drain_diff_results();
        let linear_states_changed = self.drain_linear_states_results();
        let models_changed = self.drain_model_catalog_results();

        if state_changed {
            let text = self.t();
            let new = self
                .notification_tracker
                .observe_in(self.backend.state(), text);
            record_notifications(&mut self.notification_history, &new);
            push_notifications(&mut self.notifications, new);
            self.clamp_selections();
        }

        state_changed
            || attach_changed
            || conflict_changed
            || diff_changed
            || linear_states_changed
            || models_changed
    }

    /// Returns `true` when any background worker has an in-flight request whose completion should
    /// be picked up promptly by the event loop.
    pub fn has_async_work_in_flight(&self) -> bool {
        self.backend.has_poll_in_flight()
            || self.model_catalogs.has_in_flight()
            || self
                .conflict_worker
                .as_ref()
                .is_some_and(|w| w.in_flight.is_some())
            || self
                .diff_worker
                .as_ref()
                .is_some_and(|w| w.in_flight.is_some())
            || self
                .linear_states_worker
                .as_ref()
                .is_some_and(|w| w.in_flight.is_some())
    }

    /// Returns `true` when spinners or transient banners are visible on screen and need periodic redraws.
    pub fn has_active_animation(&self) -> bool {
        if self.backend.is_syncing()
            || self.toast.is_some()
            || !self.notifications.is_empty()
            || matches!(&self.modal, Some(ActiveModal::LinearStatus(m)) if m.loading)
        {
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

        self.sync_selected_tree_issue_if_diverged();
        let state_changed = self.backend.poll_tick();
        let attach_changed = self.drain_attach_resumes();
        let conflict_changed = self.drain_conflict_results();
        let diff_changed = self.drain_diff_results();
        let linear_states_changed = self.drain_linear_states_results();
        let models_changed = self.drain_model_catalog_results();

        if state_changed || self.backend.is_demo() {
            let text = self.t();
            let new = self
                .notification_tracker
                .observe_in(self.backend.state(), text);
            if !new.is_empty() {
                needs_draw = true;
            }
            record_notifications(&mut self.notification_history, &new);
            push_notifications(&mut self.notifications, new);
            self.clamp_selections();
        }

        needs_draw
            || state_changed
            || attach_changed
            || conflict_changed
            || diff_changed
            || linear_states_changed
            || models_changed
            || self.has_active_animation()
    }

    pub fn is_compact(&self) -> bool {
        let w = self.viewport_width.get();
        w > 0 && w < crate::ui::COMPACT_WIDTH
    }

    pub fn reset_detail_scrolls(&mut self) {
        self.diff_scroll = 0;
        self.overview_scroll.set(0);
        self.memo_scroll.set(0);
        self.inbox_detail_scroll.set(0);
        self.logs_scroll_from_bottom.set(0);
    }

    /// True when compact layout is showing a drilled-in detail/sub-pane that can navigate back.
    pub fn in_compact_subpane(&self) -> bool {
        if !self.is_compact() {
            return false;
        }
        match self.view {
            ViewMode::Tree => self.compact_tree_detail,
            ViewMode::Inbox => self.compact_inbox_pane == CompactInboxPane::Detail,
            ViewMode::Usage => self.compact_usage_detail,
            ViewMode::Settings => {
                self.settings.focus == SettingsPaneFocus::Fields && !self.settings.is_editing()
            }
            ViewMode::Timeline => self.compact_timeline_tab == CompactTimelineTab::Detail,
            ViewMode::Board => false,
        }
    }

    /// Navigates back from a drilled-in compact sub-pane to its master list.
    /// Returns `true` if navigation occurred.
    pub fn compact_go_back(&mut self) -> bool {
        if !self.is_compact() {
            return false;
        }
        match self.view {
            ViewMode::Tree if self.compact_tree_detail => {
                self.compact_tree_detail = false;
                true
            }
            ViewMode::Inbox if self.compact_inbox_pane == CompactInboxPane::Detail => {
                self.compact_inbox_pane = CompactInboxPane::List;
                true
            }
            ViewMode::Usage if self.compact_usage_detail => {
                self.compact_usage_detail = false;
                true
            }
            ViewMode::Timeline if self.compact_timeline_tab == CompactTimelineTab::Detail => {
                self.compact_timeline_tab = CompactTimelineTab::Lanes;
                true
            }
            ViewMode::Settings if self.settings.focus == SettingsPaneFocus::Fields => {
                self.settings.focus_sections();
                true
            }
            _ => false,
        }
    }

    pub fn set_view(&mut self, view: ViewMode) {
        self.view = view;
        if view != ViewMode::Tree {
            self.compact_tree_detail = false;
        }
        if view == ViewMode::Inbox && self.compact_inbox_pane == CompactInboxPane::Detail {
            self.compact_inbox_pane = CompactInboxPane::List;
        }
        if view != ViewMode::Usage {
            self.compact_usage_detail = false;
        }
        if view == ViewMode::Settings && self.is_compact() && !self.settings.is_editing() {
            self.settings.focus_sections();
        }
        self.clamp_selections();
    }

    pub fn toggle_detail_meta(&mut self) {
        self.show_detail_meta = !self.show_detail_meta;
    }

    pub fn cycle_view(&mut self) {
        self.view = match self.view {
            ViewMode::Tree => ViewMode::Inbox,
            ViewMode::Inbox => ViewMode::Board,
            ViewMode::Board => ViewMode::Timeline,
            ViewMode::Timeline => ViewMode::Usage,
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
            ViewMode::Timeline => ViewMode::Board,
            ViewMode::Usage => ViewMode::Timeline,
            ViewMode::Settings => ViewMode::Usage,
        };
        self.clamp_selections();
    }
}
