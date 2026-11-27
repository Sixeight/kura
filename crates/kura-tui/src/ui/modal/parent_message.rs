#![allow(unused_imports)]
use super::{centered_rect, modal_padding, register_modal_chrome, render_single_line_input};
use crate::app::{
    App, AttentionModal, NotificationsModal, ParentMessageModal, ReviewModal, TextInput,
    WorkerConfigField, WorkerConfigModal,
};
use crate::notification::NotificationLevel;
use crate::ui::markdown::render_markdown_indented_nonblocking as render_markdown_indented;
use crate::ui::{format_local_hm, parent_state_color, spinner_char};
use kura_core::{AgentBackend, ParentMessageSender, ParentState};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation,
    ScrollbarState, Wrap,
};

pub fn render_parent_message_modal(frame: &mut Frame, app: &App, modal: &ParentMessageModal) {
    let area = centered_rect(72, 74, frame.area());
    frame.render_widget(Clear, area);

    let state = app.state();
    let t = app.t();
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
        .title(t.modal_parent_message_title(&parent.key))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(modal_padding(area, 2, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    register_modal_chrome(frame, app, area);

    if inner.width < 10 || inner.height < 6 {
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
                format!("{state_glyph}{}", t.parent_state(parent_state)),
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
    let history_area = sections[1];
    let history_md_width = history_area.width.saturating_sub(2).max(1);
    let mut history_lines: Vec<Line> = Vec::new();
    let messages = ctx.map(|c| c.messages.as_slice()).unwrap_or(&[]);
    if messages.is_empty() && !is_awake {
        history_lines.push(Line::from(Span::styled(
            t.no_messages_yet(),
            Style::default().fg(Color::DarkGray),
        )));
        history_lines.push(Line::from(Span::styled(
            t.parent_message_empty_hint(),
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for (idx, msg) in messages.iter().enumerate() {
            if idx > 0 {
                history_lines.push(Line::from(""));
            }
            let (label_color, prefix) = match msg.sender {
                ParentMessageSender::Operator => (Color::Cyan, t.sender_label(msg.sender)),
                ParentMessageSender::Parent => (Color::Magenta, t.sender_label(msg.sender)),
            };
            let mut meta_spans = vec![
                Span::styled(
                    prefix,
                    Style::default()
                        .fg(label_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {}", format_local_hm(msg.timestamp)),
                    Style::default().fg(Color::DarkGray),
                ),
            ];
            if msg.sender == ParentMessageSender::Operator && !msg.delivered {
                meta_spans.push(Span::styled(
                    t.queued_tag(),
                    Style::default().fg(Color::Yellow),
                ));
            }
            history_lines.push(Line::from(meta_spans));
            history_lines.extend(render_markdown_indented(
                &msg.content,
                "  ",
                history_md_width,
            ));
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
                Span::styled(t.parent_evaluating(), Style::default().fg(Color::Magenta)),
            ]));
        }
    }

    let history_paragraph = Paragraph::new(history_lines).wrap(Wrap { trim: false });
    let visible_height = history_area.height;
    let initial_lines = history_paragraph
        .line_count(history_area.width)
        .min(u16::MAX as usize) as u16;
    let show_scrollbar = initial_lines > visible_height && history_area.width > 3;
    let text_area = if show_scrollbar {
        Rect {
            width: history_area.width.saturating_sub(2),
            ..history_area
        }
    } else {
        history_area
    };
    let total_wrapped_lines = if show_scrollbar {
        history_paragraph
            .line_count(text_area.width)
            .min(u16::MAX as usize) as u16
    } else {
        initial_lines
    };
    let max_scroll = total_wrapped_lines.saturating_sub(visible_height);
    modal.sync_scroll_metrics(max_scroll, visible_height);
    let scroll_y = max_scroll.saturating_sub(modal.scroll_offset());
    frame.render_widget(history_paragraph.scroll((scroll_y, 0)), text_area);

    if show_scrollbar {
        let scrollbar_area = Rect {
            x: history_area.x.saturating_add(history_area.width - 1),
            width: 1,
            ..history_area
        };
        let mut scrollbar_state = ScrollbarState::new(usize::from(max_scroll).saturating_add(1))
            .position(usize::from(scroll_y))
            .viewport_content_length(usize::from(visible_height));
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some("│"))
            .track_style(Style::default().fg(Color::DarkGray))
            .thumb_symbol("█")
            .thumb_style(Style::default().fg(border_color));
        frame.render_stateful_widget(scrollbar, scrollbar_area, &mut scrollbar_state);
    }

    // 3) Input box with exact hardware cursor positioning for IME preedit & candidate windows
    render_single_line_input(frame, sections[2], &modal.input, Color::Cyan);

    // 4) Hints bar
    let hints = Line::from(vec![
        Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(t.hint_send(), Style::default().fg(Color::DarkGray)),
        Span::styled("↑/↓", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(t.hint_scroll(), Style::default().fg(Color::DarkGray)),
        Span::styled("ctrl+u", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(t.hint_clear(), Style::default().fg(Color::DarkGray)),
        Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(t.hint_close(), Style::default().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(hints), sections[3]);
}
