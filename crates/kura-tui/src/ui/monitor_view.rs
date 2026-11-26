use crate::app::{App, CompactMonitorTab};
use crate::mouse::MouseTarget;
use crate::ui::{
    format_elapsed, format_local_hms, format_tokens, human_summary_text, phase_color,
    phase_stepper_spans, progress_bar, push_hit, session_status_color, sparkline_str, spinner_char,
    sticky_scroll, truncate_chars,
};
use chrono::Utc;
use kura_core::{SessionStatus, TodoStatus};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap};

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    if app.is_compact() {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(4)])
            .split(area);
        render_compact_tabs(frame, app, chunks[0]);
        match app.compact_monitor_tab {
            CompactMonitorTab::Workers => render_worker_cards(frame, app, chunks[1]),
            CompactMonitorTab::Timeline => render_right_panel(frame, app, chunks[1]),
        }
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([Constraint::Length(3), Constraint::Min(8)])
        .split(area);

    render_summary_strip(frame, app, chunks[0]);

    let body = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(62), Constraint::Fill(38)])
        .split(chunks[1]);

    render_worker_cards(frame, app, body[0]);
    render_right_panel(frame, app, body[1]);
}

fn render_compact_tabs(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let sessions = app.monitor_sessions();
    let running = sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count();
    let total_tokens: u64 = sessions.iter().map(|s| s.effective_total_tokens()).sum();

    let tabs = [
        (
            CompactMonitorTab::Workers,
            format!("{}({})", t.compact_workers_tab(), sessions.len()),
        ),
        (
            CompactMonitorTab::Timeline,
            t.compact_milestones_tab().to_string(),
        ),
    ];
    let mut spans: Vec<Span> = Vec::new();
    let mut x = area.x;
    for (idx, (tab, label)) in tabs.into_iter().enumerate() {
        if idx > 0 {
            spans.push(Span::raw("  "));
            x = x.saturating_add(2);
        }
        let w = Span::raw(&label).width() as u16;
        push_hit(
            app,
            area,
            Rect::new(x, area.y, w, 1),
            MouseTarget::CompactMonitorTab(tab),
        );
        let style = if app.compact_monitor_tab == tab {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        spans.push(Span::styled(label, style));
        x = x.saturating_add(w);
    }
    spans.push(Span::styled("  · ", Style::default().fg(Color::DarkGray)));
    spans.push(Span::styled(
        format!("●{running} "),
        Style::default().fg(if running > 0 {
            Color::Cyan
        } else {
            Color::DarkGray
        }),
    ));
    spans.push(Span::styled(
        format!("{} tok", format_tokens(total_tokens)),
        Style::default().fg(Color::DarkGray),
    ));
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_summary_strip(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let sessions = app.monitor_sessions();
    let state = app.state();

    let running = sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count();
    let waiting = sessions
        .iter()
        .filter(|s| {
            matches!(
                s.status,
                SessionStatus::WaitingHuman | SessionStatus::Paused
            )
        })
        .count();
    let total_tokens: u64 = sessions.iter().map(|s| s.effective_total_tokens()).sum();

    let mut total_files = 0usize;
    let mut total_ins = 0usize;
    let mut total_del = 0usize;
    for s in &sessions {
        if let Some(summary) = state
            .issue_by_id(&s.issue_id)
            .and_then(|i| i.review_summary.as_ref())
        {
            total_files += summary.files_changed;
            total_ins += summary.insertions;
            total_del += summary.deletions;
        }
    }

    let mut spans = vec![
        Span::styled(
            if running > 0 {
                format!("{} ", spinner_char(state.tick_count))
            } else {
                "○ ".into()
            },
            Style::default().fg(if running > 0 {
                Color::Cyan
            } else {
                Color::DarkGray
            }),
        ),
        Span::styled(
            t.monitor_running_count(running),
            Style::default()
                .fg(if running > 0 {
                    Color::Cyan
                } else {
                    Color::DarkGray
                })
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            t.monitor_waiting_count(waiting),
            Style::default().fg(if waiting > 0 {
                Color::Yellow
            } else {
                Color::DarkGray
            }),
        ),
    ];

    if total_files > 0 || total_ins > 0 || total_del > 0 {
        spans.extend([
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::raw(t.monitor_files_count(total_files)),
            Span::raw(" "),
            Span::styled(format!("+{total_ins}"), Style::default().fg(Color::Green)),
            Span::raw(" "),
            Span::styled(format!("-{total_del}"), Style::default().fg(Color::Red)),
        ]);
    }

    spans.extend([
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::raw(format!("{} tok", format_tokens(total_tokens))),
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::styled(t.monitor_open_hint(), Style::default().fg(Color::DarkGray)),
    ]);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::horizontal(1));
    frame.render_widget(Paragraph::new(Line::from(spans)).block(block), area);
}

fn render_worker_cards(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let state = app.state();
    let sessions = app.monitor_sessions();
    let now = Utc::now();

    let block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                t.monitor_workers_title(sessions.len()),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .padding(Padding::new(1, 1, 1, 0));

    let inner = block.inner(area);
    frame.render_widget(block, area);
    push_hit(app, area, area, MouseTarget::MonitorList);

    if sessions.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.monitor_empty(),
                Style::default().fg(Color::DarkGray),
            )),
            inner,
        );
        return;
    }

    let compact_card = inner.width < 58;
    let card_height: u16 = if compact_card { 5 } else { 6 };
    let visible_slots = (inner.height / card_height).max(1) as usize;
    let selected = app.monitor_idx.min(sessions.len().saturating_sub(1));
    let scroll_start = sticky_scroll(
        app.monitor_scroll.get(),
        selected,
        visible_slots,
        sessions.len(),
    );
    app.monitor_scroll.set(scroll_start);

    for (slot_idx, (idx, sess)) in sessions
        .iter()
        .enumerate()
        .skip(scroll_start)
        .take(visible_slots)
        .enumerate()
    {
        let y = inner.y + (slot_idx as u16) * card_height;
        if y + card_height > inner.y + inner.height {
            break;
        }
        let card_area = Rect {
            x: inner.x,
            y,
            width: inner.width,
            height: card_height,
        };
        push_hit(app, inner, card_area, MouseTarget::MonitorCard(idx));

        let is_selected = idx == selected;
        let issue = state.issue_by_id(&sess.issue_id);
        let ext_meta = state.external_meta(&sess.id);
        let key = state.session_display_key(sess);
        let repo = state.session_display_repo(sess);
        let s_color = session_status_color(sess.status);
        let elapsed = if sess.status == SessionStatus::Running {
            format_elapsed(sess.started_at, now)
        } else {
            format_elapsed(sess.started_at, sess.updated_at)
        };

        let pointer = if is_selected {
            Span::styled(
                "❯ ",
                Style::default().fg(s_color).add_modifier(Modifier::BOLD),
            )
        } else {
            Span::raw("  ")
        };
        let glyph = if sess.status == SessionStatus::Running {
            spinner_char(state.tick_count)
        } else if state.is_external_session_idle(sess) {
            "◦"
        } else {
            match sess.status {
                SessionStatus::Completed => "✓",
                SessionStatus::WaitingHuman => "!",
                SessionStatus::Failed => "✗",
                SessionStatus::Paused => "⏸",
                _ => "○",
            }
        };

        let mut line1_spans = vec![
            pointer,
            Span::styled(format!("{glyph} "), Style::default().fg(s_color)),
        ];
        if sess.is_external() {
            line1_spans.push(Span::styled(
                "[EXT] ",
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        line1_spans.push(Span::styled(
            format!("{key}  "),
            Style::default().add_modifier(Modifier::BOLD),
        ));
        line1_spans.push(Span::styled(repo, Style::default().fg(Color::Cyan)));
        if let Some(branch) = ext_meta.and_then(|m| m.branch.as_deref()) {
            line1_spans.push(Span::styled(
                format!(" ({branch})"),
                Style::default().fg(Color::DarkGray),
            ));
        }
        line1_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        if state.is_external_session_idle(sess) {
            line1_spans.push(Span::styled(
                t.session_status_idle(),
                Style::default().fg(Color::Magenta),
            ));
        } else {
            line1_spans.push(Span::styled(
                t.session_phase(sess.progress.phase),
                Style::default()
                    .fg(phase_color(sess.progress.phase))
                    .add_modifier(Modifier::BOLD),
            ));
        }
        line1_spans.extend([
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::raw(elapsed),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!(
                "{} tok",
                format_tokens(sess.effective_total_tokens())
            )),
        ]);
        let line1 = Line::from(line1_spans);

        // Line 2: Phase stepper + progress bar (compact bar on narrow cards)
        let line2 = if compact_card {
            let (filled, track) = progress_bar(sess.progress_pct, 10);
            Line::from(vec![
                Span::raw("  "),
                Span::styled(filled, Style::default().fg(s_color)),
                Span::styled(track, Style::default().fg(Color::DarkGray)),
                Span::raw(format!(" {:>3}% ", sess.progress_pct)),
                Span::styled(
                    format!("{} tok", format_tokens(sess.effective_total_tokens())),
                    Style::default().fg(Color::DarkGray),
                ),
            ])
        } else {
            let (filled, track) = progress_bar(sess.progress_pct, 12);
            let mut line2_spans = vec![Span::raw("  ")];
            line2_spans.extend(phase_stepper_spans(sess.progress.phase, sess.status, t));
            line2_spans.extend([
                Span::raw("   "),
                Span::styled(filled, Style::default().fg(s_color)),
                Span::styled(track, Style::default().fg(Color::DarkGray)),
                Span::raw(format!(" {:>3}%", sess.progress_pct)),
            ]);
            Line::from(line2_spans)
        };

        // Line 3: Human-readable intent / blocker summary
        let max_summary = usize::from(card_area.width).saturating_sub(8).max(16);
        let line3 = if let Some(blocker) = sess.progress.blocker_note.as_deref() {
            Line::from(vec![
                Span::styled(
                    "  ! ",
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    truncate_chars(blocker, max_summary),
                    Style::default().fg(Color::Yellow),
                ),
            ])
        } else if let Some(summary) = human_summary_text(sess) {
            Line::from(vec![
                Span::styled("  ▸ ", Style::default().fg(Color::Cyan)),
                Span::raw(truncate_chars(summary, max_summary)),
            ])
        } else if let Some(title) = issue
            .map(|i| i.title.as_str())
            .or_else(|| ext_meta.and_then(|m| m.prompt_summary.as_deref()))
        {
            Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    truncate_chars(title, max_summary),
                    Style::default().fg(Color::DarkGray),
                ),
            ])
        } else {
            Line::from("")
        };

        // Line 4: Checklist + live artifacts diff + activity sparkline
        let mut line4_spans = vec![Span::raw("  ")];
        let mut has_meta = false;
        let (todo_done, todo_total) = sess.progress.todo_counts();
        if todo_total > 0 {
            line4_spans.push(Span::styled(
                format!("✓ {todo_done}/{todo_total}"),
                Style::default().fg(Color::Green),
            ));
            has_meta = true;
        }
        if let Some(summary) = issue.and_then(|i| i.review_summary.as_ref()) {
            if has_meta {
                line4_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
            }
            line4_spans.push(Span::raw(t.monitor_files_count(summary.files_changed)));
            line4_spans.push(Span::raw(" "));
            line4_spans.push(Span::styled(
                format!("+{}", summary.insertions),
                Style::default().fg(Color::Green),
            ));
            line4_spans.push(Span::raw(" "));
            line4_spans.push(Span::styled(
                format!("-{}", summary.deletions),
                Style::default().fg(Color::Red),
            ));
            if summary.has_uncommitted_changes {
                line4_spans.push(Span::styled(" *", Style::default().fg(Color::Yellow)));
            }
            has_meta = true;
        }
        if !sess.progress.activity_history.is_empty() {
            if has_meta {
                line4_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
            }
            line4_spans.push(Span::styled(
                sparkline_str(&sess.progress.activity_history),
                Style::default().fg(Color::Cyan),
            ));
        }
        let line4 = Line::from(line4_spans);

        let border_color = if is_selected {
            s_color
        } else {
            Color::DarkGray
        };
        let card_lines = if compact_card {
            vec![line1, line2, line3]
        } else {
            vec![line1, line2, line3, line4]
        };
        let card = Paragraph::new(card_lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(border_color))
                .padding(Padding::horizontal(1)),
        );
        frame.render_widget(card, card_area);
    }
}

fn render_right_panel(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let state = app.state();
    let sessions = app.monitor_sessions();
    let selected_sess = sessions.get(app.monitor_idx.min(sessions.len().saturating_sub(1)));

    let has_todos = selected_sess.is_some_and(|s| !s.progress.todos.is_empty());
    let (checklist_area, timeline_area) = if has_todos && area.height >= 14 {
        let todo_count = selected_sess.map(|s| s.progress.todos.len()).unwrap_or(0);
        let h = (todo_count.min(6) as u16) + 3;
        let split = Layout::default()
            .direction(Direction::Vertical)
            .spacing(1)
            .constraints([Constraint::Length(h), Constraint::Min(6)])
            .split(area);
        (Some(split[0]), split[1])
    } else {
        (None, area)
    };

    if let (Some(c_area), Some(sess)) = (checklist_area, selected_sess) {
        let (done, total) = sess.progress.todo_counts();
        let issue_key = state
            .issue_by_id(&sess.issue_id)
            .map(|i| i.key.as_str())
            .unwrap_or("?");
        let mut lines = Vec::new();
        for item in &sess.progress.todos {
            let (glyph, g_style, text_style) = match item.status {
                TodoStatus::Completed => (
                    "✓ ",
                    Style::default().fg(Color::Green),
                    Style::default().add_modifier(Modifier::DIM),
                ),
                TodoStatus::InProgress => (
                    "● ",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                TodoStatus::Pending => {
                    ("☐ ", Style::default().fg(Color::DarkGray), Style::default())
                }
            };
            let label = item
                .active_form
                .as_deref()
                .filter(|_| item.status == TodoStatus::InProgress)
                .unwrap_or(item.content.as_str());
            lines.push(Line::from(vec![
                Span::styled(glyph, g_style),
                Span::styled(label.to_string(), text_style),
            ]));
        }
        let block = Block::default()
            .title(Line::from(vec![
                Span::raw(" "),
                Span::styled(
                    format!("{issue_key} · {} ({done}/{total})", t.checklist_heading()),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::raw(" "),
            ]))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray))
            .padding(Padding::new(1, 1, 0, 0));
        frame.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(block),
            c_area,
        );
    }

    // Cross-worker milestone timeline (newest first)
    let mut milestones: Vec<(
        chrono::DateTime<Utc>,
        String,
        kura_core::SessionPhase,
        String,
    )> = Vec::new();
    for sess in &sessions {
        let key = state.session_display_key(sess);
        for ms in &sess.progress.milestones {
            milestones.push((ms.timestamp, key.clone(), ms.phase, ms.label.clone()));
        }
    }
    milestones.sort_by_key(|a| std::cmp::Reverse(a.0));

    let lines: Vec<Line> = if milestones.is_empty() {
        vec![Line::from(Span::styled(
            t.monitor_no_milestones(),
            Style::default().fg(Color::DarkGray),
        ))]
    } else {
        milestones
            .into_iter()
            .take(24)
            .map(|(ts, key, phase, _label)| {
                Line::from(vec![
                    Span::styled(
                        format!("{}  ", format_local_hms(ts)),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        format!("{key:<9} "),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        t.session_phase(phase),
                        Style::default().fg(phase_color(phase)),
                    ),
                ])
            })
            .collect()
    };

    let block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                t.milestones_title(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::new(1, 1, 1, 0));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        timeline_area,
    );
}
