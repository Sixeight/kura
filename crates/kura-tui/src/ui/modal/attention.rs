use super::{centered_rect, render_single_line_input};
use crate::app::{App, AttentionModal};
use crate::ui::markdown::{
    add_modifier_to_lines, prefix_lines, prefixed_content_width,
    render_markdown_nonblocking as render_markdown,
    render_markdown_prefixed_nonblocking as render_markdown_prefixed, tint_plain_spans,
};
use kura_core::SessionRole;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph, Wrap};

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

    let outer = Block::default()
        .title(t.modal_attention_title())
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Yellow))
        .padding(Padding::new(3, 3, 1, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    let content_width = inner.width.max(1);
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
    ];

    lines.extend(render_markdown(&att.question, content_width));

    if !att.context.trim().is_empty() {
        lines.push(Line::from(""));
        lines.extend(add_modifier_to_lines(
            render_markdown(&att.context, content_width),
            Modifier::DIM,
        ));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        t.options_plain(),
        Style::default().fg(Color::DarkGray),
    )));

    for (idx, opt) in att.options.iter().enumerate() {
        let selected = !modal.custom_mode && modal.selected_option == idx;
        let label = format!("{}. ", idx + 1);
        let cont_spaces = " ".repeat(2 + label.chars().count());
        let cont_prefix = vec![Span::raw(cont_spaces)];
        if selected {
            let first_prefix = vec![Span::styled(
                format!("❯ {label}"),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )];
            let opt_width = prefixed_content_width(&first_prefix, &cont_prefix, content_width);
            let rendered =
                tint_plain_spans(render_markdown(opt, opt_width), Color::Cyan, Modifier::BOLD);
            lines.extend(prefix_lines(rendered, first_prefix, cont_prefix));
        } else {
            let first_prefix = vec![Span::styled(
                format!("  {label}"),
                Style::default().fg(Color::DarkGray),
            )];
            lines.extend(render_markdown_prefixed(
                opt,
                first_prefix,
                cont_prefix,
                content_width,
            ));
        }
    }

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
        let hints = Line::from(vec![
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
        ]);
        if inner.height >= 3 {
            let sections = Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Min(1), Constraint::Length(1)])
                .split(inner);
            frame.render_widget(
                Paragraph::new(lines).wrap(Wrap { trim: false }),
                sections[0],
            );
            frame.render_widget(Paragraph::new(hints), sections[1]);
        } else {
            lines.push(Line::from(""));
            lines.push(hints);
            frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
        }
    }
}
