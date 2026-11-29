use super::register_modal_chrome;
use crate::app::{ActionAccent, App, KeyPrefix};
use crate::mouse::MouseTarget;
use crate::ui::{fit_display_width, push_hit};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph};

fn accent_color(accent: ActionAccent) -> Color {
    match accent {
        ActionAccent::Default => Color::White,
        ActionAccent::Primary => Color::Cyan,
        ActionAccent::Positive => Color::Green,
        ActionAccent::Warning => Color::Yellow,
        ActionAccent::Accent => Color::Magenta,
    }
}

/// Renders a compact bottom-anchored which-key overlay while a two-stroke prefix is active.
pub fn render_which_key_popup(frame: &mut Frame, app: &App, prefix: KeyPrefix) {
    let entries = app.which_key_entries(prefix);
    if entries.is_empty() {
        return;
    }

    let area = frame.area();
    if area.width < 20 || area.height < 6 {
        return;
    }

    let t = app.t();
    let cols = if area.width >= 104 && entries.len() >= 5 {
        3
    } else if area.width >= 66 && entries.len() >= 2 {
        2
    } else {
        1
    };
    let rows = entries.len().div_ceil(cols);
    let compact = area.width < crate::ui::COMPACT_WIDTH;
    let popup_width = if compact {
        area.width.saturating_sub(2).max(18)
    } else {
        area.width.saturating_sub(6).clamp(24, 112)
    };
    // 2 border rows + grid rows + 1 hint row + 1 gap
    let popup_height = ((rows as u16) + 4).min(area.height.saturating_sub(2));
    let x = area.x + (area.width.saturating_sub(popup_width)) / 2;
    // Anchor just above the footer line.
    let footer_offset = if compact { 1 } else { 2 };
    let y = area
        .bottom()
        .saturating_sub(popup_height + footer_offset)
        .max(area.y + 1);
    let rect = Rect::new(x, y, popup_width, popup_height);

    frame.render_widget(Clear, rect);

    let selected_issue = app
        .selected_issue_id()
        .and_then(|id| app.state().issue_by_id(&id));
    let title = match selected_issue {
        Some(issue)
            if matches!(
                prefix,
                KeyPrefix::Review | KeyPrefix::Agent | KeyPrefix::Open
            ) =>
        {
            let base = format!(
                " {} · {} — {}",
                prefix.key_char(),
                t.wk_prefix_title(prefix),
                issue.key
            );
            let title_text = issue.title.trim();
            let max_inner = usize::from(popup_width).saturating_sub(6);
            let base_w = Span::raw(&base).width();
            let rem = max_inner.saturating_sub(base_w + 3);
            if !title_text.is_empty() && rem >= 8 {
                format!("{base}: {} ", fit_display_width(title_text, rem))
            } else {
                format!("{base} ")
            }
        }
        _ => format!(" {} · {} ", prefix.key_char(), t.wk_prefix_title(prefix)),
    };

    let block = Block::default()
        .title(Line::from(vec![Span::styled(
            title,
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .padding(Padding::horizontal(if compact { 1 } else { 2 }));

    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    register_modal_chrome(frame, app, rect);
    if inner.height < 2 || inner.width < 10 {
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(inner);

    let col_constraints: Vec<Constraint> = (0..cols).map(|_| Constraint::Fill(1)).collect();
    let col_areas = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(2)
        .constraints(col_constraints)
        .split(chunks[0]);

    for col_idx in 0..cols {
        let mut lines = Vec::new();
        for row_idx in 0..rows {
            let entry_idx = col_idx * rows + row_idx;
            let Some(entry) = entries.get(entry_idx) else {
                break;
            };
            let hit_y = col_areas[col_idx].y.saturating_add(row_idx as u16);
            if entry.enabled && hit_y < col_areas[col_idx].bottom() {
                push_hit(
                    app,
                    col_areas[col_idx],
                    Rect::new(col_areas[col_idx].x, hit_y, col_areas[col_idx].width, 1),
                    MouseTarget::WhichKeyOption(entry.key),
                );
            }
            let key_style = if entry.enabled {
                Style::default()
                    .fg(accent_color(entry.accent))
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::DIM)
            };
            let label_style = if entry.enabled {
                Style::default()
            } else {
                Style::default()
                    .fg(Color::DarkGray)
                    .add_modifier(Modifier::DIM)
            };
            let mut spans = vec![
                Span::styled(format!("{} ", entry.key), key_style),
                Span::styled("→ ", Style::default().fg(Color::DarkGray)),
                Span::styled(entry.label.clone(), label_style),
            ];
            if let Some(detail) = &entry.detail {
                let detail_style = if entry.enabled {
                    Style::default().fg(accent_color(entry.accent))
                } else {
                    Style::default()
                        .fg(Color::DarkGray)
                        .add_modifier(Modifier::DIM)
                };
                spans.push(Span::styled(format!("  [{detail}]"), detail_style));
            }
            lines.push(Line::from(spans));
        }
        frame.render_widget(Paragraph::new(lines), col_areas[col_idx]);
    }

    let hint = Line::from(vec![
        Span::styled("esc / q", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(t.hint_cancel(), Style::default().fg(Color::DarkGray)),
        Span::raw("   "),
        Span::styled("?", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(
            format!(" {}", t.action_help()),
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    frame.render_widget(Paragraph::new(hint), chunks[1]);
}
