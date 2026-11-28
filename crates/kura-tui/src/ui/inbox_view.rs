use crate::app::{ActionKind, App, CompactInboxPane, InboxItem};
use crate::hyperlink::format_pr_label;
use crate::mouse::MouseTarget;
use crate::ui::markdown::{
    add_modifier_to_lines, prefix_lines, prefixed_content_width,
    render_markdown_nonblocking as render_markdown,
    render_markdown_prefixed_nonblocking as render_markdown_prefixed, tint_plain_spans,
};
use crate::ui::{format_local_hms, push_hit, session_status_color, sticky_scroll};
use kura_core::{
    AttentionRequest, AttentionSeverity, InboxPriority, InboxPriorityLevel, Issue, ParentState,
    SessionRole, SessionStatus,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Cell, Padding, Paragraph, Row, Table, Wrap};

const EMPTY_INBOX_HEIGHT: u16 = 7;

enum EmptyInboxState {
    FilteredHidden {
        repo_label: String,
        hidden_count: usize,
    },
    Running {
        running_sessions: usize,
        awake_parents: usize,
    },
    Idle,
}

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    let items = app.inbox_items();

    if app.is_compact() {
        render_compact_inbox(frame, app, &items, area);
        return;
    }

    let vertical_constraints = if items.is_empty() {
        [Constraint::Length(EMPTY_INBOX_HEIGHT), Constraint::Fill(1)]
    } else {
        [Constraint::Fill(56), Constraint::Fill(44)]
    };
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints(vertical_constraints)
        .split(area);

    render_attention_section(frame, app, &items, vertical[0]);

    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(64), Constraint::Fill(36)])
        .split(vertical[1]);

    render_sessions_table(frame, app, bottom[0]);
    render_event_timeline(frame, app, bottom[1]);
}

fn render_compact_inbox(frame: &mut Frame, app: &App, items: &[InboxItem], area: Rect) {
    let t = app.t();
    let state = app.state();
    let rf = app.repo_filter.as_ref();
    let sess_count = state
        .sessions
        .iter()
        .filter(|s| !state.is_issue_id_archived(&s.issue_id) && rf.is_none_or(|f| &s.repo_id == f))
        .count();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(1), Constraint::Min(4)])
        .split(area);

    // Sub-tab bar: Inbox(N) | Sessions(M) | Log
    let active_pane = if app.compact_inbox_pane == CompactInboxPane::Detail && items.is_empty() {
        CompactInboxPane::List
    } else {
        app.compact_inbox_pane
    };
    let tabs = [
        (
            CompactInboxPane::List,
            format!("{}({})", t.compact_inbox_tab(), items.len()),
        ),
        (
            CompactInboxPane::Sessions,
            format!("{}({sess_count})", t.compact_sessions_tab()),
        ),
        (
            CompactInboxPane::Activity,
            t.compact_activity_tab().to_string(),
        ),
    ];
    let mut tab_spans: Vec<Span> = Vec::new();
    let mut x = chunks[0].x;
    for (idx, (pane, label)) in tabs.into_iter().enumerate() {
        if idx > 0 {
            tab_spans.push(Span::raw("  "));
            x = x.saturating_add(2);
        }
        let w = Span::raw(&label).width() as u16;
        push_hit(
            app,
            chunks[0],
            Rect::new(x, chunks[0].y, w, 1),
            MouseTarget::CompactInboxTab(pane),
        );
        let selected = active_pane == pane
            || (pane == CompactInboxPane::List && active_pane == CompactInboxPane::Detail);
        let style = if selected {
            Style::default()
                .fg(if pane == CompactInboxPane::List && !items.is_empty() {
                    Color::Yellow
                } else {
                    Color::Cyan
                })
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            Style::default().fg(Color::DarkGray)
        };
        tab_spans.push(Span::styled(label, style));
        x = x.saturating_add(w);
    }
    frame.render_widget(Paragraph::new(Line::from(tab_spans)), chunks[0]);

    match active_pane {
        CompactInboxPane::List => {
            if items.is_empty() {
                render_empty_inbox(frame, app, chunks[1]);
            } else {
                render_inbox_cards_list(frame, app, items, chunks[1], true);
            }
        }
        CompactInboxPane::Detail => {
            let selected_idx = app.inbox_idx.min(items.len().saturating_sub(1));
            match items.get(selected_idx) {
                Some(InboxItem::Attention(att_id)) => {
                    if let Some(att) = state.attentions.iter().find(|a| &a.id == att_id) {
                        render_attention_details(frame, app, att, chunks[1]);
                    }
                }
                Some(InboxItem::Review(issue_id)) => {
                    if let Some(issue) = state.issue_by_id(issue_id) {
                        render_review_details(frame, app, issue, chunks[1]);
                    }
                }
                None => render_empty_inbox(frame, app, chunks[1]),
            }
        }
        CompactInboxPane::Sessions => render_compact_sessions(frame, app, chunks[1]),
        CompactInboxPane::Activity => render_event_timeline(frame, app, chunks[1]),
    }
}

fn render_compact_sessions(frame: &mut Frame, app: &App, area: Rect) {
    let state = app.state();
    let t = app.t();
    let rf = app.repo_filter.as_ref();
    let now = chrono::Utc::now();

    let block = Block::default()
        .title(t.sessions_title())
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::new(1, 1, 0, 0));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let sessions: Vec<_> = state
        .sessions
        .iter()
        .filter(|s| !state.is_issue_id_archived(&s.issue_id) && rf.is_none_or(|f| &s.repo_id == f))
        .collect();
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

    let mut lines: Vec<Line> = Vec::new();
    for (idx, s) in sessions.iter().enumerate() {
        if idx > 0 {
            lines.push(Line::from(""));
        }
        let key = state
            .issue_by_id(&s.issue_id)
            .map(|i| i.key.clone())
            .unwrap_or_else(|| {
                if s.role == SessionRole::Supervisor || s.issue_id.0.is_empty() {
                    "SUPERVISOR".into()
                } else {
                    "?".into()
                }
            });
        let elapsed = if s.status == SessionStatus::Running {
            crate::ui::format_elapsed(s.started_at, now)
        } else {
            crate::ui::format_elapsed(s.started_at, s.updated_at)
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("{key} "),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                t.session_status(s.status),
                Style::default().fg(session_status_color(s.status)),
            ),
            Span::raw(format!(" {}% ", s.progress_pct)),
            Span::styled(elapsed, Style::default().fg(Color::DarkGray)),
        ]));
        let activity = crate::ui::latest_activity_text(s)
            .map(|m| {
                crate::ui::truncate_chars(m, usize::from(inner.width).saturating_sub(2).max(12))
            })
            .unwrap_or_else(|| format!("{} · {}", s.backend.short_label(), s.display_model()));
        lines.push(Line::from(Span::styled(
            format!("  {activity}"),
            Style::default().fg(Color::DarkGray),
        )));
    }
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), inner);
}

fn classify_empty_inbox(app: &App) -> EmptyInboxState {
    let state = app.state();
    let rf = app.repo_filter.as_ref();

    if rf.is_some() {
        let hidden_count = state.pending_attentions(None).len() + state.pending_reviews(None).len();
        if hidden_count > 0 {
            return EmptyInboxState::FilteredHidden {
                repo_label: app.active_repo_filter_label(),
                hidden_count,
            };
        }
    }

    let running_sessions = state
        .sessions
        .iter()
        .filter(|s| {
            s.status == SessionStatus::Running
                && !state.is_issue_id_archived(&s.issue_id)
                && rf.is_none_or(|f| &s.repo_id == f)
        })
        .count();
    let awake_parents = state
        .parent_contexts
        .iter()
        .filter(|c| {
            c.state == ParentState::Awake
                && !state.is_issue_id_archived(&c.issue_id)
                && rf.is_none_or(|f| {
                    state
                        .issue_by_id(&c.issue_id)
                        .is_some_and(|issue| &issue.repo_id == f)
                })
        })
        .count();

    if running_sessions > 0 || awake_parents > 0 {
        EmptyInboxState::Running {
            running_sessions,
            awake_parents,
        }
    } else {
        EmptyInboxState::Idle
    }
}

fn render_empty_inbox(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let (border_color, icon, title, subtitle, hints): (
        Color,
        &'static str,
        String,
        String,
        Vec<(&'static str, &'static str)>,
    ) = match classify_empty_inbox(app) {
        EmptyInboxState::FilteredHidden {
            repo_label,
            hidden_count,
        } => (
            Color::Yellow,
            "! ",
            t.inbox_empty_filtered_title(&repo_label),
            t.inbox_empty_filtered_subtitle(hidden_count),
            vec![
                ("r", t.inbox_hint_switch_repo()),
                ("1", t.inbox_hint_tree()),
            ],
        ),
        EmptyInboxState::Running {
            running_sessions,
            awake_parents,
        } => (
            Color::Green,
            "✓ ",
            t.inbox_empty_running_title().into(),
            t.inbox_empty_running_subtitle(running_sessions, awake_parents),
            vec![("1", t.inbox_hint_tree()), ("6", t.inbox_hint_timeline())],
        ),
        EmptyInboxState::Idle => (
            Color::DarkGray,
            "· ",
            t.inbox_empty_idle_title().into(),
            t.inbox_empty_idle_subtitle().into(),
            vec![
                ("1", t.inbox_hint_start_in_tree()),
                ("R", t.inbox_hint_sync_linear()),
            ],
        ),
    };

    let mut hint_spans = Vec::new();
    for (idx, (key, label)) in hints.into_iter().enumerate() {
        if idx > 0 {
            hint_spans.push(Span::raw("   "));
        }
        hint_spans.push(Span::styled(
            format!("{key} "),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
        hint_spans.push(Span::styled(label, Style::default().fg(Color::Gray)));
    }

    let compact = app.is_compact();
    let block = Block::default()
        .title(format!(" {} ", t.attention_inbox_title(0)))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(if compact {
            Padding::new(1, 1, 0, 0)
        } else {
            Padding::new(2, 2, 1, 1)
        });
    let p = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                icon,
                Style::default()
                    .fg(border_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(title, Style::default().add_modifier(Modifier::BOLD)),
        ]),
        Line::from(Span::styled(subtitle, Style::default().fg(Color::DarkGray))),
        Line::from(hint_spans),
    ])
    .wrap(Wrap { trim: false })
    .block(block);
    frame.render_widget(p, area);
}

fn render_attention_section(frame: &mut Frame, app: &App, items: &[InboxItem], area: Rect) {
    let state = app.state();

    if items.is_empty() {
        render_empty_inbox(frame, app, area);
        return;
    }

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(45), Constraint::Fill(55)])
        .split(area);

    render_inbox_cards_list(frame, app, items, cols[0], false);

    let selected_idx = app.inbox_idx.min(items.len().saturating_sub(1));
    match items.get(selected_idx) {
        Some(InboxItem::Attention(att_id)) => {
            if let Some(att) = state.attentions.iter().find(|a| &a.id == att_id) {
                render_attention_details(frame, app, att, cols[1]);
            }
        }
        Some(InboxItem::Review(issue_id)) => {
            if let Some(issue) = state.issue_by_id(issue_id) {
                render_review_details(frame, app, issue, cols[1]);
            }
        }
        None => {}
    }
}

fn render_inbox_cards_list(
    frame: &mut Frame,
    app: &App,
    items: &[InboxItem],
    area: Rect,
    compact: bool,
) {
    let state = app.state();
    let t = app.t();
    let has_attention = items
        .iter()
        .any(|item| matches!(item, InboxItem::Attention(_)));
    let accent = if has_attention {
        Color::Yellow
    } else {
        Color::Green
    };

    let inbox_block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                t.attention_inbox_title(items.len()),
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(accent))
        .padding(if compact {
            Padding::new(0, 0, 0, 0)
        } else {
            Padding::new(1, 1, 1, 0)
        });

    let inbox_inner = inbox_block.inner(area);
    frame.render_widget(inbox_block, area);
    push_hit(app, area, area, MouseTarget::InboxList);

    let any_priority_reason = items.iter().any(|item| {
        let prio = match item {
            InboxItem::Attention(att_id) => state.inbox_priority_for_attention(att_id),
            InboxItem::Review(issue_id) => state.inbox_priority_for_review(issue_id),
        };
        prio.is_some_and(|p| !p.reason.trim().is_empty())
    });

    // Render each inbox item as a crisp rounded card (4 lines tall, or 5 when priority reasons exist)
    let card_height: u16 = if any_priority_reason { 5 } else { 4 };
    let visible_slots = (inbox_inner.height / card_height).max(1) as usize;
    let selected_idx = app.inbox_idx.min(items.len().saturating_sub(1));
    let scroll_start = sticky_scroll(
        app.inbox_scroll.get(),
        selected_idx,
        visible_slots,
        items.len(),
    );
    app.inbox_scroll.set(scroll_start);

    for (slot_idx, (idx, item)) in items
        .iter()
        .enumerate()
        .skip(scroll_start)
        .take(visible_slots)
        .enumerate()
    {
        let y = inbox_inner.y + (slot_idx as u16) * card_height;
        if y + card_height > inbox_inner.y + inbox_inner.height {
            break;
        }
        let card_area = Rect {
            x: inbox_inner.x,
            y,
            width: inbox_inner.width,
            height: card_height,
        };
        push_hit(app, inbox_inner, card_area, MouseTarget::InboxCard(idx));

        let selected = idx == selected_idx;
        match item {
            InboxItem::Attention(att_id) => {
                if let Some(att) = state.attentions.iter().find(|a| &a.id == att_id) {
                    render_attention_card(
                        frame,
                        app,
                        att,
                        selected,
                        card_area,
                        any_priority_reason,
                    );
                }
            }
            InboxItem::Review(issue_id) => {
                if let Some(issue) = state.issue_by_id(issue_id) {
                    render_review_card(frame, app, issue, selected, card_area, any_priority_reason);
                }
            }
        }
    }
}

fn inbox_priority_color(level: InboxPriorityLevel) -> Color {
    match level {
        InboxPriorityLevel::Critical => Color::Red,
        InboxPriorityLevel::High => Color::Yellow,
        InboxPriorityLevel::Medium => Color::Cyan,
        InboxPriorityLevel::Low => Color::DarkGray,
    }
}

fn priority_badge_span(t: crate::i18n::Text, prio: &InboxPriority) -> Span<'static> {
    let color = inbox_priority_color(prio.level);
    Span::styled(
        format!("[#{} {}] ", prio.rank, t.inbox_priority_badge(prio.level)),
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    )
}

fn priority_detail_lines(
    t: crate::i18n::Text,
    prio: &InboxPriority,
    content_width: u16,
) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(vec![
        priority_badge_span(t, prio),
        Span::styled(
            t.inbox_priority_heading(),
            Style::default().fg(Color::DarkGray),
        ),
    ])];
    let reason = prio.reason.trim();
    if !reason.is_empty() {
        lines.extend(tint_plain_spans(
            render_markdown(reason, content_width),
            inbox_priority_color(prio.level),
            Modifier::empty(),
        ));
    }
    lines.push(Line::from(""));
    lines
}

fn priority_reason_card_line(reason: &str, max_width: u16) -> Line<'static> {
    let rendered = render_markdown(reason, max_width.max(1));
    let truncated = rendered.len() > 1;
    let first = rendered
        .into_iter()
        .next()
        .unwrap_or_else(|| Line::from(""));
    let mut styled = tint_plain_spans(vec![first], Color::DarkGray, Modifier::empty())
        .into_iter()
        .next()
        .unwrap_or_else(|| Line::from(""));
    let mut spans = vec![Span::styled("  ↳ ", Style::default().fg(Color::DarkGray))];
    spans.append(&mut styled.spans);
    if truncated {
        spans.push(Span::styled("…", Style::default().fg(Color::DarkGray)));
    }
    Line::from(spans)
}

fn render_attention_card(
    frame: &mut Frame,
    app: &App,
    att: &AttentionRequest,
    selected: bool,
    card_area: Rect,
    show_reason_line: bool,
) {
    let state = app.state();
    let t = app.t();
    let issue_key = state
        .issue_by_id(&att.issue_id)
        .map(|i| i.key.as_str())
        .unwrap_or_else(|| {
            if att.role == SessionRole::Supervisor || att.issue_id.0.is_empty() {
                "SUPERVISOR"
            } else {
                "?"
            }
        });
    let repo_name = state
        .repo_by_id(&att.repo_id)
        .map(|r| r.name.as_str())
        .unwrap_or_else(|| {
            if att.role == SessionRole::Supervisor {
                t.supervisor_global_scope()
            } else {
                "?"
            }
        });
    let priority = state.inbox_priority_for_attention(&att.id);
    let sev_color = match att.severity {
        AttentionSeverity::Blocker => Color::Red,
        AttentionSeverity::Approval => Color::Yellow,
        AttentionSeverity::Decision => Color::Cyan,
    };

    let border_style = if selected {
        Style::default().fg(sev_color)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let pointer = if selected {
        Span::styled(
            "❯ ",
            Style::default().fg(sev_color).add_modifier(Modifier::BOLD),
        )
    } else {
        Span::raw("  ")
    };

    let mut line1_spans = vec![pointer];
    if let Some(prio) = priority {
        line1_spans.push(priority_badge_span(t, prio));
    }
    line1_spans.extend([
        Span::styled(
            format!("! {:<9} ", t.attention_severity(att.severity)),
            Style::default().fg(sev_color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{issue_key}  "),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(repo_name, Style::default().fg(Color::DarkGray)),
    ]);
    let line1 = Line::from(line1_spans);

    let line2 = Line::from(vec![
        Span::raw("  "),
        Span::styled(
            att.title.clone(),
            if selected {
                Style::default().add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            },
        ),
    ]);

    let mut card_lines = vec![line1, line2];
    if show_reason_line {
        let reason_line = priority
            .map(|p| p.reason.trim())
            .filter(|r| !r.is_empty())
            .map(|r| {
                let max_width = card_area.width.saturating_sub(9).max(8);
                priority_reason_card_line(r, max_width)
            })
            .unwrap_or_else(|| Line::from(""));
        card_lines.push(reason_line);
    }

    let card = Paragraph::new(card_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(border_style)
            .padding(Padding::horizontal(1)),
    );
    frame.render_widget(card, card_area);
}

fn render_review_card(
    frame: &mut Frame,
    app: &App,
    issue: &Issue,
    selected: bool,
    card_area: Rect,
    show_reason_line: bool,
) {
    let state = app.state();
    let t = app.t();
    let repo_name = state
        .repo_by_id(&issue.repo_id)
        .map(|r| r.name.as_str())
        .unwrap_or("?");
    let priority = state.inbox_priority_for_review(&issue.id);
    let has_conflicts = !app.conflicts_for_issue(&issue.id).is_empty();
    let awaiting_pr = state.is_awaiting_pr_for_team_review(issue);
    let (badge, color) = if has_conflicts {
        (t.card_badge_conflict(), Color::Red)
    } else if awaiting_pr {
        (t.card_badge_open_pr(), Color::Cyan)
    } else {
        (t.card_badge_review(), Color::Green)
    };

    let border_style = if selected {
        Style::default().fg(color)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let pointer = if selected {
        Span::styled(
            "❯ ",
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        )
    } else {
        Span::raw("  ")
    };

    let mut line1_spans = vec![pointer];
    if let Some(prio) = priority {
        line1_spans.push(priority_badge_span(t, prio));
    }
    line1_spans.extend([
        Span::styled(
            format!("{badge} "),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{}  ", issue.key),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(repo_name, Style::default().fg(Color::DarkGray)),
    ]);
    if let Some(pr) = &issue.pr_url {
        let pr_label = format_pr_label(pr);
        app.link_map
            .push_scoped(card_area, pr_label.clone(), pr.clone());
        line1_spans.push(Span::styled(
            format!("  {pr_label}"),
            Style::default().fg(Color::Cyan),
        ));
    }

    let line2 = Line::from(vec![
        Span::raw("  "),
        Span::styled(
            issue.title.clone(),
            if selected {
                Style::default().add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            },
        ),
    ]);

    let mut card_lines = vec![Line::from(line1_spans), line2];
    if show_reason_line {
        let reason_line = priority
            .map(|p| p.reason.trim())
            .filter(|r| !r.is_empty())
            .map(|r| {
                let max_width = card_area.width.saturating_sub(9).max(8);
                priority_reason_card_line(r, max_width)
            })
            .unwrap_or_else(|| Line::from(""));
        card_lines.push(reason_line);
    }

    let card = Paragraph::new(card_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(border_style)
            .padding(Padding::horizontal(1)),
    );
    frame.render_widget(card, card_area);
}

fn render_attention_details(frame: &mut Frame, app: &App, att: &AttentionRequest, area: Rect) {
    let state = app.state();
    let t = app.t();
    let content_width = area.width.saturating_sub(6).max(1);
    let issue_key = state
        .issue_by_id(&att.issue_id)
        .map(|i| i.key.as_str())
        .unwrap_or_else(|| {
            if att.role == SessionRole::Supervisor || att.issue_id.0.is_empty() {
                "SUPERVISOR"
            } else {
                "?"
            }
        });
    let mut lines = Vec::new();
    if let Some(prio) = state.inbox_priority_for_attention(&att.id) {
        lines.extend(priority_detail_lines(t, prio, content_width));
    }
    if att.role == SessionRole::Supervisor {
        lines.push(Line::from(vec![
            Span::styled(
                issue_key,
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.session_role(att.role),
                Style::default().fg(Color::DarkGray),
            ),
        ]));
    }
    lines.extend([
        Line::from(Span::styled(
            att.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            t.question(),
            Style::default().fg(Color::DarkGray),
        )),
    ]);
    lines.extend(render_markdown(&att.question, content_width));
    if !att.context.trim().is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.context(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.extend(add_modifier_to_lines(
            render_markdown(&att.context, content_width),
            Modifier::DIM,
        ));
    }
    lines.extend([
        Line::from(""),
        Line::from(vec![
            Span::styled(t.options_heading(), Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.press_enter_or_a_to_answer(),
                Style::default().fg(Color::Yellow),
            ),
        ]),
    ]);
    for (idx, opt) in att.options.iter().enumerate() {
        let prefix = format!("  {}  ", idx + 1);
        let cont = " ".repeat(prefix.chars().count());
        lines.extend(render_markdown_prefixed(
            opt,
            vec![Span::styled(prefix, Style::default().fg(Color::Cyan))],
            vec![Span::raw(cont)],
            content_width,
        ));
    }

    let compact = app.is_compact();
    let back_label = format!(" {} ", t.compact_back());
    let title = if compact {
        Line::from(vec![
            Span::styled(
                back_label.clone(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("·", Style::default().fg(Color::DarkGray)),
            Span::raw(t.decision_details_title()),
        ])
    } else {
        Line::from(t.decision_details_title())
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(if compact {
            Color::Yellow
        } else {
            Color::DarkGray
        }))
        .padding(if compact {
            Padding::new(1, 1, 0, 0)
        } else {
            Padding::new(2, 2, 1, 1)
        });
    let inner = block.inner(area);
    frame.render_widget(block, area);
    push_hit(app, area, area, MouseTarget::InboxDetailPane);
    if compact {
        let back_w = Span::raw(&back_label).width() as u16;
        push_hit(
            app,
            area,
            Rect::new(area.x + 1, area.y, back_w, 1),
            MouseTarget::CompactInboxBack,
        );
    }

    let (body_area, action_bar_area) = if compact && inner.height >= 4 {
        let parts = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(2), Constraint::Length(1)])
            .split(inner);
        (parts[0], Some(parts[1]))
    } else {
        (inner, None)
    };

    let preview = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total_wrapped = preview.line_count(body_area.width).min(u16::MAX as usize) as u16;
    let max_scroll = total_wrapped.saturating_sub(body_area.height);
    app.inbox_detail_max_scroll.set(max_scroll);
    let scroll_y = app.inbox_detail_scroll.get().min(max_scroll);
    app.inbox_detail_scroll.set(scroll_y);
    frame.render_widget(preview.scroll((scroll_y, 0)), body_area);

    if let Some(bar_area) = action_bar_area {
        render_compact_quick_actions(
            frame,
            app,
            bar_area,
            &[
                (
                    format!("[{}]", t.action_resolve()),
                    ActionKind::ResolveAttention,
                    Color::Yellow,
                ),
                (
                    format!("[{}]", t.action_dismiss()),
                    ActionKind::DismissAttention,
                    Color::Gray,
                ),
            ],
        );
    }
}

fn render_review_details(frame: &mut Frame, app: &App, issue: &Issue, area: Rect) {
    let state = app.state();
    let t = app.t();
    let content_width = area.width.saturating_sub(6).max(1);
    let conflicts = app.conflicts_for_issue(&issue.id);
    let actions = app.available_actions();
    let awaiting_pr = state.is_awaiting_pr_for_team_review(issue);
    let accent = if !conflicts.is_empty() {
        Color::Red
    } else if awaiting_pr {
        Color::Cyan
    } else {
        Color::Green
    };

    let mut lines = Vec::new();
    if let Some(prio) = state.inbox_priority_for_review(&issue.id) {
        lines.extend(priority_detail_lines(t, prio, content_width));
    }
    lines.extend([
        Line::from(vec![
            Span::styled(
                if !conflicts.is_empty() {
                    t.merge_conflict_banner()
                } else if awaiting_pr {
                    t.open_pr_for_team_review_banner()
                } else {
                    t.ready_for_review()
                },
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                issue.key.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            issue.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
    ]);

    if issue.branch_name.is_some() || issue.pr_url.is_some() {
        let mut meta = Vec::new();
        if let Some(branch) = &issue.branch_name {
            meta.push(Span::styled(
                branch.clone(),
                Style::default().fg(Color::Green),
            ));
        }
        if let Some(pr) = &issue.pr_url {
            if !meta.is_empty() {
                meta.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
            }
            meta.push(Span::styled(pr.clone(), Style::default().fg(Color::Cyan)));
        }
        lines.push(Line::from(meta));
    }

    if let Some(summary) = &issue.review_summary {
        lines.push(Line::from(vec![
            Span::raw(t.commits_and_files(summary.commits_ahead, summary.files_changed)),
            Span::styled(
                format!("+{}", summary.insertions),
                Style::default().fg(Color::Green),
            ),
            Span::raw(" "),
            Span::styled(
                format!("-{}", summary.deletions),
                Style::default().fg(Color::Red),
            ),
        ]));
    }

    if !conflicts.is_empty() {
        let preview = if conflicts.len() <= 3 {
            conflicts.join(", ")
        } else {
            format!(
                "{} {}",
                conflicts[..3].join(", "),
                t.more_items(conflicts.len() - 3)
            )
        };
        lines.push(Line::from(Span::styled(
            t.conflicting_files_inbox(&preview),
            Style::default().fg(Color::Yellow),
        )));
    }

    if let Some(review) = &issue.agent_review {
        let (badge, color) = match review.verdict {
            kura_core::ReviewVerdict::Approved => ("✓ AI Approved", Color::Green),
            kura_core::ReviewVerdict::ChangesRequested => ("! AI Changes Requested", Color::Yellow),
        };
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(
                badge,
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ·  round {}", review.round),
                Style::default().fg(Color::DarkGray),
            ),
        ]));
        lines.extend(render_markdown(&review.summary, content_width));
        for f in review.findings.iter().take(4) {
            let loc = f
                .file
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(|p| format!("{p}: "))
                .unwrap_or_default();
            let first_prefix = vec![Span::styled(
                format!("  - [{}] {loc}", f.severity),
                Style::default().fg(Color::DarkGray),
            )];
            let cont_prefix = vec![Span::raw("    ")];
            let msg_width = prefixed_content_width(&first_prefix, &cont_prefix, content_width);
            let rendered =
                add_modifier_to_lines(render_markdown(&f.message, msg_width), Modifier::DIM);
            lines.extend(prefix_lines(rendered, first_prefix, cont_prefix));
        }
    } else if state.has_running_review(&issue.id) {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "AI Review agent is currently reviewing this task...",
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        )));
    }

    if let Some(report) = state
        .latest_worker_session_for_issue(&issue.id)
        .and_then(|s| s.final_report.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.worker_report(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.extend(render_markdown(report, content_width).into_iter().take(6));
    } else if !issue.description.trim().is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.description(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.extend(
            render_markdown(&issue.description, content_width)
                .into_iter()
                .take(6),
        );
    }

    let mut action_items: Vec<(&str, &str, Color)> = Vec::new();
    if actions.resolve_attention {
        action_items.push(("⏎", t.action_resolve(), Color::Yellow));
    } else if actions.open_review_menu {
        action_items.push(("⏎", t.btn_review_menu(), Color::Cyan));
    }
    if actions.toggle_mute_review && !actions.resolve_attention {
        action_items.push(("x", t.btn_mute_review(), Color::DarkGray));
    }
    if actions.view_diff {
        action_items.push(("d", t.btn_diff(), Color::Cyan));
    }
    if actions.open_viewer {
        action_items.push((
            "v",
            if actions.has_pr {
                t.btn_open_pr()
            } else {
                t.btn_viewer()
            },
            Color::Cyan,
        ));
    }
    if actions.resolve_conflicts {
        action_items.push(("r m", t.btn_resolve_conflicts(), Color::Yellow));
    }
    if actions.create_pr {
        action_items.push(("r p", t.btn_create_pr(), Color::Cyan));
    }
    if actions.run_review {
        action_items.push(("r r", "AI Review", Color::Magenta));
    }
    if actions.request_changes {
        action_items.push(("r c", t.btn_request_changes(), Color::Yellow));
    }
    if actions.approve {
        action_items.push(("r a", t.btn_approve_merge(), Color::Green));
    }

    if !action_items.is_empty() {
        lines.push(Line::from(""));
        let mut action_spans = Vec::new();
        for (idx, (k, label, color)) in action_items.iter().enumerate() {
            if idx > 0 {
                action_spans.push(Span::raw("   "));
            }
            action_spans.push(Span::styled(
                format!("{k} "),
                Style::default().fg(*color).add_modifier(Modifier::BOLD),
            ));
            action_spans.push(Span::styled(*label, Style::default().fg(*color)));
        }
        lines.push(Line::from(action_spans));
    }

    let compact = app.is_compact();
    let back_label = format!(" {} ", t.compact_back());
    let title = if compact {
        Line::from(vec![
            Span::styled(
                back_label.clone(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("·", Style::default().fg(Color::DarkGray)),
            Span::raw(t.review_details_title()),
        ])
    } else {
        Line::from(t.review_details_title())
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(if compact { accent } else { Color::DarkGray }))
        .padding(if compact {
            Padding::new(1, 1, 0, 0)
        } else {
            Padding::new(2, 2, 1, 1)
        });
    let inner = block.inner(area);
    frame.render_widget(block, area);
    push_hit(app, area, area, MouseTarget::InboxDetailPane);
    if compact {
        let back_w = Span::raw(&back_label).width() as u16;
        push_hit(
            app,
            area,
            Rect::new(area.x + 1, area.y, back_w, 1),
            MouseTarget::CompactInboxBack,
        );
    }

    let (body_area, action_bar_area) = if compact && inner.height >= 4 {
        let parts = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Min(2), Constraint::Length(1)])
            .split(inner);
        (parts[0], Some(parts[1]))
    } else {
        (inner, None)
    };

    let preview = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total_wrapped = preview.line_count(body_area.width).min(u16::MAX as usize) as u16;
    let max_scroll = total_wrapped.saturating_sub(body_area.height);
    app.inbox_detail_max_scroll.set(max_scroll);
    let scroll_y = app.inbox_detail_scroll.get().min(max_scroll);
    app.inbox_detail_scroll.set(scroll_y);
    frame.render_widget(preview.scroll((scroll_y, 0)), body_area);

    if let Some(bar_area) = action_bar_area {
        let mut quick: Vec<(String, ActionKind, Color)> = Vec::new();
        if awaiting_pr && actions.create_pr {
            quick.push((
                format!("[{}]", t.btn_create_pr()),
                ActionKind::CreatePr,
                Color::Cyan,
            ));
        } else if actions.approve {
            quick.push((
                format!("[{}]", t.btn_approve()),
                ActionKind::ApproveMerge,
                Color::Green,
            ));
        } else if actions.resolve_conflicts {
            quick.push((
                format!("[{}]", t.action_conflicts()),
                ActionKind::ResolveConflicts,
                Color::Yellow,
            ));
        }
        if actions.view_diff {
            quick.push((
                format!("[{}]", t.btn_diff()),
                ActionKind::ViewDiff,
                Color::Cyan,
            ));
        }
        if actions.request_changes {
            quick.push((
                format!("[{}]", t.btn_changes()),
                ActionKind::RequestChanges,
                Color::Yellow,
            ));
        }
        if actions.toggle_mute_review {
            quick.push((
                format!("[{}]", t.btn_mute_review()),
                ActionKind::ToggleMuteReview,
                Color::Gray,
            ));
        }
        render_compact_quick_actions(frame, app, bar_area, &quick);
    }
}

fn render_compact_quick_actions(
    frame: &mut Frame,
    app: &App,
    area: Rect,
    items: &[(String, ActionKind, Color)],
) {
    let mut spans: Vec<Span> = Vec::new();
    let mut x = area.x;
    for (idx, (label, kind, color)) in items.iter().enumerate() {
        let w = Span::raw(label).width() as u16;
        let sep_w: u16 = if idx > 0 { 1 } else { 0 };
        if x.saturating_add(sep_w).saturating_add(w) > area.right() {
            break;
        }
        if idx > 0 {
            spans.push(Span::raw(" "));
            x = x.saturating_add(1);
        }
        push_hit(
            app,
            area,
            Rect::new(x, area.y, w, 1),
            MouseTarget::QuickAction(*kind),
        );
        spans.push(Span::styled(
            label.clone(),
            Style::default().fg(*color).add_modifier(Modifier::BOLD),
        ));
        x = x.saturating_add(w);
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_sessions_table(frame: &mut Frame, app: &App, area: Rect) {
    let state = app.state();
    let t = app.t();
    let rf = app.repo_filter.as_ref();
    let now = chrono::Utc::now();

    let rows: Vec<Row> = state
        .sessions
        .iter()
        .filter(|s| !state.is_issue_id_archived(&s.issue_id) && rf.is_none_or(|f| &s.repo_id == f))
        .map(|s| {
            let key = state.session_display_key(s);
            let repo = if s.role == SessionRole::Supervisor {
                t.supervisor_global_scope().into()
            } else {
                state.session_display_repo(s)
            };
            let status_label = if state.is_external_session_idle(s) {
                t.session_status_idle()
            } else {
                t.session_status(s.status)
            };
            let effort = s.display_effort();
            let effort_style = if effort == "-" {
                Style::default().fg(Color::DarkGray)
            } else {
                Style::default().fg(Color::Yellow)
            };
            let elapsed = if s.status == kura_core::SessionStatus::Running {
                crate::ui::format_elapsed(s.started_at, now)
            } else {
                crate::ui::format_elapsed(s.started_at, s.updated_at)
            };
            let activity = crate::ui::latest_activity_text(s)
                .map(|m| crate::ui::truncate_chars(m, 48))
                .unwrap_or_else(|| "-".into());
            let activity_style = if s.status == kura_core::SessionStatus::Running {
                Style::default().fg(Color::Cyan)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            Row::new(vec![
                Cell::from(key).style(Style::default().add_modifier(Modifier::BOLD)),
                Cell::from(repo).style(Style::default().fg(Color::Cyan)),
                Cell::from(t.session_role(s.role)).style(Style::default().fg(Color::DarkGray)),
                Cell::from(s.backend.short_label()).style(Style::default().fg(Color::Magenta)),
                Cell::from(s.display_model()),
                Cell::from(effort).style(effort_style),
                Cell::from(status_label).style(Style::default().fg(session_status_color(s.status))),
                Cell::from(format!("{:>3}%", s.progress_pct)),
                Cell::from(elapsed).style(Style::default().fg(Color::DarkGray)),
                Cell::from(format!("{}k", s.tokens_used / 1000))
                    .style(Style::default().fg(Color::DarkGray)),
                Cell::from(activity).style(activity_style),
            ])
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(9),
            Constraint::Length(10),
            Constraint::Length(8),
            Constraint::Length(11),
            Constraint::Length(12),
            Constraint::Length(6),
            Constraint::Length(13),
            Constraint::Length(4),
            Constraint::Length(7),
            Constraint::Length(6),
            Constraint::Fill(1),
        ],
    )
    .column_spacing(1)
    .header(
        Row::new(t.sessions_table_headers().to_vec())
            .style(Style::default().fg(Color::DarkGray))
            .bottom_margin(1),
    )
    .block(
        Block::default()
            .title(t.sessions_title())
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray))
            .padding(Padding::new(1, 1, 1, 1)),
    );

    frame.render_widget(table, area);
}

fn render_event_timeline(frame: &mut Frame, app: &App, area: Rect) {
    let state = app.state();
    let t = app.t();
    let rf = app.repo_filter.as_ref();

    let lines: Vec<Line> = state
        .events
        .iter()
        .rev()
        .filter(|e| rf.is_none_or(|f| e.repo_id.as_ref() == Some(f)))
        .take(14)
        .map(|e| {
            Line::from(vec![
                Span::styled(
                    format!("{}  ", format_local_hms(e.timestamp)),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    format!("{:<9} ", e.issue_key.as_deref().unwrap_or("-")),
                    Style::default().fg(Color::Cyan),
                ),
                Span::raw(e.message.clone()),
            ])
        })
        .collect();

    let p = Paragraph::new(lines).wrap(Wrap { trim: true }).block(
        Block::default()
            .title(t.activity_title())
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray))
            .padding(Padding::new(2, 2, 1, 1)),
    );
    frame.render_widget(p, area);
}
