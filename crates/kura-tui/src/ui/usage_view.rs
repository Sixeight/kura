use crate::app::{App, IssueUsageRow, UsageSortMode};
use crate::mouse::MouseTarget;
use crate::ui::{
    fit_display_width, format_local_md_hm, format_tokens, format_usd, push_hit,
    session_status_color, status_color, sticky_scroll,
};
use kura_core::{SessionRole, TokenUsage};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Cell, List, ListItem, ListState, Padding, Paragraph, Row, Table,
    Wrap,
};

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    let rows = app.usage_rows();

    if app.is_compact() {
        let vertical = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(3), Constraint::Min(6)])
            .split(area);
        render_compact_summary(frame, app, &rows, vertical[0]);
        if app.compact_usage_detail {
            render_selected_detail(frame, app, &rows, vertical[1]);
        } else {
            render_issue_ranking(frame, app, &rows, vertical[1]);
        }
        return;
    }

    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([Constraint::Length(7), Constraint::Min(8)])
        .split(area);

    render_summary_strip(frame, app, &rows, vertical[0]);

    let body = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(54), Constraint::Fill(46)])
        .split(vertical[1]);

    render_issue_ranking(frame, app, &rows, body[0]);
    render_selected_detail(frame, app, &rows, body[1]);
}

fn render_compact_summary(frame: &mut Frame, app: &App, rows: &[IssueUsageRow], area: Rect) {
    let mut total_tokens = 0u64;
    let mut total_cost = 0.0f64;
    let mut worker_tokens = 0u64;
    for row in rows {
        total_tokens = total_tokens.saturating_add(row.total_tokens);
        total_cost += row.cost_usd;
        worker_tokens = worker_tokens.saturating_add(row.worker_tokens);
    }
    let worker_pct = (worker_tokens * 100).checked_div(total_tokens).unwrap_or(0);
    let line = Line::from(vec![
        Span::styled(
            format!("{} tok", format_tokens(total_tokens)),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  ", Style::default()),
        Span::styled(
            format_usd(total_cost),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" · ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            format!("w:{worker_pct}%"),
            Style::default().fg(Color::Cyan),
        ),
        Span::styled(
            format!(" ({})", rows.len()),
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    let block = Block::default()
        .title(app.t().usage_total_consumption())
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::horizontal(1));
    frame.render_widget(Paragraph::new(line).block(block), area);
}

fn render_summary_strip(frame: &mut Frame, app: &App, rows: &[IssueUsageRow], area: Rect) {
    let t = app.t();
    let cards = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Fill(1),
        ])
        .split(area);

    let mut total_tokens = 0u64;
    let mut total_cost = 0.0f64;
    let mut worker_tokens = 0u64;
    let mut worker_sessions = 0usize;
    let mut parent_tokens = 0u64;
    let mut parent_sessions = 0usize;
    let mut agg_usage = TokenUsage::default();

    for row in rows {
        total_tokens = total_tokens.saturating_add(row.total_tokens);
        total_cost += row.cost_usd;
        worker_tokens = worker_tokens.saturating_add(row.worker_tokens);
        worker_sessions += row.worker_sessions;
        parent_tokens = parent_tokens.saturating_add(row.parent_tokens);
        parent_sessions += row.parent_sessions;
        agg_usage.add_assign(&row.usage);
    }
    let total_sessions = worker_sessions + parent_sessions;
    let scope_label = if app.usage_include_archived {
        t.usage_scope_all_issues()
    } else {
        t.usage_scope_active_only()
    };

    // Card 1: Total Spend
    let cache_pct = (agg_usage.cache_read_input_tokens * 100)
        .checked_div(agg_usage.total_tokens())
        .unwrap_or(0);
    let card1 = Paragraph::new(vec![
        Line::from(vec![
            Span::styled(
                format_tokens(total_tokens),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(" tok   ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format_usd(total_cost),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::raw(t.usage_issues_count(rows.len())),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::raw(t.usage_sessions_count(total_sessions)),
        ]),
        Line::from(Span::styled(
            if agg_usage.total_tokens() > 0 {
                t.usage_cache_read_scope(cache_pct, scope_label)
            } else {
                t.usage_legacy_scope(scope_label)
            },
            Style::default().fg(Color::DarkGray),
        )),
    ])
    .block(summary_block(t.usage_total_consumption()));
    frame.render_widget(card1, cards[0]);

    // Card 2: Worker vs Parent Split
    let role_bar_w = cards[1].width.saturating_sub(6).clamp(8, 28) as usize;
    let worker_pct = (worker_tokens * 100).checked_div(total_tokens).unwrap_or(0);
    let parent_pct = if total_tokens > 0 {
        100u64.saturating_sub(worker_pct)
    } else {
        0
    };
    let w_cells = if total_tokens > 0 {
        ((worker_tokens as usize * role_bar_w) / (total_tokens as usize).max(1)).min(role_bar_w)
    } else {
        0
    };
    let p_cells = if total_tokens > 0 {
        role_bar_w.saturating_sub(w_cells)
    } else {
        0
    };
    let role_bar = if total_tokens > 0 {
        Line::from(vec![
            Span::styled("━".repeat(w_cells), Style::default().fg(Color::Cyan)),
            Span::styled("━".repeat(p_cells), Style::default().fg(Color::Magenta)),
        ])
    } else {
        Line::from(Span::styled(
            "─".repeat(role_bar_w),
            Style::default().fg(Color::DarkGray),
        ))
    };
    let card2 = Paragraph::new(vec![
        role_bar,
        Line::from(vec![
            Span::styled("● ", Style::default().fg(Color::Cyan)),
            Span::raw(t.usage_worker_line(
                &format_tokens(worker_tokens),
                worker_pct,
                worker_sessions,
            )),
        ]),
        Line::from(vec![
            Span::styled("● ", Style::default().fg(Color::Magenta)),
            Span::raw(t.usage_parent_line(
                &format_tokens(parent_tokens),
                parent_pct,
                parent_sessions,
            )),
        ]),
    ])
    .block(summary_block(t.usage_worker_vs_parent()));
    frame.render_widget(card2, cards[1]);

    // Card 3: Token Breakdown (cache_read / cache_write / output / input)
    let brk_bar_w = cards[2].width.saturating_sub(6).clamp(8, 28) as usize;
    let brk_line = render_usage_stacked_bar(&agg_usage, brk_bar_w);
    let card3 = Paragraph::new(vec![
        brk_line,
        Line::from(vec![
            Span::styled("cr ", Style::default().fg(Color::Cyan)),
            Span::raw(format!(
                "{:<6} ",
                format_tokens(agg_usage.cache_read_input_tokens)
            )),
            Span::styled("cw ", Style::default().fg(Color::Yellow)),
            Span::raw(format_tokens(agg_usage.cache_creation_input_tokens)),
        ]),
        Line::from(vec![
            Span::styled("out ", Style::default().fg(Color::Green)),
            Span::raw(format!("{:<5} ", format_tokens(agg_usage.output_tokens))),
            Span::styled("in ", Style::default().fg(Color::DarkGray)),
            Span::raw(format_tokens(agg_usage.input_tokens)),
        ]),
    ])
    .block(summary_block(t.usage_breakdown_title()));
    frame.render_widget(card3, cards[2]);
}

fn render_issue_ranking(frame: &mut Frame, app: &App, rows: &[IssueUsageRow], area: Rect) {
    let t = app.t();
    let sort_label = t.usage_sort(app.usage_sort);
    let scope = if app.usage_include_archived {
        t.usage_scope_short_all()
    } else {
        t.usage_scope_short_active()
    };

    let block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                t.usage_by_issue(rows.len()),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                t.usage_sort_and_scope(sort_label, scope),
                Style::default().fg(Color::DarkGray),
            ),
        ]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .padding(Padding::new(1, 1, 1, 1));

    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.usage_empty(),
                Style::default().fg(Color::DarkGray),
            ))
            .block(block),
            area,
        );
        return;
    }

    let max_metric: f64 = rows
        .iter()
        .map(|r| match app.usage_sort {
            UsageSortMode::Tokens => r.total_tokens as f64,
            UsageSortMode::Cost => r.cost_usd,
            UsageSortMode::Sessions => (r.worker_sessions + r.parent_sessions) as f64,
        })
        .fold(0.0, f64::max)
        .max(1.0);

    let inner = block.inner(area);
    let row_width = usize::from(inner.width);
    let compact = area.width < 52;
    let metrics_w = if compact { 20 } else { 28 };
    let bar_w = row_width.saturating_sub(metrics_w).clamp(0, 24);
    let selected = app.usage_idx.min(rows.len().saturating_sub(1));

    let items: Vec<ListItem> = rows
        .iter()
        .enumerate()
        .map(|(idx, row)| {
            let is_sel = idx == selected;
            let pointer = if is_sel {
                Span::styled("▎ ", Style::default().fg(Color::Cyan))
            } else {
                Span::raw("  ")
            };
            let metric = match app.usage_sort {
                UsageSortMode::Tokens => row.total_tokens as f64,
                UsageSortMode::Cost => row.cost_usd,
                UsageSortMode::Sessions => (row.worker_sessions + row.parent_sessions) as f64,
            };
            let ratio = (metric / max_metric).clamp(0.0, 1.0);
            let filled = ((ratio * bar_w as f64).round() as usize).min(bar_w);
            let filled = if metric > 0.0 && filled == 0 && bar_w > 0 {
                1
            } else {
                filled
            };
            let bar_color = if ratio >= 0.75 {
                Color::Red
            } else if ratio >= 0.40 {
                Color::Yellow
            } else {
                Color::Cyan
            };

            let counts = format!("{}w/{}p", row.worker_sessions, row.parent_sessions);
            let key_style = if is_sel {
                Style::default().add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let cost_str = format_usd(row.cost_usd);

            let mut line1_spans = vec![
                pointer,
                Span::styled(
                    format!("{} ", row.status.icon()),
                    Style::default().fg(status_color(row.status)),
                ),
                Span::styled(format!("{:<8} ", row.issue_key), key_style),
            ];
            let used_w: usize = line1_spans.iter().map(Span::width).sum();
            let title_budget = row_width.saturating_sub(used_w);
            if title_budget > 0 && !row.title.trim().is_empty() {
                let title_style = if is_sel {
                    Style::default().add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Gray)
                };
                line1_spans.push(Span::styled(
                    fit_display_width(&row.title, title_budget),
                    title_style,
                ));
            }

            let mut line2_spans = vec![Span::raw("    ")];
            if bar_w > 0 {
                line2_spans.push(Span::styled("━".repeat(filled), Style::default().fg(bar_color)));
                line2_spans.push(Span::styled(
                    "─".repeat(bar_w.saturating_sub(filled)),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            line2_spans.push(Span::styled(
                format!(" {:>7}", format_tokens(row.total_tokens)),
                Style::default().add_modifier(Modifier::BOLD),
            ));
            line2_spans.push(Span::styled(
                format!("  {cost_str:>6}"),
                Style::default().fg(Color::Yellow),
            ));
            if !compact {
                line2_spans.push(Span::styled(
                    format!("  {counts:>6}"),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            ListItem::new(vec![Line::from(line1_spans), Line::from(line2_spans)])
        })
        .collect();

    let visible = (usize::from(inner.height) / 2).max(1);
    let offset = sticky_scroll(app.usage_scroll.get(), selected, visible, items.len());
    let mut list_state = ListState::default()
        .with_offset(offset)
        .with_selected(Some(selected));

    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(Color::Rgb(44, 48, 62)));
    frame.render_stateful_widget(list, area, &mut list_state);
    app.usage_scroll.set(list_state.offset());

    push_hit(app, area, area, MouseTarget::UsageList);
    for (slot, idx) in (list_state.offset()..rows.len()).enumerate() {
        let y = inner.y.saturating_add((slot as u16) * 2);
        if y >= inner.bottom() {
            break;
        }
        let h = 2u16.min(inner.bottom().saturating_sub(y));
        push_hit(
            app,
            inner,
            Rect::new(inner.x, y, inner.width, h),
            MouseTarget::UsageRow(idx),
        );
    }
}

fn render_selected_detail(frame: &mut Frame, app: &App, rows: &[IssueUsageRow], area: Rect) {
    let t = app.t();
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
            Span::styled("· ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.usage_detail_title(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ])
    } else {
        Line::from(vec![
            Span::raw(" "),
            Span::styled(
                t.usage_detail_title(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ])
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(if compact {
            Padding::new(1, 1, 0, 0)
        } else {
            Padding::new(2, 2, 1, 1)
        });

    let inner = block.inner(area);
    frame.render_widget(block, area);
    if compact {
        let back_w = Span::raw(&back_label).width() as u16;
        push_hit(
            app,
            area,
            Rect::new(area.x + 1, area.y, back_w, 1),
            MouseTarget::CompactUsageBack,
        );
    }

    let Some(row) = rows.get(app.usage_idx) else {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.usage_select_issue_hint(),
                Style::default().fg(Color::DarkGray),
            )),
            inner,
        );
        return;
    };

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(10), // issue header + breakdown
            Constraint::Length(1),  // divider
            Constraint::Min(4),     // sessions table
        ])
        .split(inner);

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{} ", row.status.icon()),
                Style::default().fg(status_color(row.status)),
            ),
            Span::styled(
                format!("{}  ", row.issue_key),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                t.issue_status(row.status),
                Style::default()
                    .fg(status_color(row.status))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::styled(row.repo_name.clone(), Style::default().fg(Color::Cyan)),
        ]),
        Line::from(Span::styled(
            row.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled(t.usage_total_label(), Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("{} tok", format_tokens(row.total_tokens)),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(t.usage_cost_label(), Style::default().fg(Color::DarkGray)),
            Span::styled(
                format_usd(row.cost_usd),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled(t.usage_role_label(), Style::default().fg(Color::DarkGray)),
            Span::raw(t.usage_role_detail(
                &format_tokens(row.worker_tokens),
                row.worker_sessions,
                &format_tokens(row.parent_tokens),
                row.parent_sessions,
            )),
        ]),
    ];

    let bar_w = chunks[0].width.clamp(10, 36) as usize;
    lines.push(Line::from(""));
    lines.push(render_usage_stacked_bar(&row.usage, bar_w));
    if row.usage.total_tokens() > 0 {
        lines.push(Line::from(vec![
            Span::styled("cache_r ", Style::default().fg(Color::Cyan)),
            Span::raw(format!(
                "{:<7} ",
                format_tokens(row.usage.cache_read_input_tokens)
            )),
            Span::styled("cache_w ", Style::default().fg(Color::Yellow)),
            Span::raw(format!(
                "{:<7} ",
                format_tokens(row.usage.cache_creation_input_tokens)
            )),
            Span::styled("out ", Style::default().fg(Color::Green)),
            Span::raw(format!("{:<6} ", format_tokens(row.usage.output_tokens))),
            Span::styled("in ", Style::default().fg(Color::DarkGray)),
            Span::raw(format_tokens(row.usage.input_tokens)),
        ]));
    } else {
        lines.push(Line::from(Span::styled(
            t.usage_legacy_detail_note(),
            Style::default().fg(Color::DarkGray),
        )));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), chunks[0]);
    frame.render_widget(
        Block::default()
            .borders(Borders::TOP)
            .border_style(Style::default().fg(Color::DarkGray)),
        chunks[1],
    );

    let state = app.state();
    let mut sess_list: Vec<_> = state
        .sessions
        .iter()
        .filter(|s| {
            s.issue_id == row.issue_id
                || row
                    .issue_id
                    .0
                    .strip_prefix("external:")
                    .is_some_and(|sid| s.id.0 == sid)
        })
        .collect();
    sess_list.sort_by(|a, b| {
        b.effective_total_tokens()
            .cmp(&a.effective_total_tokens())
            .then_with(|| b.started_at.cmp(&a.started_at))
    });

    if sess_list.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.usage_no_individual_sessions(),
                Style::default().fg(Color::DarkGray),
            )),
            chunks[2],
        );
        return;
    }

    if chunks[2].width < 60 {
        let compact_rows: Vec<Row> = sess_list
            .into_iter()
            .map(|s| {
                let role_color = match s.role {
                    SessionRole::SubWorker => Color::Cyan,
                    SessionRole::ParentOrchestrator => Color::Magenta,
                    SessionRole::Reviewer => Color::Green,
                    SessionRole::Supervisor => Color::Yellow,
                    SessionRole::Knowledge => Color::Blue,
                    SessionRole::External => Color::LightMagenta,
                };
                Row::new(vec![
                    Cell::from(t.session_role(s.role)).style(Style::default().fg(role_color)),
                    Cell::from(t.session_status(s.status))
                        .style(Style::default().fg(session_status_color(s.status))),
                    Cell::from(format_tokens(s.effective_total_tokens()))
                        .style(Style::default().add_modifier(Modifier::BOLD)),
                    Cell::from(format_usd(s.effective_cost_usd()))
                        .style(Style::default().fg(Color::Yellow)),
                ])
            })
            .collect();
        let headers = t.usage_sessions_headers();
        let table = Table::new(
            compact_rows,
            [
                Constraint::Fill(1),
                Constraint::Length(10),
                Constraint::Length(7),
                Constraint::Length(7),
            ],
        )
        .column_spacing(1)
        .header(
            Row::new(vec![headers[0], headers[3], headers[4], headers[5]])
                .style(Style::default().fg(Color::DarkGray)),
        );
        frame.render_widget(table, chunks[2]);
        return;
    }

    let table_rows: Vec<Row> = sess_list
        .into_iter()
        .map(|s| {
            let role_color = match s.role {
                SessionRole::SubWorker => Color::Cyan,
                SessionRole::ParentOrchestrator => Color::Magenta,
                SessionRole::Reviewer => Color::Green,
                SessionRole::Supervisor => Color::Yellow,
                SessionRole::Knowledge => Color::Blue,
                SessionRole::External => Color::LightMagenta,
            };
            let model_cell = match s.display_effort() {
                "-" => s.display_model().to_string(),
                effort => format!("{}/{}", s.display_model(), effort),
            };
            Row::new(vec![
                Cell::from(t.session_role(s.role)).style(Style::default().fg(role_color)),
                Cell::from(s.backend.short_label()).style(Style::default().fg(Color::Magenta)),
                Cell::from(model_cell).style(Style::default().fg(Color::DarkGray)),
                Cell::from(t.session_status(s.status))
                    .style(Style::default().fg(session_status_color(s.status))),
                Cell::from(format_tokens(s.effective_total_tokens()))
                    .style(Style::default().add_modifier(Modifier::BOLD)),
                Cell::from(format_usd(s.effective_cost_usd()))
                    .style(Style::default().fg(Color::Yellow)),
                Cell::from(format_local_md_hm(s.started_at))
                    .style(Style::default().fg(Color::DarkGray)),
            ])
        })
        .collect();

    let table = Table::new(
        table_rows,
        [
            Constraint::Length(8),
            Constraint::Length(11),
            Constraint::Fill(1),
            Constraint::Length(10),
            Constraint::Length(7),
            Constraint::Length(7),
            Constraint::Length(11),
        ],
    )
    .column_spacing(1)
    .header(
        Row::new(t.usage_sessions_headers().to_vec())
            .style(Style::default().fg(Color::DarkGray))
            .bottom_margin(1),
    );
    frame.render_widget(table, chunks[2]);
}

fn summary_block(title: &'static str) -> Block<'static> {
    Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::new(2, 2, 1, 1))
}

fn render_usage_stacked_bar(usage: &TokenUsage, width: usize) -> Line<'static> {
    let total = usage.total_tokens();
    if total == 0 || width == 0 {
        return Line::from(Span::styled(
            "─".repeat(width),
            Style::default().fg(Color::DarkGray),
        ));
    }

    let parts = [
        (usage.cache_read_input_tokens, Color::Cyan),
        (usage.cache_creation_input_tokens, Color::Yellow),
        (usage.output_tokens, Color::Green),
        (usage.input_tokens, Color::Gray),
    ];

    let mut remaining = width;
    let mut spans = Vec::new();
    for (idx, (val, color)) in parts.iter().enumerate() {
        if *val == 0 || remaining == 0 {
            continue;
        }
        let is_last_nonzero = parts[idx + 1..].iter().all(|(v, _)| *v == 0);
        let seg_w = if is_last_nonzero {
            remaining
        } else {
            let scaled = ((*val as usize) * width) / (total as usize).max(1);
            scaled.clamp(1, remaining)
        };
        remaining = remaining.saturating_sub(seg_w);
        spans.push(Span::styled("━".repeat(seg_w), Style::default().fg(*color)));
    }
    if remaining > 0 {
        spans.push(Span::styled(
            "─".repeat(remaining),
            Style::default().fg(Color::DarkGray),
        ));
    }
    Line::from(spans)
}
