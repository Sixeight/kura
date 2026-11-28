use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Tree,
    Inbox,
    Board,
    Usage,
    Settings,
    Timeline,
}

/// Active sub-pane of the Inbox view when rendered in compact (mobile) layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CompactInboxPane {
    #[default]
    List,
    Detail,
    Sessions,
    Activity,
}

/// Active sub-tab of the Timeline view when rendered in compact (mobile) layout.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CompactTimelineTab {
    #[default]
    Lanes,
    Detail,
}

/// Time window span displayed along the horizontal axis of the Timeline view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TimelineWindow {
    #[default]
    Auto,
    Min15,
    Min30,
    Hour1,
    Hour4,
    Hour24,
}

impl TimelineWindow {
    pub const fn next(self) -> Self {
        match self {
            Self::Auto => Self::Min15,
            Self::Min15 => Self::Min30,
            Self::Min30 => Self::Hour1,
            Self::Hour1 => Self::Hour4,
            Self::Hour4 => Self::Hour24,
            Self::Hour24 => Self::Auto,
        }
    }

    pub const fn prev(self) -> Self {
        match self {
            Self::Auto => Self::Hour24,
            Self::Min15 => Self::Auto,
            Self::Min30 => Self::Min15,
            Self::Hour1 => Self::Min30,
            Self::Hour4 => Self::Hour1,
            Self::Hour24 => Self::Hour4,
        }
    }

    pub const fn fixed_secs(self) -> Option<i64> {
        match self {
            Self::Auto => None,
            Self::Min15 => Some(15 * 60),
            Self::Min30 => Some(30 * 60),
            Self::Hour1 => Some(60 * 60),
            Self::Hour4 => Some(4 * 60 * 60),
            Self::Hour24 => Some(24 * 60 * 60),
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Min15 => "15m",
            Self::Min30 => "30m",
            Self::Hour1 => "1h",
            Self::Hour4 => "4h",
            Self::Hour24 => "24h",
        }
    }
}

/// Tappable action buttons shown in the compact footer bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FooterButton {
    Back,
    Detail,
    Primary,
    Actions,
    Search,
    ClearSearch,
    Sync,
    Help,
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
    pub model_picker: ModelPickerState,
    pub effort_options: Vec<Option<String>>,
    pub effort_idx: usize,
    pub harness_defaults: Vec<HarnessWorkerDefaults>,
}

impl WorkerConfigModal {
    pub fn from_state_with_catalog(
        settings: &WorkerSettingsState,
        catalog: Option<&kura_core::ModelCatalog>,
    ) -> Self {
        let harness_idx = AgentBackend::LIVE_HARNESSES
            .iter()
            .position(|&h| h == settings.harness)
            .unwrap_or(0);
        let mut model_input = TextInput::new();
        model_input.insert_str(&settings.model);
        let model_picker = ModelPickerState::new(settings.harness, &settings.model, catalog);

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
            model_picker,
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

    pub fn select_harness_with_catalog(
        &mut self,
        idx: usize,
        catalog: Option<&kura_core::ModelCatalog>,
    ) {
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
        self.model_picker = ModelPickerState::new(harness, &self.model_input.value, catalog);
    }
}

#[derive(Debug, Clone)]
pub struct LinearStatusModal {
    pub issue_id: IssueId,
    pub issue_key: String,
    pub issue_title: String,
    pub current_state_id: Option<String>,
    pub current_state_name: String,
    pub states: Vec<kura_core::WorkflowState>,
    pub selected: usize,
    pub scroll: Cell<usize>,
    pub loading: bool,
    pub error: Option<String>,
}

impl LinearStatusModal {
    pub fn is_current_state(&self, state: &kura_core::WorkflowState) -> bool {
        if let Some(cur_id) = self.current_state_id.as_deref() {
            state.id == cur_id
        } else {
            !self.current_state_name.is_empty()
                && state.name.eq_ignore_ascii_case(&self.current_state_name)
        }
    }

    pub fn select_current(&mut self) {
        if let Some(pos) = self.states.iter().position(|s| self.is_current_state(s)) {
            self.selected = pos;
        } else {
            self.selected = 0;
        }
    }
}

#[derive(Debug, Clone)]
pub enum ActiveModal {
    Attention(AttentionModal),
    ParentMessage(ParentMessageModal),
    WorkerConfig(WorkerConfigModal),
    Notifications(NotificationsModal),
    Heartbeat(HeartbeatModal),
    ActionMenu(ActionMenuModal),
    LinearStatus(LinearStatusModal),
}

/// Active two-stroke shortcut prefix shown in the which-key popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPrefix {
    Go,
    Review,
    Agent,
    Open,
    Filter,
}

impl KeyPrefix {
    pub const fn key_char(self) -> char {
        match self {
            Self::Go => 'g',
            Self::Review => 'r',
            Self::Agent => 'a',
            Self::Open => 'o',
            Self::Filter => 'f',
        }
    }
}

/// Semantic highlight role for shortcut entries, mapped to terminal colors in UI rendering.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionAccent {
    Default,
    Primary,
    Positive,
    Warning,
    Accent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionCategory {
    Primary,
    Review,
    Agent,
    Open,
    Filter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    // Primary / Attention
    ResolveAttention,
    DismissAttention,
    OpenTimelineInTree,
    ToggleTimelineActive,
    CycleTimelineWindow,
    // Agent & Issue
    StartIssue,
    RefineParent,
    DecomposeParent,
    WakeParent,
    MessageParent,
    TogglePause,
    AttachWorker,
    MoveToTodo,
    ChangeLinearStatus,
    FoldParent,
    // Review
    ViewDiff,
    OpenViewer,
    CreatePr,
    RunAiReview,
    RequestChanges,
    ResolveConflicts,
    ApproveMerge,
    ToggleMuteReview,
    // Open / Tools
    OpenInLinear,
    OpenWorkerConfig,
    OpenHeartbeat,
    OpenNotifications,
    OpenSettings,
    // Filter / Sync
    CycleRepoFilter,
    ToggleBacklog,
    StartSearch,
    ClearFilters,
    CycleUsageSort,
    ToggleUsageArchived,
    SyncLinear,
    // Navigation
    JumpTop,
    TabOverview,
    TabLogs,
    TabParentMemo,
    TabDiff,
}

/// One entry in a which-key prefix popup (also used directly to dispatch the second key).
#[derive(Debug, Clone)]
pub struct WhichKeyEntry {
    pub key: char,
    pub label: String,
    pub detail: Option<String>,
    pub enabled: bool,
    pub accent: ActionAccent,
    pub action: ActionKind,
}

/// One executable item in the `Space` contextual action menu.
#[derive(Debug, Clone)]
pub struct ActionMenuItem {
    pub category: ActionCategory,
    pub kind: ActionKind,
    pub shortcut: &'static str,
    pub label: String,
    pub detail: Option<String>,
    pub accent: ActionAccent,
}

/// Contextual action palette opened with `Space`.
#[derive(Debug, Clone, Default)]
pub struct ActionMenuModal {
    pub selected: usize,
    pub scroll: Cell<usize>,
}

/// Scrollable history of past notifications; `scroll` counts entries skipped from the newest.
#[derive(Debug, Clone, Default)]
pub struct NotificationsModal {
    pub scroll: usize,
}

/// Supervisor heartbeat status, summary, handoff notes, and scrollable run history.
#[derive(Debug, Clone, Default)]
pub struct HeartbeatModal {
    pub scroll: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewMenuAction {
    ViewDiff,
    OpenViewer,
    ResolveConflicts,
    CreatePr,
    RunReview,
    RequestChanges,
    Approve,
}

impl ReviewMenuAction {
    pub const fn shortcut_key(self) -> char {
        match self {
            Self::ViewDiff => 'd',
            Self::OpenViewer => 'v',
            Self::ResolveConflicts => 'M',
            Self::CreatePr => 'P',
            Self::RunReview => 'V',
            Self::RequestChanges => 'C',
            Self::Approve => 'A',
        }
    }
}

#[derive(Debug, Clone)]
pub enum ReviewModal {
    Menu {
        issue_id: IssueId,
        actions: Vec<ReviewMenuAction>,
        selected_option: usize,
    },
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
    /// When true and `kura` is running inside Rex (`REX_BLOCK`), open in a Rex floating pane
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
    pub open_review_menu: bool,
    pub start_parent: bool,
    pub refine_parent: bool,
    pub decompose_parent: bool,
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
    pub run_review: bool,
    pub request_changes: bool,
    pub resolve_conflicts: bool,
    pub approve: bool,
    pub toggle_mute_review: bool,
    pub review_muted: bool,
    pub move_to_todo: bool,
    pub change_linear_status: bool,
    pub has_pr: bool,
    pub has_linear_url: bool,
}
