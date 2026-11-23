use super::push_hit;
use crate::app::{App, ViewMode};
use crate::mouse::MouseTarget;
use crate::notification::NotificationLevel;
use kura_core::{HeartbeatState, ParentState, SessionStatus};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

pub(super) fn render_header(frame: &mut Frame, app: &App, area: Rect) {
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
    let (hb_label, hb_style) = match state.heartbeat.state {
        HeartbeatState::Running => (
            t.header_hb_run(),
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ),
        HeartbeatState::Error => (
            t.header_hb_err(),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ),
        _ if state.heartbeat.enabled => (t.header_hb_on(), Style::default().fg(Color::Green)),
        _ => (t.header_hb_off(), Style::default().fg(Color::DarkGray)),
    };
    right.push(Span::styled(hb_label, hb_style));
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
        ViewMode::Monitor,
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

pub(super) fn render_notifications(frame: &mut Frame, app: &App, area: Rect) {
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
