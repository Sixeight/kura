#![allow(unused_imports)]
use super::{centered_rect, render_single_line_input};
use crate::app::{
    App, AttentionModal, NotificationsModal, ParentMessageModal, ReviewModal, TextInput,
    WorkerConfigField, WorkerConfigModal,
};
use crate::notification::NotificationLevel;
use crate::ui::helpers::render_model_picker_list;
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

pub fn render_worker_config_modal(frame: &mut Frame, app: &App, modal: &WorkerConfigModal) {
    let area = centered_rect(72, 74, frame.area());
    frame.render_widget(Clear, area);

    let settings = &app.state().worker_settings;
    let border_color = if settings.overridden {
        Color::Yellow
    } else {
        Color::Cyan
    };

    let outer = Block::default()
        .title(" Worker Settings (Runtime Override) ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(Padding::new(3, 3, 1, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    if inner.width < 20 || inner.height < 11 {
        return;
    }

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // description
            Constraint::Length(2), // harness row
            Constraint::Length(1), // gap
            Constraint::Length(1), // model label
            Constraint::Length(3), // model input box
            Constraint::Min(3),    // model picker list
            Constraint::Length(2), // effort row
            Constraint::Length(1), // gap
            Constraint::Length(1), // hints
        ])
        .split(inner);

    // Description / current status
    let status_badge = if settings.overridden {
        Span::styled(
            format!("Active override: {}", settings.compact_label()),
            Style::default().fg(Color::Yellow),
        )
    } else {
        Span::styled(
            format!("Using config.toml defaults ({})", settings.compact_label()),
            Style::default().fg(Color::DarkGray),
        )
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled(
                "Applies to newly dispatched workers without editing config.toml.",
                Style::default().fg(Color::DarkGray),
            )),
            Line::from(status_badge),
        ]),
        sections[0],
    );

    // 1) Harness selector
    let harness_focused = modal.field == WorkerConfigField::Harness;
    let mut harness_spans = vec![Span::styled(
        if harness_focused {
            "❯ Harness  "
        } else {
            "  Harness  "
        },
        if harness_focused {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::DarkGray)
        },
    )];
    for (idx, backend) in AgentBackend::LIVE_HARNESSES.iter().enumerate() {
        if idx > 0 {
            harness_spans.push(Span::raw("  "));
        }
        let selected = idx == modal.harness_idx;
        if selected {
            let color = if harness_focused {
                Color::Cyan
            } else {
                Color::White
            };
            harness_spans.push(Span::styled(
                format!("[{}]", backend.label()),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ));
        } else {
            harness_spans.push(Span::styled(
                backend.label(),
                Style::default().fg(Color::DarkGray),
            ));
        }
    }
    frame.render_widget(
        Paragraph::new(vec![Line::from(""), Line::from(harness_spans)]),
        sections[1],
    );

    // 2) Model input + selectable catalog list
    let model_focused = modal.field == WorkerConfigField::Model;
    let selected_harness = modal.selected_harness();
    let catalog = app.model_catalogs.get(selected_harness);
    let loading = app.model_catalogs.is_loading(selected_harness);
    let source_hint = if loading {
        "(loading latest models...)".to_string()
    } else if let Some(cat) = catalog {
        format!(
            "({} · {} models, type to filter or custom)",
            cat.source.label(),
            cat.models.len()
        )
    } else {
        "(empty = CLI default)".to_string()
    };
    let model_label = Line::from(vec![
        Span::styled(
            if model_focused {
                "❯ Model  "
            } else {
                "  Model  "
            },
            if model_focused {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::DarkGray)
            },
        ),
        Span::styled(source_hint, Style::default().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(model_label), sections[3]);

    if model_focused {
        render_single_line_input(frame, sections[4], &modal.model_input, Color::Cyan);
    } else {
        let shown = if modal.model_input.value.trim().is_empty() {
            Span::styled("(CLI default)", Style::default().fg(Color::DarkGray))
        } else {
            Span::raw(modal.model_input.value.clone())
        };
        let box_widget = Paragraph::new(Line::from(vec![Span::raw("  "), shown])).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::DarkGray))
                .padding(Padding::horizontal(1)),
        );
        frame.render_widget(box_widget, sections[4]);
    }

    render_model_picker_list(
        frame,
        sections[5],
        &modal.model_picker,
        &modal.model_input.value,
        catalog,
        loading,
        model_focused,
        Color::Cyan,
    );

    // 3) Effort selector
    let effort_focused = modal.field == WorkerConfigField::Effort;
    let mut effort_spans = vec![Span::styled(
        if effort_focused {
            "❯ Effort   "
        } else {
            "  Effort   "
        },
        if effort_focused {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::DarkGray)
        },
    )];
    for (idx, opt) in modal.effort_options.iter().enumerate() {
        if idx > 0 {
            effort_spans.push(Span::raw("  "));
        }
        let label = opt.as_deref().unwrap_or("default");
        let selected = idx == modal.effort_idx;
        if selected {
            let color = if effort_focused {
                Color::Cyan
            } else {
                Color::White
            };
            effort_spans.push(Span::styled(
                format!("[{label}]"),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ));
        } else {
            effort_spans.push(Span::styled(label, Style::default().fg(Color::DarkGray)));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(effort_spans)), sections[6]);

    // Hints
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Tab", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" field   ", Style::default().fg(Color::DarkGray)),
            Span::styled("↑/↓/←/→", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" select   ", Style::default().fg(Color::DarkGray)),
            Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" apply   ", Style::default().fg(Color::DarkGray)),
            Span::styled("ctrl+f", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" refresh   ", Style::default().fg(Color::DarkGray)),
            Span::styled("ctrl+r", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" reset   ", Style::default().fg(Color::DarkGray)),
            Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
        ])),
        sections[8],
    );
}
