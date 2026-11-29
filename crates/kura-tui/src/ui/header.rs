use super::{fit_display_width, push_hit};
use crate::app::{App, ViewMode};
use crate::mouse::MouseTarget;
use crate::notification::NotificationLevel;
use kura_core::{HeartbeatState, ParentState, SessionStatus};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

const ALL_VIEWS: [ViewMode; 6] = [
    ViewMode::Tree,
    ViewMode::Inbox,
    ViewMode::Board,
    ViewMode::Timeline,
    ViewMode::Usage,
    ViewMode::Settings,
];

/// Index where utility views (`Usage`, `Settings`) start after the 4 operational tabs.
const UTILITY_SPLIT_IDX: usize = 4;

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
    let running_workers = state
        .sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count();
    let active_agents = running_workers + awake_parents;

    // Right: exception-first telemetry — only surface active filters, running agents,
    // pending human items, or anomalies. Track offsets for clickable chips.
    let mut right: Vec<Span> = Vec::new();
    let mut repo_span_range: Option<(u16, u16)> = None;
    let mut inbox_span_start: Option<u16> = None;
    let mut inbox_span_end: u16 = 0;

    let push_sep = |spans: &mut Vec<Span>| {
        if !spans.is_empty() {
            spans.push(Span::raw("  "));
        }
    };
    let cur_width = |spans: &[Span]| -> u16 { Line::from(spans.to_vec()).width() as u16 };

    if app.repo_filter.is_some() {
        let chip = format!("[{}]", app.active_repo_filter_label());
        let start = cur_width(&right);
        let w = Span::raw(&chip).width() as u16;
        right.push(Span::styled(chip, Style::default().fg(Color::Cyan)));
        repo_span_range = Some((start, w));
    }

    if !app.backlog_visible {
        push_sep(&mut right);
        right.push(Span::styled(
            t.header_backlog_hidden(),
            Style::default().fg(Color::Yellow),
        ));
    }

    if state.worker_settings.overridden {
        push_sep(&mut right);
        right.push(Span::styled(
            format!("worker {}", state.worker_settings.compact_label()),
            Style::default().fg(Color::Yellow),
        ));
    }

    if active_agents > 0 {
        push_sep(&mut right);
        right.push(Span::styled(
            format!("● {active_agents}"),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ));
    }

    match state.heartbeat.state {
        HeartbeatState::Running => {
            push_sep(&mut right);
            right.push(Span::styled(
                t.header_hb_run(),
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        HeartbeatState::Error => {
            push_sep(&mut right);
            right.push(Span::styled(
                t.header_hb_err(),
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ));
        }
        _ => {}
    }

    if pending_count > 0 {
        push_sep(&mut right);
        let start = cur_width(&right);
        let text = format!("! {pending_count}");
        let w = Span::raw(&text).width() as u16;
        right.push(Span::styled(
            text,
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
        inbox_span_start = Some(start);
        inbox_span_end = start.saturating_add(w);
    }

    if review_count > 0 {
        push_sep(&mut right);
        let start = cur_width(&right);
        let text = format!("◈ {review_count}");
        let w = Span::raw(&text).width() as u16;
        right.push(Span::styled(
            text,
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ));
        if inbox_span_start.is_none() {
            inbox_span_start = Some(start);
        }
        inbox_span_end = start.saturating_add(w);
    }

    if app.backend.is_disconnected() {
        push_sep(&mut right);
        right.push(Span::styled(
            t.header_daemon_disconnected(),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        ));
    } else if app.backend.is_outdated_daemon() {
        push_sep(&mut right);
        right.push(Span::styled(
            t.header_daemon_outdated(),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    } else if app.backend.is_syncing() {
        push_sep(&mut right);
        right.push(Span::styled("↻", Style::default().fg(Color::Cyan)));
    } else if right.is_empty() {
        right.push(Span::styled("✓", Style::default().fg(Color::Green)));
    }

    let right_line = Line::from(right);
    let right_width = (right_line.width() as u16).min(area.width);

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Fill(1), Constraint::Length(right_width)])
        .split(area);

    // Register clickable hits on right-side chips.
    if let Some((offset, w)) = repo_span_range {
        push_hit(
            app,
            cols[1],
            Rect::new(cols[1].x.saturating_add(offset), cols[1].y, w, 1),
            MouseTarget::HeaderRepoFilter,
        );
    }
    if let Some(start) = inbox_span_start {
        let w = inbox_span_end.saturating_sub(start);
        if w > 0 {
            push_hit(
                app,
                cols[1],
                Rect::new(cols[1].x.saturating_add(start), cols[1].y, w, 1),
                MouseTarget::HeaderInboxJump,
            );
        }
    }

    // Left: clean wordmark + 4 operational tabs · 2 utility tabs (Usage, Settings)
    let mut left = vec![
        Span::styled(
            "kura",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw("   "),
    ];

    for (idx, view) in ALL_VIEWS.iter().enumerate() {
        if idx == UTILITY_SPLIT_IDX {
            left.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        } else if idx > 0 {
            left.push(Span::raw("  "));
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
                .fg(Color::Green)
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

    // Row 1: all 6 view tabs with a subtle `·` between operational (1-4) and utility (5-6) views
    let avail = usize::from(rows[1].width);
    let full_labels: Vec<String> = ALL_VIEWS
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{} {}", i + 1, t.view_name(*v)))
        .collect();
    let short_labels: Vec<String> = ALL_VIEWS
        .iter()
        .enumerate()
        .map(|(i, v)| format!("{}{}", i + 1, t.view_short_name(*v)))
        .collect();
    // 4 normal gaps + 1 split gap ("  ·  " = 5 for full, " · " = 3 for short)
    let full_total: usize = full_labels.iter().map(|s| Span::raw(s).width()).sum::<usize>() + 4 * 2 + 5;
    let short_total: usize =
        short_labels.iter().map(|s| Span::raw(s).width()).sum::<usize>() + 4 + 3;

    let (labels, sep, split_sep): (Vec<String>, &str, &str) = if full_total <= avail {
        (full_labels, "  ", "  ·  ")
    } else if short_total <= avail {
        (short_labels, " ", " · ")
    } else {
        let minimal = ALL_VIEWS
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
        (minimal, " ", " · ")
    };

    let mut tab_spans: Vec<Span> = Vec::new();
    let mut cursor_x = rows[1].x;
    for (idx, (view, label)) in ALL_VIEWS.iter().zip(labels).enumerate() {
        if idx == UTILITY_SPLIT_IDX {
            tab_spans.push(Span::styled(split_sep, Style::default().fg(Color::DarkGray)));
            cursor_x = cursor_x.saturating_add(Span::raw(split_sep).width() as u16);
        } else if idx > 0 {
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
            let mut spans = vec![
                Span::styled("● ", Style::default().fg(color)),
                Span::styled(
                    format!("{} ", n.issue_key),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
            ];
            if let Some(title) = n
                .issue_title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty() && !n.message.contains(*t))
            {
                spans.push(Span::styled(
                    format!("({}) ", fit_display_width(title, 28)),
                    Style::default().fg(Color::Gray),
                ));
            }
            spans.push(Span::raw(n.message.as_str()));
            Line::from(spans)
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
