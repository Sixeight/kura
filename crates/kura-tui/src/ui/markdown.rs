use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

/// Renders Markdown text into styled ratatui lines, preserving line breaks and
/// formatting headings, lists, blockquotes, fenced code blocks, horizontal rules,
/// and inline spans (`**bold**`, `*italic*`, `` `code` ``, `~~strike~~`, `[label](url)`).
pub fn render_markdown(input: &str) -> Vec<Line<'static>> {
    render_markdown_with_indent(input, "")
}

/// Renders Markdown text with a fixed prefix prepended to every non-empty line.
pub fn render_markdown_indented(input: &str, indent: &str) -> Vec<Line<'static>> {
    render_markdown_with_indent(input, indent)
}

fn render_markdown_with_indent(input: &str, indent: &str) -> Vec<Line<'static>> {
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut in_code_block = false;
    let mut code_fence_char = '`';
    let mut code_fence_len = 3usize;
    let mut prev_blank = false;

    for raw_line in input.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let trimmed = line.trim();

        if in_code_block {
            if is_closing_fence(trimmed, code_fence_char, code_fence_len) {
                in_code_block = false;
                continue;
            }
            let mut spans = Vec::new();
            if !indent.is_empty() {
                spans.push(Span::raw(indent.to_string()));
            }
            spans.push(Span::styled("│ ", Style::default().fg(Color::DarkGray)));
            spans.push(Span::styled(
                line.to_string(),
                Style::default().fg(Color::Yellow),
            ));
            out.push(Line::from(spans));
            prev_blank = false;
            continue;
        }

        if let Some((fence_char, fence_len, lang)) = parse_opening_fence(trimmed) {
            in_code_block = true;
            code_fence_char = fence_char;
            code_fence_len = fence_len;
            if !lang.is_empty() {
                let mut spans = Vec::new();
                if !indent.is_empty() {
                    spans.push(Span::raw(indent.to_string()));
                }
                spans.push(Span::styled(
                    format!("┌ {lang}"),
                    Style::default().fg(Color::DarkGray),
                ));
                out.push(Line::from(spans));
            }
            prev_blank = false;
            continue;
        }

        if trimmed.is_empty() {
            if !out.is_empty() && !prev_blank {
                out.push(Line::from(""));
                prev_blank = true;
            }
            continue;
        }
        prev_blank = false;

        let mut spans = Vec::new();
        if !indent.is_empty() {
            spans.push(Span::raw(indent.to_string()));
        }

        if is_horizontal_rule(trimmed) {
            spans.push(Span::styled(
                "────────────────────────────────",
                Style::default().fg(Color::DarkGray),
            ));
            out.push(Line::from(spans));
            continue;
        }

        if let Some((level, heading_text)) = parse_heading(trimmed) {
            let heading_style = match level {
                1 => Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                2 => Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
                _ => Style::default().add_modifier(Modifier::BOLD),
            };
            spans.extend(render_inline(heading_text, heading_style));
            out.push(Line::from(spans));
            continue;
        }

        if let Some(quote_text) = parse_blockquote(line) {
            spans.push(Span::styled("│ ", Style::default().fg(Color::DarkGray)));
            spans.extend(render_inline(
                quote_text,
                Style::default().add_modifier(Modifier::ITALIC),
            ));
            out.push(Line::from(spans));
            continue;
        }

        if let Some((leading_ws, task_state, item_text)) = parse_unordered_list_item(line) {
            if !leading_ws.is_empty() {
                spans.push(Span::raw(leading_ws.to_string()));
            }
            let (bullet, bullet_style, text_style) = match task_state {
                Some(true) => (
                    "✓ ",
                    Style::default().fg(Color::Green),
                    Style::default().add_modifier(Modifier::DIM),
                ),
                Some(false) => ("☐ ", Style::default().fg(Color::DarkGray), Style::default()),
                None => {
                    let glyph = if leading_ws.len() >= 2 {
                        "◦ "
                    } else {
                        "• "
                    };
                    (glyph, Style::default().fg(Color::Cyan), Style::default())
                }
            };
            spans.push(Span::styled(bullet, bullet_style));
            spans.extend(render_inline(item_text, text_style));
            out.push(Line::from(spans));
            continue;
        }

        if let Some((leading_ws, number_marker, item_text)) = parse_ordered_list_item(line) {
            if !leading_ws.is_empty() {
                spans.push(Span::raw(leading_ws.to_string()));
            }
            spans.push(Span::styled(
                format!("{number_marker} "),
                Style::default().fg(Color::Cyan),
            ));
            spans.extend(render_inline(item_text, Style::default()));
            out.push(Line::from(spans));
            continue;
        }

        spans.extend(render_inline(line, Style::default()));
        out.push(Line::from(spans));
    }

    if out.is_empty() {
        out.push(Line::from(""));
    }

    out
}

/// Parses inline Markdown spans on a single line using `base_style` as the default style.
pub fn render_inline(input: &str, base_style: Style) -> Vec<Span<'static>> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut buf = String::new();
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    let flush = |buf: &mut String, spans: &mut Vec<Span<'static>>, style: Style| {
        if !buf.is_empty() {
            spans.push(Span::styled(std::mem::take(buf), style));
        }
    };

    while i < len {
        let rest = &input[i..];

        // Backslash escape for ASCII punctuation
        if bytes[i] == b'\\' && i + 1 < len && bytes[i + 1].is_ascii_punctuation() {
            buf.push(bytes[i + 1] as char);
            i += 2;
            continue;
        }

        // Inline code: `...` or ``...``
        if bytes[i] == b'`' {
            let tick_count = rest.bytes().take_while(|&b| b == b'`').count();
            let delim = &rest[..tick_count];
            if let Some(close_rel) = rest[tick_count..].find(delim) {
                let code_content = &rest[tick_count..tick_count + close_rel];
                let code_trimmed = if tick_count > 1
                    && code_content.starts_with(' ')
                    && code_content.ends_with(' ')
                    && code_content.len() >= 2
                {
                    &code_content[1..code_content.len() - 1]
                } else {
                    code_content
                };
                flush(&mut buf, &mut spans, base_style);
                spans.push(Span::styled(
                    code_trimmed.to_string(),
                    base_style.fg(Color::Yellow),
                ));
                i += tick_count + close_rel + tick_count;
                continue;
            }
        }

        // Bold + Italic: ***...***
        if rest.starts_with("***")
            && let Some(close_rel) = find_closing_delim(&rest[3..], "***")
            && close_rel > 0
        {
            flush(&mut buf, &mut spans, base_style);
            let inner = &rest[3..3 + close_rel];
            spans.extend(render_inline(
                inner,
                base_style.add_modifier(Modifier::BOLD | Modifier::ITALIC),
            ));
            i += 3 + close_rel + 3;
            continue;
        }

        // Bold: **...**
        if rest.starts_with("**")
            && let Some(close_rel) = find_closing_delim(&rest[2..], "**")
            && close_rel > 0
        {
            flush(&mut buf, &mut spans, base_style);
            let inner = &rest[2..2 + close_rel];
            spans.extend(render_inline(
                inner,
                base_style.add_modifier(Modifier::BOLD),
            ));
            i += 2 + close_rel + 2;
            continue;
        }

        // Bold: __...__ (only on non-alphanumeric boundaries to avoid snake_case)
        if rest.starts_with("__")
            && !prev_is_alnum(input, i)
            && let Some(close_rel) = find_closing_delim(&rest[2..], "__")
            && close_rel > 0
            && !next_is_alnum(input, i + 2 + close_rel + 2)
        {
            flush(&mut buf, &mut spans, base_style);
            let inner = &rest[2..2 + close_rel];
            spans.extend(render_inline(
                inner,
                base_style.add_modifier(Modifier::BOLD),
            ));
            i += 2 + close_rel + 2;
            continue;
        }

        // Strikethrough: ~~...~~
        if rest.starts_with("~~")
            && let Some(close_rel) = find_closing_delim(&rest[2..], "~~")
            && close_rel > 0
        {
            flush(&mut buf, &mut spans, base_style);
            let inner = &rest[2..2 + close_rel];
            spans.extend(render_inline(
                inner,
                base_style.add_modifier(Modifier::CROSSED_OUT),
            ));
            i += 2 + close_rel + 2;
            continue;
        }

        // Italic: *...* (must not start with whitespace)
        if bytes[i] == b'*'
            && !rest.starts_with("**")
            && i + 1 < len
            && !bytes[i + 1].is_ascii_whitespace()
            && let Some(close_rel) = find_closing_single_star(&rest[1..])
            && close_rel > 0
        {
            flush(&mut buf, &mut spans, base_style);
            let inner = &rest[1..1 + close_rel];
            spans.extend(render_inline(
                inner,
                base_style.add_modifier(Modifier::ITALIC),
            ));
            i += 1 + close_rel + 1;
            continue;
        }

        // Markdown link: [label](url)
        if bytes[i] == b'['
            && let Some((label, url, consumed)) = parse_markdown_link(rest)
        {
            flush(&mut buf, &mut spans, base_style);
            spans.push(Span::styled(
                label.to_string(),
                base_style
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::UNDERLINED),
            ));
            if !url.is_empty() && url != label {
                spans.push(Span::styled(
                    format!(" ({url})"),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            i += consumed;
            continue;
        }

        let ch = rest.chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }

    flush(&mut buf, &mut spans, base_style);
    if spans.is_empty() {
        spans.push(Span::styled(String::new(), base_style));
    }
    spans
}

fn find_closing_delim(s: &str, delim: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if bytes[i] == b'\\' && i + 1 < len {
            i += 2;
            continue;
        }
        // Skip inline code spans so delimiters inside `...` don't close outer formatting.
        if bytes[i] == b'`' {
            let tick_count = s[i..].bytes().take_while(|&b| b == b'`').count();
            let tick_delim = &s[i..i + tick_count];
            if let Some(close_rel) = s[i + tick_count..].find(tick_delim) {
                i += tick_count + close_rel + tick_count;
                continue;
            }
        }
        if s[i..].starts_with(delim) {
            return Some(i);
        }
        i += s[i..].chars().next().unwrap().len_utf8();
    }
    None
}

fn find_closing_single_star(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if bytes[i] == b'\\' && i + 1 < len {
            i += 2;
            continue;
        }
        if bytes[i] == b'`' {
            let tick_count = s[i..].bytes().take_while(|&b| b == b'`').count();
            let tick_delim = &s[i..i + tick_count];
            if let Some(close_rel) = s[i + tick_count..].find(tick_delim) {
                i += tick_count + close_rel + tick_count;
                continue;
            }
        }
        if bytes[i] == b'*' {
            if s[i..].starts_with("**") {
                i += 2;
                continue;
            }
            if i > 0 && !bytes[i - 1].is_ascii_whitespace() {
                return Some(i);
            }
        }
        i += s[i..].chars().next().unwrap().len_utf8();
    }
    None
}

fn parse_markdown_link(s: &str) -> Option<(&str, &str, usize)> {
    let after_open = s.strip_prefix('[')?;
    let close_bracket = after_open.find(']')?;
    let label = &after_open[..close_bracket];
    if label.is_empty() || label.contains('[') {
        return None;
    }
    let after_bracket = &after_open[close_bracket + 1..];
    let after_paren = after_bracket.strip_prefix('(')?;
    let close_paren = after_paren.find(')')?;
    let url = after_paren[..close_paren].trim();
    if url.is_empty() || url.contains(char::is_whitespace) {
        return None;
    }
    let consumed = 1 + close_bracket + 1 + 1 + close_paren + 1;
    Some((label, url, consumed))
}

fn prev_is_alnum(s: &str, idx: usize) -> bool {
    s[..idx]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_ascii_alphanumeric())
}

fn next_is_alnum(s: &str, idx: usize) -> bool {
    s.get(idx..)
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| c.is_ascii_alphanumeric())
}

fn parse_opening_fence(trimmed: &str) -> Option<(char, usize, &str)> {
    let first = trimmed.chars().next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count < 3 {
        return None;
    }
    let lang = trimmed[count..].trim();
    // Backtick fence info string cannot contain backticks (inline code on one line).
    if first == '`' && lang.contains('`') {
        return None;
    }
    Some((first, count, lang))
}

fn is_closing_fence(trimmed: &str, fence_char: char, min_len: usize) -> bool {
    let count = trimmed.chars().take_while(|&c| c == fence_char).count();
    count >= min_len && trimmed[count..].trim().is_empty()
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let mut chars = trimmed.chars().filter(|c| !c.is_whitespace());
    let Some(first) = chars.next() else {
        return false;
    };
    if !matches!(first, '-' | '*' | '_') {
        return false;
    }
    let mut count = 1usize;
    for c in chars {
        if c != first {
            return false;
        }
        count += 1;
    }
    count >= 3
}

fn parse_heading(trimmed: &str) -> Option<(usize, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = trimmed[hashes..].strip_prefix(' ')?;
    Some((hashes, rest.trim_end_matches('#').trim()))
}

fn parse_blockquote(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn parse_unordered_list_item(line: &str) -> Option<(&str, Option<bool>, &str)> {
    let ws_len = line.len() - line.trim_start_matches(' ').len();
    let leading_ws = &line[..ws_len];
    let rest = &line[ws_len..];
    let after_marker = rest
        .strip_prefix("- ")
        .or_else(|| rest.strip_prefix("* "))
        .or_else(|| rest.strip_prefix("+ "))?;
    if let Some(task) = after_marker
        .strip_prefix("[x] ")
        .or_else(|| after_marker.strip_prefix("[X] "))
    {
        return Some((leading_ws, Some(true), task));
    }
    if let Some(task) = after_marker.strip_prefix("[ ] ") {
        return Some((leading_ws, Some(false), task));
    }
    Some((leading_ws, None, after_marker))
}

fn parse_ordered_list_item(line: &str) -> Option<(&str, &str, &str)> {
    let ws_len = line.len() - line.trim_start_matches(' ').len();
    let leading_ws = &line[..ws_len];
    let rest = &line[ws_len..];
    let digit_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digit_len == 0 || digit_len > 9 {
        return None;
    }
    let after_digits = &rest[digit_len..];
    let after_delim = after_digits
        .strip_prefix(". ")
        .or_else(|| after_digits.strip_prefix(") "))?;
    let marker = &rest[..digit_len + 1];
    Some((leading_ws, marker, after_delim))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_text(line: &Line<'_>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn renders_bold_with_nested_inline_code_and_japanese() {
        let input = "- **SIX-40 (`O` で Linear を開く) **: コミット `30848e3b` あり";
        let lines = render_markdown(input);
        assert_eq!(lines.len(), 1);
        let text = line_text(&lines[0]);
        assert!(
            text.starts_with("• SIX-40 (O で Linear を開く) : コミット 30848e3b あり"),
            "{text}"
        );
        assert!(
            !text.contains("**"),
            "bold markers must be stripped: {text}"
        );
        assert!(!text.contains('`'), "backticks must be stripped: {text}");

        // `O` inside bold should be both BOLD and Yellow
        let o_span = lines[0]
            .spans
            .iter()
            .find(|s| s.content == "O")
            .expect("inline code span O");
        assert!(o_span.style.add_modifier.contains(Modifier::BOLD));
        assert_eq!(o_span.style.fg, Some(Color::Yellow));
    }

    #[test]
    fn preserves_multiline_lists_headings_quotes_and_code_blocks() {
        let input = "\
## Summary
Paragraph line 1
Paragraph line 2

- item one
  - nested item
- [x] done task
1. first **step**
2. second `step`

> quoted note

```rust
let x = 1;
```";
        let lines = render_markdown(input);
        let texts: Vec<String> = lines.iter().map(line_text).collect();
        assert_eq!(texts[0], "Summary");
        assert_eq!(texts[1], "Paragraph line 1");
        assert_eq!(texts[2], "Paragraph line 2");
        assert_eq!(texts[3], "");
        assert_eq!(texts[4], "• item one");
        assert_eq!(texts[5], "  ◦ nested item");
        assert_eq!(texts[6], "✓ done task");
        assert_eq!(texts[7], "1. first step");
        assert_eq!(texts[8], "2. second step");
        assert_eq!(texts[9], "");
        assert_eq!(texts[10], "│ quoted note");
        assert_eq!(texts[11], "");
        assert_eq!(texts[12], "┌ rust");
        assert_eq!(texts[13], "│ let x = 1;");
    }

    #[test]
    fn snake_case_underscores_are_not_treated_as_bold() {
        let spans = render_inline("foo__bar__baz and __real bold__", Style::default());
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "foo__bar__baz and real bold");
        let bold = spans.iter().find(|s| s.content == "real bold").unwrap();
        assert!(bold.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn renders_links_and_strikethrough() {
        let spans = render_inline(
            "See [Linear](https://linear.app) and ~~old~~",
            Style::default(),
        );
        let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text, "See Linear (https://linear.app) and old");
        let link = spans.iter().find(|s| s.content == "Linear").unwrap();
        assert_eq!(link.style.fg, Some(Color::Cyan));
        assert!(link.style.add_modifier.contains(Modifier::UNDERLINED));
        let strike = spans.iter().find(|s| s.content == "old").unwrap();
        assert!(strike.style.add_modifier.contains(Modifier::CROSSED_OUT));
    }
}
