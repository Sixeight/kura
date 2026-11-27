#![allow(unused_imports)]
use super::{centered_rect, modal_padding, register_modal_chrome, render_single_line_input};
use crate::app::{
    App, AttentionModal, NotificationsModal, ParentMessageModal, ReviewModal, TextInput,
    WorkerConfigField, WorkerConfigModal,
};
use crate::mouse::MouseTarget;
use crate::notification::NotificationLevel;
use crate::ui::helpers::render_model_picker_list;
use crate::ui::markdown::render_markdown_indented;
use crate::ui::{parent_state_color, push_hit, spinner_char};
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
        .padding(modal_padding(area, 3, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    register_modal_chrome(frame, app, area);

    if inner.width < 16 || inner.height < 8 {
        return;
    }

    let short = inner.height < 16;
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints(if short {
            [
                Constraint::Length(1), // status
                Constraint::Length(1), // harness row
                Constraint::Length(0), // gap
                Constraint::Length(1), // model label
                Constraint::Length(3), // model input box
                Constraint::Min(2),    // model picker list
                Constraint::Length(1), // effort row
                Constraint::Length(0), // gap
                Constraint::Length(1), // hints
            ]
        } else {
            [
                Constraint::Length(2), // description
                Constraint::Length(2), // harness row
                Constraint::Length(1), // gap
                Constraint::Length(1), // model label
                Constraint::Length(3), // model input box
                Constraint::Min(3),    // model picker list
                Constraint::Length(2), // effort row
                Constraint::Length(1), // gap
                Constraint::Length(1), // hints
            ]
        })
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
    let desc_lines = if short {
        vec![Line::from(status_badge)]
    } else {
        vec![
            Line::from(Span::styled(
                "Applies to newly dispatched workers without editing config.toml.",
                Style::default().fg(Color::DarkGray),
            )),
            Line::from(status_badge),
        ]
    };
    frame.render_widget(Paragraph::new(desc_lines), sections[0]);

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
    let harness_y = if short {
        sections[1].y
    } else {
        sections[1].y.saturating_add(1)
    };
    let mut hx = sections[1].x.saturating_add(
        Line::from(harness_spans.clone()).width() as u16,
    );
    for (idx, backend) in AgentBackend::LIVE_HARNESSES.iter().enumerate() {
        if idx > 0 {
            harness_spans.push(Span::raw("  "));
            hx = hx.saturating_add(2);
        }
        let selected = idx == modal.harness_idx;
        let label = if selected {
            format!("[{}]", backend.label())
        } else {
            backend.label().to_string()
        };
        let w = Span::raw(&label).width() as u16;
        push_hit(
            app,
            sections[1],
            Rect::new(hx, harness_y, w, 1),
            MouseTarget::WorkerConfigHarness(idx),
        );
        hx = hx.saturating_add(w);
        if selected {
            let color = if harness_focused {
                Color::Cyan
            } else {
                Color::White
            };
            harness_spans.push(Span::styled(
                label,
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ));
        } else {
            harness_spans.push(Span::styled(label, Style::default().fg(Color::DarkGray)));
        }
    }
    let harness_lines = if short {
        vec![Line::from(harness_spans)]
    } else {
        vec![Line::from(""), Line::from(harness_spans)]
    };
    frame.render_widget(Paragraph::new(harness_lines), sections[1]);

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
    let mut ex = sections[6].x.saturating_add(
        Line::from(effort_spans.clone()).width() as u16,
    );
    for (idx, opt) in modal.effort_options.iter().enumerate() {
        if idx > 0 {
            effort_spans.push(Span::raw("  "));
            ex = ex.saturating_add(2);
        }
        let raw_label = opt.as_deref().unwrap_or("default");
        let selected = idx == modal.effort_idx;
        let label = if selected {
            format!("[{raw_label}]")
        } else {
            raw_label.to_string()
        };
        let w = Span::raw(&label).width() as u16;
        push_hit(
            app,
            sections[6],
            Rect::new(ex, sections[6].y, w, 1),
            MouseTarget::WorkerConfigEffort(idx),
        );
        ex = ex.saturating_add(w);
        if selected {
            let color = if effort_focused {
                Color::Cyan
            } else {
                Color::White
            };
            effort_spans.push(Span::styled(
                label,
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ));
        } else {
            effort_spans.push(Span::styled(label, Style::default().fg(Color::DarkGray)));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(effort_spans)), sections[6]);

    // Hints / tappable Apply + Reset on compact screens
    if app.is_compact() {
        let apply_lbl = "[⏎ Apply]";
        let reset_lbl = "[Reset]";
        let apply_w = Span::raw(apply_lbl).width() as u16;
        let reset_w = Span::raw(reset_lbl).width() as u16;
        push_hit(
            app,
            sections[8],
            Rect::new(sections[8].x, sections[8].y, apply_w, 1),
            MouseTarget::WorkerConfigApply,
        );
        push_hit(
            app,
            sections[8],
            Rect::new(sections[8].x.saturating_add(apply_w + 1), sections[8].y, reset_w, 1),
            MouseTarget::WorkerConfigReset,
        );
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    apply_lbl,
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(" "),
                Span::styled(reset_lbl, Style::default().fg(Color::Yellow)),
            ])),
            sections[8],
        );
    } else {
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
}
