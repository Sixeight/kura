mod action_menu;
mod attention;
mod heartbeat;
mod help;
mod linear_status;
mod notifications;
mod parent_message;
mod review;
mod which_key;
mod worker_config;

pub use action_menu::render_action_menu_modal;
pub use attention::render_attention_modal;
pub use heartbeat::render_heartbeat_modal;
pub use help::render_help_modal;
pub use linear_status::render_linear_status_modal;
pub use notifications::render_notifications_modal;
pub use parent_message::render_parent_message_modal;
pub use review::render_review_modal;
pub use which_key::render_which_key_popup;
pub use worker_config::render_worker_config_modal;

use crate::app::{App, TextInput};
use crate::mouse::MouseTarget;
use crate::ui::push_hit;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};

pub(crate) fn render_single_line_input(
    frame: &mut Frame,
    area: Rect,
    input: &TextInput,
    border_color: Color,
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.width < 3 || inner.height == 0 {
        return;
    }

    const PROMPT: &str = "❯ ";
    let prompt_width = Span::raw(PROMPT).width();
    let avail_width = usize::from(inner.width).saturating_sub(prompt_width);
    // Reserve 1 cell so the hardware cursor always stays strictly inside `inner`.
    let max_before_width = avail_width.saturating_sub(1);

    let (before, after) = input.split_at_cursor();

    // Advance on whole char boundaries so double-width CJK chars are never split in half.
    let mut visible_before = before;
    while Span::raw(visible_before).width() > max_before_width {
        let mut chars = visible_before.chars();
        if chars.next().is_none() {
            break;
        }
        visible_before = chars.as_str();
    }
    let visible_before_width = Span::raw(visible_before).width();

    // Truncate `after` on whole char boundaries to fit the remaining width cleanly.
    let remaining = avail_width.saturating_sub(visible_before_width);
    let mut after_end = 0;
    let mut after_width = 0;
    for (idx, ch) in after.char_indices() {
        let mut buf = [0u8; 4];
        let ch_str: &str = ch.encode_utf8(&mut buf);
        let ch_w = Span::raw(ch_str).width();
        if after_width + ch_w > remaining {
            break;
        }
        after_width += ch_w;
        after_end = idx + ch.len_utf8();
    }
    let visible_after = &after[..after_end];

    let line = Line::from(vec![
        Span::styled(
            PROMPT,
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(visible_before.to_string()),
        Span::raw(visible_after.to_string()),
    ]);
    frame.render_widget(Paragraph::new(line), inner);

    let cursor_x = inner
        .x
        .saturating_add((prompt_width + visible_before_width) as u16)
        .min(inner.x.saturating_add(inner.width.saturating_sub(1)));
    frame.set_cursor_position(Position::new(cursor_x, inner.y));
}

pub(super) fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    if r.width < crate::ui::COMPACT_WIDTH {
        let margin_x: u16 = if r.width >= 30 { 1 } else { 0 };
        let margin_y: u16 = if r.height >= 14 { 1 } else { 0 };
        let width = r.width.saturating_sub(margin_x * 2).max(1);
        let max_h = r.height.saturating_sub(margin_y * 2).max(1);
        let target_h = ((u32::from(r.height) * u32::from(percent_y.max(82))) / 100) as u16;
        let height = target_h.clamp(max_h.min(10), max_h);
        let y = r.y + (r.height.saturating_sub(height)) / 2;
        return Rect::new(r.x + margin_x, y, width, height);
    }

    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

pub(super) fn modal_padding(area: Rect, desktop_h: u16, desktop_v: u16) -> Padding {
    if area.width < 60 || area.height < 18 {
        Padding::new(1, 1, 0, 0)
    } else {
        Padding::new(desktop_h, desktop_h, desktop_v, desktop_v)
    }
}

/// Registers backdrop dismiss, modal surface click absorption, and a tappable `×` close
/// control on the top-right border of `modal_area`.
pub(super) fn register_modal_chrome(frame: &mut Frame, app: &App, modal_area: Rect) {
    let full = frame.area();
    push_hit(app, full, full, MouseTarget::ModalBackdrop);
    push_hit(app, full, modal_area, MouseTarget::ModalSurface);
    if modal_area.width >= 8 && modal_area.height >= 2 {
        let close_label = " × ";
        let close_w = Span::raw(close_label).width() as u16;
        let close_x = modal_area.right().saturating_sub(close_w + 1);
        let close_rect = Rect::new(close_x, modal_area.y, close_w, 1);
        frame.render_widget(
            Paragraph::new(Span::styled(
                close_label,
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )),
            close_rect,
        );
        push_hit(app, modal_area, close_rect, MouseTarget::ModalClose);
    }
}
