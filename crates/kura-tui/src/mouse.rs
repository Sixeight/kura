use crate::app::{
    ActionKind, ActiveModal, App, CompactInboxPane, CompactTimelineTab, DetailTab, FooterButton,
    ViewMode,
};
use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use std::cell::RefCell;

const WHEEL_LINES: u16 = 3;

/// What a screen region does when clicked or scrolled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseTarget {
    View(ViewMode),
    HeaderRepoFilter,
    HeaderInboxJump,
    DetailTab(DetailTab),
    TreeList,
    TreeRow(usize),
    TreeFold(usize),
    CompactTreeBack,
    TimelineList,
    TimelineLane(usize),
    TimelineToggleActive,
    TimelineCycleSort,
    CompactTimelineTab(CompactTimelineTab),
    DetailPane,
    InboxList,
    InboxCard(usize),
    InboxDetailPane,
    CompactInboxBack,
    BoardColumn(usize),
    BoardColumnTab(usize),
    BoardCard { col: usize, row: usize },
    UsageList,
    UsageRow(usize),
    CompactUsageBack,
    SettingsSection(usize),
    SettingsField(usize),
    SettingsFieldList,
    CompactSettingsBack,
    FooterAction(FooterButton),
    QuickAction(ActionKind),
    // Modal / overlay targets (active only while an overlay is open)
    ModalBackdrop,
    ModalSurface,
    ModalClose,
    HelpSearch,
    HelpClearSearch,
    ActionMenuItem(usize),
    AttentionOption(usize),
    AttentionCustomReply,
    AttentionDismiss,
    ReviewModalOption(usize),
    LinearStatusOption(usize),
    WhichKeyOption(char),
    HeartbeatRun,
    HeartbeatToggle,
    WorkerConfigHarness(usize),
    WorkerConfigEffort(usize),
    WorkerConfigApply,
    WorkerConfigReset,
}

impl MouseTarget {
    fn is_modal_clickable(self) -> bool {
        matches!(
            self,
            Self::ModalBackdrop
                | Self::ModalSurface
                | Self::ModalClose
                | Self::HelpSearch
                | Self::HelpClearSearch
                | Self::ActionMenuItem(_)
                | Self::AttentionOption(_)
                | Self::AttentionCustomReply
                | Self::AttentionDismiss
                | Self::ReviewModalOption(_)
                | Self::LinearStatusOption(_)
                | Self::WhichKeyOption(_)
                | Self::HeartbeatRun
                | Self::HeartbeatToggle
                | Self::WorkerConfigHarness(_)
                | Self::WorkerConfigEffort(_)
                | Self::WorkerConfigApply
                | Self::WorkerConfigReset
        )
    }

    fn is_clickable(self) -> bool {
        !self.is_modal_clickable()
            && !matches!(
                self,
                Self::TreeList
                    | Self::TimelineList
                    | Self::DetailPane
                    | Self::InboxList
                    | Self::InboxDetailPane
                    | Self::BoardColumn(_)
                    | Self::UsageList
                    | Self::SettingsFieldList
            )
    }

    fn is_scrollable(self) -> bool {
        matches!(
            self,
            Self::TreeList
                | Self::TimelineList
                | Self::DetailPane
                | Self::InboxList
                | Self::InboxDetailPane
                | Self::BoardColumn(_)
                | Self::UsageList
                | Self::SettingsFieldList
        )
    }
}

/// Screen regions recorded during the last render, so mouse events map to what was drawn.
#[derive(Debug, Default)]
pub struct HitMap {
    regions: RefCell<Vec<(Rect, MouseTarget)>>,
}

impl HitMap {
    pub fn clear(&self) {
        self.regions.borrow_mut().clear();
    }

    pub fn push(&self, area: Rect, target: MouseTarget) {
        self.regions.borrow_mut().push((area, target));
    }

    #[cfg(test)]
    pub fn rect_for(&self, target: MouseTarget) -> Option<Rect> {
        self.regions
            .borrow()
            .iter()
            .find(|(_, t)| *t == target)
            .map(|(r, _)| *r)
    }

    /// Innermost (most recently drawn) target at the position that satisfies `accept`.
    fn find(&self, column: u16, row: u16, accept: fn(MouseTarget) -> bool) -> Option<MouseTarget> {
        let pos = Position::new(column, row);
        self.regions
            .borrow()
            .iter()
            .rev()
            .find(|(area, target)| area.contains(pos) && accept(*target))
            .map(|(_, target)| *target)
    }
}

impl App {
    pub fn handle_mouse(&mut self, event: MouseEvent) {
        // Fallback for terminals that forward Ctrl/Cmd+Click instead of intercepting OSC 8.
        if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
            && event
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER)
            && let Some(span) = self.link_map.find(event.column, event.row)
        {
            self.pending_prefix = None;
            self.open_url_in_browser(&span.url, span.url.clone());
            return;
        }

        if self.search_editing {
            if matches!(event.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(MouseTarget::FooterAction(FooterButton::ClearSearch)) =
                    self.hit_map
                        .find(event.column, event.row, MouseTarget::is_clickable)
            {
                self.clear_search();
            }
            return;
        }
        if self.settings.is_editing() {
            return;
        }

        if self.show_help
            || self.modal.is_some()
            || self.review_modal.is_some()
            || self.pending_prefix.is_some()
        {
            self.handle_overlay_mouse(event);
            return;
        }

        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(target) =
                    self.hit_map
                        .find(event.column, event.row, MouseTarget::is_clickable)
                {
                    self.pending_prefix = None;
                    self.click(target);
                }
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = event.kind == MouseEventKind::ScrollDown;
                if let Some(target) =
                    self.hit_map
                        .find(event.column, event.row, MouseTarget::is_scrollable)
                {
                    self.pending_prefix = None;
                    self.scroll(target, down);
                }
            }
            _ => {}
        }
    }

    fn handle_overlay_mouse(&mut self, event: MouseEvent) {
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let Some(target) = self.hit_map.find(
                    event.column,
                    event.row,
                    MouseTarget::is_modal_clickable,
                ) else {
                    return;
                };
                match target {
                    MouseTarget::ModalBackdrop | MouseTarget::ModalClose => {
                        self.close_active_overlay();
                    }
                    MouseTarget::ModalSurface => {
                        if self.show_help && self.help_search_editing {
                            self.help_search_editing = false;
                        }
                    }
                    MouseTarget::HelpSearch => {
                        if self.show_help {
                            self.start_help_search();
                        }
                    }
                    MouseTarget::HelpClearSearch => {
                        if self.show_help {
                            self.clear_help_search();
                        }
                    }
                    MouseTarget::ActionMenuItem(idx) => {
                        self.execute_action_menu_item(idx);
                    }
                    MouseTarget::AttentionOption(idx) => {
                        self.select_attention_option(idx);
                    }
                    MouseTarget::AttentionCustomReply => {
                        self.enter_attention_custom_reply();
                    }
                    MouseTarget::AttentionDismiss => {
                        self.dismiss_active_attention();
                    }
                    MouseTarget::ReviewModalOption(idx) => {
                        self.select_review_modal_option(idx);
                    }
                    MouseTarget::LinearStatusOption(idx) => {
                        self.select_linear_status_option(idx);
                    }
                    MouseTarget::WhichKeyOption(ch) => {
                        if let Some(prefix) = self.pending_prefix.take() {
                            let entries = self.which_key_entries(prefix);
                            if let Some(entry) = entries.into_iter().find(|e| e.key == ch) {
                                self.execute_action(entry.action);
                            }
                        }
                    }
                    MouseTarget::HeartbeatRun => self.trigger_heartbeat(),
                    MouseTarget::HeartbeatToggle => self.toggle_heartbeat_enabled(),
                    MouseTarget::WorkerConfigHarness(idx) => {
                        self.select_worker_config_harness(idx);
                    }
                    MouseTarget::WorkerConfigEffort(idx) => {
                        self.select_worker_config_effort(idx);
                    }
                    MouseTarget::WorkerConfigApply => self.apply_worker_config_modal(),
                    MouseTarget::WorkerConfigReset => self.reset_worker_config_modal(),
                    _ => {}
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let down = event.kind == MouseEventKind::ScrollDown;
                if self.show_help {
                    if down {
                        self.help_scroll = self.help_scroll.saturating_add(usize::from(WHEEL_LINES));
                    } else {
                        self.help_scroll = self.help_scroll.saturating_sub(usize::from(WHEEL_LINES));
                    }
                } else if let Some(modal) = &mut self.modal {
                    match modal {
                        ActiveModal::ParentMessage(m) => {
                            if down {
                                m.scroll_down(WHEEL_LINES);
                            } else {
                                m.scroll_up(WHEEL_LINES);
                            }
                        }
                        ActiveModal::Notifications(m) => {
                            let last = self.notification_history.len().saturating_sub(1);
                            if down {
                                m.scroll = (m.scroll + usize::from(WHEEL_LINES)).min(last);
                            } else {
                                m.scroll = m.scroll.saturating_sub(usize::from(WHEEL_LINES));
                            }
                        }
                        ActiveModal::Heartbeat(m) => {
                            let last = self
                                .backend
                                .state()
                                .heartbeat
                                .recent_reports
                                .len()
                                .saturating_sub(1);
                            if down {
                                m.scroll = (m.scroll + usize::from(WHEEL_LINES)).min(last);
                            } else {
                                m.scroll = m.scroll.saturating_sub(usize::from(WHEEL_LINES));
                            }
                        }
                        ActiveModal::ActionMenu(_) => {
                            let len = self.action_menu_items().len();
                            if let Some(ActiveModal::ActionMenu(m)) = &mut self.modal
                                && len > 0
                            {
                                if down {
                                    m.selected = (m.selected + 1).min(len - 1);
                                } else {
                                    m.selected = m.selected.saturating_sub(1);
                                }
                            }
                        }
                        ActiveModal::LinearStatus(m) => {
                            let len = m.states.len();
                            if !m.loading && len > 0 {
                                if down {
                                    m.selected = (m.selected + 1).min(len - 1);
                                } else {
                                    m.selected = m.selected.saturating_sub(1);
                                }
                            }
                        }
                        ActiveModal::Attention(_) => {
                            let max = self.modal_max_scroll.get();
                            if down {
                                let next = self.modal_scroll.get().saturating_add(WHEEL_LINES);
                                self.modal_scroll
                                    .set(if max > 0 { next.min(max) } else { next });
                            } else {
                                self.modal_scroll
                                    .set(self.modal_scroll.get().saturating_sub(WHEEL_LINES));
                            }
                        }
                        ActiveModal::WorkerConfig(_) => {}
                    }
                } else if self.review_modal.is_some() {
                    let max = self.modal_max_scroll.get();
                    if down {
                        let next = self.modal_scroll.get().saturating_add(WHEEL_LINES);
                        self.modal_scroll
                            .set(if max > 0 { next.min(max) } else { next });
                    } else {
                        self.modal_scroll
                            .set(self.modal_scroll.get().saturating_sub(WHEEL_LINES));
                    }
                }
            }
            _ => {}
        }
    }

    fn click(&mut self, target: MouseTarget) {
        match target {
            MouseTarget::View(view) => self.set_view(view),
            MouseTarget::HeaderRepoFilter => self.cycle_repo_filter(),
            MouseTarget::HeaderInboxJump => {
                self.set_view(ViewMode::Inbox);
                self.compact_inbox_pane = CompactInboxPane::List;
            }
            MouseTarget::DetailTab(tab) => {
                self.reset_detail_scrolls();
                self.detail_tab = tab;
            }
            MouseTarget::TreeFold(idx) => {
                let rows = self.tree_rows();
                if let Some(row) = rows.get(idx) {
                    let id = row.issue_id().clone();
                    self.set_tree_idx(idx);
                    self.toggle_fold_parent_by_id(id);
                }
            }
            MouseTarget::TreeRow(idx) => {
                if self.tree_idx != idx {
                    self.reset_detail_scrolls();
                    self.set_tree_idx(idx);
                }
                if self.is_compact() {
                    self.compact_tree_detail = true;
                }
            }
            MouseTarget::CompactTreeBack => {
                self.compact_tree_detail = false;
            }
            MouseTarget::TimelineLane(idx) => {
                if self.timeline_idx == idx {
                    if self.is_compact() {
                        self.compact_timeline_tab = CompactTimelineTab::Detail;
                    } else {
                        self.open_selected_timeline_issue();
                    }
                } else {
                    self.timeline_idx = idx;
                }
            }
            MouseTarget::TimelineToggleActive => {
                self.toggle_timeline_active_only();
            }
            MouseTarget::TimelineCycleSort => {
                self.cycle_timeline_sort_next();
            }
            MouseTarget::CompactTimelineTab(tab) => {
                self.compact_timeline_tab = tab;
            }
            MouseTarget::InboxCard(idx) => {
                if self.inbox_idx != idx {
                    self.inbox_detail_scroll.set(0);
                    self.inbox_idx = idx;
                }
                if self.is_compact() {
                    self.compact_inbox_pane = CompactInboxPane::Detail;
                }
            }
            MouseTarget::CompactInboxBack => {
                self.compact_inbox_pane = CompactInboxPane::List;
            }
            MouseTarget::BoardColumnTab(col) => {
                self.board_col = col.min(3);
            }
            MouseTarget::BoardCard { col, row } => {
                let already_selected = self.board_col == col && self.board_row == row;
                self.board_col = col;
                self.board_row = row;
                self.clamp_selections();
                if self.is_compact() && already_selected {
                    let actions = self.available_actions();
                    if actions.resolve_attention || actions.open_review_menu {
                        self.open_attention_for_selection();
                    } else {
                        self.open_action_menu();
                    }
                }
            }
            MouseTarget::UsageRow(idx) => {
                self.usage_idx = idx;
                if self.is_compact() {
                    self.compact_usage_detail = true;
                }
            }
            MouseTarget::CompactUsageBack => {
                self.compact_usage_detail = false;
            }
            MouseTarget::SettingsSection(idx) => {
                self.settings.select_section(idx);
                if self.is_compact() {
                    self.settings.focus_fields();
                } else {
                    self.settings.focus_sections();
                }
            }
            MouseTarget::SettingsField(idx) => {
                let already_selected = self.settings.focus
                    == crate::settings::SettingsPaneFocus::Fields
                    && self.settings.field_idx == idx;
                self.settings.focus_fields();
                self.settings.field_idx = idx;
                self.settings.clamp();
                if self.is_compact() && already_selected {
                    self.activate_settings_selected();
                }
            }
            MouseTarget::CompactSettingsBack => {
                self.settings.focus_sections();
            }
            MouseTarget::FooterAction(btn) => match btn {
                FooterButton::Back => {
                    self.compact_go_back();
                }
                FooterButton::Detail => match self.view {
                    ViewMode::Tree if self.selected_issue_id().is_some() => {
                        self.reset_detail_scrolls();
                        self.compact_tree_detail = true;
                    }
                    ViewMode::Inbox if !self.inbox_items().is_empty() => {
                        self.inbox_detail_scroll.set(0);
                        self.compact_inbox_pane = CompactInboxPane::Detail;
                    }
                    ViewMode::Usage if !self.usage_rows().is_empty() => {
                        self.compact_usage_detail = true;
                    }
                    ViewMode::Timeline => self.open_selected_timeline_issue(),
                    _ => {}
                },
                FooterButton::Primary => match self.view {
                    ViewMode::Settings => self.activate_settings_selected(),
                    ViewMode::Timeline => self.open_selected_timeline_issue(),
                    _ => self.open_attention_for_selection(),
                },
                FooterButton::Actions => {
                    if self.view == ViewMode::Settings {
                        self.save_settings();
                    } else {
                        self.open_action_menu();
                    }
                }
                FooterButton::Search => {
                    if matches!(self.view, ViewMode::Tree | ViewMode::Board) {
                        self.start_search();
                    }
                }
                FooterButton::ClearSearch => self.clear_search(),
                FooterButton::Sync => self.sync_linear(),
                FooterButton::Help => {
                    self.open_help();
                }
            },
            MouseTarget::QuickAction(action) => self.execute_action(action),
            _ => {}
        }
        self.clamp_selections();
    }

    fn scroll(&mut self, target: MouseTarget, down: bool) {
        match target {
            MouseTarget::DetailPane | MouseTarget::InboxDetailPane => {
                if down {
                    self.scroll_diff_down();
                } else {
                    self.scroll_diff_up();
                }
            }
            MouseTarget::BoardColumn(col) => {
                if self.board_col != col {
                    self.board_col = col;
                    self.clamp_selections();
                }
                self.move_selection(down);
            }
            MouseTarget::SettingsFieldList => {
                self.settings.focus_fields();
                self.move_selection(down);
            }
            MouseTarget::TreeList
            | MouseTarget::TimelineList
            | MouseTarget::InboxList
            | MouseTarget::UsageList => self.move_selection(down),
            _ => {}
        }
    }

    fn move_selection(&mut self, down: bool) {
        if down {
            self.move_down();
        } else {
            self.move_up();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::TreeRow;
    use crate::ui::render;
    use crossterm::event::KeyModifiers;
    use kura_core::KuraEngine;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn draw(terminal: &mut Terminal<TestBackend>, app: &App) {
        terminal.draw(|f| render(f, app)).unwrap();
    }

    /// Top-left cell of the first match of an ASCII `needle` whose x lies in `xs`.
    fn find_text(
        terminal: &Terminal<TestBackend>,
        needle: &str,
        xs: std::ops::Range<u16>,
    ) -> Option<(u16, u16)> {
        let buf = terminal.backend().buffer();
        let chars: Vec<char> = needle.chars().collect();
        for y in 0..buf.area.height {
            for x in xs.clone() {
                if x as usize + chars.len() > buf.area.width as usize {
                    break;
                }
                let hit = chars
                    .iter()
                    .enumerate()
                    .all(|(i, c)| buf[(x + i as u16, y)].symbol() == c.to_string());
                if hit {
                    return Some((x, y));
                }
            }
        }
        None
    }

    fn mouse(kind: MouseEventKind, (column, row): (u16, u16)) -> MouseEvent {
        MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn click(app: &mut App, pos: (u16, u16)) {
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), pos));
    }

    fn tree_key(app: &App, idx: usize) -> String {
        let rows = app.tree_rows();
        let id = rows[idx].issue_id();
        format!("{} ", app.state().issue_by_id(id).unwrap().key)
    }

    fn sub_row_idx(app: &App, nth: usize) -> usize {
        app.tree_rows()
            .iter()
            .enumerate()
            .filter(|(_, r)| matches!(r, TreeRow::Sub(_)))
            .nth(nth)
            .map(|(i, _)| i)
            .expect("demo data has sub issues")
    }

    #[test]
    fn click_on_tree_row_selects_it() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        draw(&mut terminal, &app);

        let target = sub_row_idx(&app, 1);
        let pos = find_text(&terminal, &tree_key(&app, target), 0..70).expect("row is drawn");
        click(&mut app, pos);

        assert_eq!(app.tree_idx, target);
    }

    #[test]
    fn click_on_view_name_switches_view() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        draw(&mut terminal, &app);

        let pos = find_text(&terminal, "3 Board", 0..140).expect("header is drawn");
        click(&mut app, pos);
        assert_eq!(app.view, ViewMode::Board);

        draw(&mut terminal, &app);
        let pos = find_text(&terminal, "2 Inbox", 0..140).expect("header is drawn");
        click(&mut app, (pos.0 + 3, pos.1));
        assert_eq!(app.view, ViewMode::Inbox);
    }

    #[test]
    fn click_on_detail_tab_switches_tab() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        draw(&mut terminal, &app);

        let pos = find_text(&terminal, "Diff", 60..140).expect("tab title is drawn");
        click(&mut app, pos);
        assert_eq!(app.detail_tab, DetailTab::Diff);

        draw(&mut terminal, &app);
        let pos = find_text(&terminal, "Logs", 60..140).expect("tab title is drawn");
        click(&mut app, (pos.0 + 2, pos.1));
        assert_eq!(app.detail_tab, DetailTab::Logs);
    }

    #[test]
    fn wheel_over_tree_moves_selection() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        draw(&mut terminal, &app);
        let pos = find_text(&terminal, &tree_key(&app, 0), 0..70).unwrap();

        app.handle_mouse(mouse(MouseEventKind::ScrollDown, pos));
        app.handle_mouse(mouse(MouseEventKind::ScrollDown, pos));
        assert_eq!(app.tree_idx, 2);

        app.handle_mouse(mouse(MouseEventKind::ScrollUp, pos));
        assert_eq!(app.tree_idx, 1);
    }

    #[test]
    fn wheel_over_diff_tab_scrolls_diff() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.detail_tab = DetailTab::Diff;
        draw(&mut terminal, &app);
        let pos = find_text(&terminal, "Diff", 60..140).unwrap();
        let inside_pane = (pos.0, pos.1 + 5);

        app.handle_mouse(mouse(MouseEventKind::ScrollDown, inside_pane));
        assert_eq!(app.diff_scroll, 4);
        assert_eq!(
            app.tree_idx, 0,
            "wheel over the detail pane leaves the tree alone"
        );
    }

    #[test]
    fn click_on_board_card_selects_column_and_row() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(ViewMode::Board);
        draw(&mut terminal, &app);

        let cols = app.board_columns();
        let (col, row) = (0..4)
            .rev()
            .find_map(|c| (cols[c].len() > 1).then_some((c, 1)))
            .expect("demo data has a column with two cards");
        let key = app
            .state()
            .issue_by_id(&cols[col][row])
            .unwrap()
            .key
            .clone();
        let col_x = 2 + (136 / 4) * col as u16;
        let pos = find_text(&terminal, &key, col_x..140).expect("card is drawn");
        click(&mut app, pos);

        assert_eq!((app.board_col, app.board_row), (col, row));
    }

    #[test]
    fn click_on_inbox_card_selects_it() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(ViewMode::Inbox);
        draw(&mut terminal, &app);

        let pending = app.state().pending_attentions(None);
        assert!(pending.len() > 1, "demo data has two pending attentions");
        let key = app
            .state()
            .issue_by_id(&pending[1].issue_id)
            .unwrap()
            .key
            .clone();
        let pos = find_text(&terminal, &format!("{key}  "), 0..70).expect("card is drawn");
        click(&mut app, pos);

        assert_eq!(app.inbox_idx, 1);
    }

    #[test]
    fn click_is_ignored_while_modal_is_open() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        draw(&mut terminal, &app);
        let target = sub_row_idx(&app, 1);
        let pos = find_text(&terminal, &tree_key(&app, target), 0..70).unwrap();

        app.show_help = true;
        click(&mut app, pos);
        assert_eq!(app.tree_idx, 0);
    }

    #[test]
    fn mouse_motion_changes_nothing() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        draw(&mut terminal, &app);
        let pos = find_text(&terminal, "3 Board", 0..140).unwrap();

        app.handle_mouse(mouse(MouseEventKind::Moved, pos));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), pos));
        assert_eq!(app.view, ViewMode::Tree);
    }

    #[test]
    fn clicked_tree_row_stays_under_the_pointer() {
        // Short terminal so the tree list scrolls.
        let mut terminal = Terminal::new(TestBackend::new(140, 16)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        let last = app.tree_rows().len() - 1;
        app.tree_idx = last;
        draw(&mut terminal, &app);

        let target = last - 2;
        let key = tree_key(&app, target);
        let before = find_text(&terminal, &key, 0..58).expect("row near the bottom is visible");
        click(&mut app, before);
        assert_eq!(app.tree_idx, target);

        draw(&mut terminal, &app);
        let after = find_text(&terminal, &key, 0..58).expect("row is still visible");
        assert_eq!(after, before);
    }
    #[test]
    fn tree_refills_viewport_after_list_shrinks() {
        let mut app = App::new(KuraEngine::with_demo_data());
        let parents: Vec<_> = app
            .tree_rows()
            .iter()
            .filter(|r| matches!(r, TreeRow::Parent(_)))
            .map(|r| r.issue_id().clone())
            .collect();
        // Size the terminal so the full tree scrolls, while all collapsed parents (plus spacers) fit.
        let collapsed_lines = parents.len() * 2 - 1;
        let term_height = (collapsed_lines + 11) as u16;
        let mut terminal = Terminal::new(TestBackend::new(140, term_height)).unwrap();

        app.tree_idx = app.tree_rows().len() - 1;
        draw(&mut terminal, &app);
        assert!(app.tree_scroll.get() > 0, "the full tree is scrolled");

        app.collapsed_parents.extend(parents);
        app.clamp_selections();
        draw(&mut terminal, &app);

        let first = tree_key(&app, 0);
        assert!(
            find_text(&terminal, &first, 0..70).is_some(),
            "all collapsed parents fit, so the first one is shown"
        );
    }

    #[test]
    fn ctrl_click_on_hyperlink_opens_url_while_plain_click_selects_row() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        draw(&mut terminal, &app);

        let target = 2;
        let key = tree_key(&app, target);
        let pos = find_text(&terminal, &key, 0..70).expect("issue key is visible in tree");

        // Plain left-click selects the row and does not open the browser.
        click(&mut app, pos);
        assert_eq!(app.tree_idx, target);
        assert!(app.toast.is_none());

        // Ctrl+Click opens the resolved hyperlink URL (toast in demo mode).
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: pos.0,
            row: pos.1,
            modifiers: KeyModifiers::CONTROL,
        });
        let toast = app
            .toast
            .as_ref()
            .map(|(msg, _)| msg.as_str())
            .unwrap_or("");
        assert!(
            toast.starts_with("Demo mode: would open https://"),
            "expected browser open toast, got {toast:?}"
        );
    }
}
