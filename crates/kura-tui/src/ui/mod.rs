mod board_view;
mod footer;
mod header;
mod helpers;
mod inbox_view;
mod markdown;
mod modal;
mod monitor_view;
mod settings_view;
mod tree_view;
mod usage_view;

#[cfg(test)]
mod tests;

pub use helpers::{
    format_activity_age, format_elapsed, format_local_datetime, format_local_hm, format_local_hms,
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

pub fn render(frame: &mut Frame, app: &App) {
    app.hit_map.clear();
    app.link_map.clear();

    // Generous outer breathing room (Claude Code / yazi style)
    let outer = frame.area().inner(Margin {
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

    render_header(
        frame,
        app,
        chunks[0].inner(Margin {
            horizontal: 1,
            vertical: 0,
        }),
    );

    match app.view {
        ViewMode::Tree => tree_view::render(frame, app, chunks[2]),
        ViewMode::Inbox => inbox_view::render(frame, app, chunks[2]),
        ViewMode::Board => board_view::render(frame, app, chunks[2]),
        ViewMode::Usage => usage_view::render(frame, app, chunks[2]),
        ViewMode::Settings => settings_view::render(frame, app, chunks[2]),
        ViewMode::Monitor => monitor_view::render(frame, app, chunks[2]),
    }

    render_notifications(frame, app, chunks[2]);

    render_footer(
        frame,
        app,
        chunks[4].inner(Margin {
            horizontal: 1,
            vertical: 0,
        }),
    );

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
