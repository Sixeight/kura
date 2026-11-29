#![allow(unused_imports)]
use super::{centered_rect, modal_padding, register_modal_chrome, render_single_line_input};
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

pub fn render_notifications_modal(frame: &mut Frame, app: &App, modal: &NotificationsModal) {
    let area = centered_rect(72, 70, frame.area());
    frame.render_widget(Clear, area);

    let t = app.t();
    let outer = Block::default()
        .title(t.modal_notifications_title())
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .padding(modal_padding(area, 2, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    register_modal_chrome(frame, app, area);
    if inner.height < 3 {
        return;
    }

    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(inner);

    let lines: Vec<Line> = if app.notification_history.is_empty() {
        vec![Line::from(Span::styled(
            t.modal_notifications_empty(),
            Style::default().fg(Color::DarkGray),
        ))]
    } else {
        app.notification_history
            .iter()
            .rev()
            .skip(modal.scroll)
            .map(|n| {
                let color = match n.level {
                    NotificationLevel::Info => Color::Cyan,
                    NotificationLevel::Success => Color::Green,
                    NotificationLevel::Attention => Color::Yellow,
                    NotificationLevel::Error => Color::Red,
                };
                let mut spans = vec![
                    Span::styled(
                        format!("{}  ", n.at.format("%H:%M:%S")),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled("● ", Style::default().fg(color)),
                    Span::styled(
                        format!("{}  ", n.issue_key),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                ];
                if let Some(title) = n
                    .issue_title
                    .as_deref()
                    .map(str::trim)
                    .filter(|t| !t.is_empty() && !n.message.contains(*t))
                {
                    spans.push(Span::styled(
                        format!("{title}  —  "),
                        Style::default().fg(Color::Gray),
                    ));
                }
                spans.push(Span::raw(n.message.clone()));
                Line::from(spans)
            })
            .collect()
    };
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), parts[0]);
    frame.render_widget(
        Paragraph::new(Span::styled(
            t.modal_notifications_hint(),
            Style::default().fg(Color::DarkGray),
        )),
        parts[1],
    );
}
