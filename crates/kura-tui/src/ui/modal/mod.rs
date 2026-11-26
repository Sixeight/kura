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

use crate::app::TextInput;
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
