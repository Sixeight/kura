use super::{centered_rect, modal_padding, register_modal_chrome};
use crate::app::{App, HeartbeatModal};
use crate::mouse::MouseTarget;
use crate::ui::markdown::{
    render_markdown_nonblocking as render_markdown,
    render_markdown_prefixed_nonblocking as render_markdown_prefixed,
};
use crate::ui::{format_local_datetime, format_local_hms, format_tokens, push_hit};
use kura_core::HeartbeatState;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

pub fn render_heartbeat_modal(frame: &mut Frame, app: &App, modal: &HeartbeatModal) {
    let area = centered_rect(76, 78, frame.area());
    frame.render_widget(Clear, area);

    let hb = &app.state().heartbeat;
    let t = app.t();

    let border_color = match hb.state {
        HeartbeatState::Running => Color::Magenta,
        HeartbeatState::Error => Color::Red,
        _ if hb.enabled => Color::Green,
        _ => Color::Cyan,
    };

    let outer = Block::default()
        .title(t.modal_heartbeat_title())
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(modal_padding(area, 2, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    register_modal_chrome(frame, app, area);
    if inner.height < 4 {
        return;
    }

    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(inner);

    let (enabled_label, enabled_color) = if hb.enabled {
        (t.modal_heartbeat_enabled(), Color::Green)
    } else {
        (t.modal_heartbeat_disabled(), Color::DarkGray)
    };
    let state_color = match hb.state {
        HeartbeatState::Running => Color::Magenta,
        HeartbeatState::Error => Color::Red,
        HeartbeatState::Paused => Color::Yellow,
        HeartbeatState::Idle => Color::Cyan,
    };

    let last_beat_str = hb
        .last_beat_at
        .map(format_local_datetime)
        .unwrap_or_else(|| t.modal_heartbeat_never().to_string());
    let next_beat_str = hb
        .next_beat_at
        .map(format_local_datetime)
        .unwrap_or_else(|| "-".to_string());

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                t.modal_heartbeat_status_label(),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                enabled_label,
                Style::default()
                    .fg(enabled_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  (", Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.heartbeat_state(hb.state),
                Style::default()
                    .fg(state_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(")   |   ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.modal_heartbeat_interval_label(),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                format!("{}s", hb.interval_secs),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled("   |   ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.modal_heartbeat_beats_label(),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                hb.beat_count.to_string(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled("   |   ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.modal_heartbeat_tokens_label(),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                format_tokens(hb.total_tokens),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled(
                t.modal_heartbeat_last_beat_label(),
                Style::default().fg(Color::DarkGray),
            ),
            Span::raw(last_beat_str),
            Span::styled("   |   ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.modal_heartbeat_next_beat_label(),
                Style::default().fg(Color::DarkGray),
            ),
            Span::raw(next_beat_str),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            t.modal_heartbeat_latest_summary(),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
    ];

    let content_width = parts[0].width.max(1);

    if let Some(summary) = hb
        .last_summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        lines.extend(render_markdown(summary, content_width));
    } else {
        lines.push(Line::from(Span::styled(
            t.modal_heartbeat_no_summary(),
            Style::default().fg(Color::DarkGray),
        )));
    }

    if let Some(latest_actions) = hb
        .recent_reports
        .last()
        .map(|r| &r.actions_taken)
        .filter(|actions| !actions.is_empty())
    {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.modal_heartbeat_recent_actions(),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )));
        for action in latest_actions.iter().take(5) {
            lines.extend(render_markdown_prefixed(
                action,
                vec![Span::styled("  • ", Style::default().fg(Color::Green))],
                vec![Span::raw("    ")],
                content_width,
            ));
        }
    }

    if !hb.decisions.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.modal_heartbeat_handoff_notes(),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )));
        for note in hb.decisions.iter().rev().take(6) {
            lines.extend(render_markdown_prefixed(
                note,
                vec![Span::styled("  - ", Style::default().fg(Color::Yellow))],
                vec![Span::raw("    ")],
                content_width,
            ));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!(
            "{} ({})",
            t.modal_heartbeat_history(),
            hb.recent_reports.len()
        ),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));

    if hb.recent_reports.is_empty() {
        lines.push(Line::from(Span::styled(
            t.modal_heartbeat_no_history(),
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for report in hb.recent_reports.iter().rev().skip(modal.scroll) {
            let (mark, mark_color) = if report.success {
                ("✓", Color::Green)
            } else {
                ("!", Color::Red)
            };
            let prefix = vec![
                Span::styled(
                    format!("{} ", format_local_hms(report.timestamp)),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    format!("{mark} "),
                    Style::default().fg(mark_color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("[{}] ", report.trigger_reason),
                    Style::default().fg(Color::DarkGray),
                ),
            ];
            let mut rendered = render_markdown_prefixed(
                &report.summary,
                prefix,
                vec![Span::raw("    ")],
                content_width,
            );
            if report.tokens_used > 0
                && let Some(last) = rendered.last_mut()
            {
                last.spans.push(Span::styled(
                    format!("  ({})", format_tokens(report.tokens_used)),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            lines.extend(rendered);
            if let Some(err) = report
                .error
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                lines.push(Line::from(Span::styled(
                    format!("    error: {err}"),
                    Style::default().fg(Color::Red),
                )));
            }
        }
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), parts[0]);
    let run_label = format!("r/⏎{}", t.hint_heartbeat_run());
    let toggle_label = format!("e/Space{}", t.hint_heartbeat_toggle());
    let run_w = Span::raw(&run_label).width() as u16;
    let toggle_w = Span::raw(&toggle_label).width() as u16;
    push_hit(
        app,
        parts[1],
        Rect::new(parts[1].x, parts[1].y, run_w, 1),
        MouseTarget::HeartbeatRun,
    );
    push_hit(
        app,
        parts[1],
        Rect::new(parts[1].x.saturating_add(run_w), parts[1].y, toggle_w, 1),
        MouseTarget::HeartbeatToggle,
    );
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("r/⏎", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.hint_heartbeat_run(), Style::default().fg(Color::DarkGray)),
            Span::styled("e/Space", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(
                t.hint_heartbeat_toggle(),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.hint_scroll(), Style::default().fg(Color::DarkGray)),
            Span::styled("esc/q", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.hint_close(), Style::default().fg(Color::DarkGray)),
        ])),
        parts[1],
    );
}
