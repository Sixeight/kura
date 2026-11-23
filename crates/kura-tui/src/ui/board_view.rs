use crate::app::App;
use crate::ui::spinner_char;
use kura_core::SessionStatus;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    let cols = app.board_columns();
    let state = app.state();

    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Fill(1),
        ])
        .split(area);

    let meta = [
        ("!", "Needs Human", Color::Yellow),
        ("●", "Running", Color::Cyan),
        ("○", "Queued", Color::Reset),
        ("✓", "Done / Review", Color::Green),
    ];

    const CARD_HEIGHT: u16 = 5;

    for (col_idx, (icon, title, color)) in meta.iter().enumerate() {
        let is_active_col = app.board_col == col_idx;
        let border_color = if is_active_col {
            *color
        } else {
            Color::DarkGray
        };

        let title_line = Line::from(vec![
            Span::raw(" "),
            Span::styled(format!("{icon} "), Style::default().fg(*color)),
            Span::styled(
                *title,
                if is_active_col {
                    Style::default().add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                },
            ),
            Span::styled(
                format!(" ({}) ", cols[col_idx].len()),
                Style::default().fg(Color::DarkGray),
            ),
        ]);

        let col_block = Block::default()
            .title(title_line)
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(border_color))
            .padding(Padding::new(1, 1, 1, 0));

        let col_inner = col_block.inner(chunks[col_idx]);
        frame.render_widget(col_block, chunks[col_idx]);

        let issues: Vec<_> = cols[col_idx]
            .iter()
            .filter_map(|id| state.issue_by_id(id))
            .collect();

        if issues.is_empty() {
            frame.render_widget(
                Paragraph::new(Span::styled(
                    "  Empty",
                    Style::default().fg(Color::DarkGray),
                )),
                col_inner,
            );
            continue;
        }

        let visible_slots = (col_inner.height / CARD_HEIGHT).max(1) as usize;
        let selected_row = app.board_row.min(issues.len().saturating_sub(1));
        let scroll_start = if is_active_col && selected_row >= visible_slots {
            selected_row + 1 - visible_slots
        } else {
            0
        };

        for (slot_idx, (row_idx, issue)) in issues
            .iter()
            .enumerate()
            .skip(scroll_start)
            .take(visible_slots)
            .enumerate()
        {
            let y = col_inner.y + (slot_idx as u16) * CARD_HEIGHT;
            if y + CARD_HEIGHT > col_inner.y + col_inner.height {
                break;
            }
            let card_area = Rect {
                x: col_inner.x,
                y,
                width: col_inner.width,
                height: CARD_HEIGHT,
            };

            let is_selected = is_active_col && selected_row == row_idx;
            let repo = state
                .repo_by_id(&issue.repo_id)
                .map(|r| r.name.as_str())
                .unwrap_or("?");
            let sess = state.latest_session_for_issue(&issue.id);
            let progress_badge = match sess {
                Some(s) if s.status == SessionStatus::Running => {
                    format!("  {} {}%", spinner_char(state.tick_count), s.progress_pct)
                }
                Some(s) if s.status == SessionStatus::Paused => "  paused".into(),
                Some(s) if s.status == SessionStatus::WaitingHuman => "  waiting".into(),
                Some(s) if s.status == SessionStatus::Completed => "  PR".into(),
                _ => String::new(),
            };

            let parent_key = issue
                .parent_id()
                .and_then(|pid| state.issue_by_id(pid))
                .map(|p| p.key.as_str())
                .unwrap_or("-");

            let card_border_color = if is_selected {
                *color
            } else {
                Color::DarkGray
            };

            let pointer = if is_selected {
                Span::styled("❯ ", Style::default().fg(*color).add_modifier(Modifier::BOLD))
            } else {
                Span::raw("  ")
            };

            let line1 = Line::from(vec![
                pointer,
                Span::styled(
                    format!("{}  ", issue.key),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(progress_badge.trim_start().to_string(), Style::default().fg(*color)),
            ]);

            let line2 = Line::from(vec![
                Span::raw("  "),
                Span::styled(
                    issue.title.clone(),
                    if is_selected {
                        Style::default().add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    },
                ),
            ]);

            let line3 = Line::from(vec![
                Span::raw("  "),
                Span::styled(repo, Style::default().fg(Color::Cyan)),
                Span::styled(
                    format!("  ·  {parent_key}"),
                    Style::default().fg(Color::DarkGray),
                ),
            ]);

            let card = Paragraph::new(vec![line1, line2, line3]).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(card_border_color))
                    .padding(Padding::horizontal(1)),
            );

            frame.render_widget(card, card_area);
        }
    }
}
