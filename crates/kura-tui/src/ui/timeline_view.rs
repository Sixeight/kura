use crate::app::{App, CompactTimelineTab, TimelineWindow};
use crate::mouse::MouseTarget;
use crate::ui::{
    format_duration_secs, format_elapsed, format_local_hm, format_local_hms, format_local_md_hm,
    format_tokens, format_usd, human_summary_text, latest_activity_text, phase_color,
    phase_stepper_spans, progress_bar, push_hit, session_status_color, sparkline_str, spinner_char,
    sticky_scroll, truncate_chars,
};
use chrono::{DateTime, Duration, Utc};
use kura_core::{AgentSession, LogLevel, SessionPhase, SessionProgress, SessionRole, SessionStatus, TodoStatus};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap};

/// Semantic category for a contiguous time span on an agent's timeline lane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SegmentKind {
    Phase(SessionPhase),
    Waiting,
    Paused,
    Queued,
}

/// One chronological slice of an agent session plotted along the shared time axis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TimelineSegment {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub kind: SegmentKind,
    pub label: Option<String>,
}

/// Reconstruct chronological phase and wait/pause intervals for a session.
pub(crate) fn compute_phase_segments(
    sess: &AgentSession,
    now: DateTime<Utc>,
) -> Vec<TimelineSegment> {
    let started = sess.started_at;
    if sess.status == SessionStatus::Queued {
        return vec![TimelineSegment {
            start: started,
            end: now.max(started),
            kind: SegmentKind::Queued,
            label: None,
        }];
    }

    let work_end = if sess.status == SessionStatus::Running {
        now.max(started)
    } else {
        sess.updated_at.max(started)
    };

    let mut transitions: Vec<(DateTime<Utc>, SessionPhase, Option<String>)> = Vec::new();
    if !sess.progress.milestones.is_empty() {
        for ms in &sess.progress.milestones {
            let ts = ms.timestamp.clamp(started, work_end);
            let lbl = (!ms.label.trim().is_empty()).then(|| ms.label.clone());
            transitions.push((ts, ms.phase, lbl));
        }
        transitions.sort_by_key(|(ts, _, _)| *ts);
    } else if !sess.logs.is_empty() {
        let mut last_phase: Option<SessionPhase> = None;
        for entry in &sess.logs {
            let inferred = if sess.role == SessionRole::Reviewer {
                Some(SessionPhase::Reviewing)
            } else {
                SessionProgress::infer_phase_from_log(entry.level, &entry.message)
            };
            if let Some(phase) = inferred
                && last_phase != Some(phase)
            {
                let ts = entry.timestamp.clamp(started, work_end);
                transitions.push((ts, phase, Some(entry.message.clone())));
                last_phase = Some(phase);
            }
        }
        transitions.sort_by_key(|(ts, _, _)| *ts);
    }

    let mut segments: Vec<TimelineSegment> = Vec::new();
    if transitions.is_empty() {
        let phase = if sess.role == SessionRole::Reviewer && sess.progress.phase == SessionPhase::Starting {
            SessionPhase::Reviewing
        } else {
            sess.progress.phase
        };
        segments.push(TimelineSegment {
            start: started,
            end: work_end,
            kind: SegmentKind::Phase(phase),
            label: sess.progress.current_summary.clone(),
        });
    } else {
        let first_ts = transitions[0].0;
        if first_ts > started {
            segments.push(TimelineSegment {
                start: started,
                end: first_ts,
                kind: SegmentKind::Phase(SessionPhase::Starting),
                label: None,
            });
        }
        for (i, (ts, phase, label)) in transitions.iter().enumerate() {
            let next_ts = transitions
                .get(i + 1)
                .map(|(next, _, _)| *next)
                .unwrap_or(work_end);
            segments.push(TimelineSegment {
                start: *ts,
                end: next_ts.max(*ts),
                kind: SegmentKind::Phase(*phase),
                label: label.clone(),
            });
        }
    }

    if now > work_end {
        match sess.status {
            SessionStatus::WaitingHuman => segments.push(TimelineSegment {
                start: work_end,
                end: now,
                kind: SegmentKind::Waiting,
                label: sess.progress.blocker_note.clone(),
            }),
            SessionStatus::Paused => segments.push(TimelineSegment {
                start: work_end,
                end: now,
                kind: SegmentKind::Paused,
                label: None,
            }),
            _ => {}
        }
    }

    segments
}

/// Computes `[window_start, window_end]` for the shared timeline axis.
pub(crate) fn compute_time_window(
    sessions: &[&AgentSession],
    window: TimelineWindow,
    now: DateTime<Utc>,
) -> (DateTime<Utc>, DateTime<Utc>) {
    if let Some(secs) = window.fixed_secs() {
        return (now - Duration::seconds(secs), now);
    }

    const MIN_AUTO_SECS: i64 = 10 * 60;
    const MAX_AUTO_SECS: i64 = 24 * 60 * 60;

    let cutoff_24h = now - Duration::seconds(MAX_AUTO_SECS);
    let earliest_active = sessions
        .iter()
        .filter(|s| {
            matches!(
                s.status,
                SessionStatus::Running
                    | SessionStatus::WaitingHuman
                    | SessionStatus::Paused
                    | SessionStatus::Queued
            ) && s.started_at >= cutoff_24h
        })
        .map(|s| s.started_at)
        .min();

    let earliest_recent = sessions
        .iter()
        .filter(|s| s.started_at >= cutoff_24h)
        .map(|s| s.started_at)
        .min();

    let earliest = earliest_recent.or(earliest_active);
    let raw_span = earliest
        .map(|ts| (now - ts).num_seconds().max(0))
        .unwrap_or(30 * 60);

    // Add ~10% left breathing room so the earliest bar doesn't press against col 0.
    let padded = raw_span + (raw_span / 10).max(60);
    let span = padded.clamp(MIN_AUTO_SECS, MAX_AUTO_SECS);
    (now - Duration::seconds(span), now)
}

fn time_to_col(
    ts: DateTime<Utc>,
    window_start: DateTime<Utc>,
    window_end: DateTime<Utc>,
    track_w: usize,
) -> usize {
    if track_w <= 1 {
        return 0;
    }
    let span_ms = (window_end - window_start).num_milliseconds().max(1);
    let offset_ms = (ts - window_start).num_milliseconds().clamp(0, span_ms);
    let col = ((offset_ms as i128) * ((track_w - 1) as i128)) / (span_ms as i128);
    (col as usize).min(track_w - 1)
}

/// Rasterizes one session's phase segments into styled terminal spans across `track_w` columns.
pub(crate) fn render_lane_track(
    sess: &AgentSession,
    segments: &[TimelineSegment],
    window_start: DateTime<Utc>,
    window_end: DateTime<Utc>,
    track_w: usize,
    grid_cols: &[usize],
    is_idle_ext: bool,
) -> Vec<Span<'static>> {
    if track_w == 0 {
        return Vec::new();
    }

    let mut cells: Vec<(char, Style)> = vec![(' ', Style::default()); track_w];
    let grid_style = Style::default().fg(Color::DarkGray);
    for &col in grid_cols {
        if col < track_w {
            cells[col] = ('┊', grid_style);
        }
    }
    if track_w >= 4 {
        cells[track_w - 1] = ('┆', grid_style);
    }

    let seg_end_max = segments
        .iter()
        .map(|s| s.end)
        .max()
        .unwrap_or(sess.updated_at);

    if seg_end_max < window_start {
        cells[0] = ('◀', Style::default().fg(Color::DarkGray));
        return coalesce_cells(cells);
    }

    let work_glyph = if matches!(sess.status, SessionStatus::Completed | SessionStatus::Failed) {
        '━'
    } else {
        '█'
    };

    let mut last_painted_col: Option<usize> = None;
    let mut left_edge_color: Option<Color> = None;

    for seg in segments {
        if seg.end < window_start || seg.start > window_end {
            continue;
        }
        let clipped_start = seg.start.max(window_start);
        let clipped_end = seg.end.min(window_end);
        let c0 = time_to_col(clipped_start, window_start, window_end, track_w);
        let c1 = time_to_col(clipped_end, window_start, window_end, track_w).max(c0);

        let (ch, color) = match seg.kind {
            SegmentKind::Phase(phase) => (work_glyph, phase_color(phase)),
            SegmentKind::Waiting => ('░', Color::Yellow),
            SegmentKind::Paused => ('·', Color::DarkGray),
            SegmentKind::Queued => ('◌', Color::DarkGray),
        };
        let style = Style::default().fg(color);
        if seg.start < window_start && left_edge_color.is_none() {
            left_edge_color = Some(color);
        }
        for cell in cells.iter_mut().take(c1 + 1).skip(c0) {
            *cell = (ch, style);
        }
        last_painted_col = Some(last_painted_col.map_or(c1, |prev| prev.max(c1)));
    }

    if let Some(color) = left_edge_color {
        cells[0] = ('◀', Style::default().fg(color).add_modifier(Modifier::BOLD));
    }

    if let Some(end_col) = last_painted_col {
        let (end_glyph, end_style) = match sess.status {
            SessionStatus::Running => (
                '▸',
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            SessionStatus::WaitingHuman => (
                '!',
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            SessionStatus::Paused => (
                if is_idle_ext { '◦' } else { '⏸' },
                Style::default().fg(Color::Magenta),
            ),
            SessionStatus::Completed => (
                '✓',
                Style::default()
                    .fg(Color::Green)
                    .add_modifier(Modifier::BOLD),
            ),
            SessionStatus::Failed => (
                '✗',
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
            SessionStatus::Queued => ('◌', Style::default().fg(Color::DarkGray)),
        };
        let target_col = if sess.status == SessionStatus::Running {
            track_w - 1
        } else {
            end_col
        };
        cells[target_col] = (end_glyph, end_style);
    }

    coalesce_cells(cells)
}

fn coalesce_cells(cells: Vec<(char, Style)>) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut buf = String::new();
    let mut cur_style: Option<Style> = None;

    for (ch, style) in cells {
        if cur_style == Some(style) {
            buf.push(ch);
        } else {
            if let Some(prev) = cur_style {
                spans.push(Span::styled(std::mem::take(&mut buf), prev));
            }
            buf.push(ch);
            cur_style = Some(style);
        }
    }
    if let Some(prev) = cur_style
        && !buf.is_empty()
    {
        spans.push(Span::styled(buf, prev));
    }
    spans
}

fn role_short_tag(role: SessionRole) -> Option<(&'static str, Color)> {
    match role {
        SessionRole::External => Some(("[EXT]", Color::Magenta)),
        SessionRole::Reviewer => Some(("[REV]", Color::Magenta)),
        SessionRole::ParentOrchestrator => Some(("[PAR]", Color::Blue)),
        SessionRole::Supervisor => Some(("[SUP]", Color::Yellow)),
        SessionRole::Knowledge => Some(("[KNW]", Color::Green)),
        SessionRole::SubWorker => None,
    }
}

fn fit_display_width(s: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    let total_w = Span::raw(s).width();
    if total_w <= max_width {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0usize;
    let limit = max_width.saturating_sub(1);
    for ch in s.chars() {
        let mut tmp = [0u8; 4];
        let cw = Span::raw(&*ch.encode_utf8(&mut tmp)).width();
        if w + cw > limit {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

fn pad_spans_to_width(spans: &mut Vec<Span<'static>>, target_width: usize) {
    let cur: usize = spans.iter().map(Span::width).sum();
    if cur < target_width {
        spans.push(Span::raw(" ".repeat(target_width - cur)));
    }
}

fn status_glyph(
    sess: &AgentSession,
    tick_count: u64,
    is_idle_ext: bool,
) -> &'static str {
    if sess.status == SessionStatus::Running {
        spinner_char(tick_count)
    } else if is_idle_ext {
        "◦"
    } else {
        match sess.status {
            SessionStatus::Completed => "✓",
            SessionStatus::WaitingHuman => "!",
            SessionStatus::Failed => "✗",
            SessionStatus::Paused => "⏸",
            SessionStatus::Queued | SessionStatus::Running => "◌",
        }
    }
}

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    if app.is_compact() {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(4)])
            .split(area);
        render_compact_tabs(frame, app, chunks[0]);
        match app.compact_timeline_tab {
            CompactTimelineTab::Lanes => render_compact_lanes(frame, app, chunks[1]),
            CompactTimelineTab::Detail => render_compact_detail(frame, app, chunks[1]),
        }
        return;
    }

    let show_inspector = area.height >= 18;
    if show_inspector {
        let inspector_h = if area.height >= 32 { 11 } else { 9 };
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .spacing(1)
            .constraints([
                Constraint::Length(3),
                Constraint::Min(8),
                Constraint::Length(inspector_h),
            ])
            .split(area);

        render_summary_strip(frame, app, chunks[0]);
        render_swimlanes_panel(frame, app, chunks[1]);
        render_inspector_panel(frame, app, chunks[2]);
    } else {
        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .spacing(1)
            .constraints([Constraint::Length(3), Constraint::Min(6)])
            .split(area);
        render_summary_strip(frame, app, chunks[0]);
        render_swimlanes_panel(frame, app, chunks[1]);
    }
}

fn render_compact_tabs(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let sessions = app.timeline_sessions();
    let running = sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count();
    let waiting = sessions
        .iter()
        .filter(|s| s.status == SessionStatus::WaitingHuman)
        .count();

    let tabs = [
        (
            CompactTimelineTab::Lanes,
            format!("{}({})", t.compact_timeline_lanes_tab(), sessions.len()),
        ),
        (
            CompactTimelineTab::Detail,
            t.compact_timeline_detail_tab().to_string(),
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
            MouseTarget::CompactTimelineTab(tab),
        );
        let style = if app.compact_timeline_tab == tab {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        spans.push(Span::styled(label, style));
        x = x.saturating_add(w);
    }

    spans.push(Span::styled("  ", Style::default()));
    x = x.saturating_add(2);
    let win_chip = format!("[{}]", app.timeline_window.short_label());
    let win_w = Span::raw(&win_chip).width() as u16;
    push_hit(
        app,
        area,
        Rect::new(x, area.y, win_w, 1),
        MouseTarget::TimelineCycleWindow,
    );
    spans.push(Span::styled(win_chip, Style::default().fg(Color::Cyan)));
    x = x.saturating_add(win_w);

    spans.push(Span::raw(" "));
    x = x.saturating_add(1);
    let filter_chip = format!(
        "[{}]",
        if app.timeline_active_only {
            t.timeline_filter_active()
        } else {
            t.timeline_filter_all()
        }
    );
    let filter_w = Span::raw(&filter_chip).width() as u16;
    push_hit(
        app,
        area,
        Rect::new(x, area.y, filter_w, 1),
        MouseTarget::TimelineToggleActive,
    );
    spans.push(Span::styled(
        filter_chip,
        Style::default().fg(if app.timeline_active_only {
            Color::Yellow
        } else {
            Color::DarkGray
        }),
    ));

    spans.push(Span::raw(" "));
    spans.push(Span::styled(
        format!("●{running}"),
        Style::default().fg(if running > 0 {
            Color::Cyan
        } else {
            Color::DarkGray
        }),
    ));
    if waiting > 0 {
        spans.push(Span::styled(
            format!(" !{waiting}"),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_summary_strip(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let all_sessions = app.all_timeline_sessions();
    let state = app.state();

    let running = all_sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Running)
        .count();
    let waiting = all_sessions
        .iter()
        .filter(|s| s.status == SessionStatus::WaitingHuman)
        .count();
    let paused = all_sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Paused)
        .count();
    let done = all_sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Completed)
        .count();
    let total_tokens: u64 = all_sessions.iter().map(|s| s.effective_total_tokens()).sum();

    let mut total_files = 0usize;
    let mut total_ins = 0usize;
    let mut total_del = 0usize;
    for s in &all_sessions {
        if let Some(summary) = state
            .issue_by_id(&s.issue_id)
            .and_then(|i| i.review_summary.as_ref())
        {
            total_files += summary.files_changed;
            total_ins += summary.insertions;
            total_del += summary.deletions;
        }
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let filter_chip = format!(
        "[{}]",
        if app.timeline_active_only {
            t.timeline_filter_active()
        } else {
            t.timeline_filter_all()
        }
    );
    let zoom_chip = format!("[{}]", app.timeline_window.short_label());
    let right_w = (Span::raw(&filter_chip).width() + 2 + Span::raw(&zoom_chip).width()) as u16;
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Fill(1), Constraint::Length(right_w.min(inner.width))])
        .split(inner);

    let mut left = vec![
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
            t.timeline_running_count(running),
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
            t.timeline_waiting_count(waiting),
            Style::default().fg(if waiting > 0 {
                Color::Yellow
            } else {
                Color::DarkGray
            }),
        ),
    ];

    if paused > 0 {
        left.extend([
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.timeline_paused_count(paused),
                Style::default().fg(Color::Magenta),
            ),
        ]);
    }

    left.extend([
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            t.timeline_done_count(done),
            Style::default().fg(if done > 0 {
                Color::Green
            } else {
                Color::DarkGray
            }),
        ),
    ]);

    if total_files > 0 || total_ins > 0 || total_del > 0 {
        left.extend([
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::raw(t.monitor_files_count(total_files)),
            Span::raw(" "),
            Span::styled(format!("+{total_ins}"), Style::default().fg(Color::Green)),
            Span::raw(" "),
            Span::styled(format!("-{total_del}"), Style::default().fg(Color::Red)),
        ]);
    }

    left.extend([
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::raw(format!("{} tok", format_tokens(total_tokens))),
    ]);

    frame.render_widget(Paragraph::new(Line::from(left)), cols[0]);

    // Clickable right-hand chips: [All/Active]  [Auto/30m/...]
    let mut rx = cols[1].x;
    let filter_w = Span::raw(&filter_chip).width() as u16;
    push_hit(
        app,
        cols[1],
        Rect::new(rx, cols[1].y, filter_w, 1),
        MouseTarget::TimelineToggleActive,
    );
    rx = rx.saturating_add(filter_w + 2);
    let zoom_w = Span::raw(&zoom_chip).width() as u16;
    push_hit(
        app,
        cols[1],
        Rect::new(rx, cols[1].y, zoom_w, 1),
        MouseTarget::TimelineCycleWindow,
    );

    let right_line = Line::from(vec![
        Span::styled(
            filter_chip,
            Style::default()
                .fg(if app.timeline_active_only {
                    Color::Yellow
                } else {
                    Color::Gray
                })
                .add_modifier(if app.timeline_active_only {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        ),
        Span::raw("  "),
        Span::styled(
            zoom_chip,
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
    ]);
    frame.render_widget(Paragraph::new(right_line), cols[1]);
}

fn phase_legend_line(t: crate::i18n::Text) -> Line<'static> {
    Line::from(vec![
        Span::raw(" "),
        Span::styled("■ ", Style::default().fg(phase_color(SessionPhase::Exploring))),
        Span::styled(
            t.session_phase(SessionPhase::Exploring),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw("  "),
        Span::styled(
            "■ ",
            Style::default().fg(phase_color(SessionPhase::Implementing)),
        ),
        Span::styled(
            t.session_phase(SessionPhase::Implementing),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw("  "),
        Span::styled("■ ", Style::default().fg(phase_color(SessionPhase::Testing))),
        Span::styled(
            t.session_phase(SessionPhase::Testing),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw("  "),
        Span::styled("■ ", Style::default().fg(phase_color(SessionPhase::Reviewing))),
        Span::styled(
            t.session_phase(SessionPhase::Reviewing),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw("  "),
        Span::styled(
            "■ ",
            Style::default().fg(phase_color(SessionPhase::WrappingUp)),
        ),
        Span::styled(
            t.session_phase(SessionPhase::WrappingUp),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw("  "),
        Span::styled("░ ", Style::default().fg(Color::Yellow)),
        Span::styled(
            t.timeline_legend_waiting(),
            Style::default().fg(Color::DarkGray),
        ),
        Span::raw(" "),
    ])
}

fn render_axis_lines(
    t: crate::i18n::Text,
    label_w: usize,
    track_w: usize,
    meta_w: usize,
    window_start: DateTime<Utc>,
    window_end: DateTime<Utc>,
    grid_cols: &[usize],
) -> (Line<'static>, Line<'static>) {
    let mut header_spans = vec![Span::styled(
        fit_display_width(t.timeline_axis_agent(), label_w),
        Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::BOLD),
    )];
    pad_spans_to_width(&mut header_spans, label_w);

    // Build time ruler text across `track_w` columns.
    let mut ruler: Vec<char> = vec![' '; track_w];
    let span_secs = (window_end - window_start).num_seconds().max(1);
    let long_span = span_secs >= 12 * 3600;
    let now_label = t.timeline_now();
    let now_len = now_label.len();
    let now_start = track_w.saturating_sub(now_len);

    let tick_fracs: [(usize, f64); 4] = [
        (0, 0.0),
        (grid_cols.first().copied().unwrap_or(0), 0.25),
        (grid_cols.get(1).copied().unwrap_or(0), 0.50),
        (grid_cols.get(2).copied().unwrap_or(0), 0.75),
    ];

    let mut occupied_until = 0usize;
    for (col, frac) in tick_fracs {
        if col < occupied_until {
            continue;
        }
        let ts = window_start + Duration::seconds(((span_secs as f64) * frac) as i64);
        let lbl = if long_span {
            format_local_md_hm(ts)
        } else {
            format_local_hm(ts)
        };
        let chars: Vec<char> = lbl.chars().collect();
        if col + chars.len() + 2 > now_start {
            continue;
        }
        for (i, ch) in chars.iter().enumerate() {
            if col + i < track_w {
                ruler[col + i] = *ch;
            }
        }
        occupied_until = col + chars.len() + 2;
    }

    let prefix_str: String = ruler[..now_start].iter().collect();
    header_spans.push(Span::styled(
        prefix_str,
        Style::default().fg(Color::DarkGray),
    ));
    if track_w >= now_len {
        header_spans.push(Span::styled(
            now_label,
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
    }

    let meta_lbl = t.timeline_axis_meta();
    let meta_pad = meta_w.saturating_sub(Span::raw(meta_lbl).width());
    let meta_hdr = format!("{}{meta_lbl}", " ".repeat(meta_pad));
    header_spans.push(Span::styled(
        meta_hdr,
        Style::default()
            .fg(Color::DarkGray)
            .add_modifier(Modifier::BOLD),
    ));

    // Divider line with tick connectors and NOW arrow
    let mut div_track: Vec<(char, Style)> =
        vec![('─', Style::default().fg(Color::DarkGray)); track_w];
    for &col in grid_cols {
        if col < track_w {
            div_track[col] = ('┬', Style::default().fg(Color::DarkGray));
        }
    }
    if track_w >= 4 {
        div_track[track_w - 1] = ('▼', Style::default().fg(Color::Cyan));
    }
    let mut divider_spans = vec![Span::styled(
        "─".repeat(label_w),
        Style::default().fg(Color::DarkGray),
    )];
    divider_spans.extend(coalesce_cells(div_track));
    divider_spans.push(Span::styled(
        "─".repeat(meta_w),
        Style::default().fg(Color::DarkGray),
    ));

    (Line::from(header_spans), Line::from(divider_spans))
}

fn render_swimlanes_panel(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let state = app.state();
    let all_sessions = app.all_timeline_sessions();
    let sessions = app.timeline_sessions();
    let now = Utc::now();

    let title_text = t.timeline_title(sessions.len(), all_sessions.len(), app.timeline_active_only);
    let block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(title_text, Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" "),
        ]))
        .title_bottom(phase_legend_line(t))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .padding(Padding::horizontal(1));

    let inner = block.inner(area);
    frame.render_widget(block, area);
    push_hit(app, area, area, MouseTarget::TimelineList);

    if sessions.is_empty() {
        let msg = if app.timeline_active_only && !all_sessions.is_empty() {
            t.timeline_empty_active()
        } else {
            t.timeline_empty()
        };
        frame.render_widget(
            Paragraph::new(Span::styled(msg, Style::default().fg(Color::DarkGray)))
                .wrap(Wrap { trim: false }),
            inner,
        );
        return;
    }

    if inner.height < 4 || inner.width < 32 {
        return;
    }

    let total_w = usize::from(inner.width);
    let meta_w: usize = 13; // " 100% 10m00s"
    let label_w: usize = if total_w >= 110 { 24 } else { 20 };
    let track_w = total_w.saturating_sub(label_w + meta_w).max(8);

    let (window_start, window_end) = compute_time_window(&sessions, app.timeline_window, now);
    let grid_cols: Vec<usize> = if track_w >= 16 {
        vec![track_w / 4, track_w / 2, (track_w * 3) / 4]
    } else if track_w >= 8 {
        vec![track_w / 2]
    } else {
        vec![]
    };

    let (axis_hdr, axis_div) = render_axis_lines(
        t,
        label_w,
        track_w,
        meta_w,
        window_start,
        window_end,
        &grid_cols,
    );
    frame.render_widget(
        Paragraph::new(vec![axis_hdr, axis_div]),
        Rect::new(inner.x, inner.y, inner.width, 2),
    );

    let lanes_area = Rect::new(
        inner.x,
        inner.y.saturating_add(2),
        inner.width,
        inner.height.saturating_sub(2),
    );
    let lane_height: u16 = 2;
    let visible_slots = (lanes_area.height / lane_height).max(1) as usize;
    let selected = app.timeline_idx.min(sessions.len().saturating_sub(1));
    let scroll_start = sticky_scroll(
        app.timeline_scroll.get(),
        selected,
        visible_slots,
        sessions.len(),
    );
    app.timeline_scroll.set(scroll_start);

    for (slot_idx, (idx, sess)) in sessions
        .iter()
        .enumerate()
        .skip(scroll_start)
        .take(visible_slots)
        .enumerate()
    {
        let y = lanes_area.y + (slot_idx as u16) * lane_height;
        if y + lane_height > lanes_area.bottom() {
            break;
        }
        let lane_rect = Rect::new(lanes_area.x, y, lanes_area.width, lane_height);
        push_hit(app, lanes_area, lane_rect, MouseTarget::TimelineLane(idx));

        let is_selected = idx == selected;
        let issue = state.issue_by_id(&sess.issue_id);
        let ext_meta = state.external_meta(&sess.id);
        let is_idle_ext = state.is_external_session_idle(sess);
        let key = state.session_display_key(sess);
        let repo = state.session_display_repo(sess);
        let s_color = session_status_color(sess.status);
        let elapsed = if sess.status == SessionStatus::Running {
            format_elapsed(sess.started_at, now)
        } else {
            format_elapsed(sess.started_at, sess.updated_at)
        };

        // Line 1: Pointer + status glyph + role tag + key | Gantt track | pct + elapsed
        let mut line1_spans: Vec<Span<'static>> = Vec::new();
        if is_selected {
            line1_spans.push(Span::styled(
                "❯ ",
                Style::default().fg(s_color).add_modifier(Modifier::BOLD),
            ));
        } else {
            line1_spans.push(Span::raw("  "));
        }
        line1_spans.push(Span::styled(
            format!("{} ", status_glyph(sess, state.tick_count, is_idle_ext)),
            Style::default().fg(s_color),
        ));
        if let Some((tag, tag_color)) = role_short_tag(sess.role) {
            line1_spans.push(Span::styled(
                format!("{tag} "),
                Style::default()
                    .fg(tag_color)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        let used_prefix: usize = line1_spans.iter().map(Span::width).sum();
        let avail_key = label_w.saturating_sub(used_prefix + 1);
        let fitted_key = fit_display_width(&key, avail_key);
        let key_style = if is_selected {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else if sess.status == SessionStatus::Completed {
            Style::default().fg(Color::Gray)
        } else {
            Style::default().add_modifier(Modifier::BOLD)
        };
        line1_spans.push(Span::styled(fitted_key, key_style));
        pad_spans_to_width(&mut line1_spans, label_w);

        let segments = compute_phase_segments(sess, now);
        line1_spans.extend(render_lane_track(
            sess,
            &segments,
            window_start,
            window_end,
            track_w,
            &grid_cols,
            is_idle_ext,
        ));

        let pct_str = format!(" {:>3}%", sess.progress_pct);
        let time_str = format!(" {:>6}", elapsed);
        line1_spans.push(Span::styled(
            pct_str,
            Style::default().fg(if is_selected { s_color } else { Color::Reset }),
        ));
        line1_spans.push(Span::styled(
            time_str,
            Style::default().fg(Color::DarkGray),
        ));

        // Line 2: Indent + repo · phase · checklist · what it is doing right now
        let mut line2_spans: Vec<Span<'static>> = vec![if is_selected {
            Span::styled("│   ", Style::default().fg(s_color))
        } else {
            Span::raw("    ")
        }];
        line2_spans.push(Span::styled(
            repo,
            Style::default().fg(if is_selected {
                Color::Cyan
            } else {
                Color::DarkGray
            }),
        ));
        if let Some(branch) = ext_meta.and_then(|m| m.branch.as_deref()) {
            line2_spans.push(Span::styled(
                format!(" ({branch})"),
                Style::default().fg(Color::DarkGray),
            ));
        }
        line2_spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
        if is_idle_ext {
            line2_spans.push(Span::styled(
                t.session_status_idle(),
                Style::default().fg(Color::Magenta),
            ));
        } else if sess.status == SessionStatus::WaitingHuman {
            line2_spans.push(Span::styled(
                t.timeline_waiting_label(),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            line2_spans.push(Span::styled(
                t.session_phase(sess.progress.phase),
                Style::default()
                    .fg(phase_color(sess.progress.phase))
                    .add_modifier(if is_selected {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ));
        }

        let (todo_done, todo_total) = sess.progress.todo_counts();
        if todo_total > 0 {
            line2_spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
            line2_spans.push(Span::styled(
                format!("✓{todo_done}/{todo_total}"),
                Style::default().fg(Color::Green),
            ));
        }

        let prefix_w: usize = line2_spans.iter().map(Span::width).sum();
        let rem_w = total_w.saturating_sub(prefix_w + 5);
        if rem_w >= 8 {
            if let Some(blocker) = sess.progress.blocker_note.as_deref() {
                line2_spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
                line2_spans.push(Span::styled(
                    format!("! {}", fit_display_width(blocker, rem_w)),
                    Style::default().fg(Color::Yellow),
                ));
            } else if let Some(summary) = human_summary_text(sess) {
                line2_spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
                line2_spans.push(Span::styled(
                    format!("▸ {}", fit_display_width(summary, rem_w)),
                    if is_selected {
                        Style::default().add_modifier(Modifier::BOLD)
                    } else if sess.status == SessionStatus::Completed {
                        Style::default().fg(Color::DarkGray)
                    } else {
                        Style::default()
                    },
                ));
            } else if let Some(act) = latest_activity_text(sess) {
                line2_spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
                line2_spans.push(Span::styled(
                    format!("▸ {}", fit_display_width(act, rem_w)),
                    Style::default().fg(Color::DarkGray),
                ));
            } else if let Some(title) = issue
                .map(|i| i.title.as_str())
                .or_else(|| ext_meta.and_then(|m| m.prompt_summary.as_deref()))
            {
                line2_spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
                line2_spans.push(Span::styled(
                    fit_display_width(title, rem_w),
                    Style::default().fg(Color::DarkGray),
                ));
            }
        }

        frame.render_widget(
            Paragraph::new(vec![Line::from(line1_spans), Line::from(line2_spans)]),
            lane_rect,
        );
    }
}

fn render_inspector_panel(frame: &mut Frame, app: &App, area: Rect) {
    let sessions = app.timeline_sessions();
    let Some(sess) = sessions
        .get(app.timeline_idx.min(sessions.len().saturating_sub(1)))
        .copied()
    else {
        return;
    };

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(58), Constraint::Fill(42)])
        .split(area);

    render_inspector_overview(frame, app, sess, cols[0]);
    render_inspector_phase_trail(frame, app, sess, cols[1]);
}

fn render_inspector_overview(frame: &mut Frame, app: &App, sess: &AgentSession, area: Rect) {
    let t = app.t();
    let state = app.state();
    let issue = state.issue_by_id(&sess.issue_id);
    let ext_meta = state.external_meta(&sess.id);
    let is_idle_ext = state.is_external_session_idle(sess);
    let key = state.session_display_key(sess);
    let repo = state.session_display_repo(sess);
    let s_color = session_status_color(sess.status);

    let status_label = if is_idle_ext {
        t.session_status_idle()
    } else {
        t.session_status(sess.status)
    };

    let block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(key.clone(), Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" · ", Style::default().fg(Color::DarkGray)),
            Span::styled(t.session_role(sess.role), Style::default().fg(Color::Gray)),
            Span::styled(" · ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                status_label,
                Style::default().fg(s_color).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height == 0 || inner.width < 12 {
        return;
    }
    let max_w = usize::from(inner.width);
    let mut lines: Vec<Line<'static>> = Vec::new();

    // Line 1: Issue title or external prompt
    if let Some(title) = issue
        .map(|i| i.title.as_str())
        .or_else(|| ext_meta.and_then(|m| m.prompt_summary.as_deref()))
    {
        lines.push(Line::from(Span::styled(
            fit_display_width(title, max_w),
            Style::default().add_modifier(Modifier::BOLD),
        )));
    }

    // Line 2: 4-stage Phase Stepper + progress bar
    let (filled, track) = progress_bar(sess.progress_pct, 10);
    let mut stepper_spans = phase_stepper_spans(sess.progress.phase, sess.status, t);
    stepper_spans.extend([
        Span::raw("   "),
        Span::styled(filled, Style::default().fg(s_color)),
        Span::styled(track, Style::default().fg(Color::DarkGray)),
        Span::raw(format!(" {:>3}%", sess.progress_pct)),
    ]);
    lines.push(Line::from(stepper_spans));

    // Line 3: Repo · harness/model · tokens/cost · diff · sparkline
    let mut meta_spans: Vec<Span<'static>> = vec![
        Span::styled(repo, Style::default().fg(Color::Cyan)),
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("{}/{}", sess.backend.short_label(), sess.display_model()),
            Style::default().fg(Color::Gray),
        ),
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::raw(format!(
            "{} tok",
            format_tokens(sess.effective_total_tokens())
        )),
    ];
    let cost = sess.effective_cost_usd();
    if cost > 0.0 {
        meta_spans.push(Span::styled(
            format!(" ({})", format_usd(cost)),
            Style::default().fg(Color::DarkGray),
        ));
    }
    if let Some(summary) = issue.and_then(|i| i.review_summary.as_ref()) {
        meta_spans.extend([
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::raw(t.monitor_files_count(summary.files_changed)),
            Span::raw(" "),
            Span::styled(
                format!("+{}", summary.insertions),
                Style::default().fg(Color::Green),
            ),
            Span::raw(" "),
            Span::styled(
                format!("-{}", summary.deletions),
                Style::default().fg(Color::Red),
            ),
        ]);
    }
    if !sess.progress.activity_history.is_empty() {
        meta_spans.extend([
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                sparkline_str(&sess.progress.activity_history),
                Style::default().fg(Color::Cyan),
            ),
        ]);
    }
    lines.push(Line::from(meta_spans));

    // Line 4: Focus / Blocker
    if let Some(blocker) = sess.progress.blocker_note.as_deref() {
        lines.push(Line::from(vec![
            Span::styled(
                "! ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                fit_display_width(blocker, max_w.saturating_sub(2)),
                Style::default().fg(Color::Yellow),
            ),
        ]));
    } else if let Some(summary) = human_summary_text(sess) {
        lines.push(Line::from(vec![
            Span::styled("▸ ", Style::default().fg(Color::Cyan)),
            Span::raw(fit_display_width(summary, max_w.saturating_sub(2))),
        ]));
    }

    // Remaining lines: Checklist items if present, otherwise recent logs
    let remaining = usize::from(inner.height).saturating_sub(lines.len());
    if remaining > 0 {
        if !sess.progress.todos.is_empty() {
            let (done, total) = sess.progress.todo_counts();
            lines.push(Line::from(Span::styled(
                format!("{} ({done}/{total})", t.checklist_heading()),
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )));
            for item in sess.progress.todos.iter().take(remaining.saturating_sub(1)) {
                let (glyph, g_style, text_style) = match item.status {
                    TodoStatus::Completed => (
                        "  ✓ ",
                        Style::default().fg(Color::Green),
                        Style::default().add_modifier(Modifier::DIM),
                    ),
                    TodoStatus::InProgress => (
                        "  ● ",
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    TodoStatus::Pending => (
                        "  ☐ ",
                        Style::default().fg(Color::DarkGray),
                        Style::default(),
                    ),
                };
                let label = item
                    .active_form
                    .as_deref()
                    .filter(|_| item.status == TodoStatus::InProgress)
                    .unwrap_or(item.content.as_str());
                lines.push(Line::from(vec![
                    Span::styled(glyph, g_style),
                    Span::styled(
                        fit_display_width(label, max_w.saturating_sub(4)),
                        text_style,
                    ),
                ]));
            }
        } else if !sess.logs.is_empty() {
            lines.push(Line::from(Span::styled(
                t.timeline_recent_activity_title(),
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::BOLD),
            )));
            let take_n = remaining.saturating_sub(1);
            for entry in sess.logs.iter().rev().take(take_n).collect::<Vec<_>>().into_iter().rev() {
                let lvl_color = match entry.level {
                    LogLevel::Tool => Color::Cyan,
                    LogLevel::Warn => Color::Yellow,
                    LogLevel::Success => Color::Green,
                    LogLevel::Decision => Color::Magenta,
                    LogLevel::Info => Color::Gray,
                };
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("  {}  ", format_local_hms(entry.timestamp)),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        fit_display_width(&entry.message, max_w.saturating_sub(12)),
                        Style::default().fg(lvl_color),
                    ),
                ]));
            }
        }
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_inspector_phase_trail(frame: &mut Frame, app: &App, sess: &AgentSession, area: Rect) {
    let t = app.t();
    let now = Utc::now();
    let elapsed = if sess.status == SessionStatus::Running {
        format_elapsed(sess.started_at, now)
    } else {
        format_elapsed(sess.started_at, sess.updated_at)
    };

    let block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                t.timeline_phase_trail_title(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" · {elapsed}"),
                Style::default().fg(Color::DarkGray),
            ),
            Span::raw(" "),
        ]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height == 0 || inner.width < 14 {
        return;
    }

    let segments = compute_phase_segments(sess, now);
    let max_rows = usize::from(inner.height);
    let max_w = usize::from(inner.width);

    if segments.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.timeline_no_events(),
                Style::default().fg(Color::DarkGray),
            )),
            inner,
        );
        return;
    }

    // Show the most recent segments that fit inside the inspector viewport.
    let start_idx = segments.len().saturating_sub(max_rows);
    let visible = &segments[start_idx..];
    let is_live = matches!(
        sess.status,
        SessionStatus::Running | SessionStatus::WaitingHuman | SessionStatus::Paused
    );

    let mut lines: Vec<Line<'static>> = Vec::with_capacity(visible.len());
    for (offset, seg) in visible.iter().enumerate() {
        let is_last = start_idx + offset + 1 == segments.len();
        let dur = format_duration_secs((seg.end - seg.start).num_seconds());
        let (phase_lbl, color) = match seg.kind {
            SegmentKind::Phase(p) => (t.session_phase(p), phase_color(p)),
            SegmentKind::Waiting => (t.timeline_waiting_label(), Color::Yellow),
            SegmentKind::Paused => (t.timeline_paused_label(), Color::Magenta),
            SegmentKind::Queued => (t.timeline_queued_label(), Color::DarkGray),
        };

        let mut spans: Vec<Span<'static>> = vec![
            Span::styled(
                format!("{}  ", format_local_hms(seg.start)),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled("■ ", Style::default().fg(color)),
            Span::styled(
                fit_display_width(phase_lbl, 10),
                Style::default()
                    .fg(color)
                    .add_modifier(if is_last && is_live {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
        ];
        pad_spans_to_width(&mut spans, 22);
        spans.push(Span::styled(
            format!("{dur:>6}"),
            Style::default().fg(if is_last && is_live {
                Color::Reset
            } else {
                Color::DarkGray
            }),
        ));

        let used_w: usize = spans.iter().map(Span::width).sum();
        let rem_w = max_w.saturating_sub(used_w + 2);
        if rem_w >= 6
            && let Some(lbl) = seg.label.as_deref()
        {
            spans.push(Span::raw("  "));
            spans.push(Span::styled(
                fit_display_width(lbl, rem_w),
                Style::default().fg(Color::DarkGray),
            ));
        }

        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_compact_lanes(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let state = app.state();
    let all_sessions = app.all_timeline_sessions();
    let sessions = app.timeline_sessions();
    let now = Utc::now();

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    push_hit(app, area, area, MouseTarget::TimelineList);

    if sessions.is_empty() {
        let msg = if app.timeline_active_only && !all_sessions.is_empty() {
            t.timeline_empty_active()
        } else {
            t.timeline_empty()
        };
        frame.render_widget(
            Paragraph::new(Span::styled(msg, Style::default().fg(Color::DarkGray)))
                .wrap(Wrap { trim: false }),
            inner,
        );
        return;
    }

    let (window_start, window_end) = compute_time_window(&sessions, app.timeline_window, now);
    let lane_height: u16 = 3;
    let visible_slots = (inner.height / lane_height).max(1) as usize;
    let selected = app.timeline_idx.min(sessions.len().saturating_sub(1));
    let scroll_start = sticky_scroll(
        app.timeline_scroll.get(),
        selected,
        visible_slots,
        sessions.len(),
    );
    app.timeline_scroll.set(scroll_start);

    let w = usize::from(inner.width);
    let track_w = w.saturating_sub(16).clamp(8, 28);

    for (slot_idx, (idx, sess)) in sessions
        .iter()
        .enumerate()
        .skip(scroll_start)
        .take(visible_slots)
        .enumerate()
    {
        let y = inner.y + (slot_idx as u16) * lane_height;
        if y + lane_height > inner.bottom() {
            break;
        }
        let lane_rect = Rect::new(inner.x, y, inner.width, lane_height);
        push_hit(app, inner, lane_rect, MouseTarget::TimelineLane(idx));

        let is_selected = idx == selected;
        let is_idle_ext = state.is_external_session_idle(sess);
        let key = state.session_display_key(sess);
        let s_color = session_status_color(sess.status);
        let elapsed = if sess.status == SessionStatus::Running {
            format_elapsed(sess.started_at, now)
        } else {
            format_elapsed(sess.started_at, sess.updated_at)
        };

        let mut l1 = vec![
            Span::styled(
                if is_selected { "❯ " } else { "  " },
                Style::default().fg(s_color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{} ", status_glyph(sess, state.tick_count, is_idle_ext)),
                Style::default().fg(s_color),
            ),
            Span::styled(
                fit_display_width(&key, w.saturating_sub(20)),
                Style::default()
                    .fg(if is_selected { Color::Cyan } else { Color::Reset })
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" · ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.session_phase(sess.progress.phase),
                Style::default().fg(phase_color(sess.progress.phase)),
            ),
            Span::styled(
                format!(" {:>3}% {}", sess.progress_pct, elapsed),
                Style::default().fg(Color::DarkGray),
            ),
        ];
        if let Some((tag, tag_color)) = role_short_tag(sess.role) {
            l1.insert(
                2,
                Span::styled(format!("{tag} "), Style::default().fg(tag_color)),
            );
        }

        let segments = compute_phase_segments(sess, now);
        let mut l2 = vec![Span::raw("  ")];
        l2.extend(render_lane_track(
            sess,
            &segments,
            window_start,
            window_end,
            track_w,
            &[],
            is_idle_ext,
        ));
        l2.push(Span::styled(
            format!(" {}", t.timeline_now()),
            Style::default().fg(Color::DarkGray),
        ));

        let summary_text = sess
            .progress
            .blocker_note
            .as_deref()
            .or_else(|| human_summary_text(sess))
            .or_else(|| latest_activity_text(sess))
            .unwrap_or("");
        let l3 = if let Some(blocker) = sess.progress.blocker_note.as_deref() {
            Line::from(vec![
                Span::styled("  ! ", Style::default().fg(Color::Yellow)),
                Span::styled(
                    truncate_chars(blocker, w.saturating_sub(4).max(8)),
                    Style::default().fg(Color::Yellow),
                ),
            ])
        } else {
            Line::from(vec![
                Span::styled("  ▸ ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    truncate_chars(summary_text, w.saturating_sub(4).max(8)),
                    Style::default().fg(Color::Gray),
                ),
            ])
        };

        frame.render_widget(
            Paragraph::new(vec![Line::from(l1), Line::from(l2), l3]),
            lane_rect,
        );
    }
}

fn render_compact_detail(frame: &mut Frame, app: &App, area: Rect) {
    let sessions = app.timeline_sessions();
    let Some(sess) = sessions
        .get(app.timeline_idx.min(sessions.len().saturating_sub(1)))
        .copied()
    else {
        let t = app.t();
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.timeline_empty(),
                Style::default().fg(Color::DarkGray),
            )),
            area,
        );
        return;
    };

    if area.height >= 16 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .spacing(1)
            .constraints([Constraint::Fill(55), Constraint::Fill(45)])
            .split(area);
        render_inspector_overview(frame, app, sess, split[0]);
        render_inspector_phase_trail(frame, app, sess, split[1]);
    } else {
        render_inspector_overview(frame, app, sess, area);
    }
}
