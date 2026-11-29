mod board_view;
mod footer;
mod header;
mod helpers;
mod inbox_view;
mod markdown;
mod modal;
mod settings_view;
mod timeline_view;
mod tree_view;
mod usage_view;

#[cfg(test)]
mod tests;

pub use helpers::{
    fit_display_width, format_activity_age, format_duration_secs, format_elapsed,
    format_issue_with_title, format_local_datetime, format_local_hm, format_local_hms,
    format_local_md_hm, format_tokens, format_usd, human_summary_text, latest_activity_text,
    parent_state_color, phase_color, phase_stepper_spans, progress_bar, session_status_color,
    sparkline_str, spinner_char, status_color, tool_call_count, truncate_chars,
};
pub(crate) use helpers::{push_hit, sticky_scroll};

use crate::app::{ActiveModal, App, ViewMode};
use footer::render_footer;
use header::{render_header, render_notifications};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Margin};

pub use markdown::{has_pending_markdown, take_markdown_dirty};

/// Viewport width threshold below which `kura-tui` switches to the single-pane compact/mobile layout
/// tailored for narrow screens such as Rex on iPhone.
pub const COMPACT_WIDTH: u16 = 88;

pub fn render(frame: &mut Frame, app: &App) {
    app.hit_map.clear();
    app.link_map.clear();

    let frame_area = frame.area();
    app.viewport_width.set(frame_area.width);
    let compact = frame_area.width < COMPACT_WIDTH;

    let (header_area, body_area, footer_area) = if compact {
        if frame_area.width < 20 || frame_area.height < 8 {
            return;
        }
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(2),
                Constraint::Min(4),
                Constraint::Length(1),
            ])
            .split(frame_area);
        (chunks[0], chunks[1], chunks[2])
    } else {
        // Generous outer breathing room (Claude Code / yazi style)
        let outer = frame_area.inner(Margin {
            horizontal: 2,
            vertical: 1,
        });

        if outer.width < 20 || outer.height < 10 {
            return;
        }

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(1), // calm gap below header
                Constraint::Min(8),
                Constraint::Length(1), // calm gap above footer
                Constraint::Length(1),
            ])
            .split(outer);
        (
            chunks[0].inner(Margin {
                horizontal: 1,
                vertical: 0,
            }),
            chunks[2],
            chunks[4].inner(Margin {
                horizontal: 1,
                vertical: 0,
            }),
        )
    };

    render_header(frame, app, header_area);

    match app.view {
        ViewMode::Tree => tree_view::render(frame, app, body_area),
        ViewMode::Inbox => inbox_view::render(frame, app, body_area),
        ViewMode::Board => board_view::render(frame, app, body_area),
        ViewMode::Usage => usage_view::render(frame, app, body_area),
        ViewMode::Settings => settings_view::render(frame, app, body_area),
        ViewMode::Timeline => timeline_view::render(frame, app, body_area),
    }

    render_notifications(frame, app, body_area);

    render_footer(frame, app, footer_area);

    if app.show_help {
        modal::render_help_modal(frame, app);
    } else if let Some(active_modal) = &app.modal {
        match active_modal {
            ActiveModal::Attention(att_modal) => {
                modal::render_attention_modal(frame, app, att_modal);
            }
            ActiveModal::ParentMessage(msg_modal) => {
                modal::render_parent_message_modal(frame, app, msg_modal);
            }
            ActiveModal::WorkerConfig(worker_modal) => {
                modal::render_worker_config_modal(frame, app, worker_modal);
            }
            ActiveModal::Notifications(notif_modal) => {
                modal::render_notifications_modal(frame, app, notif_modal);
            }
            ActiveModal::Heartbeat(hb_modal) => {
                modal::render_heartbeat_modal(frame, app, hb_modal);
            }
            ActiveModal::ActionMenu(menu_modal) => {
                modal::render_action_menu_modal(frame, app, menu_modal);
            }
            ActiveModal::LinearStatus(status_modal) => {
                modal::render_linear_status_modal(frame, app, status_modal);
            }
        }
    } else if let Some(rev_modal) = &app.review_modal {
        modal::render_review_modal(frame, app, rev_modal);
    } else if let Some(prefix) = app.pending_prefix {
        modal::render_which_key_popup(frame, app, prefix);
    }

    app.link_map.resolve(frame.buffer_mut(), app.state());
}
