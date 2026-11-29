use super::*;

fn tree_issue_sort_rank(state: &StateSnapshot, issue: &kura_core::Issue) -> u8 {
    let status = state.effective_human_status(issue);
    let parent_state = state.parent_context(&issue.id).map(|ctx| ctx.state);

    if matches!(status, IssueStatus::WaitingHuman | IssueStatus::Failed)
        || state.pending_attention_for_issue(&issue.id).is_some()
        || parent_state == Some(ParentState::WaitingHuman)
    {
        return 0;
    }
    if status == IssueStatus::InReview
        && !issue.review_muted
        && !state.is_awaiting_team_review(issue)
    {
        return 1;
    }
    if status == IssueStatus::InProgress || parent_state == Some(ParentState::Awake) {
        return 2;
    }
    match status {
        IssueStatus::Ready => 3,
        IssueStatus::Backlog => 4,
        IssueStatus::Done | IssueStatus::InReview => 5,
        IssueStatus::Archived => 6,
        IssueStatus::WaitingHuman | IssueStatus::Failed | IssueStatus::InProgress => unreachable!(),
    }
}

impl App {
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

    pub fn toggle_fold_parent_by_id(&mut self, parent_id: IssueId) {
        if self.view != ViewMode::Tree {
            return;
        }
        if !self.collapsed_parents.remove(&parent_id) {
            self.collapsed_parents.insert(parent_id.clone());
            // Keep selection on the collapsed parent row itself
            if let Some(pos) = self
                .tree_rows()
                .iter()
                .position(|r| matches!(r, TreeRow::Parent(id) if id == &parent_id))
            {
                self.tree_idx = pos;
                self.selected_tree_issue_id = Some(parent_id);
                self.synced_tree_idx = pos;
            }
        }
        self.clamp_selections();
    }

    pub fn toggle_fold_selected_parent(&mut self) {
        if self.view != ViewMode::Tree {
            return;
        }
        let Some(parent_id) = self.selected_parent_id() else {
            return;
        };
        self.toggle_fold_parent_by_id(parent_id);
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

    pub fn is_hidden_backlog(&self, issue: &kura_core::Issue) -> bool {
        !self.backlog_visible && issue.status == IssueStatus::Backlog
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

    pub(super) fn on_search_changed(&mut self) {
        self.diff_scroll = 0;
        self.logs_scroll_from_bottom.set(0);
        self.tree_idx = 0;
        self.selected_tree_issue_id = None;
        self.synced_tree_idx = 0;
        self.board_row = 0;
        self.clamp_selections();
    }

    /// True when every whitespace-separated word of the query appears in the issue's key or
    /// title, ignoring case.
    pub(super) fn issue_matches_search(&self, issue: &kura_core::Issue) -> bool {
        let key = issue.key.to_lowercase();
        let title = issue.title.to_lowercase();
        self.search
            .value
            .to_lowercase()
            .split_whitespace()
            .all(|word| key.contains(word) || title.contains(word))
    }

    /// Matches the issue itself or its parent, so searching a parent lists all of its tasks.
    pub(super) fn issue_or_parent_matches_search(&self, issue: &kura_core::Issue) -> bool {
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
        let mut groups: Vec<(u8, &kura_core::Issue, Vec<&kura_core::Issue>)> = Vec::new();
        for parent in state.visible_parent_issues(rf) {
            let parent_hit = !searching || self.issue_matches_search(parent);
            let mut subs: Vec<_> = state
                .visible_sub_issues(&parent.id, rf)
                .into_iter()
                .filter(|sub| !self.is_hidden_backlog(sub))
                .filter(|sub| parent_hit || self.issue_matches_search(sub))
                .collect();
            if (!parent_hit || self.is_hidden_backlog(parent)) && subs.is_empty() {
                continue;
            }
            subs.sort_by_key(|sub| tree_issue_sort_rank(state, sub));
            let parent_rank = subs
                .iter()
                .map(|sub| tree_issue_sort_rank(state, sub))
                .fold(tree_issue_sort_rank(state, parent), u8::min);
            groups.push((parent_rank, parent, subs));
        }
        groups.sort_by_key(|(rank, _, _)| *rank);

        let mut rows = Vec::new();
        for (_, parent, subs) in groups {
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
            let col_idx = match state.effective_human_status(issue) {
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
        if state.inbox_priorities.is_empty() {
            return items;
        }
        let mut keyed: Vec<(u8, u32, usize, InboxItem)> = items
            .into_iter()
            .enumerate()
            .map(|(idx, item)| {
                let rank = match &item {
                    InboxItem::Attention(att_id) => {
                        state.inbox_priority_for_attention(att_id).map(|p| p.rank)
                    }
                    InboxItem::Review(issue_id) => {
                        state.inbox_priority_for_review(issue_id).map(|p| p.rank)
                    }
                };
                match rank {
                    Some(r) => (0, r, idx, item),
                    None => (1, u32::MAX, idx, item),
                }
            })
            .collect();
        keyed.sort_by_key(|(bucket, rank, idx, _)| (*bucket, *rank, *idx));
        keyed.into_iter().map(|(_, _, _, item)| item).collect()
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
            ViewMode::Timeline => self
                .timeline_sessions()
                .get(self.timeline_idx)
                .map(|s| s.issue_id.clone()),
            ViewMode::Settings => None,
        }
    }

    /// All non-archived sessions matching the repo filter, ordered according to `timeline_sort`.
    pub fn all_timeline_sessions(&self) -> Vec<&kura_core::AgentSession> {
        let state = self.state();
        let rf = self.repo_filter.as_ref();
        let mut list: Vec<&kura_core::AgentSession> = state
            .sessions
            .iter()
            .filter(|s| !state.is_issue_id_archived(&s.issue_id))
            .filter(|s| rf.is_none_or(|f| &s.repo_id == f))
            .collect();
        match self.timeline_sort {
            TimelineSortMode::Status => {
                list.sort_by_key(|s| {
                    let rank = match s.status {
                        SessionStatus::Running => 0u8,
                        SessionStatus::WaitingHuman => 1,
                        SessionStatus::Paused => 2,
                        SessionStatus::Queued => 3,
                        SessionStatus::Failed => 4,
                        SessionStatus::Completed => 5,
                    };
                    (rank, std::cmp::Reverse(s.updated_at))
                });
            }
            TimelineSortMode::Progress => {
                list.sort_by_key(|s| {
                    let step = if s.status == SessionStatus::Completed {
                        4usize
                    } else {
                        s.progress.phase.step_index()
                    };
                    (
                        std::cmp::Reverse(step),
                        std::cmp::Reverse(s.progress_pct),
                        std::cmp::Reverse(s.updated_at),
                    )
                });
            }
            TimelineSortMode::Recent => {
                list.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
            }
        }
        list
    }

    /// Sessions shown as swimlanes in the Timeline view, applying the active-only filter when enabled.
    pub fn timeline_sessions(&self) -> Vec<&kura_core::AgentSession> {
        let list = self.all_timeline_sessions();
        if !self.timeline_active_only {
            return list;
        }
        list.into_iter()
            .filter(|s| {
                matches!(
                    s.status,
                    SessionStatus::Running
                        | SessionStatus::WaitingHuman
                        | SessionStatus::Paused
                        | SessionStatus::Queued
                )
            })
            .collect()
    }

    pub fn selected_timeline_session(&self) -> Option<&kura_core::AgentSession> {
        self.timeline_sessions().get(self.timeline_idx).copied()
    }

    pub fn toggle_timeline_active_only(&mut self) {
        self.timeline_active_only = !self.timeline_active_only;
        let t = self.t();
        self.set_toast(if self.timeline_active_only {
            t.toast_timeline_active_only()
        } else {
            t.toast_timeline_all_sessions()
        });
        self.clamp_selections();
    }

    pub fn cycle_timeline_sort_next(&mut self) {
        self.timeline_sort = self.timeline_sort.next();
        self.clamp_selections();
    }

    pub fn cycle_timeline_sort_prev(&mut self) {
        self.timeline_sort = self.timeline_sort.prev();
        self.clamp_selections();
    }

    pub fn open_selected_timeline_issue(&mut self) {
        let Some(sess) = self.selected_timeline_session().cloned() else {
            return;
        };
        if !sess.issue_id.0.is_empty() && self.state().issue_by_id(&sess.issue_id).is_some() {
            self.select_issue_in_tree(&sess.issue_id);
            if self.is_compact() {
                self.compact_tree_detail = true;
            }
        } else if sess.is_external() {
            self.focus_or_attach_external_session(&sess);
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

    pub(crate) fn sync_selected_tree_issue(&mut self) {
        self.selected_tree_issue_id = self
            .tree_rows()
            .get(self.tree_idx)
            .map(|r| r.issue_id().clone());
        self.synced_tree_idx = self.tree_idx;
    }

    pub(crate) fn sync_selected_tree_issue_if_diverged(&mut self) {
        if self.tree_idx != self.synced_tree_idx {
            self.sync_selected_tree_issue();
        }
    }

    pub(crate) fn set_tree_idx(&mut self, idx: usize) {
        self.tree_idx = idx;
        self.sync_selected_tree_issue();
    }

    pub(crate) fn clamp_selections(&mut self) {
        if let Some(rf) = &self.repo_filter
            && self.state().repo_by_id(rf).is_none()
        {
            self.repo_filter = None;
        }

        let rows = self.tree_rows();
        if rows.is_empty() {
            self.tree_idx = 0;
            self.selected_tree_issue_id = None;
            self.synced_tree_idx = 0;
        } else {
            if self.tree_idx == self.synced_tree_idx
                && let Some(selected_id) = &self.selected_tree_issue_id
                && let Some(pos) = rows.iter().position(|r| r.issue_id() == selected_id)
            {
                self.tree_idx = pos;
            } else if self.tree_idx >= rows.len() {
                self.tree_idx = rows.len() - 1;
            }
            self.selected_tree_issue_id = Some(rows[self.tree_idx].issue_id().clone());
            self.synced_tree_idx = self.tree_idx;
        }

        let inbox_len = self.inbox_items().len();
        if inbox_len == 0 {
            self.inbox_idx = 0;
            if self.compact_inbox_pane == CompactInboxPane::Detail {
                self.compact_inbox_pane = CompactInboxPane::List;
            }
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
        let timeline_len = self.timeline_sessions().len();
        if timeline_len == 0 {
            self.timeline_idx = 0;
            if self.compact_timeline_tab == CompactTimelineTab::Detail {
                self.compact_timeline_tab = CompactTimelineTab::Lanes;
            }
        } else if self.timeline_idx >= timeline_len {
            self.timeline_idx = timeline_len - 1;
        }
        self.settings.clamp();
    }

    pub fn move_down(&mut self) {
        if self.is_compact()
            && ((self.view == ViewMode::Tree && self.compact_tree_detail)
                || (self.view == ViewMode::Inbox
                    && self.compact_inbox_pane == CompactInboxPane::Detail))
        {
            self.scroll_diff_down();
            return;
        }
        self.reset_detail_scrolls();
        match self.view {
            ViewMode::Tree => {
                let len = self.tree_rows().len();
                if len > 0 {
                    self.set_tree_idx((self.tree_idx + 1).min(len - 1));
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
            ViewMode::Timeline => {
                let len = self.timeline_sessions().len();
                if len > 0 {
                    self.timeline_idx = (self.timeline_idx + 1).min(len - 1);
                }
            }
            ViewMode::Settings => self.settings.move_down(),
        }
    }

    pub fn move_up(&mut self) {
        if self.is_compact()
            && ((self.view == ViewMode::Tree && self.compact_tree_detail)
                || (self.view == ViewMode::Inbox
                    && self.compact_inbox_pane == CompactInboxPane::Detail))
        {
            self.scroll_diff_up();
            return;
        }
        self.reset_detail_scrolls();
        match self.view {
            ViewMode::Tree => self.set_tree_idx(self.tree_idx.saturating_sub(1)),
            ViewMode::Inbox => self.inbox_idx = self.inbox_idx.saturating_sub(1),
            ViewMode::Board => self.board_row = self.board_row.saturating_sub(1),
            ViewMode::Usage => self.usage_idx = self.usage_idx.saturating_sub(1),
            ViewMode::Timeline => self.timeline_idx = self.timeline_idx.saturating_sub(1),
            ViewMode::Settings => self.settings.move_up(),
        }
    }

    pub fn move_top(&mut self) {
        self.reset_detail_scrolls();
        match self.view {
            ViewMode::Tree => self.set_tree_idx(0),
            ViewMode::Inbox => self.inbox_idx = 0,
            ViewMode::Board => self.board_row = 0,
            ViewMode::Usage => self.usage_idx = 0,
            ViewMode::Timeline => self.timeline_idx = 0,
            ViewMode::Settings => self.settings.move_top(),
        }
    }

    pub fn move_bottom(&mut self) {
        self.reset_detail_scrolls();
        match self.view {
            ViewMode::Tree => {
                let len = self.tree_rows().len();
                if len > 0 {
                    self.set_tree_idx(len - 1);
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
            ViewMode::Timeline => {
                let len = self.timeline_sessions().len();
                if len > 0 {
                    self.timeline_idx = len - 1;
                }
            }
            ViewMode::Settings => self.settings.move_bottom(),
        }
    }

    pub fn move_half_page_down(&mut self) {
        if self.is_compact()
            && ((self.view == ViewMode::Tree && self.compact_tree_detail)
                || (self.view == ViewMode::Inbox
                    && self.compact_inbox_pane == CompactInboxPane::Detail))
        {
            self.scroll_diff_down();
            self.scroll_diff_down();
            return;
        }
        self.reset_detail_scrolls();
        const STEP: usize = 5;
        match self.view {
            ViewMode::Tree => {
                let len = self.tree_rows().len();
                if len > 0 {
                    self.set_tree_idx((self.tree_idx + STEP).min(len - 1));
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
            ViewMode::Timeline => {
                let len = self.timeline_sessions().len();
                if len > 0 {
                    self.timeline_idx = (self.timeline_idx + STEP).min(len - 1);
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
        if self.is_compact()
            && ((self.view == ViewMode::Tree && self.compact_tree_detail)
                || (self.view == ViewMode::Inbox
                    && self.compact_inbox_pane == CompactInboxPane::Detail))
        {
            self.scroll_diff_up();
            self.scroll_diff_up();
            return;
        }
        self.reset_detail_scrolls();
        const STEP: usize = 5;
        match self.view {
            ViewMode::Tree => self.set_tree_idx(self.tree_idx.saturating_sub(STEP)),
            ViewMode::Inbox => self.inbox_idx = self.inbox_idx.saturating_sub(STEP),
            ViewMode::Board => self.board_row = self.board_row.saturating_sub(STEP),
            ViewMode::Usage => self.usage_idx = self.usage_idx.saturating_sub(STEP),
            ViewMode::Timeline => self.timeline_idx = self.timeline_idx.saturating_sub(STEP),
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
            self.set_tree_idx(next_idx);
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
            self.set_tree_idx(prev_idx);
        }
    }

    pub fn move_left(&mut self) {
        match self.view {
            ViewMode::Board => {
                self.board_col = self.board_col.saturating_sub(1);
                self.clamp_selections();
            }
            ViewMode::Tree => {
                if self.is_compact() {
                    if !self.compact_tree_detail {
                        return;
                    }
                    if self.detail_tab == DetailTab::Overview {
                        self.compact_tree_detail = false;
                        return;
                    }
                }
                self.reset_detail_scrolls();
                self.detail_tab = match self.detail_tab {
                    DetailTab::Overview => DetailTab::Diff,
                    DetailTab::Logs => DetailTab::Overview,
                    DetailTab::ParentMemo => DetailTab::Logs,
                    DetailTab::Diff => DetailTab::ParentMemo,
                };
            }
            ViewMode::Inbox if self.is_compact() => {
                self.compact_inbox_pane = match self.compact_inbox_pane {
                    CompactInboxPane::Detail => CompactInboxPane::List,
                    CompactInboxPane::List => CompactInboxPane::Activity,
                    CompactInboxPane::Sessions => CompactInboxPane::List,
                    CompactInboxPane::Activity => CompactInboxPane::Sessions,
                };
            }
            ViewMode::Timeline if self.is_compact() => {
                self.compact_timeline_tab = match self.compact_timeline_tab {
                    CompactTimelineTab::Lanes => CompactTimelineTab::Detail,
                    CompactTimelineTab::Detail => CompactTimelineTab::Lanes,
                };
            }
            ViewMode::Timeline => self.cycle_timeline_sort_prev(),
            ViewMode::Usage if self.is_compact() => {
                self.compact_usage_detail = false;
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
                if self.is_compact() && !self.compact_tree_detail {
                    if self.selected_issue_id().is_some() {
                        self.reset_detail_scrolls();
                        self.compact_tree_detail = true;
                    }
                    return;
                }
                self.reset_detail_scrolls();
                self.detail_tab = match self.detail_tab {
                    DetailTab::Overview => DetailTab::Logs,
                    DetailTab::Logs => DetailTab::ParentMemo,
                    DetailTab::ParentMemo => DetailTab::Diff,
                    DetailTab::Diff => DetailTab::Overview,
                };
            }
            ViewMode::Inbox if self.is_compact() => {
                self.compact_inbox_pane = match self.compact_inbox_pane {
                    CompactInboxPane::List if !self.inbox_items().is_empty() => {
                        self.inbox_detail_scroll.set(0);
                        CompactInboxPane::Detail
                    }
                    CompactInboxPane::List => CompactInboxPane::Sessions,
                    CompactInboxPane::Detail => CompactInboxPane::Sessions,
                    CompactInboxPane::Sessions => CompactInboxPane::Activity,
                    CompactInboxPane::Activity => CompactInboxPane::List,
                };
            }
            ViewMode::Timeline if self.is_compact() => {
                self.compact_timeline_tab = match self.compact_timeline_tab {
                    CompactTimelineTab::Lanes => CompactTimelineTab::Detail,
                    CompactTimelineTab::Detail => CompactTimelineTab::Lanes,
                };
            }
            ViewMode::Timeline => self.cycle_timeline_sort_next(),
            ViewMode::Usage if self.is_compact() => {
                if !self.usage_rows().is_empty() {
                    self.compact_usage_detail = true;
                }
            }
            ViewMode::Settings => {
                if self.settings.focus == SettingsPaneFocus::Sections {
                    self.settings.focus_fields();
                }
            }
            ViewMode::Inbox | ViewMode::Usage => {}
        }
    }

    /// Jump the Tree selection to `issue_id`, expanding its parent if currently folded.
    pub fn select_issue_in_tree(&mut self, issue_id: &IssueId) {
        if let Some(parent_id) = self
            .state()
            .issue_by_id(issue_id)
            .and_then(|i| i.parent_id().cloned())
        {
            self.collapsed_parents.remove(&parent_id);
        }
        if let Some(idx) = self
            .tree_rows()
            .iter()
            .position(|r| r.issue_id() == issue_id)
        {
            if self.tree_idx != idx {
                self.diff_scroll = 0;
                self.logs_scroll_from_bottom.set(0);
            }
            self.set_tree_idx(idx);
            self.view = ViewMode::Tree;
        }
    }
}
