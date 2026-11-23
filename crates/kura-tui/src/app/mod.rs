mod actions;
mod attach;
mod modals;
mod navigation;
mod review;
mod settings;
mod types;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub use attach::plan_attach;
pub use attach::{AgentBinaries, plan_attach_with_text};
pub use types::{
    ActiveModal, AttentionModal, AvailableActions, DetailTab, ExternalViewerLaunch, HeartbeatModal,
    InboxItem, IssueUsageRow, NotificationsModal, ParentMessageModal, ReviewModal, TextInput,
    TreeRow, UsageSortMode, ViewMode, WorkerConfigField, WorkerConfigModal,
};

use crate::backend::KuraBackend;
use crate::hyperlink::LinkMap;
use crate::i18n::Text;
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
    TokenUsage, UiConfig, WorkerSettingsState, binary_in_path, collect_issue_diff,
    detect_github_remote, detect_merge_conflicts,
};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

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
    pub monitor_idx: usize,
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
    /// Number of wrapped lines scrolled up from the bottom of the Logs tab (0 = auto-tail LIVE).
    pub logs_scroll_from_bottom: Cell<u16>,
    /// Maximum valid `logs_scroll_from_bottom` observed during the most recent render.
    pub logs_max_scroll: Cell<u16>,
    pub cached_diff: Option<IssueDiff>,
    pub diff_error: Option<(IssueId, String)>,
    pub diff_daemon_fallback: bool,
    diff_cache_tick: u64,
    /// Cached live merge-conflict probe for the currently selected reviewable issue.
    conflict_cache: Option<(IssueId, Vec<String>, u64)>,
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
    pub notification_history: Vec<NotificationRecord>,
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
    pub monitor_scroll: Cell<usize>,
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
            monitor_idx: 0,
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
            logs_scroll_from_bottom: Cell::new(0),
            logs_max_scroll: Cell::new(0),
            cached_diff: None,
            diff_error: None,
            diff_daemon_fallback: false,
            diff_cache_tick: 0,
            conflict_cache: None,
            pending_viewer: None,
            pending_config_editor: None,
            settings: SettingsState::new(None, KuraConfig::default()),
            attach_resume_tx,
            attach_resume_rx,
            agent_binaries: AgentBinaries::default(),
            toast: None,
            notifications: Vec::new(),
            notification_history: Vec::new(),
            notification_tracker: NotificationTracker::default(),
            pending_g_ttl: 0,
            should_quit: false,
            hit_map: HitMap::default(),
            link_map: LinkMap::default(),
            tree_scroll: Cell::new(0),
            monitor_scroll: Cell::new(0),
            inbox_scroll: Cell::new(0),
            board_scroll: Cell::new((0, 0)),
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

    fn drain_attach_resumes(&mut self) {
        while let Ok((session_id, label)) = self.attach_resume_rx.try_recv() {
            match self.resume_session_if_paused(&session_id) {
                Ok(true) => self.set_toast(format!("Closed {label} — resumed worker")),
                Ok(false) => {}
                Err(e) => self.set_toast(format!("Failed to resume worker: {e}")),
            }
        }
    }

    pub fn on_tick(&mut self) {
        if self.pending_g_ttl > 0 {
            self.pending_g_ttl -= 1;
        }
        if let Some((_, ttl)) = &mut self.toast {
            if *ttl <= 1 {
                self.toast = None;
            } else {
                *ttl -= 1;
            }
        }
        expire_notifications(&mut self.notifications);
        self.backend.poll_tick();
        self.drain_attach_resumes();
        let text = self.t();
        let new = self
            .notification_tracker
            .observe_in(self.backend.state(), text);
        record_notifications(&mut self.notification_history, &new);
        push_notifications(&mut self.notifications, new);
        self.clamp_selections();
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
            ViewMode::Settings => ViewMode::Monitor,
            ViewMode::Monitor => ViewMode::Tree,
        };
        self.clamp_selections();
    }

    pub fn cycle_view_prev(&mut self) {
        self.view = match self.view {
            ViewMode::Tree => ViewMode::Monitor,
            ViewMode::Inbox => ViewMode::Tree,
            ViewMode::Board => ViewMode::Inbox,
            ViewMode::Usage => ViewMode::Board,
            ViewMode::Settings => ViewMode::Usage,
            ViewMode::Monitor => ViewMode::Settings,
        };
        self.clamp_selections();
    }
}
