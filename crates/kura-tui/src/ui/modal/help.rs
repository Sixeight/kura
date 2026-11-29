use super::{centered_rect, modal_padding, register_modal_chrome};
use crate::app::{App, TextInput};
use crate::i18n::HelpSection;
use crate::mouse::MouseTarget;
use crate::ui::push_hit;
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

const KEY_COL_WIDTH: usize = 17;

struct FilteredHelpSection {
    title: &'static str,
    bindings: Vec<(&'static str, &'static str)>,
}

fn search_terms(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_string)
        .collect()
}

fn filter_help_sections(sections: &[HelpSection], terms: &[String]) -> Vec<FilteredHelpSection> {
    if terms.is_empty() {
        return sections
            .iter()
            .map(|s| FilteredHelpSection {
                title: s.title,
                bindings: s.bindings.to_vec(),
            })
            .collect();
    }

    sections
        .iter()
        .filter_map(|section| {
            let title_lower = section.title.to_lowercase();
            let bindings: Vec<_> = section
                .bindings
                .iter()
                .copied()
                .filter(|(key, desc)| {
                    let key_lower = key.to_lowercase();
                    let desc_lower = desc.to_lowercase();
                    terms.iter().all(|term| {
                        title_lower.contains(term)
                            || key_lower.contains(term)
                            || desc_lower.contains(term)
                    })
                })
                .collect();
            if bindings.is_empty() {
                None
            } else {
                Some(FilteredHelpSection {
                    title: section.title,
                    bindings,
                })
            }
        })
        .collect()
}

/// Splits `text` into styled spans with case-insensitive matches of `terms` highlighted.
/// Maps lowercased byte offsets back to original UTF-8 char boundaries so Unicode case-folding
/// differences can never panic.
fn highlighted_spans(
    text: &str,
    terms: &[String],
    base: Style,
    highlight: Style,
) -> Vec<Span<'static>> {
    if terms.is_empty() || text.is_empty() {
        return vec![Span::styled(text.to_string(), base)];
    }

    let mut lower = String::with_capacity(text.len());
    let mut byte_origins: Vec<(usize, usize)> = Vec::with_capacity(text.len());
    for (orig_start, ch) in text.char_indices() {
        let orig_end = orig_start + ch.len_utf8();
        for lch in ch.to_lowercase() {
            let mut buf = [0u8; 4];
            let s = lch.encode_utf8(&mut buf);
            lower.push_str(s);
            for _ in 0..s.len() {
                byte_origins.push((orig_start, orig_end));
            }
        }
    }

    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for term in terms {
        if term.is_empty() {
            continue;
        }
        for (start, matched) in lower.match_indices(term.as_str()) {
            let end = start + matched.len();
            if start < byte_origins.len() && end > start && end <= byte_origins.len() {
                ranges.push((byte_origins[start].0, byte_origins[end - 1].1));
            }
        }
    }

    if ranges.is_empty() {
        return vec![Span::styled(text.to_string(), base)];
    }

    ranges.sort_unstable_by_key(|&(start, end)| (start, end));
    let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }

    let mut spans = Vec::with_capacity(merged.len() * 2 + 1);
    let mut cursor = 0;
    for (start, end) in merged {
        if start > cursor {
            spans.push(Span::styled(text[cursor..start].to_string(), base));
        }
        spans.push(Span::styled(text[start..end].to_string(), highlight));
        cursor = end;
    }
    if cursor < text.len() {
        spans.push(Span::styled(text[cursor..].to_string(), base));
    }
    spans
}

fn section_lines(sections: &[FilteredHelpSection], terms: &[String]) -> Vec<Line<'static>> {
    let title_style = Style::default()
        .fg(Color::Cyan)
        .add_modifier(Modifier::BOLD);
    let key_style = Style::default().add_modifier(Modifier::BOLD);
    let desc_style = Style::default().fg(Color::DarkGray);
    let highlight_style = Style::default()
        .fg(Color::Yellow)
        .add_modifier(Modifier::BOLD);

    let mut lines = Vec::new();
    for (idx, section) in sections.iter().enumerate() {
        if idx > 0 {
            lines.push(Line::from(""));
        }
        let mut heading_spans = vec![Span::styled("── ", title_style)];
        heading_spans.extend(highlighted_spans(
            section.title,
            terms,
            title_style,
            highlight_style,
        ));
        heading_spans.push(Span::styled(" ──", title_style));
        lines.push(Line::from(heading_spans));

        for &(key, desc) in &section.bindings {
            let mut spans = highlighted_spans(key, terms, key_style, highlight_style);
            let pad = KEY_COL_WIDTH.saturating_sub(Span::raw(key).width()) + 1;
            spans.push(Span::raw(" ".repeat(pad)));
            spans.extend(highlighted_spans(desc, terms, desc_style, highlight_style));
            lines.push(Line::from(spans));
        }
    }
    lines
}

fn balanced_column_split(sections: &[FilteredHelpSection]) -> usize {
    let line_count = |slice: &[FilteredHelpSection]| -> usize {
        slice
            .iter()
            .enumerate()
            .map(|(i, s)| usize::from(i > 0) + 1 + s.bindings.len())
            .sum()
    };
    let mut best_split = sections.len().div_ceil(2);
    let mut best_height = usize::MAX;
    for split in 1..sections.len() {
        let height = line_count(&sections[..split]).max(line_count(&sections[split..]));
        if height < best_height {
            best_height = height;
            best_split = split;
        }
    }
    best_split
}

fn render_help_search_bar(frame: &mut Frame, app: &App, area: Rect) {
    if area.height == 0 || area.width < 4 {
        return;
    }
    let t = app.t();
    let row = Rect::new(area.x, area.y, area.width, 1);
    push_hit(app, area, row, MouseTarget::HelpSearch);

    const PREFIX: &str = "/ ";
    let prefix_width = Span::raw(PREFIX).width();

    if app.help_search_editing {
        if app.help_search.value.is_empty() {
            let line = Line::from(vec![
                Span::styled(
                    PREFIX,
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    t.modal_help_search_editing_placeholder(),
                    Style::default().fg(Color::DarkGray),
                ),
            ]);
            frame.render_widget(Paragraph::new(line), row);
            let cursor_x = row
                .x
                .saturating_add(prefix_width as u16)
                .min(row.x.saturating_add(row.width.saturating_sub(1)));
            frame.set_cursor_position(Position::new(cursor_x, row.y));
        } else {
            render_editing_query(frame, row, &app.help_search, PREFIX, prefix_width);
        }
        return;
    }

    if app.is_help_searching() {
        let clear_label = " [×]";
        let clear_w = Span::raw(clear_label).width();
        let query = app.help_search.value.trim();
        let avail_query_w = usize::from(row.width).saturating_sub(prefix_width + clear_w);
        let mut shown = String::new();
        let mut shown_w = 0;
        for ch in query.chars() {
            let mut buf = [0u8; 4];
            let ch_str: &str = ch.encode_utf8(&mut buf);
            let ch_w = Span::raw(ch_str).width();
            if shown_w + ch_w > avail_query_w {
                break;
            }
            shown.push(ch);
            shown_w += ch_w;
        }

        let clear_x = row.x.saturating_add((prefix_width + shown_w) as u16);
        let clear_rect = Rect::new(clear_x, row.y, clear_w as u16, 1);
        push_hit(app, row, clear_rect, MouseTarget::HelpClearSearch);

        let line = Line::from(vec![
            Span::styled(
                PREFIX,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(shown, Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(clear_label, Style::default().fg(Color::DarkGray)),
        ]);
        frame.render_widget(Paragraph::new(line), row);
    } else {
        let line = Line::from(vec![
            Span::styled(PREFIX, Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.modal_help_search_placeholder(),
                Style::default().fg(Color::DarkGray),
            ),
        ]);
        frame.render_widget(Paragraph::new(line), row);
    }
}

fn render_editing_query(
    frame: &mut Frame,
    row: Rect,
    input: &TextInput,
    prefix: &str,
    prefix_width: usize,
) {
    let avail_width = usize::from(row.width).saturating_sub(prefix_width);
    let max_before_width = avail_width.saturating_sub(1);
    let (before, after) = input.split_at_cursor();

    let mut visible_before = before;
    while Span::raw(visible_before).width() > max_before_width {
        let mut chars = visible_before.chars();
        if chars.next().is_none() {
            break;
        }
        visible_before = chars.as_str();
    }
    let visible_before_width = Span::raw(visible_before).width();

    let remaining = avail_width.saturating_sub(visible_before_width);
    let mut after_end = 0;
    let mut after_width = 0;
    for (idx, ch) in after.char_indices() {
        let mut buf = [0u8; 4];
        let ch_str: &str = ch.encode_utf8(&mut buf);
        let ch_w = Span::raw(ch_str).width();
        if after_width + ch_w > remaining {
            break;
        }
        after_width += ch_w;
        after_end = idx + ch.len_utf8();
    }
    let visible_after = &after[..after_end];

    let line = Line::from(vec![
        Span::styled(
            prefix,
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(visible_before.to_string()),
        Span::raw(visible_after.to_string()),
    ]);
    frame.render_widget(Paragraph::new(line), row);

    let cursor_x = row
        .x
        .saturating_add((prefix_width + visible_before_width) as u16)
        .min(row.x.saturating_add(row.width.saturating_sub(1)));
    frame.set_cursor_position(Position::new(cursor_x, row.y));
}

pub fn render_help_modal(frame: &mut Frame, app: &App) {
    let area = centered_rect(86, 88, frame.area());
    frame.render_widget(Clear, area);

    let t = app.t();
    let sections = t.help_sections();
    let terms = search_terms(&app.help_search.value);
    let filtered = filter_help_sections(sections, &terms);
    let total_bindings: usize = sections.iter().map(|s| s.bindings.len()).sum();
    let matched_bindings: usize = filtered.iter().map(|s| s.bindings.len()).sum();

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

    let search_height = if inner.height >= 6 { 2 } else { 1 };
    let parts = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(search_height),
            Constraint::Min(1),
            Constraint::Length(1),
        ])
        .split(inner);

    let mut heading_spans = vec![
        Span::styled("◈ ", Style::default().fg(Color::Cyan)),
        Span::styled(
            t.modal_help_heading(),
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ];
    if !terms.is_empty() {
        let count_color = if matched_bindings == 0 {
            Color::Yellow
        } else {
            Color::DarkGray
        };
        heading_spans.push(Span::styled(
            format!("  ({matched_bindings}/{total_bindings})"),
            Style::default().fg(count_color),
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(heading_spans)), parts[0]);

    render_help_search_bar(frame, app, parts[1]);

    let body_area = parts[2];
    let visible_h = usize::from(body_area.height).max(1);

    if filtered.is_empty() {
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                t.modal_help_search_empty(app.help_search.value.trim()),
                Style::default().fg(Color::DarkGray),
            )))
            .wrap(Wrap { trim: false }),
            body_area,
        );
    } else if body_area.width >= 104 && filtered.len() >= 4 {
        let split_at = if terms.is_empty() {
            // Two balanced columns: left = Navigation + Quick Actions, right = Prefixes + Settings
            2
        } else {
            balanced_column_split(&filtered)
        };
        let left_lines = section_lines(&filtered[..split_at], &terms);
        let right_lines = section_lines(&filtered[split_at..], &terms);
        let max_len = left_lines.len().max(right_lines.len());
        let max_scroll = max_len.saturating_sub(visible_h);
        let scroll = app.help_scroll.min(max_scroll) as u16;

        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .spacing(3)
            .constraints([Constraint::Fill(1), Constraint::Fill(1)])
            .split(body_area);

        frame.render_widget(Paragraph::new(left_lines).scroll((scroll, 0)), cols[0]);
        frame.render_widget(Paragraph::new(right_lines).scroll((scroll, 0)), cols[1]);
    } else {
        let all_lines = section_lines(&filtered, &terms);
        let para = Paragraph::new(all_lines).wrap(Wrap { trim: false });
        let total = para.line_count(body_area.width);
        let max_scroll = total.saturating_sub(visible_h);
        let scroll = app.help_scroll.min(max_scroll) as u16;
        frame.render_widget(para.scroll((scroll, 0)), body_area);
    }

    let bold = Style::default().add_modifier(Modifier::BOLD);
    let dim = Style::default().fg(Color::DarkGray);
    let footer_spans = if app.help_search_editing {
        vec![
            Span::styled("⏎", bold),
            Span::styled(t.hint_apply(), dim),
            Span::styled("↑/↓", bold),
            Span::styled(t.hint_scroll(), dim),
            Span::styled("esc", bold),
            Span::styled(t.hint_clear_filter_end(), dim),
        ]
    } else if app.is_help_searching() {
        vec![
            Span::styled("/", bold),
            Span::styled(t.hint_search(), dim),
            Span::styled("j/k", bold),
            Span::styled(t.hint_scroll(), dim),
            Span::styled("esc", bold),
            Span::styled(t.hint_clear_filter(), dim),
            Span::styled("?", bold),
            Span::styled(t.hint_close(), dim),
        ]
    } else {
        vec![
            Span::styled("/", bold),
            Span::styled(t.hint_search(), dim),
            Span::styled("j/k", bold),
            Span::styled(t.hint_scroll(), dim),
            Span::styled("esc", bold),
            Span::styled(t.modal_help_or(), dim),
            Span::styled("?", bold),
            Span::styled(t.modal_help_to_close(), dim),
        ]
    };

    frame.render_widget(Paragraph::new(Line::from(footer_spans)), parts[3]);
}
