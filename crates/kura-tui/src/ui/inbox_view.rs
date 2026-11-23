use crate::app::{App, InboxItem};
use crate::hyperlink::format_pr_label;
use crate::mouse::MouseTarget;
use crate::ui::markdown::render_markdown_nonblocking as render_markdown;
use crate::ui::{push_hit, session_status_color, sticky_scroll};
use kura_core::{AttentionRequest, AttentionSeverity, Issue};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Cell, Padding, Paragraph, Row, Table, Wrap};

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([Constraint::Fill(56), Constraint::Fill(44)])
        .split(area);

    render_attention_section(frame, app, vertical[0]);

    let bottom = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(64), Constraint::Fill(36)])
        .split(vertical[1]);

    render_sessions_table(frame, app, bottom[0]);
    render_event_timeline(frame, app, bottom[1]);
}

fn render_attention_section(frame: &mut Frame, app: &App, area: Rect) {
    let state = app.state();
    let items = app.inbox_items();
    let t = app.t();

    if items.is_empty() {
        let block = Block::default()
            .title(format!(" {} ", t.attention_inbox_title(0)))
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Green))
            .padding(Padding::new(2, 2, 1, 1));
        let p = Paragraph::new(vec![
            Line::from(vec![
                Span::styled("✓ ", Style::default().fg(Color::Green)),
                Span::styled(
                    t.inbox_clear_title(),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                t.inbox_clear_subtitle(),
                Style::default().fg(Color::DarkGray),
            )),
        ])
        .block(block);
        frame.render_widget(p, area);
        return;
    }

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(45), Constraint::Fill(55)])
        .split(area);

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
        .padding(Padding::new(1, 1, 1, 0));

    let inbox_inner = inbox_block.inner(cols[0]);
    frame.render_widget(inbox_block, cols[0]);
    push_hit(app, cols[0], cols[0], MouseTarget::InboxList);

    // Render each inbox item as a crisp rounded card (4 lines tall)
    const CARD_HEIGHT: u16 = 4;
    let visible_slots = (inbox_inner.height / CARD_HEIGHT).max(1) as usize;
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
        let y = inbox_inner.y + (slot_idx as u16) * CARD_HEIGHT;
        if y + CARD_HEIGHT > inbox_inner.y + inbox_inner.height {
            break;
        }
        let card_area = Rect {
            x: inbox_inner.x,
            y,
            width: inbox_inner.width,
            height: CARD_HEIGHT,
        };
        push_hit(app, inbox_inner, card_area, MouseTarget::InboxCard(idx));

        let selected = idx == selected_idx;
        match item {
            InboxItem::Attention(att_id) => {
                if let Some(att) = state.attentions.iter().find(|a| &a.id == att_id) {
                    render_attention_card(frame, app, att, selected, card_area);
                }
            }
            InboxItem::Review(issue_id) => {
                if let Some(issue) = state.issue_by_id(issue_id) {
                    render_review_card(frame, app, issue, selected, card_area);
                }
            }
        }
    }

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

fn render_attention_card(
    frame: &mut Frame,
    app: &App,
    att: &AttentionRequest,
    selected: bool,
    card_area: Rect,
) {
    let state = app.state();
    let t = app.t();
    let issue_key = state
        .issue_by_id(&att.issue_id)
        .map(|i| i.key.as_str())
        .unwrap_or("?");
    let repo_name = state
        .repo_by_id(&att.repo_id)
        .map(|r| r.name.as_str())
        .unwrap_or("?");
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

    let line1 = Line::from(vec![
        pointer,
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

    let card = Paragraph::new(vec![line1, line2]).block(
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
) {
    let state = app.state();
    let t = app.t();
    let repo_name = state
        .repo_by_id(&issue.repo_id)
        .map(|r| r.name.as_str())
        .unwrap_or("?");
    let has_conflicts = !app.conflicts_for_issue(&issue.id).is_empty();
    let (badge, color) = if has_conflicts {
        (t.card_badge_conflict(), Color::Red)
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

    let mut line1_spans = vec![
        pointer,
        Span::styled(
            format!("{badge} "),
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!("{}  ", issue.key),
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(repo_name, Style::default().fg(Color::DarkGray)),
    ];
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

    let card = Paragraph::new(vec![Line::from(line1_spans), line2]).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(border_style)
            .padding(Padding::horizontal(1)),
    );
    frame.render_widget(card, card_area);
}

fn render_attention_details(frame: &mut Frame, app: &App, att: &AttentionRequest, area: Rect) {
    let t = app.t();
    let mut lines = vec![
        Line::from(Span::styled(
            att.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            t.question(),
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(att.question.clone()),
        Line::from(""),
        Line::from(Span::styled(
            t.context(),
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(Span::styled(
            att.context.clone(),
            Style::default().add_modifier(Modifier::DIM),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(t.options_heading(), Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.press_enter_or_a_to_answer(),
                Style::default().fg(Color::Yellow),
            ),
        ]),
    ];
    for (idx, opt) in att.options.iter().enumerate() {
        lines.push(Line::from(vec![
            Span::styled(format!("  {}  ", idx + 1), Style::default().fg(Color::Cyan)),
            Span::raw(opt.clone()),
        ]));
    }

    let preview = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .title(t.decision_details_title())
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray))
            .padding(Padding::new(2, 2, 1, 1)),
    );
    frame.render_widget(preview, area);
}

fn render_review_details(frame: &mut Frame, app: &App, issue: &Issue, area: Rect) {
    let state = app.state();
    let t = app.t();
    let conflicts = app.conflicts_for_issue(&issue.id);
    let actions = app.available_actions();
    let accent = if conflicts.is_empty() {
        Color::Green
    } else {
        Color::Red
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                if conflicts.is_empty() {
                    t.ready_for_review()
                } else {
                    t.merge_conflict_banner()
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
    ];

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
        lines.push(Line::from(review.summary.clone()));
        for f in review.findings.iter().take(4) {
            let loc = f
                .file
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .map(|p| format!("{p}: "))
                .unwrap_or_default();
            lines.push(Line::from(Span::styled(
                format!("  - [{}] {loc}{}", f.severity, f.message),
                Style::default().fg(Color::DarkGray),
            )));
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
        let inner_width = area.width.saturating_sub(6).max(1);
        lines.extend(render_markdown(report, inner_width).into_iter().take(6));
    } else if !issue.description.trim().is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.description(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(Span::styled(
            issue.description.clone(),
            Style::default().add_modifier(Modifier::DIM),
        )));
    }

    let mut action_items: Vec<(&str, &str, Color)> = Vec::new();
    if actions.view_diff {
        action_items.push(("⏎/d", t.btn_diff(), Color::Cyan));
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
        action_items.push(("M", t.btn_resolve_conflicts(), Color::Yellow));
    }
    if actions.create_pr {
        action_items.push(("P", t.btn_create_pr(), Color::Cyan));
    }
    if actions.run_review {
        action_items.push(("V", "AI Review", Color::Magenta));
    }
    if actions.request_changes {
        action_items.push(("C", t.btn_request_changes(), Color::Yellow));
    }
    if actions.approve {
        action_items.push(("A", t.btn_approve_merge(), Color::Green));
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

    let preview = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .title(t.review_details_title())
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray))
            .padding(Padding::new(2, 2, 1, 1)),
    );
    frame.render_widget(preview, area);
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
            let key = state
                .issue_by_id(&s.issue_id)
                .map(|i| i.key.clone())
                .unwrap_or_else(|| "?".into());
            let repo = state
                .repo_by_id(&s.repo_id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "?".into());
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
                Cell::from(t.session_status(s.status))
                    .style(Style::default().fg(session_status_color(s.status))),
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
                    format!("{}  ", e.timestamp.format("%H:%M:%S")),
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
