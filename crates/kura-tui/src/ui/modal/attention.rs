#![allow(unused_imports)]
use super::{centered_rect, render_single_line_input};
use crate::app::{
    App, AttentionModal, NotificationsModal, ParentMessageModal, ReviewModal, TextInput,
    WorkerConfigField, WorkerConfigModal,
};
use crate::notification::NotificationLevel;
use crate::ui::markdown::render_markdown_indented;
use crate::ui::{parent_state_color, spinner_char};
use kura_core::{AgentBackend, ParentMessageSender, ParentState, SessionRole};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation,
    ScrollbarState, Wrap,
};

pub fn render_attention_modal(frame: &mut Frame, app: &App, modal: &AttentionModal) {
    let area = centered_rect(68, 66, frame.area());
    frame.render_widget(Clear, area);

    let state = app.state();
    let t = app.t();
    let Some(att) = state.attentions.iter().find(|a| a.id == modal.attention_id) else {
        return;
    };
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

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("! {}  ", t.attention_severity(att.severity)),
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
            t.options_plain(),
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

    let outer = Block::default()
        .title(t.modal_attention_title())
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Yellow))
        .padding(Padding::new(3, 3, 1, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    if modal.custom_mode && inner.height >= 6 {
        let sections = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),    // details + options
                Constraint::Length(1), // "Custom Reply" label
                Constraint::Length(3), // input box
                Constraint::Length(1), // hints
            ])
            .split(inner);

        frame.render_widget(
            Paragraph::new(lines).wrap(Wrap { trim: false }),
            sections[0],
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                t.modal_custom_reply(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ))),
            sections[1],
        );
        render_single_line_input(frame, sections[2], &modal.custom_input, Color::Cyan);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_send(), Style::default().fg(Color::DarkGray)),
                Span::styled("ctrl+u", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_clear(), Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(
                    t.hint_back_to_options(),
                    Style::default().fg(Color::DarkGray),
                ),
            ])),
            sections[3],
        );
    } else {
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.hint_select(), Style::default().fg(Color::DarkGray)),
            Span::styled("1-9 / ⏎", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.hint_submit(), Style::default().fg(Color::DarkGray)),
            Span::styled("i", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.hint_custom_reply(), Style::default().fg(Color::DarkGray)),
            Span::styled("x", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.hint_dismiss(), Style::default().fg(Color::DarkGray)),
            Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.hint_cancel(), Style::default().fg(Color::DarkGray)),
        ]));
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    }
}
