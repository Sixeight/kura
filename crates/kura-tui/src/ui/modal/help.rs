#![allow(unused_imports)]
use super::{centered_rect, render_single_line_input};
use crate::app::{
    App, AttentionModal, NotificationsModal, ParentMessageModal, ReviewModal, TextInput,
    WorkerConfigField, WorkerConfigModal,
};
use crate::notification::NotificationLevel;
use crate::ui::markdown::render_markdown_indented;
use crate::ui::{parent_state_color, spinner_char};
use kura_core::{AgentBackend, ParentMessageSender, ParentState};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation,
    ScrollbarState, Wrap,
};

pub fn render_help_modal(frame: &mut Frame, app: &App) {
    let area = centered_rect(64, 100, frame.area());
    frame.render_widget(Clear, area);

    let t = app.t();
    let bindings = t.help_bindings();

    let mut lines = vec![
        Line::from(vec![
            Span::styled("◈ ", Style::default().fg(Color::Cyan)),
            Span::styled(
                t.modal_help_heading(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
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
        Span::styled(t.modal_help_or(), Style::default().fg(Color::DarkGray)),
        Span::styled("?", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(
            t.modal_help_to_close(),
            Style::default().fg(Color::DarkGray),
        ),
    ]));

    let p = Paragraph::new(lines).block(
        Block::default()
            .title(t.modal_help_title())
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Cyan))
            .padding(Padding::new(3, 3, 0, 0)),
    );
    frame.render_widget(p, area);
}
