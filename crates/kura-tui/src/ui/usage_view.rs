use crate::app::{App, IssueUsageRow, UsageSortMode};
use crate::ui::{format_tokens, format_usd, session_status_color, status_color};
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
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([Constraint::Length(7), Constraint::Min(8)])
        .split(area);

    let rows = app.usage_rows();
    render_summary_strip(frame, app, &rows, vertical[0]);

    let body = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(54), Constraint::Fill(46)])
        .split(vertical[1]);

    render_issue_ranking(frame, app, &rows, body[0]);
    render_selected_detail(frame, app, &rows, body[1]);
}

fn render_summary_strip(frame: &mut Frame, app: &App, rows: &[IssueUsageRow], area: Rect) {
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
        "all issues"
    } else {
        "active only"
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
            Span::raw(format!("{} issues", rows.len())),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!("{total_sessions} sessions")),
        ]),
        Line::from(Span::styled(
            if agg_usage.total_tokens() > 0 {
                format!("cache read {cache_pct}%  ·  {scope_label}")
            } else {
                format!("legacy totals only  ·  {scope_label}")
            },
            Style::default().fg(Color::DarkGray),
        )),
    ])
    .block(summary_block(" Total Consumption "));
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
            Span::raw(format!(
                "Worker  {:>6} ({:>2}%) · {} runs",
                format_tokens(worker_tokens),
                worker_pct,
                worker_sessions
            )),
        ]),
        Line::from(vec![
            Span::styled("● ", Style::default().fg(Color::Magenta)),
            Span::raw(format!(
                "Parent  {:>6} ({:>2}%) · {} wakes",
                format_tokens(parent_tokens),
                parent_pct,
                parent_sessions
            )),
        ]),
    ])
    .block(summary_block(" Worker vs Parent "));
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
    .block(summary_block(" Breakdown (cr/cw/out/in) "));
    frame.render_widget(card3, cards[2]);
}

fn render_issue_ranking(frame: &mut Frame, app: &App, rows: &[IssueUsageRow], area: Rect) {
    let sort_label = match app.usage_sort {
        UsageSortMode::Tokens => "tokens",
        UsageSortMode::Cost => "cost",
        UsageSortMode::Sessions => "sessions",
    };
    let scope = if app.usage_include_archived {
        "all"
    } else {
        "active"
    };

    let block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                format!("Usage by Issue ({})", rows.len()),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("  ·  sort: {sort_label}  ·  {scope} "),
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
                "No recorded token usage for the current filter.",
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

    let bar_w = area.width.saturating_sub(42).clamp(8, 22) as usize;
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
            let filled = if metric > 0.0 && filled == 0 {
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

            ListItem::new(Line::from(vec![
                pointer,
                Span::styled(
                    format!("{} ", row.status.icon()),
                    Style::default().fg(status_color(row.status)),
                ),
                Span::styled(format!("{:<8} ", row.issue_key), key_style),
                Span::styled("━".repeat(filled), Style::default().fg(bar_color)),
                Span::styled(
                    "─".repeat(bar_w.saturating_sub(filled)),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    format!(" {:>7}", format_tokens(row.total_tokens)),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {cost_str:>6}"),
                    Style::default().fg(Color::Yellow),
                ),
                Span::styled(
                    format!("  {counts:>6}"),
                    Style::default().fg(Color::DarkGray),
                ),
            ]))
        })
        .collect();

    let mut list_state = ListState::default();
    list_state.select(Some(selected));

    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(Color::Rgb(44, 48, 62)));
    frame.render_stateful_widget(list, area, &mut list_state);
}

fn render_selected_detail(frame: &mut Frame, app: &App, rows: &[IssueUsageRow], area: Rect) {
    let block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                "Issue Breakdown & Sessions",
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::new(2, 2, 1, 1));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let Some(row) = rows.get(app.usage_idx) else {
        frame.render_widget(
            Paragraph::new(Span::styled(
                "Select an issue on the left to inspect its token breakdown.",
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
                row.status.label(),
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
            Span::styled("Total   ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("{} tok", format_tokens(row.total_tokens)),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("   Cost ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format_usd(row.cost_usd),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("Role    ", Style::default().fg(Color::DarkGray)),
            Span::raw(format!(
                "Worker {} ({} runs)  ·  Parent {} ({} wakes)",
                format_tokens(row.worker_tokens),
                row.worker_sessions,
                format_tokens(row.parent_tokens),
                row.parent_sessions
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
            "Detailed breakdown recorded on new sessions (legacy total shown above).",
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
        .filter(|s| s.issue_id == row.issue_id)
        .collect();
    sess_list.sort_by(|a, b| {
        b.effective_total_tokens()
            .cmp(&a.effective_total_tokens())
            .then_with(|| b.started_at.cmp(&a.started_at))
    });

    if sess_list.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                "No individual session records (parent context aggregate only).",
                Style::default().fg(Color::DarkGray),
            )),
            chunks[2],
        );
        return;
    }

    let table_rows: Vec<Row> = sess_list
        .into_iter()
        .map(|s| {
            let role_color = match s.role {
                SessionRole::SubWorker => Color::Cyan,
                SessionRole::ParentOrchestrator => Color::Magenta,
                SessionRole::Reviewer => Color::Green,
            };
            let model_cell = match s.display_effort() {
                "-" => s.display_model().to_string(),
                effort => format!("{}/{}", s.display_model(), effort),
            };
            Row::new(vec![
                Cell::from(s.role.label()).style(Style::default().fg(role_color)),
                Cell::from(s.backend.short_label()).style(Style::default().fg(Color::Magenta)),
                Cell::from(model_cell).style(Style::default().fg(Color::DarkGray)),
                Cell::from(s.status.label())
                    .style(Style::default().fg(session_status_color(s.status))),
                Cell::from(format_tokens(s.effective_total_tokens()))
                    .style(Style::default().add_modifier(Modifier::BOLD)),
                Cell::from(format_usd(s.effective_cost_usd()))
                    .style(Style::default().fg(Color::Yellow)),
                Cell::from(s.started_at.format("%m/%d %H:%M").to_string())
                    .style(Style::default().fg(Color::DarkGray)),
            ])
        })
        .collect();

    let table = Table::new(
        table_rows,
        [
            Constraint::Length(6),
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
        Row::new(vec![
            "Role", "Harness", "Model", "Status", "Tokens", "Cost", "Started",
        ])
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
