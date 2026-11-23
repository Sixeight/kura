use crate::app::App;
use crate::mouse::MouseTarget;
use crate::ui::{push_hit, session_status_color, sticky_scroll};
use kura_core::AttentionSeverity;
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
    let pending = state.pending_attentions(app.repo_filter.as_ref());

    if pending.is_empty() {
        let block = Block::default()
            .title(" Attention Inbox (0) ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Green))
            .padding(Padding::new(2, 2, 1, 1));
        let p = Paragraph::new(vec![
            Line::from(vec![
                Span::styled("✓ ", Style::default().fg(Color::Green)),
                Span::styled(
                    "Inbox clear — no pending human decisions",
                    Style::default().add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(""),
            Line::from(Span::styled(
                "Agents are running autonomously. Press 1 for Tree view to inspect progress and parent memos.",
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

    let inbox_block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                format!("Attention Inbox ({})", pending.len()),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Yellow))
        .padding(Padding::new(1, 1, 1, 0));

    let inbox_inner = inbox_block.inner(cols[0]);
    frame.render_widget(inbox_block, cols[0]);
    push_hit(app, cols[0], cols[0], MouseTarget::InboxList);

    // Render each pending attention request as a crisp rounded card (4 lines tall)
    const CARD_HEIGHT: u16 = 4;
    let visible_slots = (inbox_inner.height / CARD_HEIGHT).max(1) as usize;
    let selected_idx = app.inbox_idx.min(pending.len().saturating_sub(1));
    let scroll_start = sticky_scroll(
        app.inbox_scroll.get(),
        selected_idx,
        visible_slots,
        pending.len(),
    );
    app.inbox_scroll.set(scroll_start);

    for (slot_idx, (idx, att)) in pending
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
                format!("! {:<9} ", att.severity.label()),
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

    if let Some(att) = pending.get(selected_idx) {
        let mut lines = vec![
            Line::from(Span::styled(
                att.title.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from(Span::styled(
                "Question",
                Style::default().fg(Color::DarkGray),
            )),
            Line::from(att.question.clone()),
            Line::from(""),
            Line::from(Span::styled(
                "Context",
                Style::default().fg(Color::DarkGray),
            )),
            Line::from(Span::styled(
                att.context.clone(),
                Style::default().add_modifier(Modifier::DIM),
            )),
            Line::from(""),
            Line::from(vec![
                Span::styled("Options  ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    "(press Enter or a to answer)",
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
                .title(" Decision Details ")
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::DarkGray))
                .padding(Padding::new(2, 2, 1, 1)),
        );
        frame.render_widget(preview, cols[1]);
    }
}

fn render_sessions_table(frame: &mut Frame, app: &App, area: Rect) {
    let state = app.state();
    let rf = app.repo_filter.as_ref();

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
            Row::new(vec![
                Cell::from(key).style(Style::default().add_modifier(Modifier::BOLD)),
                Cell::from(repo).style(Style::default().fg(Color::Cyan)),
                Cell::from(s.role.label()).style(Style::default().fg(Color::DarkGray)),
                Cell::from(s.backend.short_label()).style(Style::default().fg(Color::Magenta)),
                Cell::from(s.display_model()),
                Cell::from(effort).style(effort_style),
                Cell::from(s.status.label())
                    .style(Style::default().fg(session_status_color(s.status))),
                Cell::from(format!("{:>3}%", s.progress_pct)),
                Cell::from(format!("{}k", s.tokens_used / 1000))
                    .style(Style::default().fg(Color::DarkGray)),
            ])
        })
        .collect();

    let table = Table::new(
        rows,
        [
            Constraint::Length(9),
            Constraint::Length(10),
            Constraint::Length(6),
            Constraint::Length(11),
            Constraint::Fill(1),
            Constraint::Length(6),
            Constraint::Length(13),
            Constraint::Length(4),
            Constraint::Length(6),
        ],
    )
    .column_spacing(1)
    .header(
        Row::new(vec![
            "Issue", "Repo", "Role", "Harness", "Model", "Effort", "Status", "Prog", "Tok",
        ])
        .style(Style::default().fg(Color::DarkGray))
        .bottom_margin(1),
    )
    .block(
        Block::default()
            .title(" Sessions ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray))
            .padding(Padding::new(1, 1, 1, 1)),
    );

    frame.render_widget(table, area);
}

fn render_event_timeline(frame: &mut Frame, app: &App, area: Rect) {
    let state = app.state();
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
            .title(" Activity ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::DarkGray))
            .padding(Padding::new(2, 2, 1, 1)),
    );
    frame.render_widget(p, area);
}
