use crate::app::{ActiveModal, App, DetailTab, ViewMode};
use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::{Position, Rect};
use std::cell::RefCell;

const WHEEL_LINES: u16 = 3;

/// What a screen region does when clicked or scrolled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseTarget {
    View(ViewMode),
    DetailTab(DetailTab),
    TreeList,
    TreeRow(usize),
    MonitorList,
    MonitorCard(usize),
    DetailPane,
    InboxList,
    InboxCard(usize),
    BoardColumn(usize),
    BoardCard { col: usize, row: usize },
    SettingsSection(usize),
    SettingsField(usize),
    SettingsFieldList,
}

impl MouseTarget {
    fn is_clickable(self) -> bool {
        !matches!(
            self,
            Self::TreeList
                | Self::MonitorList
                | Self::DetailPane
                | Self::InboxList
                | Self::BoardColumn(_)
                | Self::SettingsFieldList
        )
    }

    fn is_scrollable(self) -> bool {
        matches!(
            self,
            Self::TreeList
                | Self::MonitorList
                | Self::DetailPane
                | Self::InboxList
                | Self::BoardColumn(_)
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

        if self.show_help
            || self.review_modal.is_some()
            || self.search_editing
            || self.settings.is_editing()
        {
            return;
        }
        if let Some(modal) = &self.modal {
            if let ActiveModal::ParentMessage(m) = modal {
                match event.kind {
                    MouseEventKind::ScrollUp => m.scroll_up(WHEEL_LINES),
                    MouseEventKind::ScrollDown => m.scroll_down(WHEEL_LINES),
                    _ => {}
                }
            }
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

    fn click(&mut self, target: MouseTarget) {
        match target {
            MouseTarget::View(view) => self.set_view(view),
            MouseTarget::DetailTab(tab) => {
                self.diff_scroll = 0;
                self.logs_scroll_from_bottom.set(0);
                self.detail_tab = tab;
            }
            MouseTarget::TreeRow(idx) => {
                if self.tree_idx != idx {
                    self.diff_scroll = 0;
                    self.logs_scroll_from_bottom.set(0);
                    self.set_tree_idx(idx);
                }
            }
            MouseTarget::MonitorCard(idx) => {
                if self.monitor_idx == idx {
                    self.open_selected_monitor_issue();
                } else {
                    self.monitor_idx = idx;
                }
            }
            MouseTarget::InboxCard(idx) => self.inbox_idx = idx,
            MouseTarget::BoardCard { col, row } => {
                self.board_col = col;
                self.board_row = row;
            }
            MouseTarget::SettingsSection(idx) => {
                self.settings.focus_sections();
                self.settings.select_section(idx);
            }
            MouseTarget::SettingsField(idx) => {
                self.settings.focus_fields();
                self.settings.field_idx = idx;
                self.settings.clamp();
            }
            MouseTarget::TreeList
            | MouseTarget::MonitorList
            | MouseTarget::DetailPane
            | MouseTarget::InboxList
            | MouseTarget::BoardColumn(_)
            | MouseTarget::SettingsFieldList => {}
        }
        self.clamp_selections();
    }

    fn scroll(&mut self, target: MouseTarget, down: bool) {
        match target {
            MouseTarget::DetailPane => {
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
            MouseTarget::TreeList | MouseTarget::MonitorList | MouseTarget::InboxList => {
                self.move_selection(down)
            }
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

        let pos = find_text(&terminal, "gd Diff", 60..140).expect("tab title is drawn");
        click(&mut app, pos);
        assert_eq!(app.detail_tab, DetailTab::Diff);

        draw(&mut terminal, &app);
        let pos = find_text(&terminal, "gl Logs", 60..140).expect("tab title is drawn");
        click(&mut app, (pos.0 + 5, pos.1));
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
        let pos = find_text(&terminal, "gd Diff", 60..140).unwrap();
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
        let before = find_text(&terminal, &key, 0..70).expect("row near the bottom is visible");
        click(&mut app, before);
        assert_eq!(app.tree_idx, target);

        draw(&mut terminal, &app);
        let after = find_text(&terminal, &key, 0..70).expect("row is still visible");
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
