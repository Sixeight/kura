use crate::app::{App, AttentionModal};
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

pub fn render_help_modal(frame: &mut Frame) {
    let area = centered_rect(60, 70, frame.area());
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
