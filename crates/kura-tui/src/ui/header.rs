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
    if area.height >= 2 {
        render_compact_header(frame, app, area);
        return;
    }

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
        ViewMode::Timeline,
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

fn render_compact_header(frame: &mut Frame, app: &App, area: Rect) {
    let state = app.state();
    let t = app.t();
    let pending_count = state.pending_attentions(app.repo_filter.as_ref()).len();
    let review_count = state.pending_reviews(app.repo_filter.as_ref()).len();
    let running_workers = state
        .sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count();

    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Length(1)])
        .split(area);

    // Row 0: brand + tappable repo filter on left, compact status badges on right
    let repo_label = if app.repo_filter.is_some() {
        app.active_repo_filter_label()
    } else {
        t.compact_all().to_string()
    };
    let repo_chip = format!("[{repo_label}]");

    let mut right_spans: Vec<Span> = Vec::new();
    let mut inbox_badge_width: u16 = 0;
    if pending_count > 0 {
        let s = format!("!{pending_count}");
        inbox_badge_width = inbox_badge_width.saturating_add(Span::raw(&s).width() as u16);
        right_spans.push(Span::styled(
            s,
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if review_count > 0 {
        if !right_spans.is_empty() {
            right_spans.push(Span::raw(" "));
            inbox_badge_width = inbox_badge_width.saturating_add(1);
        }
        let s = format!("◈{review_count}");
        inbox_badge_width = inbox_badge_width.saturating_add(Span::raw(&s).width() as u16);
        right_spans.push(Span::styled(
            s,
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if running_workers > 0 {
        if !right_spans.is_empty() {
            right_spans.push(Span::raw(" "));
        }
        right_spans.push(Span::styled(
            format!("●{running_workers}"),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if matches!(
        state.heartbeat.state,
        HeartbeatState::Running | HeartbeatState::Error
    ) {
        if !right_spans.is_empty() {
            right_spans.push(Span::raw(" "));
        }
        let (hb, color) = if state.heartbeat.state == HeartbeatState::Error {
            ("HB!", Color::Red)
        } else {
            ("HB", Color::Magenta)
        };
        right_spans.push(Span::styled(
            hb,
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ));
    }
    if app.backend.is_disconnected() {
        if !right_spans.is_empty() {
            right_spans.push(Span::raw(" "));
        }
        right_spans.push(Span::styled(
            "OFF",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ));
    } else if app.backend.is_syncing() {
        if !right_spans.is_empty() {
            right_spans.push(Span::raw(" "));
        }
        right_spans.push(Span::styled("↻", Style::default().fg(Color::Cyan)));
    } else if right_spans.is_empty() {
        right_spans.push(Span::styled("✓", Style::default().fg(Color::Green)));
    }

    let right_line = Line::from(right_spans);
    let right_w = (right_line.width() as u16).min(rows[0].width.saturating_sub(8));
    let top_cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Fill(1), Constraint::Length(right_w)])
        .split(rows[0]);

    let mut left_spans = vec![
        Span::styled(
            "kura",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(" "),
    ];
    let repo_x = top_cols[0].x + Line::from(left_spans.clone()).width() as u16;
    let repo_w = Span::raw(&repo_chip).width() as u16;
    push_hit(
        app,
        top_cols[0],
        Rect::new(repo_x, top_cols[0].y, repo_w, 1),
        MouseTarget::HeaderRepoFilter,
    );
    left_spans.push(Span::styled(
        repo_chip,
        Style::default().fg(if app.repo_filter.is_some() {
            Color::Cyan
        } else {
            Color::DarkGray
        }),
    ));
    if !app.backlog_visible {
        left_spans.push(Span::styled(" -BL", Style::default().fg(Color::Yellow)));
    }
    frame.render_widget(Paragraph::new(Line::from(left_spans)), top_cols[0]);
    frame.render_widget(
        Paragraph::new(right_line).alignment(Alignment::Right),
        top_cols[1],
    );
    if inbox_badge_width > 0 {
        let hit_w = inbox_badge_width.min(top_cols[1].width);
        let hit_x = top_cols[1].x;
        push_hit(
            app,
            top_cols[1],
            Rect::new(hit_x, top_cols[1].y, hit_w, 1),
            MouseTarget::HeaderInboxJump,
        );
    }

    // Row 1: full-width tappable view switcher (fits down to ~32 cols)
    let views = [
        ViewMode::Tree,
        ViewMode::Inbox,
        ViewMode::Board,
        ViewMode::Usage,
        ViewMode::Timeline,
        ViewMode::Settings,
    ];
    let avail = usize::from(rows[1].width);
    let full_labels: Vec<String> = views
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{} {}", i + 1, t.view_name(*v)))
        .collect();
    let short_labels: Vec<String> = views
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{}{}", i + 1, t.view_short_name(*v)))
        .collect();
    let full_total: usize = full_labels.iter().map(|s| Span::raw(s).width()).sum::<usize>() + 10;
    let short_total: usize =
        short_labels.iter().map(|s| Span::raw(s).width()).sum::<usize>() + 5;

    let (labels, sep): (Vec<String>, &str) = if full_total <= avail {
        (full_labels, "  ")
    } else if short_total <= avail {
        (short_labels, " ")
    } else {
        let minimal = views
            .iter()
            .enumerate()
            .map(|(i, v)| {
                if app.view == *v {
                    format!("{}{}", i + 1, t.view_short_name(*v))
                } else {
                    format!("{}", i + 1)
                }
            })
            .collect();
        (minimal, " ")
    };

    let mut tab_spans: Vec<Span> = Vec::new();
    let mut cursor_x = rows[1].x;
    for (idx, (view, label)) in views.iter().zip(labels).enumerate() {
        if idx > 0 {
            tab_spans.push(Span::raw(sep));
            cursor_x = cursor_x.saturating_add(sep.len() as u16);
        }
        let w = Span::raw(&label).width() as u16;
        push_hit(
            app,
            rows[1],
            Rect::new(cursor_x, rows[1].y, w, 1),
            MouseTarget::View(*view),
        );
        if app.view == *view {
            tab_spans.push(Span::styled(
                label,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
            ));
        } else {
            tab_spans.push(Span::styled(label, Style::default().fg(Color::DarkGray)));
        }
        cursor_x = cursor_x.saturating_add(w);
    }
    frame.render_widget(Paragraph::new(Line::from(tab_spans)), rows[1]);
}

pub(super) fn render_notifications(frame: &mut Frame, app: &App, area: Rect) {
    if app.notifications.is_empty() {
        return;
    }
    let compact = area.width < super::COMPACT_WIDTH;
    let area = area.inner(if compact {
        Margin {
            horizontal: 1,
            vertical: 0,
        }
    } else {
        Margin {
            horizontal: 2,
            vertical: 1,
        }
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
    let max_width = if compact { area.width } else { area.width / 2 };
    let width = (content_width + 4)
        .min(max_width)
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
