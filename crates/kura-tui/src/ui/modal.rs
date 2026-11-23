use crate::app::{App, AttentionModal, ParentMessageModal};
use crate::ui::{parent_state_color, spinner_char};
use kura_core::{ParentMessageSender, ParentState};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap};

pub fn render_attention_modal(frame: &mut Frame, app: &App, modal: &AttentionModal) {
    let area = centered_rect(68, 66, frame.area());
    frame.render_widget(Clear, area);

    let state = app.state();
    let Some(att) = state.attentions.iter().find(|a| a.id == modal.attention_id) else {
        return;
    };
    let issue_key = state
        .issue_by_id(&att.issue_id)
        .map(|i| i.key.as_str())
        .unwrap_or("?");
    let repo_name = state
        .repo_by_id(&att.repo_id)
        .map(|r| r.name.as_str())
        .unwrap_or("?");

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("! {}  ", att.severity.label()),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{issue_key}  ·  {repo_name}"),
                Style::default().fg(Color::DarkGray),
            ),
        ]),
        Line::from(Span::styled(
            att.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(att.question.clone()),
        Line::from(""),
        Line::from(Span::styled(
            att.context.clone(),
            Style::default().add_modifier(Modifier::DIM),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Options",
            Style::default().fg(Color::DarkGray),
        )),
    ];

    for (idx, opt) in att.options.iter().enumerate() {
        let selected = !modal.custom_mode && modal.selected_option == idx;
        if selected {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("❯ {}. ", idx + 1),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    opt.clone(),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        } else {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {}. ", idx + 1),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::raw(opt.clone()),
            ]));
        }
    }

    lines.push(Line::from(""));
    if modal.custom_mode {
        lines.push(Line::from(Span::styled(
            "Custom Reply",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(vec![
            Span::styled("❯ ", Style::default().fg(Color::Cyan)),
            Span::raw(modal.custom_input.clone()),
            Span::styled("▍", Style::default().fg(Color::Cyan)),
        ]));
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" send   ", Style::default().fg(Color::DarkGray)),
            Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" back to options", Style::default().fg(Color::DarkGray)),
        ]));
    } else {
        lines.push(Line::from(vec![
            Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" select   ", Style::default().fg(Color::DarkGray)),
            Span::styled("1-9 / ⏎", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" submit   ", Style::default().fg(Color::DarkGray)),
            Span::styled("i", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" custom reply   ", Style::default().fg(Color::DarkGray)),
            Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
        ]));
    }

    let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
        Block::default()
            .title(" Human Decision / Approval ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Yellow))
            .padding(Padding::new(3, 3, 1, 1)),
    );
    frame.render_widget(p, area);
}

pub fn render_parent_message_modal(
    frame: &mut Frame,
    app: &App,
    modal: &ParentMessageModal,
) {
    let area = centered_rect(72, 74, frame.area());
    frame.render_widget(Clear, area);

    let state = app.state();
    let Some(parent) = state.issue_by_id(&modal.parent_id) else {
        return;
    };
    let ctx = state.parent_context(&modal.parent_id);
    let parent_state = ctx.map(|c| c.state).unwrap_or(ParentState::Idle);
    let is_awake = parent_state == ParentState::Awake;
    let border_color = if is_awake {
        Color::Magenta
    } else {
        Color::Cyan
    };

    let outer = Block::default()
        .title(format!(" Message Parent Agent — {} ", parent.key))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(Padding::new(2, 2, 1, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    if inner.width < 10 || inner.height < 8 {
        return;
    }

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // header + divider
            Constraint::Min(4),    // conversation history
            Constraint::Length(3), // input box
            Constraint::Length(1), // keybinding hints
        ])
        .split(inner);

    // 1) Header
    let state_glyph = if is_awake {
        format!("{} ", spinner_char(state.tick_count))
    } else {
        String::new()
    };
    let header_lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{}  ", parent.key),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{state_glyph}{}", parent_state.label()),
                Style::default()
                    .fg(parent_state_color(parent_state))
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            parent.title.clone(),
            Style::default().fg(Color::DarkGray),
        )),
    ];
    let header_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Length(1)])
        .split(sections[0]);
    frame.render_widget(
        Paragraph::new(header_lines).wrap(Wrap { trim: true }),
        header_chunks[0],
    );
    frame.render_widget(
        Block::default()
            .borders(Borders::TOP)
            .border_style(Style::default().fg(Color::DarkGray)),
        header_chunks[1],
    );

    // 2) Conversation history
    let mut history_lines: Vec<Line> = Vec::new();
    let messages = ctx.map(|c| c.messages.as_slice()).unwrap_or(&[]);
    if messages.is_empty() && !is_awake {
        history_lines.push(Line::from(Span::styled(
            "No messages yet.",
            Style::default().fg(Color::DarkGray),
        )));
        history_lines.push(Line::from(Span::styled(
            "Send instructions, priority changes, or questions to the Parent Orchestrator.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for (idx, msg) in messages.iter().enumerate() {
            if idx > 0 {
                history_lines.push(Line::from(""));
            }
            let (label_color, prefix) = match msg.sender {
                ParentMessageSender::Operator => (Color::Cyan, "You"),
                ParentMessageSender::Parent => (Color::Magenta, "Parent"),
            };
            let mut meta_spans = vec![
                Span::styled(
                    prefix,
                    Style::default()
                        .fg(label_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {}", msg.timestamp.format("%H:%M")),
                    Style::default().fg(Color::DarkGray),
                ),
            ];
            if msg.sender == ParentMessageSender::Operator && !msg.delivered {
                meta_spans.push(Span::styled(
                    "  (queued)",
                    Style::default().fg(Color::Yellow),
                ));
            }
            history_lines.push(Line::from(meta_spans));
            for line in msg.content.lines() {
                history_lines.push(Line::from(format!("  {line}")));
            }
        }
        if is_awake {
            if !messages.is_empty() {
                history_lines.push(Line::from(""));
            }
            history_lines.push(Line::from(vec![
                Span::styled(
                    format!("{} ", spinner_char(state.tick_count)),
                    Style::default()
                        .fg(Color::Magenta)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "Parent orchestrator is evaluating...",
                    Style::default().fg(Color::Magenta),
                ),
            ]));
        }
    }

    let total_wrapped_lines = estimate_wrapped_line_count(&history_lines, sections[1].width);
    let history_paragraph = Paragraph::new(history_lines).wrap(Wrap { trim: false });
    let visible_height = sections[1].height;
    let max_scroll = total_wrapped_lines.saturating_sub(visible_height);
    let scroll_y = max_scroll.saturating_sub(modal.scroll_offset.min(max_scroll));
    frame.render_widget(history_paragraph.scroll((scroll_y, 0)), sections[1]);

    // 3) Input box (with horizontal scrolling so long UTF-8 input keeps the cursor visible)
    let (before_cursor, after_cursor) = modal.split_at_cursor();
    let prefix_width = Line::from(vec![
        Span::raw("❯ "),
        Span::raw(before_cursor),
        Span::raw("▍"),
    ])
    .width() as u16;
    let input_inner_width = sections[2].width.saturating_sub(4).max(1);
    let input_scroll_x = prefix_width.saturating_sub(input_inner_width);
    let input_line = Line::from(vec![
        Span::styled(
            "❯ ",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(before_cursor.to_string()),
        Span::styled("▍", Style::default().fg(Color::Cyan)),
        Span::raw(after_cursor.to_string()),
    ]);
    let input_widget = Paragraph::new(input_line)
        .scroll((0, input_scroll_x))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::Cyan))
                .padding(Padding::horizontal(1)),
        );
    frame.render_widget(input_widget, sections[2]);

    // 4) Hints bar
    let hints = Line::from(vec![
        Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" send   ", Style::default().fg(Color::DarkGray)),
        Span::styled("↑/↓", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" scroll   ", Style::default().fg(Color::DarkGray)),
        Span::styled("ctrl+u", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" clear   ", Style::default().fg(Color::DarkGray)),
        Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" close", Style::default().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(hints), sections[3]);
}

pub fn render_help_modal(frame: &mut Frame) {
    let area = centered_rect(60, 74, frame.area());
    frame.render_widget(Clear, area);

    let bindings = [
        ("1-3 / Tab / S-Tab", "Switch view (Tree / Inbox / Board)"),
        ("r / R", "Cycle repo filter / Sync Linear issues"),
        ("j / k  (↑ / ↓)", "Move selection"),
        ("gg / G", "Jump to top / bottom"),
        ("Ctrl+d / Ctrl+u", "Move half-page down / up"),
        ("{ / }", "Jump to previous / next parent group"),
        ("Space", "Fold / unfold parent issue group"),
        ("h / l  (← / →)", "Switch detail tab / Board column"),
        ("o / L / m", "Jump to Overview / Logs / Parent Memo"),
        ("Enter / a", "Resolve decision (or start Ready parent)"),
        ("s", "Start selected Linear parent issue"),
        ("w", "Wake parent orchestrator (one-shot)"),
        ("c", "Message parent orchestrator agent"),
        ("p", "Pause / resume selected worker"),
        ("q / Ctrl+C", "Quit"),
    ];

    let mut lines = vec![
        Line::from(vec![
            Span::styled("◈ ", Style::default().fg(Color::Cyan)),
            Span::styled("kura — Keybindings", Style::default().add_modifier(Modifier::BOLD)),
        ]),
        Line::from(""),
    ];

    for (key, desc) in bindings {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{key:<18}"),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(desc, Style::default().fg(Color::DarkGray)),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" or ", Style::default().fg(Color::DarkGray)),
        Span::styled("?", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" to close", Style::default().fg(Color::DarkGray)),
    ]));

    let p = Paragraph::new(lines).block(
        Block::default()
            .title(" Help ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Cyan))
            .padding(Padding::new(3, 3, 1, 1)),
    );
    frame.render_widget(p, area);
}

fn estimate_wrapped_line_count(lines: &[Line<'_>], width: u16) -> u16 {
    let w = usize::from(width.max(1));
    let total: usize = lines
        .iter()
        .map(|line| {
            let lw = line.width();
            if lw == 0 { 1 } else { lw.div_ceil(w) }
        })
        .sum();
    total.min(u16::MAX as usize) as u16
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
