use crate::backend::KuraBackend;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kura_core::{
    AttentionId, Command, IssueId, IssueStatus, ParentState, RepoId, SessionStatus, StateSnapshot,
};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Tree,
    Inbox,
    Board,
}

impl ViewMode {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Tree => "Tree",
            Self::Inbox => "Inbox",
            Self::Board => "Board",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    Overview,
    Logs,
    ParentMemo,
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
    pub scroll_offset: u16,
}

impl ParentMessageModal {
    pub fn new(parent_id: IssueId) -> Self {
        Self {
            parent_id,
            input: TextInput::new(),
            scroll_offset: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ActiveModal {
    Attention(AttentionModal),
    ParentMessage(ParentMessageModal),
}

pub struct App {
    pub backend: KuraBackend,
    pub view: ViewMode,
    pub detail_tab: DetailTab,
    pub repo_filter: Option<RepoId>,
    pub tree_idx: usize,
    pub inbox_idx: usize,
    pub board_col: usize,
    pub board_row: usize,
    pub collapsed_parents: HashSet<IssueId>,
    pub show_help: bool,
    pub modal: Option<ActiveModal>,
    pub toast: Option<(String, u8)>,
    pub pending_g_ttl: u8,
    pub should_quit: bool,
}

impl App {
    #[cfg(test)]
    pub fn new(engine: kura_core::KuraEngine) -> Self {
        Self::with_backend(KuraBackend::local(engine))
    }

    pub fn with_backend(backend: KuraBackend) -> Self {
        Self {
            backend,
            view: ViewMode::Tree,
            detail_tab: DetailTab::Overview,
            repo_filter: None,
            tree_idx: 0,
            inbox_idx: 0,
            board_col: 0,
            board_row: 0,
            collapsed_parents: HashSet::new(),
            show_help: false,
            modal: None,
            toast: None,
            pending_g_ttl: 0,
            should_quit: false,
        }
    }

    pub fn state(&self) -> &StateSnapshot {
        self.backend.state()
    }

    pub fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), 16));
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
        self.backend.poll_tick();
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
            ViewMode::Board => ViewMode::Tree,
        };
        self.clamp_selections();
    }

    pub fn cycle_view_prev(&mut self) {
        self.view = match self.view {
            ViewMode::Tree => ViewMode::Board,
            ViewMode::Inbox => ViewMode::Tree,
            ViewMode::Board => ViewMode::Inbox,
        };
        self.clamp_selections();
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
        self.set_toast(format!("Repo filter: {label}"));
        self.clamp_selections();
    }

    pub fn active_repo_filter_label(&self) -> String {
        match &self.repo_filter {
            None => "All Repos".into(),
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

    pub fn sync_linear(&mut self) {
        match self.backend.dispatch(Command::SyncLinear) {
            Ok(()) => {
                if self.backend.is_demo() {
                    self.set_toast("Demo mode: Linear sync skipped");
                } else {
                    self.set_toast("Syncing issues from Linear...");
                }
            }
            Err(e) => self.set_toast(format!("{e}")),
        }
    }

    pub fn tree_rows(&self) -> Vec<TreeRow> {
        let state = self.state();
        let rf = self.repo_filter.as_ref();
        let mut rows = Vec::new();
        for parent in state.parent_issues(rf) {
            rows.push(TreeRow::Parent(parent.id.clone()));
            if !self.collapsed_parents.contains(&parent.id) {
                for sub in state.sub_issues(&parent.id, rf) {
                    rows.push(TreeRow::Sub(sub.id.clone()));
                }
            }
        }
        rows
    }

    pub fn board_columns(&self) -> [Vec<IssueId>; 4] {
        let state = self.state();
        let rf = self.repo_filter.as_ref();
        let mut cols: [Vec<IssueId>; 4] = Default::default();
        for issue in &state.issues {
            if issue.is_parent() {
                continue;
            }
            if let Some(f) = rf
                && &issue.repo_id != f
            {
                continue;
            }
            let col_idx = match issue.status {
                IssueStatus::WaitingHuman | IssueStatus::Failed => 0,
                IssueStatus::Ready | IssueStatus::Backlog => 1,
                IssueStatus::InProgress => 2,
                IssueStatus::Done | IssueStatus::InReview => 3,
            };
            cols[col_idx].push(issue.id.clone());
        }
        cols
    }

    pub fn selected_issue_id(&self) -> Option<IssueId> {
        match self.view {
            ViewMode::Tree => self
                .tree_rows()
                .get(self.tree_idx)
                .map(|r| r.issue_id().clone()),
            ViewMode::Inbox => self
                .state()
                .pending_attentions(self.repo_filter.as_ref())
                .get(self.inbox_idx)
                .map(|a| a.issue_id.clone()),
            ViewMode::Board => {
                let cols = self.board_columns();
                cols.get(self.board_col)
                    .and_then(|c| c.get(self.board_row))
                    .cloned()
            }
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

    fn clamp_selections(&mut self) {
        let tree_len = self.tree_rows().len();
        if tree_len == 0 {
            self.tree_idx = 0;
        } else if self.tree_idx >= tree_len {
            self.tree_idx = tree_len - 1;
        }

        let inbox_len = self
            .state()
            .pending_attentions(self.repo_filter.as_ref())
            .len();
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
    }

    pub fn move_down(&mut self) {
        match self.view {
            ViewMode::Tree => {
                let len = self.tree_rows().len();
                if len > 0 {
                    self.tree_idx = (self.tree_idx + 1).min(len - 1);
                }
            }
            ViewMode::Inbox => {
                let len = self
                    .state()
                    .pending_attentions(self.repo_filter.as_ref())
                    .len();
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
        }
    }

    pub fn move_up(&mut self) {
        match self.view {
            ViewMode::Tree => self.tree_idx = self.tree_idx.saturating_sub(1),
            ViewMode::Inbox => self.inbox_idx = self.inbox_idx.saturating_sub(1),
            ViewMode::Board => self.board_row = self.board_row.saturating_sub(1),
        }
    }

    pub fn move_top(&mut self) {
        match self.view {
            ViewMode::Tree => self.tree_idx = 0,
            ViewMode::Inbox => self.inbox_idx = 0,
            ViewMode::Board => self.board_row = 0,
        }
    }

    pub fn move_bottom(&mut self) {
        match self.view {
            ViewMode::Tree => {
                let len = self.tree_rows().len();
                if len > 0 {
                    self.tree_idx = len - 1;
                }
            }
            ViewMode::Inbox => {
                let len = self
                    .state()
                    .pending_attentions(self.repo_filter.as_ref())
                    .len();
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
        }
    }

    pub fn move_half_page_down(&mut self) {
        const STEP: usize = 5;
        match self.view {
            ViewMode::Tree => {
                let len = self.tree_rows().len();
                if len > 0 {
                    self.tree_idx = (self.tree_idx + STEP).min(len - 1);
                }
            }
            ViewMode::Inbox => {
                let len = self
                    .state()
                    .pending_attentions(self.repo_filter.as_ref())
                    .len();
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
        }
    }

    pub fn move_half_page_up(&mut self) {
        const STEP: usize = 5;
        match self.view {
            ViewMode::Tree => self.tree_idx = self.tree_idx.saturating_sub(STEP),
            ViewMode::Inbox => self.inbox_idx = self.inbox_idx.saturating_sub(STEP),
            ViewMode::Board => self.board_row = self.board_row.saturating_sub(STEP),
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
                self.detail_tab = match self.detail_tab {
                    DetailTab::Overview => DetailTab::ParentMemo,
                    DetailTab::Logs => DetailTab::Overview,
                    DetailTab::ParentMemo => DetailTab::Logs,
                };
            }
            ViewMode::Inbox => {}
        }
    }

    pub fn move_right(&mut self) {
        match self.view {
            ViewMode::Board => {
                self.board_col = (self.board_col + 1).min(3);
                self.clamp_selections();
            }
            ViewMode::Tree => {
                self.detail_tab = match self.detail_tab {
                    DetailTab::Overview => DetailTab::Logs,
                    DetailTab::Logs => DetailTab::ParentMemo,
                    DetailTab::ParentMemo => DetailTab::Overview,
                };
            }
            ViewMode::Inbox => {}
        }
    }

    pub fn start_selected_parent(&mut self) {
        let Some(parent_id) = self.selected_parent_id() else {
            self.set_toast("Select a parent issue to start");
            return;
        };
        let status = self.state().issue_by_id(&parent_id).map(|i| i.status);
        let parent_state = self.state().parent_context(&parent_id).map(|c| c.state);
        let can_start = matches!(status, Some(IssueStatus::Ready | IssueStatus::Backlog))
            || matches!(parent_state, Some(kura_core::ParentState::Idle) | None);
        if !can_start {
            self.set_toast("Parent issue already started (press [w] to wake parent)");
            return;
        }
        match self
            .backend
            .dispatch(Command::StartParentIssue { issue_id: parent_id })
        {
            Ok(()) => self.set_toast("Parent agent woken (one-shot) — dispatching sub-issues soon"),
            Err(e) => self.set_toast(format!("Error: {e}")),
        }
    }

    pub fn wake_selected_parent(&mut self) {
        let Some(parent_id) = self.selected_parent_id() else {
            return;
        };
        let res = self.backend.dispatch(Command::WakeParent {
            issue_id: parent_id,
            reason: "Manual wake requested by operator".into(),
        });
        match res {
            Ok(()) => self.set_toast("Parent agent woken (one-shot) — will sleep after evaluation"),
            Err(e) => self.set_toast(format!("Error: {e}")),
        }
    }

    pub fn toggle_pause_selected_session(&mut self) {
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let sess_info = self
            .state()
            .latest_session_for_issue(&issue_id)
            .map(|s| (s.id.clone(), s.status));
        let Some((session_id, status)) = sess_info else {
            self.set_toast("No active session for the selected issue");
            return;
        };
        if !matches!(status, SessionStatus::Running | SessionStatus::Paused) {
            self.set_toast("Only Running or Paused sessions can be toggled");
            return;
        }
        if let Err(e) = self
            .backend
            .dispatch(Command::TogglePauseSession { session_id })
        {
            self.set_toast(format!("Error: {e}"));
        }
    }

    pub fn open_attention_for_selection(&mut self) {
        let pending_id = match self.view {
            ViewMode::Inbox => self
                .state()
                .pending_attentions(self.repo_filter.as_ref())
                .get(self.inbox_idx)
                .map(|a| a.id.clone()),
            ViewMode::Tree | ViewMode::Board => {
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

        // If on a Ready/Backlog/Idle parent in Tree view and user pressed Enter, start it!
        if self.view == ViewMode::Tree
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

        // Otherwise if there are any pending attentions, prompt user to check Inbox
        if !self
            .state()
            .pending_attentions(self.repo_filter.as_ref())
            .is_empty()
        {
            self.set_toast("No pending decision on this issue (press [2] for Inbox)");
        } else {
            self.set_toast("No pending human decisions");
        }
    }

    pub fn open_parent_message_modal(&mut self) {
        let Some(parent_id) = self.selected_parent_id() else {
            self.set_toast("Select an issue to message its parent agent");
            return;
        };
        self.modal = Some(ActiveModal::ParentMessage(ParentMessageModal::new(
            parent_id,
        )));
    }

    pub fn handle_modal_key(&mut self, key: KeyEvent) {
        match self.modal {
            Some(ActiveModal::Attention(_)) => self.handle_attention_modal_key(key),
            Some(ActiveModal::ParentMessage(_)) => self.handle_parent_message_modal_key(key),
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
                        match self.backend.dispatch(Command::ResolveAttention {
                            attention_id,
                            answer,
                        }) {
                            Ok(()) => self.set_toast("Decision sent — agent resumed"),
                            Err(e) => self.set_toast(format!("Error: {e}")),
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
            KeyCode::Char(c) if c.is_ascii_digit() && c != '0' => {
                let idx = (c as usize) - ('1' as usize);
                if let Some(ans) = options.get(idx).cloned() {
                    let attention_id = modal.attention_id.clone();
                    self.modal = None;
                    match self.backend.dispatch(Command::ResolveAttention {
                        attention_id,
                        answer: ans,
                    }) {
                        Ok(()) => self.set_toast("Decision sent — agent resumed"),
                        Err(e) => self.set_toast(format!("Error: {e}")),
                    }
                }
            }
            KeyCode::Enter => {
                if let Some(ans) = options.get(modal.selected_option).cloned() {
                    let attention_id = modal.attention_id.clone();
                    self.modal = None;
                    match self.backend.dispatch(Command::ResolveAttention {
                        attention_id,
                        answer: ans,
                    }) {
                        Ok(()) => self.set_toast("Decision sent — agent resumed"),
                        Err(e) => self.set_toast(format!("Error: {e}")),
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

                match self.backend.dispatch(Command::SendParentMessage {
                    issue_id: parent_id,
                    message,
                }) {
                    Ok(()) => {
                        if let Some(ActiveModal::ParentMessage(m)) = &mut self.modal {
                            m.input.clear();
                            m.scroll_offset = 0;
                        }
                        if was_awake && !self.backend.is_demo() {
                            self.set_toast(format!(
                                "Queued message for {parent_key} (parent is currently awake)"
                            ));
                        } else {
                            self.set_toast(format!(
                                "Message sent to {parent_key} — parent agent woken"
                            ));
                        }
                    }
                    Err(e) => self.set_toast(format!("Error: {e}")),
                }
            }
            KeyCode::Up => modal.scroll_offset = modal.scroll_offset.saturating_add(1),
            KeyCode::Down => modal.scroll_offset = modal.scroll_offset.saturating_sub(1),
            KeyCode::PageUp => modal.scroll_offset = modal.scroll_offset.saturating_add(5),
            KeyCode::PageDown => modal.scroll_offset = modal.scroll_offset.saturating_sub(5),
            _ => {}
        }
    }
}
