use super::{centered_rect, modal_padding, register_modal_chrome};
use crate::app::{App, LinearStatusModal};
use crate::mouse::MouseTarget;
use crate::ui::{push_hit, spinner_char, sticky_scroll};
use kura_core::{IssueStatus, WorkflowState};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

fn workflow_state_visual(state: &WorkflowState) -> (&'static str, Color) {
    match state.state_type.to_ascii_lowercase().as_str() {
        "canceled" | "cancelled" => ("✗", Color::DarkGray),
        "completed" => ("✓", Color::Green),
        _ => match state.classify() {
            IssueStatus::Backlog => ("○", Color::DarkGray),
            IssueStatus::Ready => ("◌", Color::White),
            IssueStatus::InProgress => ("●", Color::Cyan),
            IssueStatus::InReview => ("◈", Color::Magenta),
            IssueStatus::Done | IssueStatus::Archived => ("✓", Color::Green),
            IssueStatus::WaitingHuman => ("!", Color::Yellow),
            IssueStatus::Failed => ("✗", Color::Red),
        },
    }
}

pub fn render_linear_status_modal(frame: &mut Frame, app: &App, modal: &LinearStatusModal) {
    let area = centered_rect(58, 62, frame.area());
    frame.render_widget(Clear, area);

    let t = app.t();
    let title = format!("{}— {} ", t.modal_linear_status_title(), modal.issue_key);
    let border_color = if modal.error.is_some() {
        Color::Red
    } else {
        Color::Cyan
    };

    let outer = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(modal_padding(area, 2, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    register_modal_chrome(frame, app, area);

    if inner.height < 4 || inner.width < 12 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let header_lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{}  ", modal.issue_key),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                t.modal_linear_status_current_label(),
                Style::default().fg(Color::DarkGray),
            ),
            Span::styled(
                modal.current_state_name.clone(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            modal.issue_title.clone(),
            Style::default().fg(Color::DarkGray),
        )),
    ];
    frame.render_widget(Paragraph::new(header_lines), chunks[0]);

    if modal.loading {
        let spinner = spinner_char(app.state().tick_count);
        let line = Line::from(vec![
            Span::styled(format!("{spinner} "), Style::default().fg(Color::Cyan)),
            Span::styled(
                t.modal_linear_status_loading(),
                Style::default().fg(Color::DarkGray),
            ),
        ]);
        frame.render_widget(Paragraph::new(line), chunks[1]);
    } else if let Some(err) = &modal.error {
        let lines = vec![
            Line::from(Span::styled(
                err.clone(),
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            )),
            Line::from(""),
            Line::from(Span::styled(
                t.modal_linear_status_retry_hint(),
                Style::default().fg(Color::DarkGray),
            )),
        ];
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), chunks[1]);
    } else if modal.states.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.modal_linear_status_empty(),
                Style::default().fg(Color::DarkGray),
            )),
            chunks[1],
        );
    } else {
        let selected_idx = modal.selected.min(modal.states.len() - 1);
        let visible = usize::from(chunks[1].height).max(1);
        let offset = sticky_scroll(
            modal.scroll.get(),
            selected_idx,
            visible,
            modal.states.len(),
        );
        modal.scroll.set(offset);

        let total_w = usize::from(chunks[1].width);
        let current_tag = format!("  ({})", t.wk_active_tag());
        let mut lines = Vec::new();
        for (slot, (idx, st)) in modal
            .states
            .iter()
            .enumerate()
            .skip(offset)
            .take(visible)
            .enumerate()
        {
            let row_y = chunks[1].y.saturating_add(slot as u16);
            if row_y < chunks[1].bottom() {
                push_hit(
                    app,
                    chunks[1],
                    Rect::new(chunks[1].x, row_y, chunks[1].width, 1),
                    MouseTarget::LinearStatusOption(idx),
                );
            }
            let is_sel = idx == selected_idx;
            let is_cur = modal.is_current_state(st);
            let (icon, accent) = workflow_state_visual(st);
            let pointer = if is_sel { "❯ " } else { "  " };
            let num_prefix = if idx < 9 {
                format!("{}. ", idx + 1)
            } else {
                "   ".to_string()
            };
            let cur_suffix = if is_cur { current_tag.as_str() } else { "" };
            let type_tag = st.state_type.as_str();

            let left_w = Span::raw(pointer).width()
                + Span::raw(&num_prefix).width()
                + Span::raw(icon).width()
                + 1
                + Span::raw(&st.name).width()
                + Span::raw(cur_suffix).width();
            let right_w = Span::raw(type_tag).width();
            let gap = total_w.saturating_sub(left_w + right_w).max(2);

            let name_style = if is_sel {
                Style::default().fg(accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let mut spans = vec![
                Span::styled(
                    pointer,
                    if is_sel {
                        Style::default().fg(accent).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::DarkGray)
                    },
                ),
                Span::styled(
                    num_prefix,
                    if is_sel {
                        Style::default().fg(accent).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::DarkGray)
                    },
                ),
                Span::styled(format!("{icon} "), Style::default().fg(accent)),
                Span::styled(st.name.clone(), name_style),
            ];
            if is_cur {
                spans.push(Span::styled(
                    cur_suffix.to_string(),
                    Style::default().fg(Color::Cyan),
                ));
            }
            spans.push(Span::raw(" ".repeat(gap)));
            spans.push(Span::styled(
                type_tag.to_string(),
                Style::default().fg(Color::DarkGray),
            ));

            let line = if is_sel {
                Line::from(spans).style(Style::default().bg(Color::Rgb(44, 48, 62)))
            } else {
                Line::from(spans)
            };
            lines.push(line);
        }
        frame.render_widget(Paragraph::new(lines), chunks[1]);
    }

    let max_quick = modal.states.len().min(9);
    let confirm_key = if max_quick > 1 {
        format!("1-{max_quick} / ⏎")
    } else {
        "⏎".to_string()
    };
    let mut hint_spans = Vec::new();
    if !modal.loading && !modal.states.is_empty() {
        hint_spans.push(Span::styled(
            "j/k",
            Style::default().add_modifier(Modifier::BOLD),
        ));
        hint_spans.push(Span::styled(
            t.hint_select(),
            Style::default().fg(Color::DarkGray),
        ));
        hint_spans.push(Span::styled(
            confirm_key,
            Style::default().add_modifier(Modifier::BOLD),
        ));
        hint_spans.push(Span::styled(
            t.hint_confirm(),
            Style::default().fg(Color::DarkGray),
        ));
    }
    hint_spans.push(Span::styled(
        "r",
        Style::default().add_modifier(Modifier::BOLD),
    ));
    hint_spans.push(Span::styled(
        t.hint_reload(),
        Style::default().fg(Color::DarkGray),
    ));
    hint_spans.push(Span::styled(
        "esc",
        Style::default().add_modifier(Modifier::BOLD),
    ));
    hint_spans.push(Span::styled(
        t.hint_cancel(),
        Style::default().fg(Color::DarkGray),
    ));
    frame.render_widget(Paragraph::new(Line::from(hint_spans)), chunks[2]);
}
