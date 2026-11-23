mod board_view;
mod inbox_view;
mod markdown;
mod modal;
mod settings_view;
mod tree_view;
mod usage_view;

use crate::app::{ActiveModal, App, ViewMode};
use crate::mouse::MouseTarget;
use crate::notification::NotificationLevel;
use kura_core::{IssueStatus, ParentState, SessionStatus};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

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
        }
    } else if let Some(rev_modal) = &app.review_modal {
        modal::render_review_modal(frame, app, rev_modal);
    }

    app.link_map.resolve(frame.buffer_mut(), app.state());
}

fn render_header(frame: &mut Frame, app: &App, area: Rect) {
    let state = app.state();
    let t = app.t();
    let pending_count = state.pending_attentions(app.repo_filter.as_ref()).len();
    let review_count = state.pending_reviews(app.repo_filter.as_ref()).len();
    let awake_parents = state
        .parent_contexts
        .iter()
        .filter(|c| c.state == ParentState::Awake && !state.is_issue_id_archived(&c.issue_id))
        .count();
    let sleeping_parents = state
        .parent_contexts
        .iter()
        .filter(|c| c.state == ParentState::Sleeping && !state.is_issue_id_archived(&c.issue_id))
        .count();
    let running_workers = state
        .sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count();

    // Right: compact telemetry using pure ASCII separators for guaranteed 1-cell width
    let mut right = vec![
        Span::styled(t.header_repo(), Style::default().fg(Color::DarkGray)),
        Span::styled(
            app.active_repo_filter_label(),
            Style::default().fg(Color::Cyan),
        ),
    ];
    if !app.backlog_visible {
        right.push(Span::styled("  |  ", Style::default().fg(Color::DarkGray)));
        right.push(Span::styled(
            t.header_backlog_hidden(),
            Style::default().fg(Color::Yellow),
        ));
    }
    if state.worker_settings.overridden {
        right.push(Span::styled("  |  ", Style::default().fg(Color::DarkGray)));
        right.push(Span::styled(
            format!("worker {}", state.worker_settings.compact_label()),
            Style::default().fg(Color::Yellow),
        ));
    }
    right.extend([
        Span::styled("  |  ", Style::default().fg(Color::DarkGray)),
        Span::styled(t.header_parent(), Style::default().fg(Color::DarkGray)),
    ]);

    if awake_parents > 0 {
        right.push(Span::styled(
            t.header_parent_awake(awake_parents),
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ));
    } else {
        right.push(Span::styled(
            t.header_parent_sleep(sleeping_parents),
            Style::default().add_modifier(Modifier::DIM),
        ));
    }

    right.push(Span::styled("  |  ", Style::default().fg(Color::DarkGray)));
    right.push(Span::styled(
        t.header_workers(),
        Style::default().fg(Color::DarkGray),
    ));
    right.push(Span::styled(
        format!("{running_workers}"),
        if running_workers > 0 {
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::DarkGray)
        },
    ));
    right.push(Span::styled("  |  ", Style::default().fg(Color::DarkGray)));

    if pending_count > 0 {
        right.push(Span::styled(
            t.header_needs_human(pending_count),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if review_count > 0 {
        if pending_count > 0 {
            right.push(Span::raw("  "));
        }
        right.push(Span::styled(
            t.header_review(review_count),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if pending_count == 0 && review_count == 0 {
        right.push(Span::styled(
            t.header_clear(),
            Style::default().fg(Color::Green),
        ));
    }

    if app.backend.is_disconnected() {
        right.push(Span::styled(
            t.header_daemon_disconnected(),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ));
    } else if app.backend.is_outdated_daemon() {
        right.push(Span::styled(
            t.header_daemon_outdated(),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    } else if app.backend.is_syncing() {
        right.push(Span::styled(
            t.header_syncing(),
            Style::default().fg(Color::Cyan),
        ));
    }

    let right_line = Line::from(right);
    let right_width = (right_line.width() as u16).min(area.width);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Fill(1), Constraint::Length(right_width)])
        .split(area);

    // Left: clean wordmark + understated view switcher
    let mut left = vec![
        Span::styled(
            "kura",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("    "),
    ];

    for (idx, view) in [
        ViewMode::Tree,
        ViewMode::Inbox,
        ViewMode::Board,
        ViewMode::Usage,
        ViewMode::Settings,
    ]
    .iter()
    .enumerate()
    {
        if idx > 0 {
            left.push(Span::raw("   "));
        }
        let num = idx + 1;
        let label = format!("{num} {}", t.view_name(*view));
        let x = cols[0].x + Line::from(left.clone()).width() as u16;
        let label_width = Span::raw(&label).width() as u16;
        push_hit(
            app,
            cols[0],
            Rect::new(x, cols[0].y, label_width, 1),
            MouseTarget::View(*view),
        );
        if app.view == *view {
            left.push(Span::styled(
                label,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            ));
        } else {
            left.push(Span::styled(label, Style::default().fg(Color::DarkGray)));
        }
    }

    frame.render_widget(Paragraph::new(Line::from(left)), cols[0]);
    frame.render_widget(
        Paragraph::new(right_line).alignment(Alignment::Right),
        cols[1],
    );
}

/// Records `target` for the part of `area` that lies inside `bounds` (what is actually drawn).
pub(crate) fn push_hit(app: &App, bounds: Rect, area: Rect, target: MouseTarget) {
    let visible = area.intersection(bounds);
    if !visible.is_empty() {
        app.hit_map.push(visible, target);
    }
}

/// First visible item of a `len`-item list with `visible` slots: keep the last render's
/// position unless that would hide the selection or leave slots empty after the list shrank.
pub(crate) fn sticky_scroll(prev: usize, selected: usize, visible: usize, len: usize) -> usize {
    let visible = visible.max(1);
    prev.min(len.saturating_sub(visible))
        .min(selected)
        .max((selected + 1).saturating_sub(visible))
}

/// Stacks recent notifications in the bottom-right corner of the body, inset so the
/// underlying pane keeps its border.
fn render_notifications(frame: &mut Frame, app: &App, area: Rect) {
    if app.notifications.is_empty() {
        return;
    }
    let area = area.inner(Margin {
        horizontal: 2,
        vertical: 1,
    });
    let lines: Vec<Line> = app
        .notifications
        .iter()
        .map(|n| {
            let color = match n.level {
                NotificationLevel::Info => Color::Cyan,
                NotificationLevel::Success => Color::Green,
                NotificationLevel::Attention => Color::Yellow,
                NotificationLevel::Error => Color::Red,
            };
            Line::from(vec![
                Span::styled("● ", Style::default().fg(color)),
                Span::styled(
                    format!("{} ", n.issue_key),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::raw(n.message.as_str()),
            ])
        })
        .collect();
    let content_width = lines.iter().map(Line::width).max().unwrap_or(0) as u16;
    let width = (content_width + 4)
        .min(area.width / 2)
        .max(20)
        .min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect {
        x: area.right().saturating_sub(width),
        y: area.bottom().saturating_sub(height),
        width,
        height,
    };
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::DarkGray))
                .padding(ratatui::widgets::Padding::horizontal(1)),
        ),
        rect,
    );
}

fn render_footer(frame: &mut Frame, app: &App, area: Rect) {
    if app.search_editing {
        render_search_input(frame, app, area);
        return;
    }

    if let Some((msg, _)) = &app.toast {
        let toast = Paragraph::new(Line::from(vec![
            Span::styled("● ", Style::default().fg(Color::Cyan)),
            Span::styled(msg.as_str(), Style::default().add_modifier(Modifier::BOLD)),
        ]));
        frame.render_widget(toast, area);
        return;
    }

    let t = app.t();
    let actions = app.available_actions();
    let mut pairs: Vec<(&str, &str, Option<Color>)> = Vec::new();
    let search_label = format!("/{}", app.search.value);
    if app.is_searching() {
        pairs.push((search_label.as_str(), "", Some(Color::Cyan)));
        pairs.push(("esc", t.action_clear(), None));
    } else if matches!(app.view, ViewMode::Tree | ViewMode::Board) {
        pairs.push(("/", t.action_search(), None));
    }

    match app.view {
        ViewMode::Tree => {
            pairs.push(("1-5", t.action_view(), None));
            if !app.tree_rows().is_empty() {
                pairs.push(("j/k", t.action_move(), None));
                pairs.push(("h/l", t.action_tab(), None));
            }
            if actions.resolve_attention {
                pairs.push(("⏎", t.action_resolve(), Some(Color::Yellow)));
                pairs.push(("x", t.action_dismiss(), None));
            }
            if actions.start_parent {
                pairs.push(("s", t.action_start(), Some(Color::Green)));
            }
            if actions.move_to_todo {
                pairs.push(("T", t.action_todo(), None));
            }
            if actions.resolve_conflicts {
                pairs.push(("M", t.action_conflicts(), Some(Color::Yellow)));
            }
            if actions.view_diff {
                pairs.push(("d", t.action_diff(), None));
            }
            if actions.scroll_diff {
                pairs.push(("J/K", t.action_scroll(), None));
            }
            if actions.open_viewer {
                pairs.push((
                    "v",
                    if actions.has_pr {
                        t.action_open_pr()
                    } else {
                        t.action_viewer()
                    },
                    None,
                ));
            }
            if actions.create_pr {
                pairs.push(("P", t.action_pr(), None));
            }
            if actions.run_review {
                pairs.push(("V", "review", Some(Color::Magenta)));
            }
            if actions.request_changes {
                pairs.push(("C", t.action_changes(), None));
            }
            if actions.approve {
                pairs.push(("A", t.action_approve(), Some(Color::Green)));
            }
            if let Some(pause_label) = actions.toggle_pause_label {
                pairs.push(("p", pause_label, None));
            }
            if actions.attach_worker {
                pairs.push(("t", t.action_attach(), None));
            }
            if actions.message_parent {
                pairs.push(("c", t.action_msg(), None));
            }
            if actions.fold_parent {
                pairs.push(("Space", t.action_fold(), None));
            }
            pairs.push((
                "W",
                t.action_worker(),
                app.state()
                    .worker_settings
                    .overridden
                    .then_some(Color::Yellow),
            ));
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
        ViewMode::Inbox => {
            pairs.push(("1-5", t.action_view(), None));
            if !app.inbox_items().is_empty() {
                pairs.push(("j/k", t.action_select(), None));
            }
            if actions.resolve_attention {
                pairs.push(("⏎", t.action_resolve(), Some(Color::Yellow)));
                pairs.push(("x", t.action_dismiss(), None));
            }
            if actions.view_diff {
                pairs.push(("⏎/d", t.action_diff(), Some(Color::Cyan)));
            }
            if actions.open_viewer {
                pairs.push((
                    "v",
                    if actions.has_pr {
                        t.action_open_pr()
                    } else {
                        t.action_viewer()
                    },
                    None,
                ));
            }
            if actions.resolve_conflicts {
                pairs.push(("M", t.action_conflicts(), Some(Color::Yellow)));
            }
            if actions.create_pr {
                pairs.push(("P", t.action_pr(), None));
            }
            if actions.run_review {
                pairs.push(("V", "review", Some(Color::Magenta)));
            }
            if actions.request_changes {
                pairs.push(("C", t.action_changes(), None));
            }
            if actions.approve {
                pairs.push(("A", t.action_approve(), Some(Color::Green)));
            }
            if actions.message_parent {
                pairs.push(("c", t.action_msg(), None));
            }
            pairs.push(("r", t.action_repo(), None));
            pairs.push(("R", t.action_sync(), None));
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
        ViewMode::Board => {
            pairs.push(("1-5", t.action_view(), None));
            pairs.push(("h/l", t.action_column(), None));
            if app.selected_issue_id().is_some() {
                pairs.push(("j/k", t.action_card(), None));
            }
            if actions.resolve_attention {
                pairs.push(("⏎", t.action_resolve(), Some(Color::Yellow)));
                pairs.push(("x", t.action_dismiss(), None));
            }
            if actions.start_parent {
                pairs.push(("s", t.action_start(), Some(Color::Green)));
            }
            if actions.move_to_todo {
                pairs.push(("T", t.action_todo(), None));
            }
            if actions.resolve_conflicts {
                pairs.push(("M", t.action_conflicts(), Some(Color::Yellow)));
            }
            if actions.open_viewer {
                pairs.push((
                    "v",
                    if actions.has_pr {
                        t.action_open_pr()
                    } else {
                        t.action_viewer()
                    },
                    None,
                ));
            }
            if actions.create_pr {
                pairs.push(("P", t.action_pr(), None));
            }
            if actions.run_review {
                pairs.push(("V", "review", Some(Color::Magenta)));
            }
            if actions.request_changes {
                pairs.push(("C", t.action_changes(), None));
            }
            if actions.approve {
                pairs.push(("A", t.action_approve(), Some(Color::Green)));
            }
            if let Some(pause_label) = actions.toggle_pause_label {
                pairs.push(("p", pause_label, None));
            }
            if actions.attach_worker {
                pairs.push(("t", t.action_attach(), None));
            }
            if actions.message_parent {
                pairs.push(("c", t.action_msg(), None));
            }
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
        ViewMode::Usage => {
            pairs.push(("1-5", t.action_view(), None));
            pairs.push(("j/k", t.action_select(), None));
            pairs.push(("s", t.action_sort(), None));
            pairs.push(("a", t.action_archived(), None));
            pairs.push(("r", t.action_repo(), None));
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
        ViewMode::Settings => {
            pairs.push(("1-5", t.action_view(), None));
            pairs.push(("h/l", "pane", None));
            pairs.push(("j/k", t.action_select(), None));
            pairs.push(("⏎/Space", "edit", Some(Color::Cyan)));
            if app.settings.current_section() == crate::settings::SettingsSection::Repositories {
                pairs.push(("n", "add repo", Some(Color::Green)));
                if !app.settings.draft.repos.is_empty() {
                    pairs.push(("D", "del repo", Some(Color::Red)));
                }
            }
            if app.settings.is_dirty() {
                pairs.push(("S", "save", Some(Color::Yellow)));
                pairs.push(("u", "discard", None));
            } else {
                pairs.push(("S", "save", None));
            }
            if app.settings.config_path.is_some() {
                pairs.push(("e", "$EDITOR", None));
            }
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
    }

    let mut spans = Vec::new();
    for (idx, (k, label, highlight)) in pairs.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::raw("   "));
        }
        let key_style = match highlight {
            Some(c) => Style::default().fg(*c).add_modifier(Modifier::BOLD),
            None => Style::default().add_modifier(Modifier::BOLD),
        };
        let label_style = match highlight {
            Some(c) => Style::default().fg(*c),
            None => Style::default().fg(Color::DarkGray),
        };
        spans.push(Span::styled(*k, key_style));
        if !label.is_empty() {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(*label, label_style));
        }
    }

    let mode_tag = if app.backend.is_demo() {
        t.mode_demo().to_string()
    } else if let Some(pid) = app.backend.daemon_pid() {
        t.mode_daemon(pid)
    } else {
        t.mode_live().to_string()
    };

    let right_status = if app.pending_g_ttl > 0 {
        Span::styled(
            format!("g-  |  {mode_tag}"),
            Style::default().fg(Color::Cyan),
        )
    } else {
        Span::styled(mode_tag, Style::default().fg(Color::DarkGray))
    };

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Fill(1),
            Constraint::Length(right_status.width() as u16),
        ])
        .split(area);

    frame.render_widget(Paragraph::new(Line::from(spans)), cols[0]);
    frame.render_widget(
        Paragraph::new(right_status).alignment(Alignment::Right),
        cols[1],
    );
}

/// Footer line for the `/` search input, with the hardware cursor at the insertion point so
/// IME preedit text anchors correctly.
fn render_search_input(frame: &mut Frame, app: &App, area: Rect) {
    let (before, after) = app.search.split_at_cursor();
    let hint = app.t().search_input_hint();
    let line = Line::from(vec![
        Span::styled(
            "/",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(before),
        Span::raw(after),
        Span::styled(hint, Style::default().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(line), area);

    let offset = Span::raw("/").width() + Span::raw(before).width();
    let cursor_x = area
        .x
        .saturating_add(offset as u16)
        .min(area.x.saturating_add(area.width.saturating_sub(1)));
    frame.set_cursor_position(ratatui::layout::Position::new(cursor_x, area.y));
}

pub fn status_color(status: IssueStatus) -> Color {
    match status {
        IssueStatus::WaitingHuman => Color::Yellow,
        IssueStatus::InProgress => Color::Cyan,
        IssueStatus::Done | IssueStatus::InReview => Color::Green,
        IssueStatus::Failed => Color::Red,
        IssueStatus::Ready => Color::Reset,
        IssueStatus::Backlog | IssueStatus::Archived => Color::DarkGray,
    }
}

pub fn session_status_color(status: SessionStatus) -> Color {
    match status {
        SessionStatus::Running => Color::Cyan,
        SessionStatus::WaitingHuman => Color::Yellow,
        SessionStatus::Paused => Color::Magenta,
        SessionStatus::Completed => Color::Green,
        SessionStatus::Failed => Color::Red,
        SessionStatus::Queued => Color::DarkGray,
    }
}

pub fn parent_state_color(state: ParentState) -> Color {
    match state {
        ParentState::Awake => Color::Magenta,
        ParentState::Sleeping => Color::DarkGray,
        ParentState::WaitingHuman => Color::Yellow,
        ParentState::Completed => Color::Green,
        ParentState::Idle => Color::DarkGray,
    }
}

pub fn spinner_char(tick: u64) -> &'static str {
    const FRAMES: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
    FRAMES[(tick as usize) % FRAMES.len()]
}

pub fn progress_bar(pct: u8, width: usize) -> (String, String) {
    let filled = ((pct as usize) * width + 50) / 100;
    let filled = filled.min(width);
    ("━".repeat(filled), "─".repeat(width - filled))
}

pub fn format_tokens(n: u64) -> String {
    if n >= 10_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 100_000 {
        format!("{}k", n / 1_000)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_duration_secs(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

pub fn format_elapsed(
    started_at: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
) -> String {
    format_duration_secs((now - started_at).num_seconds())
}

pub fn format_activity_age(
    updated_at: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
    t: crate::i18n::Text,
) -> String {
    let secs = (now - updated_at).num_seconds().max(0);
    if secs < 5 {
        t.activity_age_live().to_string()
    } else {
        t.activity_age_ago(&format_duration_secs(secs))
    }
}

pub fn latest_activity_text(sess: &kura_core::AgentSession) -> Option<&str> {
    sess.logs
        .iter()
        .rev()
        .map(|l| l.message.trim())
        .find(|m| !m.is_empty())
}

pub fn tool_call_count(sess: &kura_core::AgentSession) -> usize {
    sess.logs
        .iter()
        .filter(|l| l.level == kura_core::LogLevel::Tool)
        .count()
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

pub fn format_usd(cost: f64) -> String {
    if cost <= 0.0 || !cost.is_finite() {
        "-".into()
    } else if cost < 0.01 {
        "<$0.01".into()
    } else {
        format!("${cost:.2}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticky_scroll_keeps_position_while_selection_is_visible() {
        assert_eq!(sticky_scroll(2, 3, 3, 10), 2);
        assert_eq!(
            sticky_scroll(2, 1, 3, 10),
            1,
            "scrolls up to a selection above"
        );
        assert_eq!(
            sticky_scroll(2, 6, 3, 10),
            4,
            "scrolls down to a selection below"
        );
    }

    #[test]
    fn sticky_scroll_refills_viewport_after_list_shrinks() {
        assert_eq!(sticky_scroll(5, 5, 3, 6), 3);
        assert_eq!(sticky_scroll(5, 1, 3, 2), 0);
    }

    #[test]
    fn help_modal_shows_every_binding() {
        let backend = TestBackend::new(140, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.show_help = true;
        terminal.draw(|f| render(f, &app)).unwrap();

        let rows = buffer_rows(&terminal);
        assert!(rows.iter().any(|r| r.contains("Click / Wheel")));
        assert!(rows.iter().any(|r| r.contains("Q / Ctrl+C")));
    }
    use crate::app::{DetailTab, ViewMode};
    use kura_core::KuraEngine;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn buffer_rows(terminal: &Terminal<TestBackend>) -> Vec<String> {
        let buf = terminal.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn notification_renders_in_bottom_right_of_body() {
        let backend = TestBackend::new(140, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.notifications.push(crate::notification::Notification {
            level: NotificationLevel::Success,
            issue_key: "ENG-42".into(),
            message: "Done: 通知のテスト".into(),
            ttl: 10,
        });
        terminal.draw(|f| render(f, &app)).unwrap();

        let rows = buffer_rows(&terminal);
        let (y, row) = rows
            .iter()
            .enumerate()
            .find(|(_, r)| r.contains("ENG-42"))
            .expect("notification is drawn");
        // Below the body: outer margin, footer, gap (3 rows), the inset row, and the box border.
        assert_eq!(y, 40 - 3 - 1 - 2, "{row}");
        let col = row[..row.find("ENG-42").unwrap()].chars().count();
        assert!(col > 70, "{row}");
    }

    #[test]
    fn notification_with_long_wide_text_fits_small_terminal() {
        let backend = TestBackend::new(30, 12);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        for i in 0..3 {
            app.notifications.push(crate::notification::Notification {
                level: NotificationLevel::Error,
                issue_key: format!("ENG-{i}"),
                message: "とても長い日本語のタイトルが入ると幅を超える".repeat(4),
                ttl: 10,
            });
        }
        terminal.draw(|f| render(f, &app)).unwrap();
    }

    #[test]
    fn issue_header_shows_linear_state_priority_assignee_and_labels() {
        let backend = TestBackend::new(140, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(ViewMode::Tree);

        // CORE-100 has no Linear fields yet (e.g. before the first sync)
        terminal.draw(|f| render(f, &app)).unwrap();
        assert!(!buffer_rows(&terminal).iter().any(|r| r.contains("Linear:")));

        // CORE-101 carries Linear fields in the demo data
        app.move_down();
        terminal.draw(|f| render(f, &app)).unwrap();
        let rows = buffer_rows(&terminal);
        let row = rows
            .iter()
            .find(|r| r.contains("Linear: In Review"))
            .expect("Linear fields line is drawn");
        assert!(row.contains("High"), "{row}");
        assert!(row.contains("Alice"), "{row}");
        assert!(row.contains("backend, auth"), "{row}");
    }

    #[test]
    fn tree_rows_show_linear_state_name_for_parents_and_sub_issues() {
        let mut snapshot = kura_core::seed::demo_snapshot();
        // Parent with sub-issues (CORE-100)
        snapshot
            .issues
            .iter_mut()
            .find(|i| i.key == "CORE-100")
            .unwrap()
            .linear_fields = Some(kura_core::LinearFields {
            state_name: "In Progress".into(),
            priority: 0,
            assignee: None,
            labels: vec![],
        });
        // Standalone parent without sub-issues (CLI-50)
        snapshot
            .issues
            .iter_mut()
            .find(|i| i.key == "CLI-50")
            .unwrap()
            .linear_fields = Some(kura_core::LinearFields {
            state_name: "Todo".into(),
            priority: 0,
            assignee: None,
            labels: vec![],
        });
        // Sub-issue with blank state_name should not render empty brackets
        snapshot
            .issues
            .iter_mut()
            .find(|i| i.key == "CORE-102")
            .unwrap()
            .linear_fields = Some(kura_core::LinearFields {
            state_name: "   ".into(),
            priority: 0,
            assignee: None,
            labels: vec![],
        });

        let repos = snapshot
            .repos
            .iter()
            .map(|r| kura_core::config::RepoConfig {
                id: r.id.0.clone(),
                name: r.name.clone(),
                path: r.local_path.clone(),
                default_branch: r.default_branch.clone(),
                linear_workspace: None,
                linear_team: r.linear_team.clone(),
                linear_label: None,
                review_mode: None,
            })
            .collect();
        let cfg = kura_core::KuraConfig {
            codex: Default::default(),
            grok: Default::default(),
            linear: kura_core::config::LinearConfig {
                api_key: None,
                api_key_env: "KURA_TEST_UNSET_KEY".into(),
                label: None,
                assignee: vec![],
                sync_interval_secs: 0,
                workspaces: Default::default(),
            },
            harness: Default::default(),
            max_concurrent_workers: None,
            agent_language: None,
            claude: Default::default(),
            antigravity: Default::default(),
            review: Default::default(),
            ui: Default::default(),
            sandbox: Default::default(),
            storage: Default::default(),
            repos,
        };
        let store = kura_core::InMemoryStore::new(snapshot);
        let runner = kura_core::ClaudeCodeRunner::new("claude");
        let engine =
            KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

        let mut app = App::new(engine);
        app.set_view(ViewMode::Tree);
        // Collapse CORE-120 and CLI-42 so CLI-50 fits inside the viewport.
        app.collapsed_parents
            .insert(kura_core::IssueId("issue-core-120".into()));
        app.collapsed_parents
            .insert(kura_core::IssueId("issue-cli-42".into()));

        let backend = TestBackend::new(160, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();

        let left_rows: Vec<String> = buffer_rows(&terminal)
            .into_iter()
            .map(|r| r.chars().take(72).collect())
            .collect();
        let left_pane = left_rows.join("\n");

        let find_row = |key: &str| {
            left_rows
                .iter()
                .find(|r| r.contains(key))
                .unwrap_or_else(|| {
                    panic!("{key} should be visible in left tree pane:\n{left_pane}")
                })
        };

        assert!(
            find_row("CORE-100").contains("[In Progress]"),
            "parent with sub-issues should show Linear state:\n{left_pane}"
        );
        assert!(
            find_row("CORE-101").contains("[In Review]"),
            "sub-issue should show Linear state:\n{left_pane}"
        );
        assert!(
            find_row("CLI-50").contains("[Todo]"),
            "standalone parent should show Linear state:\n{left_pane}"
        );
        assert!(
            !find_row("CORE-102").contains("[]"),
            "blank Linear state_name should not render empty brackets:\n{left_pane}"
        );
        assert!(
            !find_row("CORE-103").contains('['),
            "issue without Linear fields should not render state brackets:\n{left_pane}"
        );
    }

    #[test]
    fn renders_all_views_and_modals_without_panic() {
        let backend = TestBackend::new(140, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());

        for view in [
            ViewMode::Tree,
            ViewMode::Inbox,
            ViewMode::Board,
            ViewMode::Usage,
            ViewMode::Settings,
        ] {
            app.set_view(view);
            terminal.draw(|f| render(f, &app)).unwrap();
        }

        // Settings view while editing a text field should also render cleanly.
        app.set_view(ViewMode::Settings);
        app.move_down();
        app.settings.activate_selected();
        assert!(app.settings.is_editing());
        terminal.draw(|f| render(f, &app)).unwrap();
        app.settings.cancel_edit();

        app.set_view(ViewMode::Tree);
        for tab in [
            DetailTab::Overview,
            DetailTab::Logs,
            DetailTab::ParentMemo,
            DetailTab::Diff,
        ] {
            app.detail_tab = tab;
            app.ensure_diff_loaded();
            terminal.draw(|f| render(f, &app)).unwrap();
        }

        // Select CORE-101 (Sub Issue InReview with existing PR) and test Diff tab & review modals
        app.move_down();
        app.detail_tab = DetailTab::Diff;
        app.ensure_diff_loaded();
        terminal.draw(|f| render(f, &app)).unwrap();

        // CORE-101 already has a PR -> P refuses cleanly instead of opening CreatePr modal
        app.open_create_pr_modal();
        assert!(app.review_modal.is_none());

        app.open_approve_modal();
        assert!(matches!(
            app.review_modal,
            Some(crate::app::ReviewModal::Approve {
                warn_no_pr_on_github: false,
                selected_option: 0,
                ..
            })
        ));
        terminal.draw(|f| render(f, &app)).unwrap();

        // Select CORE-102 (no PR yet) -> CreatePr opens, and Approve warns & defaults safely to Cancel (index 2)
        app.move_down();
        app.open_create_pr_modal();
        assert!(matches!(
            app.review_modal,
            Some(crate::app::ReviewModal::CreatePr { .. })
        ));
        terminal.draw(|f| render(f, &app)).unwrap();

        app.open_approve_modal();
        assert!(matches!(
            app.review_modal,
            Some(crate::app::ReviewModal::Approve {
                warn_no_pr_on_github: true,
                selected_option: 2,
                ..
            })
        ));
        terminal.draw(|f| render(f, &app)).unwrap();
        app.move_up();

        app.open_request_changes_modal();
        assert!(app.review_modal.is_some());
        terminal.draw(|f| render(f, &app)).unwrap();
        app.review_modal = None;

        app.open_resolve_conflicts_modal();
        assert!(matches!(
            app.review_modal,
            Some(crate::app::ReviewModal::ResolveConflicts {
                selected_option: 0,
                ..
            })
        ));
        terminal.draw(|f| render(f, &app)).unwrap();
        // Confirming option 0 dispatches ResolveConflicts and resumes the demo worker
        app.handle_review_modal_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(app.review_modal.is_none());
        assert_eq!(
            app.state()
                .issue_by_id(&issue_id_by_key(&app, "CORE-101"))
                .unwrap()
                .status,
            kura_core::IssueStatus::InProgress
        );

        app.set_view(ViewMode::Inbox);
        app.open_attention_for_selection();
        assert!(app.modal.is_some());
        terminal.draw(|f| render(f, &app)).unwrap();

        app.modal = None;
        app.set_view(ViewMode::Tree);
        app.open_parent_message_modal();
        assert!(matches!(app.modal, Some(ActiveModal::ParentMessage(_))));
        terminal.draw(|f| render(f, &app)).unwrap();

        app.modal = None;
        app.show_help = true;
        terminal.draw(|f| render(f, &app)).unwrap();
    }

    #[test]
    fn usage_view_sorts_and_filters_archived_issues() {
        let backend = TestBackend::new(130, 38);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());

        app.set_view(ViewMode::Usage);
        let initial_rows = app.usage_rows();
        assert!(!initial_rows.is_empty());
        // Sorted by total_tokens descending by default
        assert!(
            initial_rows
                .windows(2)
                .all(|w| w[0].total_tokens >= w[1].total_tokens)
        );

        app.cycle_usage_sort();
        let cost_rows = app.usage_rows();
        assert!(cost_rows.windows(2).all(|w| w[0].cost_usd >= w[1].cost_usd));
        terminal.draw(|f| render(f, &app)).unwrap();

        app.toggle_usage_archived();
        assert!(!app.usage_include_archived);
        terminal.draw(|f| render(f, &app)).unwrap();
    }

    #[test]
    fn contextual_actions_hide_unavailable_keys_and_block_approve_on_conflict() {
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());

        // 1) Container parent (CORE-100) has no review actions in footer
        app.set_view(ViewMode::Tree);
        app.tree_idx = 0;
        let parent_actions = app.available_actions();
        assert!(!parent_actions.approve);
        assert!(!parent_actions.create_pr);
        assert!(!parent_actions.request_changes);
        assert!(!parent_actions.resolve_conflicts);
        assert!(parent_actions.fold_parent);

        let footer_line = |s: &str| {
            s.lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .to_string()
        };

        terminal.draw(|f| render(f, &app)).unwrap();
        let screen = screen_text(&terminal);
        let footer = footer_line(&screen);
        assert!(!footer.contains("approve"), "footer: {footer}");
        assert!(!footer.contains("changes"), "footer: {footer}");
        assert!(footer.contains("fold"), "footer: {footer}");

        // 2) Ready childless parent (CLI-50) shows `s start` and no review actions
        let cli50 = issue_id_by_key(&app, "CLI-50");
        app.tree_idx = app
            .tree_rows()
            .iter()
            .position(|r| r.issue_id() == &cli50)
            .unwrap();
        let ready_actions = app.available_actions();
        assert!(ready_actions.start_parent);
        assert!(!ready_actions.approve);
        assert!(!ready_actions.create_pr);
        terminal.draw(|f| render(f, &app)).unwrap();
        let screen = screen_text(&terminal);
        let footer = footer_line(&screen);
        assert!(footer.contains("s start"), "footer: {footer}");
        assert!(!footer.contains("approve"), "footer: {footer}");

        // 2b) Ready sub-issue under an already-started parent also shows `s start` and starts it
        if let Some(ready_sub_id) = app
            .state()
            .issues
            .iter()
            .find(|i| !i.is_parent() && i.status == IssueStatus::Ready)
            .map(|i| i.id.clone())
        {
            app.tree_idx = app
                .tree_rows()
                .iter()
                .position(|r| r.issue_id() == &ready_sub_id)
                .unwrap();
            let sub_actions = app.available_actions();
            assert!(sub_actions.start_parent);
            terminal.draw(|f| render(f, &app)).unwrap();
            let screen = screen_text(&terminal);
            let footer = footer_line(&screen);
            assert!(footer.contains("s start"), "footer: {footer}");
            assert!(screen.contains("Press s to start Sub Issue"));

            app.start_selected_parent();
            assert_eq!(
                app.state().issue_by_id(&ready_sub_id).unwrap().status,
                IssueStatus::InProgress
            );
        }

        // 3) CORE-101 (InReview, PR exists, no conflicts) -> Approve available, Create PR & Conflicts hidden
        let core101 = issue_id_by_key(&app, "CORE-101");
        app.tree_idx = app
            .tree_rows()
            .iter()
            .position(|r| r.issue_id() == &core101)
            .unwrap();
        app.detail_tab = DetailTab::Overview;
        let clean_actions = app.available_actions();
        assert!(clean_actions.approve);
        assert!(!clean_actions.create_pr);
        assert!(!clean_actions.resolve_conflicts);
        terminal.draw(|f| render(f, &app)).unwrap();
        let clean_screen = screen_text(&terminal);
        assert!(clean_screen.contains("A Approve & merge"));
        assert!(!clean_screen.contains("M Resolve conflicts"));
        assert!(!clean_screen.contains("P Create PR"));

        // 4) Simulate merge conflict on CORE-101 -> Approve is blocked and hidden everywhere; M is shown
        app.detail_tab = DetailTab::Diff;
        app.ensure_diff_loaded();
        app.cached_diff
            .as_mut()
            .unwrap()
            .conflict_files
            .push("src/auth/mod.rs".into());

        let conflict_actions = app.available_actions();
        assert!(!conflict_actions.approve);
        assert!(conflict_actions.resolve_conflicts);

        // Pressing A refuses to open Approve modal and explains why
        app.open_approve_modal();
        assert!(app.review_modal.is_none());
        let toast_msg = app.toast.as_ref().map(|(m, _)| m.as_str()).unwrap_or("");
        assert!(
            toast_msg.contains("Cannot approve") && toast_msg.contains("src/auth/mod.rs"),
            "unexpected toast: {toast_msg}"
        );

        // Diff tab and Footer hide Approve and highlight Resolve conflicts
        app.toast = None;
        terminal.draw(|f| render(f, &app)).unwrap();
        let diff_screen = screen_text(&terminal);
        assert!(diff_screen.contains("M resolve conflicts"));
        assert!(diff_screen.contains("Approve is disabled until conflicts are resolved"));
        assert!(!diff_screen.contains("A approve"));
        let diff_footer = footer_line(&diff_screen);
        assert!(diff_footer.contains("M conflicts"), "footer: {diff_footer}");
        assert!(!diff_footer.contains("A approve"), "footer: {diff_footer}");

        // Overview tab also hides Approve and shows M Resolve conflicts
        app.detail_tab = DetailTab::Overview;
        terminal.draw(|f| render(f, &app)).unwrap();
        let overview_screen = screen_text(&terminal);
        assert!(overview_screen.contains("! MERGE CONFLICT"));
        assert!(overview_screen.contains("M Resolve conflicts"));
        assert!(!overview_screen.contains("A Approve"));
    }

    #[test]
    fn overview_shows_completed_worker_report() {
        let backend = TestBackend::new(140, 50);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(ViewMode::Tree);
        let core101 = issue_id_by_key(&app, "CORE-101");
        app.tree_idx = app
            .tree_rows()
            .iter()
            .position(|r| r.issue_id() == &core101)
            .unwrap();
        app.detail_tab = DetailTab::Overview;

        terminal.draw(|f| render(f, &app)).unwrap();
        let screen = screen_text(&terminal);
        assert!(screen.contains("Worker Report"), "{screen}");
        assert!(
            screen.contains("cargo test auth::oidc: 14 passed"),
            "{screen}"
        );
    }

    fn screen_text(terminal: &Terminal<TestBackend>) -> String {
        let buf = terminal.backend().buffer();
        let area = buf.area;
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buf[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn header_shows_hidden_backlog_and_footer_offers_todo_on_backlog_issue() {
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.tree_idx = app
            .tree_rows()
            .iter()
            .position(|r| app.state().issue_by_id(r.issue_id()).unwrap().key == "CORE-123")
            .unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let rows = buffer_rows(&terminal);
        assert!(rows[38].contains("T todo"), "{}", rows[38]);
        assert!(!screen_text(&terminal).contains("backlog hidden"));

        app.toggle_backlog_visible();
        app.toast = None;
        terminal.draw(|f| render(f, &app)).unwrap();
        assert!(screen_text(&terminal).contains("backlog hidden"));
    }

    #[test]
    fn footer_shows_search_input_while_typing_and_query_after_enter() {
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.start_search();
        app.handle_paste("jwks");
        terminal.draw(|f| render(f, &app)).unwrap();
        let rows = buffer_rows(&terminal);
        let footer = &rows[38];
        assert!(footer.contains("/jwks"), "{footer}");
        assert!(footer.contains("esc"), "{footer}");
        // Hardware cursor sits right after the query for IME input.
        let cursor = terminal.get_cursor_position().unwrap();
        assert_eq!(cursor.y, 38);
        let slash_x = footer.find("/jwks").unwrap() as u16;
        assert_eq!(cursor.x, slash_x + 5);

        app.handle_search_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        terminal.draw(|f| render(f, &app)).unwrap();
        let footer = &buffer_rows(&terminal)[38];
        assert!(footer.contains("/jwks"), "{footer}");
        assert!(footer.contains("esc clear"), "{footer}");
        assert!(!footer.contains("fold"), "{footer}");

        // No hits leaves Tree and Board empty without panicking.
        app.search.clear();
        app.start_search();
        app.handle_paste("zzz-no-such-task");
        for view in [ViewMode::Tree, ViewMode::Board] {
            app.set_view(view);
            assert!(app.selected_issue_id().is_none());
            terminal.draw(|f| render(f, &app)).unwrap();
        }
    }

    fn issue_id_by_key(app: &App, key: &str) -> kura_core::IssueId {
        app.state()
            .issues
            .iter()
            .find(|i| i.key == key)
            .map(|i| i.id.clone())
            .unwrap()
    }

    fn wait_for_worker(app: &mut App, issue_id: &kura_core::IssueId) {
        for _ in 0..30 {
            if app
                .state()
                .sessions
                .iter()
                .any(|s| &s.issue_id == issue_id && s.role == kura_core::SessionRole::SubWorker)
            {
                return;
            }
            app.on_tick();
        }
        panic!("no worker session was dispatched for the issue");
    }

    #[test]
    fn board_shows_parent_without_sub_issues_and_starts_it() {
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        let childless = issue_id_by_key(&app, "CLI-50");
        app.set_view(ViewMode::Board);

        let cols = app.board_columns();
        for key in ["CORE-100", "CORE-120", "CLI-42"] {
            let id = issue_id_by_key(&app, key);
            assert!(
                cols.iter().flatten().all(|c| c != &id),
                "{key} has sub-issues"
            );
        }
        app.board_col = 1;
        app.board_row = cols[1]
            .iter()
            .position(|id| id == &childless)
            .expect("Ready parent without sub-issues is Queued");
        terminal.draw(|f| render(f, &app)).unwrap();
        assert!(screen_text(&terminal).contains("CLI-50"));

        app.open_attention_for_selection();
        assert_eq!(
            app.state().issue_by_id(&childless).unwrap().status,
            kura_core::IssueStatus::InProgress
        );
        terminal.draw(|f| render(f, &app)).unwrap();
        let starting_spinner = spinner_char(app.state().tick_count);
        assert!(
            screen_text(&terminal)
                .lines()
                .any(|l| l.contains("CLI-50") && l.contains(starting_spinner)),
            "Board card should show spinner while parent orchestrator is awake"
        );
        wait_for_worker(&mut app, &childless);
        assert!(app.board_columns()[2].contains(&childless));
    }

    #[test]
    fn tree_detail_of_parent_without_sub_issues_shows_its_worker() {
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        let childless = issue_id_by_key(&app, "CLI-50");
        app.set_view(ViewMode::Tree);
        app.tree_idx = app
            .tree_rows()
            .iter()
            .position(|r| r.issue_id() == &childless)
            .unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let before_start = screen_text(&terminal);
        assert!(!before_start.contains("(0/0)"));
        assert!(!before_start.contains("Queued — waiting"));
        let childless_row = before_start
            .lines()
            .find(|l| l.contains("▎") && l.contains("CLI-50"))
            .unwrap();
        assert!(!childless_row.contains("▾"));
        assert!(!childless_row.contains("(Ready)"));
        assert!(childless_row.contains(IssueStatus::Ready.icon()));

        app.start_selected_parent();
        wait_for_worker(&mut app, &childless);
        assert_eq!(
            app.state().parent_context(&childless).unwrap().state,
            ParentState::Sleeping
        );
        terminal.draw(|f| render(f, &app)).unwrap();
        let running_screen = screen_text(&terminal);
        assert!(running_screen.contains("Recent Logs"));
        let expected_spinner = spinner_char(app.state().tick_count);
        let worker_pct = app
            .state()
            .latest_worker_session_for_issue(&childless)
            .unwrap()
            .progress_pct;
        let running_row = running_screen
            .lines()
            .find(|l| l.contains("▎") && l.contains("CLI-50"))
            .expect("childless parent row should be rendered");
        assert!(
            running_row.contains(expected_spinner)
                && running_row.contains(&format!("{worker_pct}%"))
                && !running_row.contains("(Running)"),
            "childless parent row should render like a Sub Issue while worker is active: {running_row}"
        );

        app.toggle_pause_selected_session();
        terminal.draw(|f| render(f, &app)).unwrap();
        let paused_row = screen_text(&terminal)
            .lines()
            .find(|l| l.contains("▎") && l.contains("CLI-50"))
            .unwrap()
            .to_string();
        assert!(
            paused_row.contains(IssueStatus::InProgress.icon()) && paused_row.contains("paused"),
            "paused childless parent row should show status icon and paused badge: {paused_row}"
        );
        app.toggle_pause_selected_session();

        app.detail_tab = DetailTab::Logs;
        terminal.draw(|f| render(f, &app)).unwrap();
        let logs = screen_text(&terminal);
        assert!(!logs.contains("Sub-Issue Event Stream"));
        assert!(logs.contains("git worktree add"));

        app.detail_tab = DetailTab::Diff;
        app.ensure_diff_loaded();
        terminal.draw(|f| render(f, &app)).unwrap();
        assert!(!screen_text(&terminal).contains("Select a Sub Issue"));
    }

    #[test]
    fn text_input_modals_position_hardware_cursor_accurately_for_ime() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        use ratatui::backend::Backend;

        let backend = TestBackend::new(120, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());

        // 1) ParentMessageModal: empty input -> hardware cursor at prompt end
        app.set_view(ViewMode::Tree);
        app.open_parent_message_modal();
        terminal.draw(|f| render(f, &app)).unwrap();
        let empty_pos = terminal.backend_mut().get_cursor_position().unwrap();

        // Insert 2 Japanese wide chars ("進捗", display width = 4) + 1 ASCII char ('a', width = 1)
        for ch in ['進', '捗', 'a'] {
            app.handle_modal_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        terminal.draw(|f| render(f, &app)).unwrap();
        let typed_pos = terminal.backend_mut().get_cursor_position().unwrap();
        assert_eq!(typed_pos.y, empty_pos.y);
        assert_eq!(typed_pos.x, empty_pos.x + 5);

        // Move left across 'a' (-1) and '捗' (-2)
        app.handle_modal_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        app.handle_modal_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
        terminal.draw(|f| render(f, &app)).unwrap();
        let moved_pos = terminal.backend_mut().get_cursor_position().unwrap();
        assert_eq!(moved_pos.y, empty_pos.y);
        assert_eq!(moved_pos.x, empty_pos.x + 2);

        // Long CJK text exceeding input width still keeps cursor strictly inside terminal width
        app.handle_paste(&"日本語テスト入力".repeat(12));
        terminal.draw(|f| render(f, &app)).unwrap();
        let long_pos = terminal.backend_mut().get_cursor_position().unwrap();
        assert_eq!(long_pos.y, empty_pos.y);
        assert!(long_pos.x < 120);

        // 2) AttentionModal in custom_mode also sets hardware cursor accurately
        app.modal = None;
        app.set_view(ViewMode::Inbox);
        app.open_attention_for_selection();
        app.handle_modal_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
        terminal.draw(|f| render(f, &app)).unwrap();
        let att_empty = terminal.backend_mut().get_cursor_position().unwrap();

        app.handle_paste("承認します");
        terminal.draw(|f| render(f, &app)).unwrap();
        let att_typed = terminal.backend_mut().get_cursor_position().unwrap();
        assert_eq!(att_typed.y, att_empty.y);
        assert_eq!(att_typed.x, att_empty.x + 10);
    }

    #[test]
    fn right_edges_align_across_terminal_widths() {
        for width in [90u16, 101, 127, 140, 155, 193] {
            let backend = TestBackend::new(width, 36);
            let mut terminal = Terminal::new(backend).unwrap();
            let mut app = App::new(KuraEngine::with_demo_data());

            for view in [
                ViewMode::Tree,
                ViewMode::Inbox,
                ViewMode::Board,
                ViewMode::Usage,
            ] {
                app.set_view(view);
                terminal.draw(|f| render(f, &app)).unwrap();

                let buf = terminal.backend().buffer();
                // Outer margin is horizontal=2, vertical=1:
                // Header is at y=1, top border of main panels is at y=3.
                let expected_right_x = width - 3;
                let top_right_cell = buf[(expected_right_x, 3)].symbol();
                assert_eq!(
                    top_right_cell, "╮",
                    "width={width}, view={view:?}: panel right border misaligned"
                );
                // Header is inset by 1 cell inside the panel border so text never overhangs ╮
                assert_eq!(
                    buf[(expected_right_x, 1)].symbol(),
                    " ",
                    "width={width}, view={view:?}: header should not overhang right border"
                );
                assert_ne!(
                    buf[(expected_right_x - 1, 1)].symbol(),
                    " ",
                    "width={width}, view={view:?}: header right edge should align inside border"
                );
            }
        }
    }

    #[test]
    fn archived_issues_are_hidden_from_tree_board_and_inbox() {
        let mut snapshot = kura_core::seed::demo_snapshot();
        // Archive parent CORE-120 (which has sub-issues CORE-121 with pending attention & CORE-122 running)
        // and archive sub-issue CORE-101 under active parent CORE-100.
        for issue in &mut snapshot.issues {
            if issue.key == "CORE-120" || issue.key == "CORE-101" {
                issue.status = IssueStatus::Archived;
            }
        }
        let repos = snapshot
            .repos
            .iter()
            .map(|r| kura_core::config::RepoConfig {
                id: r.id.0.clone(),
                name: r.name.clone(),
                path: r.local_path.clone(),
                default_branch: r.default_branch.clone(),
                linear_workspace: None,
                linear_team: r.linear_team.clone(),
                linear_label: None,
                review_mode: None,
            })
            .collect();
        let cfg = kura_core::KuraConfig {
            codex: Default::default(),
            grok: Default::default(),
            linear: kura_core::config::LinearConfig {
                api_key: None,
                api_key_env: "KURA_TEST_UNSET_KEY".into(),
                label: None,
                assignee: vec![],
                sync_interval_secs: 0,
                workspaces: Default::default(),
            },
            harness: Default::default(),
            max_concurrent_workers: None,
            agent_language: None,
            claude: Default::default(),
            antigravity: Default::default(),
            review: Default::default(),
            ui: Default::default(),
            sandbox: Default::default(),
            storage: Default::default(),
            repos,
        };
        let store = kura_core::InMemoryStore::new(snapshot);
        let runner = kura_core::ClaudeCodeRunner::new("claude");
        let engine =
            KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
        let mut app = App::new(engine);

        // Tree rows must hide archived parent CORE-120, its sub-issues CORE-121/122, and archived sub CORE-101
        let tree_keys: Vec<String> = app
            .tree_rows()
            .iter()
            .map(|r| app.state().issue_by_id(r.issue_id()).unwrap().key.clone())
            .collect();
        assert!(tree_keys.iter().any(|k| k == "CORE-100"));
        assert!(tree_keys.iter().any(|k| k == "CORE-102"));
        assert!(!tree_keys.iter().any(|k| k == "CORE-101"));
        assert!(!tree_keys.iter().any(|k| k == "CORE-120"));
        assert!(!tree_keys.iter().any(|k| k == "CORE-121"));
        assert!(!tree_keys.iter().any(|k| k == "CORE-122"));

        // Archived sub-issue CORE-101 still counts toward parent CORE-100's progress
        let p1_id = issue_id_by_key(&app, "CORE-100");
        assert_eq!(app.state().parent_progress(&p1_id), (1, 4));

        // Board columns must hide archived issues and children of archived parents
        let board_keys: Vec<String> = app
            .board_columns()
            .into_iter()
            .flatten()
            .map(|id| app.state().issue_by_id(&id).unwrap().key.clone())
            .collect();
        assert!(!board_keys.iter().any(|k| k == "CORE-101"));
        assert!(!board_keys.iter().any(|k| k == "CORE-120"));
        assert!(!board_keys.iter().any(|k| k == "CORE-121"));
        assert!(!board_keys.iter().any(|k| k == "CORE-122"));

        // Inbox pending attentions must hide attentions belonging to archived parent's sub-issues
        let pending_keys: Vec<String> = app
            .state()
            .pending_attentions(None)
            .iter()
            .map(|a| app.state().issue_by_id(&a.issue_id).unwrap().key.clone())
            .collect();
        assert!(pending_keys.iter().any(|k| k == "CORE-102"));
        assert!(!pending_keys.iter().any(|k| k == "CORE-121"));

        // Render all views to ensure no panic; Tree and Board must not render archived keys at all.
        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        for view in [ViewMode::Tree, ViewMode::Board] {
            app.set_view(view);
            terminal.draw(|f| render(f, &app)).unwrap();
            let text = screen_text(&terminal);
            assert!(
                !text.contains("CORE-120"),
                "view={view:?} should not render archived parent CORE-120"
            );
            assert!(
                !text.contains("CORE-121"),
                "view={view:?} should not render sub-issue CORE-121 of archived parent"
            );
            assert!(
                !text.contains("CORE-122"),
                "view={view:?} should not render sub-issue CORE-122 of archived parent"
            );
        }

        // Inbox renders without panic and hides archived issues from Attention Inbox & Sessions table
        app.set_view(ViewMode::Inbox);
        terminal.draw(|f| render(f, &app)).unwrap();
        let inbox_text = screen_text(&terminal);
        assert!(
            !inbox_text.contains("Attention Inbox (2)"),
            "archived parent's pending attention must not be counted in Inbox"
        );
        assert!(inbox_text.contains("Attention Inbox (1)"));
        assert!(
            !inbox_text.contains("CORE-122  api-server"),
            "archived parent's worker session must not appear in Inbox Sessions table"
        );
        assert!(
            !inbox_text.contains("CORE-101  api-server"),
            "archived sub-issue's worker session must not appear in Inbox Sessions table"
        );
        assert!(inbox_text.contains("CORE-102  api-server"));
    }

    #[test]
    fn inbox_sessions_table_shows_harness_model_and_effort() {
        let mut snapshot = kura_core::seed::demo_snapshot();
        snapshot.sessions[0].backend = kura_core::AgentBackend::ClaudeCode;
        snapshot.sessions[0].model = "sonnet".into();
        snapshot.sessions[0].effort = Some("low".into());
        snapshot.sessions[1].backend = kura_core::AgentBackend::Codex;
        snapshot.sessions[1].model = String::new();
        snapshot.sessions[1].effort = None;

        let repos = snapshot
            .repos
            .iter()
            .map(|r| kura_core::config::RepoConfig {
                id: r.id.0.clone(),
                name: r.name.clone(),
                path: r.local_path.clone(),
                default_branch: r.default_branch.clone(),
                linear_workspace: None,
                linear_team: r.linear_team.clone(),
                linear_label: None,
                review_mode: None,
            })
            .collect();
        let cfg = kura_core::KuraConfig {
            codex: Default::default(),
            grok: Default::default(),
            linear: kura_core::config::LinearConfig {
                api_key: None,
                api_key_env: "KURA_TEST_UNSET_KEY".into(),
                label: None,
                assignee: vec![],
                sync_interval_secs: 0,
                workspaces: Default::default(),
            },
            harness: Default::default(),
            max_concurrent_workers: None,
            agent_language: None,
            claude: Default::default(),
            antigravity: Default::default(),
            review: Default::default(),
            ui: Default::default(),
            sandbox: Default::default(),
            storage: Default::default(),
            repos,
        };
        let store = kura_core::InMemoryStore::new(snapshot);
        let runner = kura_core::ClaudeCodeRunner::new("claude");
        let engine =
            KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

        let mut app = App::new(engine);
        app.set_view(ViewMode::Inbox);
        let backend = TestBackend::new(160, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();

        let text = screen_text(&terminal);
        assert!(text.contains("Harness"), "missing Harness header:\n{text}");
        assert!(text.contains("Model"), "missing Model header:\n{text}");
        assert!(text.contains("Effort"), "missing Effort header:\n{text}");
        assert!(
            text.contains("claude-code") && text.contains("sonnet") && text.contains("low"),
            "expected claude-code / sonnet / low in Sessions table:\n{text}"
        );
        assert!(
            text.contains("codex") && text.contains("default"),
            "expected codex / default in Sessions table:\n{text}"
        );
    }

    #[test]
    fn inbox_includes_review_requests_with_details_and_actions() {
        let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(ViewMode::Inbox);

        // Demo data has 2 pending attentions (CORE-121, CORE-102) + 1 InReview issue (CORE-101)
        assert_eq!(app.inbox_items().len(), 3);

        terminal.draw(|f| render(f, &app)).unwrap();
        let screen = screen_text(&terminal);
        assert!(
            screen.contains("Attention Inbox (3)"),
            "Inbox count should include review requests:\n{screen}"
        );
        assert!(
            screen.contains("REVIEW") && screen.contains("CORE-101"),
            "Review card for CORE-101 should appear in Inbox:\n{screen}"
        );
        assert!(
            screen.contains("1 review"),
            "Header should show pending review count:\n{screen}"
        );

        // Select the review item (index 2: CORE-101)
        app.inbox_idx = 2;
        let actions = app.available_actions();
        assert!(!actions.resolve_attention);
        assert!(actions.view_diff);
        assert!(actions.approve);
        assert!(actions.request_changes);
        assert!(actions.open_viewer);
        assert!(actions.message_parent);

        terminal.draw(|f| render(f, &app)).unwrap();
        let review_screen = screen_text(&terminal);
        assert!(
            review_screen.contains("Review Details"),
            "Right pane should show Review Details:\n{review_screen}"
        );
        assert!(
            review_screen.contains("READY FOR REVIEW"),
            "Review Details should show READY FOR REVIEW:\n{review_screen}"
        );
        assert!(
            review_screen.contains("A approve"),
            "Footer should advertise approve action for review item:\n{review_screen}"
        );

        // Pressing Enter on a review item in Inbox jumps to Tree Diff view for that issue,
        // even if its parent was collapsed.
        let core100 = issue_id_by_key(&app, "CORE-100");
        app.collapsed_parents.insert(core100.clone());
        app.open_attention_for_selection();
        assert_eq!(app.view, ViewMode::Tree);
        assert_eq!(app.detail_tab, DetailTab::Diff);
        assert!(!app.collapsed_parents.contains(&core100));
        assert_eq!(
            app.selected_issue_id(),
            Some(issue_id_by_key(&app, "CORE-101"))
        );

        // Pressing `d` on a review item in Inbox also jumps to Tree Diff view
        app.set_view(ViewMode::Inbox);
        app.inbox_idx = 2;
        app.detail_tab = DetailTab::Overview;
        app.open_diff_for_selection();
        assert_eq!(app.view, ViewMode::Tree);
        assert_eq!(app.detail_tab, DetailTab::Diff);
        assert_eq!(
            app.selected_issue_id(),
            Some(issue_id_by_key(&app, "CORE-101"))
        );

        // Approving a review item directly from Inbox removes it from the Inbox
        app.set_view(ViewMode::Inbox);
        app.inbox_idx = 2;
        app.open_approve_modal();
        assert!(matches!(
            app.review_modal,
            Some(crate::app::ReviewModal::Approve { .. })
        ));
        app.handle_review_modal_key(crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Enter,
            crossterm::event::KeyModifiers::NONE,
        ));
        assert!(app.review_modal.is_none());
        assert_eq!(app.inbox_items().len(), 2);
        assert_eq!(app.inbox_idx, 1);
    }

    #[test]
    fn parent_message_modal_scrolls_accurately_with_wrapped_cjk_and_long_tokens() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        use kura_core::Command;

        let mut engine = KuraEngine::with_demo_data();
        let parent_id = engine.state().parent_issues(None)[0].id.clone();

        // Send messages with CJK text mixed with long non-breaking paths/identifiers so
        // word wrapping produces significantly more visual lines than naive width / cols.
        let messages = [
            "FIRST_MSG_TOP_MARKER main の作業ツリーに `crates/kura-tui/src/app.rs` の `attach_selected_worker` (927行目) と `plan_attach` (1772行目) があります。確認をお願いします。",
            "2番目のメッセージ: `kura/six-27` の4コミットと main の差分は空です。`worktree_path_and_very_long_identifier_name_without_spaces` も null なので片付け済みです。",
            "3番目のメッセージ:\n1. 別のチェックアウトや古いビルドを見ている可能性 `cargo build --workspace --all-targets`\n2. 手元の main が古い可能性 `git log --oneline`\n3. LAST_MSG_BOTTOM_MARKER_END",
        ];
        for msg in messages {
            engine
                .dispatch(Command::SendParentMessage {
                    issue_id: parent_id.clone(),
                    message: msg.to_string(),
                })
                .unwrap();
        }
        // Clear any trailing demo reply? No, let's check the very last line of the last message!
        let last_msg_tail = engine
            .state()
            .parent_context(&parent_id)
            .unwrap()
            .messages
            .last()
            .unwrap()
            .content
            .lines()
            .last()
            .unwrap()
            .trim()
            .to_string();
        let last_tail_marker: String = last_msg_tail
            .chars()
            .rev()
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();

        let backend = TestBackend::new(96, 26);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(engine);
        app.set_view(ViewMode::Tree);
        app.open_parent_message_modal();

        // 1) Initial render is pinned to bottom: the very bottom of the last message must be visible.
        terminal.draw(|f| render(f, &app)).unwrap();
        let bottom_screen = screen_text(&terminal);
        assert!(
            bottom_screen.contains("LAST_MSG_BOTTOM_MARKER_END")
                || bottom_screen.contains(&last_tail_marker),
            "bottom of message log should not be clipped:\n{bottom_screen}"
        );
        assert!(
            bottom_screen.contains(&last_tail_marker),
            "tail of the latest message (`{last_tail_marker}`) must be visible at bottom:\n{bottom_screen}"
        );
        assert!(
            bottom_screen.contains('█'),
            "scrollbar thumb should render when message history overflows"
        );

        // 2) Scroll up to the very top (the seeded first message of CORE-100).
        for _ in 0..40 {
            app.handle_modal_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
        }
        terminal.clear().unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let top_screen = screen_text(&terminal);
        assert!(
            top_screen.contains("CORE-104"),
            "scrolling up should reach the top of the message log:\n{top_screen}"
        );

        // 3) Pressing Up many extra times at top must be clamped (no deadzone on next Down).
        let offset_at_top = match app.modal.as_ref().unwrap() {
            ActiveModal::ParentMessage(m) => m.scroll_offset(),
            _ => unreachable!(),
        };
        assert!(offset_at_top > 0);
        for _ in 0..50 {
            app.handle_modal_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
        }
        let offset_after_extra_up = match app.modal.as_ref().unwrap() {
            ActiveModal::ParentMessage(m) => m.scroll_offset(),
            _ => unreachable!(),
        };
        assert_eq!(offset_after_extra_up, offset_at_top);

        app.handle_modal_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        let offset_after_one_down = match app.modal.as_ref().unwrap() {
            ActiveModal::ParentMessage(m) => m.scroll_offset(),
            _ => unreachable!(),
        };
        assert_eq!(offset_after_one_down, offset_at_top - 1);

        // 4) PageDown back to the bottom restores the tail marker.
        for _ in 0..40 {
            app.handle_modal_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
        }
        terminal.clear().unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let back_to_bottom = screen_text(&terminal);
        assert!(
            back_to_bottom.contains(&last_tail_marker),
            "scrolling back down should show the bottom of the message log:\n{back_to_bottom}"
        );
    }

    #[test]
    fn tree_adds_blank_line_between_parents_but_not_sub_issues() {
        let backend = TestBackend::new(140, 40);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(ViewMode::Tree);

        // Collapse CLI-42 so it sits directly above standalone parent CLI-50,
        // while keeping CORE-100, CORE-120, and CLI-60 expanded.
        app.collapsed_parents
            .insert(kura_core::IssueId("issue-cli-42".into()));

        terminal.draw(|f| render(f, &app)).unwrap();
        let screen = screen_text(&terminal);
        let lines: Vec<&str> = screen.lines().collect();
        let line_of = |key: &str| {
            lines
                .iter()
                .position(|l| {
                    // Inspect only the left Tasks pane so Detail pane text never matches.
                    let left_pane: String = l.chars().take(60).collect();
                    left_pane.contains(key)
                })
                .unwrap_or_else(|| panic!("{key} should be visible in tree pane:\n{screen}"))
        };

        // Parent -> Sub and Sub -> Sub stay compact without blank lines.
        let core_100 = line_of("CORE-100");
        let core_101 = line_of("CORE-101");
        assert_eq!(
            core_101,
            core_100 + 1,
            "no blank line expected between parent and sub:\n{screen}"
        );
        assert_eq!(
            line_of("CORE-102"),
            core_101 + 1,
            "no blank line expected between sub rows:\n{screen}"
        );

        // Every Parent row after the first is preceded by a blank line.
        assert_eq!(
            line_of("CORE-120"),
            line_of("CORE-104") + 2,
            "blank line expected before CORE-120:\n{screen}"
        );
        assert_eq!(
            line_of("CLI-42"),
            line_of("CORE-123") + 2,
            "blank line expected before CLI-42:\n{screen}"
        );
        assert_eq!(
            line_of("CLI-50"),
            line_of("CLI-42") + 2,
            "blank line expected before CLI-50:\n{screen}"
        );
        assert_eq!(
            line_of("CLI-60"),
            line_of("CLI-50") + 2,
            "blank line expected before CLI-60:\n{screen}"
        );
    }

    #[test]
    fn overview_latest_message_and_parent_memo_render_markdown_with_line_breaks() {
        let mut snapshot = kura_core::seed::demo_snapshot();
        let parent_id = snapshot.issues[0].id.clone();
        let ctx = snapshot
            .parent_contexts
            .iter_mut()
            .find(|c| c.issue_id == parent_id)
            .expect("parent context exists");
        ctx.summary = "## 進捗\n- **SIX-40** (`O` キー) 完了\n- `SIX-41` 確認中".into();
        ctx.plan = vec![
            "[x] **Step 1**: `main.rs` 更新".into(),
            "[!] `tree_view.rs` の確認".into(),
        ];
        ctx.decisions = vec!["**Markdown** を `ratatui` の `Line` に変換する".into()];
        ctx.messages.push(kura_core::ParentMessage {
            sender: kura_core::ParentMessageSender::Parent,
            content: "ソースコードを確認したところ、`main` に入っている。\n- **SIX-40 (`O` で Linear を開く)**: `30848e3b`\n1. **バイナリ未再ビルド**: 再起動が必要".into(),
            timestamp: chrono::Utc::now(),
            delivered: true,
        });

        let repos = snapshot
            .repos
            .iter()
            .map(|r| kura_core::config::RepoConfig {
                id: r.id.0.clone(),
                name: r.name.clone(),
                path: r.local_path.clone(),
                default_branch: r.default_branch.clone(),
                linear_workspace: None,
                linear_team: r.linear_team.clone(),
                linear_label: None,
                review_mode: None,
            })
            .collect();
        let cfg = kura_core::KuraConfig {
            codex: Default::default(),
            grok: Default::default(),
            linear: kura_core::config::LinearConfig {
                api_key: None,
                api_key_env: "KURA_TEST_UNSET_KEY".into(),
                label: None,
                assignee: vec![],
                sync_interval_secs: 0,
                workspaces: Default::default(),
            },
            harness: Default::default(),
            max_concurrent_workers: None,
            agent_language: None,
            claude: Default::default(),
            antigravity: Default::default(),
            review: Default::default(),
            ui: Default::default(),
            sandbox: Default::default(),
            storage: Default::default(),
            repos,
        };
        let store = kura_core::InMemoryStore::new(snapshot);
        let runner = kura_core::ClaudeCodeRunner::new("claude");
        let engine =
            KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

        let mut app = App::new(engine);
        app.set_view(ViewMode::Tree);
        app.detail_tab = DetailTab::Overview;

        let backend = TestBackend::new(160, 46);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();

        let overview_rows = buffer_rows(&terminal);
        let overview_text = overview_rows.join("\n");
        assert!(
            !overview_text.contains("**SIX-40"),
            "bold markers should be stripped in Overview:\n{overview_text}"
        );
        assert!(
            !overview_text.contains("`main`"),
            "inline code backticks should be stripped in Overview:\n{overview_text}"
        );
        let bullet_row = overview_rows
            .iter()
            .position(|r| r.contains("• SIX-40 (") && r.contains("30848e3b"))
            .unwrap_or_else(|| {
                panic!("bullet list line should render separately:\n{overview_text}")
            });
        let numbered_row = overview_rows
            .iter()
            .position(|r| r.contains("1. ") && r.contains("再 起 動"))
            .unwrap_or_else(|| {
                panic!("numbered list line should render separately:\n{overview_text}")
            });
        assert!(
            numbered_row > bullet_row,
            "numbered list must appear on a later line than bullet list:\n{overview_text}"
        );

        // Switch to Parent Memo tab and verify Summary, Plan, Decisions, and Messages
        app.detail_tab = DetailTab::ParentMemo;
        terminal.clear().unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();

        let memo_rows = buffer_rows(&terminal);
        let memo_text = memo_rows.join("\n");
        assert!(
            !memo_text.contains("**"),
            "bold markers should be stripped in Parent Memo:\n{memo_text}"
        );
        assert!(
            !memo_text.contains('`'),
            "backticks should be stripped in Parent Memo:\n{memo_text}"
        );
        assert!(
            memo_text.contains("進 捗") && !memo_text.contains("## "),
            "heading prefix should be stripped in Parent Memo summary:\n{memo_text}"
        );
        assert!(
            memo_text.contains("✓ Step 1: main.rs"),
            "completed plan step should render formatted:\n{memo_text}"
        );
        assert!(
            memo_text.contains("· Markdown ") && memo_text.contains("ratatui"),
            "decision should render formatted:\n{memo_text}"
        );
        let memo_bullet_row = memo_rows
            .iter()
            .position(|r| r.contains("• SIX-40 (") && r.contains("30848e3b"))
            .unwrap_or_else(|| panic!("message bullet list missing in Parent Memo:\n{memo_text}"));
        let memo_numbered_row = memo_rows
            .iter()
            .position(|r| r.contains("1. ") && r.contains("再 起 動"))
            .unwrap_or_else(|| {
                panic!("message numbered list missing in Parent Memo:\n{memo_text}")
            });
        assert!(
            memo_numbered_row > memo_bullet_row,
            "message lines must keep line breaks in Parent Memo:\n{memo_text}"
        );
    }

    #[test]
    fn japanese_ui_renders_all_views_and_modals_and_keeps_hitboxes() {
        let logical_screen = |terminal: &Terminal<TestBackend>| -> String {
            let buf = terminal.backend().buffer();
            (0..buf.area.height)
                .map(|y| {
                    let mut row = String::new();
                    let mut x = 0;
                    while x < buf.area.width {
                        let sym = buf[(x, y)].symbol();
                        row.push_str(sym);
                        x += Span::raw(sym).width().max(1) as u16;
                    }
                    row
                })
                .collect::<Vec<_>>()
                .join("\n")
        };

        let mut app = App::with_backend_and_config(
            crate::backend::KuraBackend::local(KuraEngine::with_demo_data()),
            kura_core::ReviewConfig::default(),
            std::collections::HashMap::new(),
            kura_core::UiConfig {
                show_backlog: true,
                language: "ja".into(),
            },
        );
        let backend = TestBackend::new(140, 40);
        let mut terminal = Terminal::new(backend).unwrap();

        // Tree view & detail tabs
        for tab in [
            DetailTab::Overview,
            DetailTab::Logs,
            DetailTab::ParentMemo,
            DetailTab::Diff,
        ] {
            app.detail_tab = tab;
            app.ensure_diff_loaded();
            terminal.draw(|f| render(f, &app)).unwrap();
        }
        app.detail_tab = DetailTab::Overview;
        terminal.draw(|f| render(f, &app)).unwrap();
        let tree_screen = logical_screen(&terminal);
        assert!(tree_screen.contains("ツリー"), "{tree_screen}");
        assert!(tree_screen.contains("タスク"), "{tree_screen}");
        assert!(tree_screen.contains("概要"), "{tree_screen}");
        assert!(tree_screen.contains("親メモ"), "{tree_screen}");
        assert!(tree_screen.contains("全リポジトリ"), "{tree_screen}");

        // Verify CJK mouse hitbox for "2 受信箱" switches view to Inbox
        let header_y = 1u16;
        let inbox_hit = app
            .hit_map
            .rect_for(MouseTarget::View(ViewMode::Inbox))
            .expect("Inbox view tab hitbox recorded");
        assert_eq!(inbox_hit.y, header_y);
        // "2 受信箱" = '2'(1) + ' '(1) + 3 CJK chars(6) = 8 display cells (not 11 UTF-8 bytes)
        assert_eq!(inbox_hit.width, 8);

        // Inbox view
        app.set_view(ViewMode::Inbox);
        terminal.draw(|f| render(f, &app)).unwrap();
        let inbox_screen = logical_screen(&terminal);
        assert!(inbox_screen.contains("確認待ち受信箱"), "{inbox_screen}");
        assert!(inbox_screen.contains("セッション"), "{inbox_screen}");
        assert!(inbox_screen.contains("アクティビティ"), "{inbox_screen}");

        // Board view
        app.set_view(ViewMode::Board);
        terminal.draw(|f| render(f, &app)).unwrap();
        let board_screen = logical_screen(&terminal);
        assert!(board_screen.contains("要確認"), "{board_screen}");
        assert!(board_screen.contains("実行中"), "{board_screen}");

        // Usage view
        app.set_view(ViewMode::Usage);
        terminal.draw(|f| render(f, &app)).unwrap();
        let usage_screen = logical_screen(&terminal);
        assert!(usage_screen.contains("総消費量"), "{usage_screen}");
        assert!(usage_screen.contains("イシュー別使用量"), "{usage_screen}");

        // Help modal
        app.show_help = true;
        terminal.draw(|f| render(f, &app)).unwrap();
        let help_screen = logical_screen(&terminal);
        assert!(help_screen.contains("ヘルプ"), "{help_screen}");
        assert!(help_screen.contains("キー操作一覧"), "{help_screen}");
    }

    #[test]
    fn notifications_modal_lists_history_newest_first_and_closes_on_esc() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let mut app = App::new(KuraEngine::with_demo_data());
        app.record_notification_history_for_test(&[
            ("SIX-1", "first finished"),
            ("SIX-2", "second needs decision"),
        ]);
        app.open_notifications_modal();
        assert!(matches!(app.modal, Some(ActiveModal::Notifications(_))));

        let backend = TestBackend::new(120, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let screen = screen_text(&terminal);
        let newest = screen.find("second needs decision").expect(&screen);
        let oldest = screen.find("first finished").expect(&screen);
        assert!(newest < oldest, "newest first:\n{screen}");

        app.handle_modal_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.modal.is_none());
    }

    #[test]
    fn notifications_modal_shows_placeholder_when_history_is_empty() {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.open_notifications_modal();
        let backend = TestBackend::new(120, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        assert!(screen_text(&terminal).contains("No notifications yet"));
    }

    #[test]
    fn worker_config_modal_switches_harness_model_effort_and_updates_header() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let mut app = App::new(KuraEngine::with_demo_data());
        app.open_worker_config_modal();
        assert!(matches!(app.modal, Some(ActiveModal::WorkerConfig(_))));

        // Render modal before applying
        let backend = TestBackend::new(120, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let modal_text = buffer_rows(&terminal).join("\n");
        assert!(modal_text.contains("Worker Settings (Runtime Override)"));
        assert!(modal_text.contains("[claude-code]"));

        // Cycle harness twice: claude-code -> antigravity -> codex
        app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        // Move to Model field, clear and type custom model
        app.handle_modal_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert!(app.is_text_input_active());
        app.handle_modal_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        for ch in "gpt-6.2-custom".chars() {
            app.handle_modal_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        // Move to Effort field and select "high" (default -> low -> medium -> high)
        app.handle_modal_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert!(!app.is_text_input_active());
        app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
        // Apply with Enter
        app.handle_modal_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.modal.is_none());

        let ws = &app.state().worker_settings;
        assert!(ws.overridden);
        assert_eq!(ws.harness, kura_core::AgentBackend::Codex);
        assert_eq!(ws.model, "gpt-6.2-custom");
        assert_eq!(ws.effort.as_deref(), Some("high"));

        // Header shows the active runtime worker override
        terminal.clear().unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let header = &buffer_rows(&terminal)[1];
        assert!(
            header.contains("worker codex/gpt-6.2-custom (high)"),
            "expected worker override in header, got: {header}"
        );

        // Re-open modal and Ctrl+R resets back to config defaults
        app.open_worker_config_modal();
        app.handle_modal_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        assert!(app.modal.is_none());
        assert!(!app.state().worker_settings.overridden);
        assert_eq!(
            app.state().worker_settings.harness,
            kura_core::AgentBackend::ClaudeCode
        );
    }

    #[test]
    fn tree_live_activity_strip_and_overview_prioritize_running_progress() {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(ViewMode::Tree);
        let running_id = app
            .state()
            .sessions
            .iter()
            .find(|s| s.status == SessionStatus::Running)
            .map(|s| s.issue_id.clone())
            .expect("demo has a running worker");
        let running_key = app.state().issue_by_id(&running_id).unwrap().key.clone();
        app.select_issue_in_tree(&running_id);

        let mut terminal = Terminal::new(TestBackend::new(150, 36)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = screen_text(&terminal);

        assert!(
            text.contains("Live ("),
            "Tree view should render Live activity strip when workers are running:\n{text}"
        );
        assert!(
            text.contains("Now       ▸"),
            "Overview should highlight current activity for a running worker:\n{text}"
        );
        let worker_pos = text.find("Worker Session").expect("Worker Session heading");
        let desc_pos = text.find("Description").expect("Description heading");
        assert!(
            worker_pos < desc_pos,
            "Active Worker Session should appear above Description"
        );
        assert!(text.contains(&running_key));
    }

    #[test]
    fn logs_tab_auto_tails_and_scrolls_up_from_bottom() {
        // 1. Running session in demo mode displays LIVE badge in Logs tab.
        let mut demo_app = App::new(KuraEngine::with_demo_data());
        demo_app.set_view(ViewMode::Tree);
        let running_id = demo_app
            .state()
            .sessions
            .iter()
            .find(|s| s.status == SessionStatus::Running)
            .map(|s| s.issue_id.clone())
            .expect("demo has a running worker");
        demo_app.select_issue_in_tree(&running_id);
        demo_app.detail_tab = crate::app::DetailTab::Logs;
        let mut terminal = Terminal::new(TestBackend::new(140, 26)).unwrap();
        terminal.draw(|f| render(f, &demo_app)).unwrap();
        let demo_logs = screen_text(&terminal);
        assert!(
            demo_logs.contains("LIVE"),
            "Running logs tab should show LIVE indicator:\n{demo_logs}"
        );

        // 2. Long log stream auto-tails to the newest entry and scrolls up with K.
        let mut snapshot = kura_core::seed::demo_snapshot();
        let sess = snapshot
            .sessions
            .iter_mut()
            .find(|s| s.status == SessionStatus::Running)
            .expect("running session");
        let issue_id = sess.issue_id.clone();
        sess.logs = (0..50)
            .map(|i| kura_core::LogEntry {
                timestamp: chrono::Utc::now(),
                level: kura_core::LogLevel::Tool,
                message: format!("Step #{i:02} executing"),
            })
            .collect();

        let cfg = kura_core::KuraConfig {
            linear: kura_core::config::LinearConfig {
                api_key: None,
                api_key_env: "KURA_TEST_UNSET_KEY".into(),
                label: None,
                assignee: vec![],
                sync_interval_secs: 0,
                workspaces: Default::default(),
            },
            ..Default::default()
        };
        let store = kura_core::InMemoryStore::new(snapshot);
        let runner = kura_core::ClaudeCodeRunner::new("claude");
        let engine =
            KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
        let mut app = App::new(engine);
        app.set_view(ViewMode::Tree);
        app.select_issue_in_tree(&issue_id);
        app.detail_tab = crate::app::DetailTab::Logs;

        terminal.clear().unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let at_bottom = screen_text(&terminal);
        assert!(
            at_bottom.contains("Step #49 executing"),
            "Logs tab should auto-tail to the newest entry:\n{at_bottom}"
        );
        assert!(
            !at_bottom.contains("Step #00 executing"),
            "Oldest entry should be scrolled off-screen at the bottom"
        );

        // Scroll up multiple times to reach earlier entries
        for _ in 0..15 {
            app.scroll_diff_up();
        }
        terminal.clear().unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let scrolled_up = screen_text(&terminal);
        assert!(
            scrolled_up.contains("↑ +"),
            "Scrolled logs tab should show scroll-up indicator:\n{scrolled_up}"
        );
        assert!(
            scrolled_up.contains("Step #00 executing"),
            "Scrolling up should reveal earliest log entries:\n{scrolled_up}"
        );
    }
}
