use super::{centered_rect, modal_padding, register_modal_chrome};
use crate::app::App;
use crate::i18n::HelpSection;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

fn section_lines(sections: &[HelpSection]) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (idx, section) in sections.iter().enumerate() {
        if idx > 0 {
            lines.push(Line::from(""));
        }
        lines.push(Line::from(Span::styled(
            format!("── {} ──", section.title),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )));
        for (key, desc) in section.bindings {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{key:<17} "),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(*desc, Style::default().fg(Color::DarkGray)),
            ]));
        }
    }
    lines
}

pub fn render_help_modal(frame: &mut Frame, app: &App) {
    let area = centered_rect(86, 88, frame.area());
    frame.render_widget(Clear, area);

    let t = app.t();
    let sections = t.help_sections();

    let outer = Block::default()
        .title(t.modal_help_title())
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .padding(modal_padding(area, 2, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    register_modal_chrome(frame, app, area);

    if inner.height < 4 || inner.width < 14 {
        return;
    }

    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("◈ ", Style::default().fg(Color::Cyan)),
            Span::styled(
                t.modal_help_heading(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ])),
        parts[0],
    );

    let visible_h = usize::from(parts[1].height).max(1);

    if parts[1].width >= 104 && sections.len() >= 4 {
        // Two balanced columns: left = Navigation + Quick Actions, right = Prefixes + Settings
        let split_at = 2;
        let left_lines = section_lines(&sections[..split_at]);
        let right_lines = section_lines(&sections[split_at..]);
        let max_len = left_lines.len().max(right_lines.len());
        let max_scroll = max_len.saturating_sub(visible_h);
        let scroll = app.help_scroll.min(max_scroll) as u16;

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .spacing(3)
            .constraints([Constraint::Fill(1), Constraint::Fill(1)])
            .split(parts[1]);

        frame.render_widget(Paragraph::new(left_lines).scroll((scroll, 0)), cols[0]);
        frame.render_widget(Paragraph::new(right_lines).scroll((scroll, 0)), cols[1]);
    } else {
        let all_lines = section_lines(sections);
        let para = Paragraph::new(all_lines).wrap(Wrap { trim: false });
        let total = para.line_count(parts[1].width);
        let max_scroll = total.saturating_sub(visible_h);
        let scroll = app.help_scroll.min(max_scroll) as u16;
        frame.render_widget(para.scroll((scroll, 0)), parts[1]);
    }

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.hint_scroll(), Style::default().fg(Color::DarkGray)),
            Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(t.modal_help_or(), Style::default().fg(Color::DarkGray)),
            Span::styled("?", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(
                t.modal_help_to_close(),
                Style::default().fg(Color::DarkGray),
            ),
        ])),
        parts[2],
    );
}
