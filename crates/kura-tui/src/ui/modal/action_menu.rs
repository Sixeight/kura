use super::{centered_rect, modal_padding, register_modal_chrome};
use crate::app::{ActionAccent, ActionCategory, ActionMenuModal, App};
use crate::mouse::MouseTarget;
use crate::ui::{push_hit, sticky_scroll};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

fn accent_color(accent: ActionAccent) -> Color {
    match accent {
        ActionAccent::Default => Color::White,
        ActionAccent::Primary => Color::Cyan,
        ActionAccent::Positive => Color::Green,
        ActionAccent::Warning => Color::Yellow,
        ActionAccent::Accent => Color::Magenta,
    }
}

pub fn render_action_menu_modal(frame: &mut Frame, app: &App, modal: &ActionMenuModal) {
    let area = centered_rect(58, 72, frame.area());
    frame.render_widget(Clear, area);

    let t = app.t();
    let items = app.action_menu_items();

    let selected_key = app
        .selected_issue_id()
        .and_then(|id| app.state().issue_by_id(&id))
        .map(|i| format!("{} — {}", i.key, i.title));

    let title = match app
        .selected_issue_id()
        .and_then(|id| app.state().issue_by_id(&id))
    {
        Some(issue) => format!("{}— {} ", t.modal_action_menu_title(), issue.key),
        None => t.modal_action_menu_title().to_string(),
    };

    let outer = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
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
            Constraint::Length(if selected_key.is_some() { 2 } else { 0 }),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    if let Some(sub) = selected_key {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                sub,
                Style::default().fg(Color::DarkGray),
            ))),
            chunks[0],
        );
    }

    if items.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.modal_action_menu_empty(),
                Style::default().fg(Color::DarkGray),
            )),
            chunks[1],
        );
    } else {
        let selected_idx = modal.selected.min(items.len() - 1);
        enum RowKind {
            Header(ActionCategory),
            Item(usize),
        }

        let mut rows: Vec<RowKind> = Vec::new();
        let mut last_cat: Option<ActionCategory> = None;
        let mut selected_visual_row = 0usize;
        for (idx, item) in items.iter().enumerate() {
            if last_cat != Some(item.category) {
                rows.push(RowKind::Header(item.category));
                last_cat = Some(item.category);
            }
            if idx == selected_idx {
                selected_visual_row = rows.len();
            }
            rows.push(RowKind::Item(idx));
        }

        let visible = usize::from(chunks[1].height).max(1);
        let offset = sticky_scroll(modal.scroll.get(), selected_visual_row, visible, rows.len());
        modal.scroll.set(offset);

        let total_w = usize::from(chunks[1].width);
        let mut lines = Vec::new();
        for (visual_slot, row) in rows.iter().skip(offset).take(visible).enumerate() {
            match row {
                RowKind::Header(cat) => {
                    lines.push(Line::from(Span::styled(
                        format!("── {} ──", t.action_category_title(*cat)),
                        Style::default()
                            .fg(Color::DarkGray)
                            .add_modifier(Modifier::BOLD),
                    )));
                }
                RowKind::Item(idx) => {
                    let row_y = chunks[1].y.saturating_add(visual_slot as u16);
                    if row_y < chunks[1].bottom() {
                        push_hit(
                            app,
                            chunks[1],
                            Rect::new(chunks[1].x, row_y, chunks[1].width, 1),
                            MouseTarget::ActionMenuItem(*idx),
                        );
                    }
                    let item = &items[*idx];
                    let is_sel = *idx == selected_idx;
                    let color = accent_color(item.accent);
                    let pointer = if is_sel { "❯ " } else { "  " };
                    let detail_str = item
                        .detail
                        .as_deref()
                        .map(|d| format!("  [{d}]"))
                        .unwrap_or_default();
                    let left_text = format!("{pointer}{}{detail_str}", item.label);
                    let left_w = Span::raw(&left_text).width();
                    let shortcut_w = Span::raw(item.shortcut).width();
                    let gap = total_w.saturating_sub(left_w + shortcut_w).max(2);

                    let label_style = if is_sel {
                        Style::default().fg(color).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    };
                    let shortcut_style = if is_sel {
                        Style::default().fg(color).add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(Color::DarkGray)
                    };

                    let mut spans = vec![
                        Span::styled(
                            pointer,
                            if is_sel {
                                Style::default().fg(color).add_modifier(Modifier::BOLD)
                            } else {
                                Style::default().fg(Color::DarkGray)
                            },
                        ),
                        Span::styled(item.label.clone(), label_style),
                    ];
                    if !detail_str.is_empty() {
                        spans.push(Span::styled(detail_str, Style::default().fg(color)));
                    }
                    spans.push(Span::raw(" ".repeat(gap)));
                    spans.push(Span::styled(item.shortcut, shortcut_style));

                    let line = if is_sel {
                        Line::from(spans).style(Style::default().bg(Color::Rgb(44, 48, 62)))
                    } else {
                        Line::from(spans)
                    };
                    lines.push(line);
                }
            }
        }
        frame.render_widget(Paragraph::new(lines), chunks[1]);
    }

    let hint = Line::from(vec![
        Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(t.hint_select(), Style::default().fg(Color::DarkGray)),
        Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(t.hint_run(), Style::default().fg(Color::DarkGray)),
        Span::styled("esc / Space", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(t.hint_close(), Style::default().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(hint), chunks[2]);
}
