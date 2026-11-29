use super::{centered_rect, modal_padding, register_modal_chrome, render_single_line_input};
use crate::app::{App, AttentionModal};
use crate::mouse::MouseTarget;
use crate::ui::markdown::{
    add_modifier_to_lines, prefix_lines, prefixed_content_width,
    render_markdown_nonblocking as render_markdown,
    render_markdown_prefixed_nonblocking as render_markdown_prefixed, tint_plain_spans,
};
use crate::ui::push_hit;
use kura_core::SessionRole;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

pub fn render_attention_modal(frame: &mut Frame, app: &App, modal: &AttentionModal) {
    let area = centered_rect(68, 66, frame.area());
    frame.render_widget(Clear, area);

    let state = app.state();
    let t = app.t();
    let Some(att) = state.attentions.iter().find(|a| a.id == modal.attention_id) else {
        return;
    };
    let issue = state.issue_by_id(&att.issue_id);
    let issue_key = issue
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
        .padding(modal_padding(area, 3, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    register_modal_chrome(frame, app, area);

    if inner.width < 8 || inner.height < 3 {
        return;
    }

    let content_width = inner.width.max(1);
    let mut detail_lines = vec![Line::from(vec![
        Span::styled(
            format!("! {}  ", t.attention_severity(att.severity)),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(issue_key, Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(
            format!("  ·  {repo_name}"),
            Style::default().fg(Color::DarkGray),
        ),
    ])];
    if let Some(title) = issue.map(|i| i.title.trim()).filter(|s| !s.is_empty()) {
        detail_lines.push(Line::from(Span::styled(
            title.to_string(),
            Style::default().fg(Color::Gray),
        )));
    }
    detail_lines.extend([
        Line::from(Span::styled(
            att.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
    ]);

    detail_lines.extend(render_markdown(&att.question, content_width));

    if !att.context.trim().is_empty() {
        detail_lines.push(Line::from(""));
        detail_lines.extend(add_modifier_to_lines(
            render_markdown(&att.context, content_width),
            Modifier::DIM,
        ));
    }

    // Build option blocks and track visual height of each option for exact touch hitboxes.
    let mut option_lines: Vec<Line> = vec![Line::from(Span::styled(
        t.options_plain(),
        Style::default().fg(Color::DarkGray),
    ))];
    let mut option_ranges: Vec<(usize, u16, u16)> = Vec::new();
    for (idx, opt) in att.options.iter().enumerate() {
        let selected = !modal.custom_mode && modal.selected_option == idx;
        let label = format!("{}. ", idx + 1);
        let cont_spaces = " ".repeat(2 + label.chars().count());
        let cont_prefix = vec![Span::raw(cont_spaces)];
        let start_y = option_lines.len() as u16;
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
            option_lines.extend(prefix_lines(rendered, first_prefix, cont_prefix));
        } else {
            let first_prefix = vec![Span::styled(
                format!("  {label}"),
                Style::default().fg(Color::DarkGray),
            )];
            option_lines.extend(render_markdown_prefixed(
                opt,
                first_prefix,
                cont_prefix,
                content_width,
            ));
        }
        let end_y = option_lines.len() as u16;
        option_ranges.push((idx, start_y, end_y.saturating_sub(start_y).max(1)));
    }

    if modal.custom_mode && inner.height >= 6 {
        let sections = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),    // details
                Constraint::Length(1), // "Custom Reply" label
                Constraint::Length(3), // input box
                Constraint::Length(1), // hints
            ])
            .split(inner);

        let detail_para = Paragraph::new(detail_lines).wrap(Wrap { trim: false });
        let total = detail_para
            .line_count(sections[0].width)
            .min(u16::MAX as usize) as u16;
        let max_scroll = total.saturating_sub(sections[0].height);
        app.modal_max_scroll.set(max_scroll);
        let scroll_y = app.modal_scroll.get().min(max_scroll);
        app.modal_scroll.set(scroll_y);
        frame.render_widget(detail_para.scroll((scroll_y, 0)), sections[0]);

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
        let options_h = (option_lines.len() as u16).min(inner.height.saturating_sub(3).max(2));
        let sections = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),            // scrollable question + context
                Constraint::Length(1),         // gap
                Constraint::Length(options_h), // tappable options (always visible!)
                Constraint::Length(1),         // hints / action buttons
            ])
            .split(inner);

        let detail_para = Paragraph::new(detail_lines).wrap(Wrap { trim: false });
        let total = detail_para
            .line_count(sections[0].width)
            .min(u16::MAX as usize) as u16;
        let max_scroll = total.saturating_sub(sections[0].height);
        app.modal_max_scroll.set(max_scroll);
        let scroll_y = app.modal_scroll.get().min(max_scroll);
        app.modal_scroll.set(scroll_y);
        frame.render_widget(detail_para.scroll((scroll_y, 0)), sections[0]);

        frame.render_widget(Paragraph::new(option_lines).wrap(Wrap { trim: false }), sections[2]);
        for (idx, rel_y, h) in option_ranges {
            let y = sections[2].y.saturating_add(rel_y);
            if y >= sections[2].bottom() {
                break;
            }
            let clamped_h = h.min(sections[2].bottom().saturating_sub(y));
            push_hit(
                app,
                sections[2],
                Rect::new(sections[2].x, y, sections[2].width, clamped_h),
                MouseTarget::AttentionOption(idx),
            );
        }

        if app.is_compact() {
            let reply_lbl = format!("[i {}]", t.hint_custom_reply().trim());
            let dismiss_lbl = format!("[x {}]", t.hint_dismiss().trim());
            let reply_w = Span::raw(&reply_lbl).width() as u16;
            let dismiss_w = Span::raw(&dismiss_lbl).width() as u16;
            let mut x = sections[3].x;
            push_hit(
                app,
                sections[3],
                Rect::new(x, sections[3].y, reply_w, 1),
                MouseTarget::AttentionCustomReply,
            );
            x = x.saturating_add(reply_w + 1);
            push_hit(
                app,
                sections[3],
                Rect::new(x, sections[3].y, dismiss_w, 1),
                MouseTarget::AttentionDismiss,
            );
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(
                        reply_lbl,
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(" "),
                    Span::styled(dismiss_lbl, Style::default().fg(Color::Gray)),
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
            frame.render_widget(Paragraph::new(hints), sections[3]);
        }
    }
}
