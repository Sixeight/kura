//! Terminal hyperlink (OSC 8) resolution and emission for Linear issue keys and PR numbers.
//!
//! Ratatui's cell buffer stores grapheme text and SGR styles but not OSC 8 metadata.
//! During rendering, widgets register scoped hints for context-dependent labels (such as
//! `PR #412` inside a specific card or header). After all views, notifications, and modals
//! finish rendering into the frame buffer, [`LinkMap::resolve`] locates those labels and
//! every visible Linear issue key / URL in the final buffer so modal overlays and text
//! wrapping are respected automatically. [`HyperlinkWriter`] then overlays the OSC 8
//! sequences onto the terminal inside the frame's synchronized update.

use crossterm::cursor::{MoveTo, RestorePosition, SavePosition};
use crossterm::queue;
use crossterm::style::{
    Attribute, Color as CtColor, Print, SetAttribute, SetBackgroundColor, SetForegroundColor,
};
use kura_core::StateSnapshot;
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

const OSC8_CLOSE: &str = "\x1b]8;;\x1b\\";

/// A single-row cell span on screen that links to `url`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HyperlinkSpan {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub url: String,
}

#[derive(Debug, Clone)]
struct ScopedLink {
    area: Rect,
    label: String,
    url: String,
}

/// Hyperlinks recorded and resolved during the last render.
#[derive(Debug, Default)]
pub struct LinkMap {
    scoped: RefCell<Vec<ScopedLink>>,
    spans: RefCell<Vec<HyperlinkSpan>>,
}

impl LinkMap {
    pub fn clear(&self) {
        self.scoped.borrow_mut().clear();
        self.spans.borrow_mut().clear();
    }

    /// Registers a context-scoped link (e.g. `PR #412` within a card, header, or modal).
    pub fn push_scoped(&self, area: Rect, label: impl Into<String>, url: impl Into<String>) {
        let label = label.into();
        let url = url.into();
        if area.is_empty() || label.is_empty() || !is_safe_http_url(&url) {
            return;
        }
        self.scoped
            .borrow_mut()
            .push(ScopedLink { area, label, url });
    }

    /// Scans the final rendered `buffer` to compute exact [`HyperlinkSpan`]s for all scoped
    /// links and all known Linear issue keys / URLs in `state`.
    pub fn resolve(&self, buffer: &Buffer, state: &StateSnapshot) {
        let mut resolved: Vec<HyperlinkSpan> = Vec::new();
        let area = buffer.area;

        // 1) Context-scoped links (PR numbers/URLs) take priority.
        for scoped in self.scoped.borrow().iter() {
            let clip = scoped.area.intersection(area);
            if clip.is_empty() {
                continue;
            }
            find_label_in_rect(buffer, clip, &scoped.label, &scoped.url, &mut resolved);
        }

        // 2) Full Linear and PR URLs verbatim on screen (before bare keys so the whole URL is one link).
        // Only scan rows that actually contain an `http://` or `https://` substring.
        let url_rows: Vec<Rect> = (area.y..area.bottom())
            .filter_map(|y| {
                let mut row_text = String::with_capacity(area.width as usize);
                for x in area.x..area.right() {
                    let cell = &buffer[(x, y)];
                    if !cell.skip {
                        row_text.push_str(cell.symbol());
                    }
                }
                (row_text.contains("http://") || row_text.contains("https://"))
                    .then(|| Rect::new(area.x, y, area.width, 1))
            })
            .collect();

        if !url_rows.is_empty() {
            let mut seen_urls: HashSet<&str> = HashSet::new();
            let mut verbatim_urls: Vec<&str> = state
                .issues
                .iter()
                .flat_map(|i| {
                    std::iter::once(i.linear_url.trim()).chain(i.pr_url.as_deref().map(str::trim))
                })
                .filter(|u| is_safe_http_url(u) && seen_urls.insert(*u))
                .collect();
            verbatim_urls.sort_by_key(|u| std::cmp::Reverse(u.len()));
            for url in verbatim_urls {
                for &row_rect in &url_rows {
                    find_label_in_rect(buffer, row_rect, url, url, &mut resolved);
                }
            }
        }

        // 3) Linear issue keys (e.g. CORE-101, SIX-44) anywhere visible on screen.
        // Single-pass scan over buffer cells using a HashMap lookup instead of O(issues * cells).
        let mut key_map: HashMap<&str, &str> = HashMap::with_capacity(state.issues.len());
        let mut special_keys: Vec<(&str, &str)> = Vec::new();
        for issue in &state.issues {
            let url = issue.linear_url.trim();
            let key = issue.key.as_str();
            if key.is_empty() || !is_safe_http_url(url) || key_map.contains_key(key) {
                continue;
            }
            if key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                key_map.insert(key, url);
            } else {
                special_keys.push((key, url));
            }
        }

        if !key_map.is_empty() {
            let mut token = String::with_capacity(32);
            for y in area.y..area.bottom() {
                let mut x = area.x;
                while x < area.right() {
                    let cell = &buffer[(x, y)];
                    if cell.skip || !is_key_word_cell(cell) {
                        x += 1;
                        continue;
                    }
                    let start_x = x;
                    token.clear();
                    while x < area.right() {
                        let cell = &buffer[(x, y)];
                        if cell.skip || !is_key_word_cell(cell) {
                            break;
                        }
                        token.push_str(cell.symbol());
                        x += 1;
                    }
                    let width = x - start_x;
                    if let Some(&url) = key_map.get(token.as_str())
                        && !overlaps(&resolved, y, start_x, width)
                    {
                        resolved.push(HyperlinkSpan {
                            x: start_x,
                            y,
                            width,
                            url: url.to_string(),
                        });
                    }
                }
            }
        }

        if !special_keys.is_empty() {
            special_keys.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
            for (key, url) in special_keys {
                find_key_in_rect(buffer, area, key, url, &mut resolved);
            }
        }

        resolved.sort_by_key(|s| (s.y, s.x));
        *self.spans.borrow_mut() = resolved;
    }

    pub fn spans(&self) -> Vec<HyperlinkSpan> {
        self.spans.borrow().clone()
    }

    pub fn find(&self, column: u16, row: u16) -> Option<HyperlinkSpan> {
        self.spans
            .borrow()
            .iter()
            .find(|s| s.y == row && column >= s.x && column < s.x.saturating_add(s.width))
            .cloned()
    }
}

/// Formats a GitHub pull request URL as `PR #<number>` when possible, falling back to a short
/// path suffix for non-standard PR URLs.
pub fn format_pr_label(pr_url: &str) -> String {
    let trimmed = pr_url.trim();
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
    let segments: Vec<&str> = without_query.split('/').filter(|s| !s.is_empty()).collect();

    if let Some(pull_pos) = segments.iter().rposition(|s| *s == "pull")
        && let Some(num) = segments.get(pull_pos + 1)
        && !num.is_empty()
        && num.bytes().all(|b| b.is_ascii_digit())
    {
        return format!("PR #{num}");
    }

    let short: Vec<&str> = segments.into_iter().rev().take(2).collect();
    if short.is_empty() {
        "PR".into()
    } else {
        let joined: Vec<&str> = short.into_iter().rev().collect();
        format!("PR {}", joined.join("/"))
    }
}

/// Returns true only for `http://` or `https://` URLs with no ASCII control characters,
/// preventing OSC 8 escape sequence injection.
pub fn is_safe_http_url(url: &str) -> bool {
    let u = url.trim();
    (u.starts_with("https://") || u.starts_with("http://"))
        && !u.bytes().any(|b| b < 0x20 || b == 0x7f)
}

/// Emits OSC 8 hyperlink sequences on top of a rendered Ratatui buffer and clears any
/// previously linked regions that changed or disappeared.
#[derive(Debug, Default)]
pub struct HyperlinkWriter {
    prev_spans: Vec<HyperlinkSpan>,
}

impl HyperlinkWriter {
    /// Forgets previous spans (call after an external interactive viewer clears the screen).
    pub fn reset(&mut self) {
        self.prev_spans.clear();
    }

    pub fn has_prev_spans(&self) -> bool {
        !self.prev_spans.is_empty()
    }

    pub fn apply<W: Write>(
        &mut self,
        out: &mut W,
        buffer: &Buffer,
        spans: &[HyperlinkSpan],
    ) -> io::Result<()> {
        if self.prev_spans.is_empty() && spans.is_empty() {
            return Ok(());
        }

        queue!(out, SavePosition)?;

        // Clear any previously linked cells that are no longer identical links.
        for prev in &self.prev_spans {
            if !spans.contains(prev) {
                write_span_cells(out, buffer, prev.x, prev.y, prev.width, None)?;
            }
        }

        // Re-emit every current link span wrapped in OSC 8 so Ratatui's cell diffs never
        // strip hyperlink metadata from redrawn rows (e.g. moving selection highlight).
        for span in spans {
            if is_safe_http_url(&span.url) {
                write_span_cells(out, buffer, span.x, span.y, span.width, Some(&span.url))?;
            }
        }

        queue!(out, SetAttribute(Attribute::Reset), RestorePosition)?;
        out.flush()?;

        self.prev_spans = spans.to_vec();
        Ok(())
    }
}

fn write_span_cells<W: Write>(
    out: &mut W,
    buffer: &Buffer,
    x: u16,
    y: u16,
    width: u16,
    url: Option<&str>,
) -> io::Result<()> {
    let area = buffer.area;
    if y < area.y || y >= area.bottom() || width == 0 {
        return Ok(());
    }
    let mut start_x = x.max(area.x);
    let end_x = x.saturating_add(width).min(area.right());
    if start_x >= end_x {
        return Ok(());
    }
    // When clearing a stale link over a cell that now holds the trailing half of a wide
    // grapheme (e.g. CJK), step back one cell so the grapheme redraws at its true origin.
    if url.is_none()
        && start_x > area.x
        && (buffer[(start_x, y)].skip || cell_width(&buffer[(start_x - 1, y)]) > 1)
    {
        start_x -= 1;
    }

    queue!(out, MoveTo(start_x, y))?;
    match url {
        Some(u) => write!(out, "\x1b]8;;{u}\x1b\\")?,
        None => out.write_all(OSC8_CLOSE.as_bytes())?,
    }

    let mut cx = start_x;
    while cx < end_x {
        let cell = &buffer[(cx, y)];
        if cell.skip {
            cx += 1;
            continue;
        }
        write_cell(out, cell)?;
        cx = cx.saturating_add(cell_width(cell));
    }

    out.write_all(OSC8_CLOSE.as_bytes())?;
    Ok(())
}

fn cell_width(cell: &Cell) -> u16 {
    ratatui::text::Span::raw(cell.symbol()).width().max(1) as u16
}

fn write_cell<W: Write>(out: &mut W, cell: &Cell) -> io::Result<()> {
    queue!(
        out,
        SetAttribute(Attribute::Reset),
        SetForegroundColor(to_crossterm_color(cell.fg)),
        SetBackgroundColor(to_crossterm_color(cell.bg)),
    )?;
    for (flag, attr) in [
        (Modifier::BOLD, Attribute::Bold),
        (Modifier::DIM, Attribute::Dim),
        (Modifier::ITALIC, Attribute::Italic),
        (Modifier::UNDERLINED, Attribute::Underlined),
        (Modifier::SLOW_BLINK, Attribute::SlowBlink),
        (Modifier::RAPID_BLINK, Attribute::RapidBlink),
        (Modifier::REVERSED, Attribute::Reverse),
        (Modifier::HIDDEN, Attribute::Hidden),
        (Modifier::CROSSED_OUT, Attribute::CrossedOut),
    ] {
        if cell.modifier.contains(flag) {
            queue!(out, SetAttribute(attr))?;
        }
    }
    queue!(out, Print(cell.symbol()))?;
    Ok(())
}

fn to_crossterm_color(color: Color) -> CtColor {
    match color {
        Color::Reset => CtColor::Reset,
        Color::Black => CtColor::Black,
        Color::Red => CtColor::DarkRed,
        Color::Green => CtColor::DarkGreen,
        Color::Yellow => CtColor::DarkYellow,
        Color::Blue => CtColor::DarkBlue,
        Color::Magenta => CtColor::DarkMagenta,
        Color::Cyan => CtColor::DarkCyan,
        Color::Gray => CtColor::Grey,
        Color::DarkGray => CtColor::DarkGrey,
        Color::LightRed => CtColor::Red,
        Color::LightGreen => CtColor::Green,
        Color::LightYellow => CtColor::Yellow,
        Color::LightBlue => CtColor::Blue,
        Color::LightMagenta => CtColor::Magenta,
        Color::LightCyan => CtColor::Cyan,
        Color::White => CtColor::White,
        Color::Rgb(r, g, b) => CtColor::Rgb { r, g, b },
        Color::Indexed(i) => CtColor::AnsiValue(i),
    }
}

fn find_label_in_rect(
    buffer: &Buffer,
    rect: Rect,
    label: &str,
    url: &str,
    out: &mut Vec<HyperlinkSpan>,
) {
    let chars: Vec<char> = label.chars().collect();
    if chars.is_empty() {
        return;
    }
    let len = chars.len() as u16;
    let first_alnum = chars[0].is_ascii_alphanumeric();
    let last_alnum = chars[chars.len() - 1].is_ascii_alphanumeric();

    for y in rect.y..rect.bottom() {
        let mut x = rect.x;
        while x.saturating_add(len) <= rect.right() {
            let matched = chars.iter().enumerate().all(|(i, c)| {
                let cell = &buffer[(x + i as u16, y)];
                !cell.skip && cell.symbol().len() == c.len_utf8() && cell.symbol().starts_with(*c)
            });
            if matched {
                let left_ok =
                    !first_alnum || x == buffer.area.x || !is_ascii_alnum_cell(&buffer[(x - 1, y)]);
                let right_ok = !last_alnum
                    || x + len >= buffer.area.right()
                    || !is_ascii_alnum_cell(&buffer[(x + len, y)]);
                if left_ok && right_ok && !overlaps(out, y, x, len) {
                    out.push(HyperlinkSpan {
                        x,
                        y,
                        width: len,
                        url: url.to_string(),
                    });
                    x += len;
                    continue;
                }
            }
            x += 1;
        }
    }
}

fn find_key_in_rect(
    buffer: &Buffer,
    rect: Rect,
    key: &str,
    url: &str,
    out: &mut Vec<HyperlinkSpan>,
) {
    let chars: Vec<char> = key.chars().collect();
    if chars.is_empty() {
        return;
    }
    let len = chars.len() as u16;

    for y in rect.y..rect.bottom() {
        let mut x = rect.x;
        while x.saturating_add(len) <= rect.right() {
            let matched = chars.iter().enumerate().all(|(i, c)| {
                let cell = &buffer[(x + i as u16, y)];
                !cell.skip && cell.symbol().len() == c.len_utf8() && cell.symbol().starts_with(*c)
            });
            if matched {
                let left_ok = x == buffer.area.x || !is_key_word_cell(&buffer[(x - 1, y)]);
                let right_ok =
                    x + len >= buffer.area.right() || !is_key_word_cell(&buffer[(x + len, y)]);
                if left_ok && right_ok && !overlaps(out, y, x, len) {
                    out.push(HyperlinkSpan {
                        x,
                        y,
                        width: len,
                        url: url.to_string(),
                    });
                    x += len;
                    continue;
                }
            }
            x += 1;
        }
    }
}

fn is_ascii_alnum_cell(cell: &Cell) -> bool {
    cell.symbol()
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
}

fn is_key_word_cell(cell: &Cell) -> bool {
    cell.symbol()
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn overlaps(spans: &[HyperlinkSpan], y: u16, x: u16, width: u16) -> bool {
    let end = x.saturating_add(width);
    spans
        .iter()
        .any(|s| s.y == y && x < s.x.saturating_add(s.width) && s.x < end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kura_core::KuraEngine;

    #[test]
    fn format_pr_label_extracts_github_pr_number() {
        assert_eq!(
            format_pr_label("https://github.com/acme/api-server/pull/412"),
            "PR #412"
        );
        assert_eq!(
            format_pr_label("https://github.com/acme/api-server/pull/412/files?w=1#diff"),
            "PR #412"
        );
        assert_eq!(
            format_pr_label("https://example.com/org/repo/merge/99"),
            "PR merge/99"
        );
    }

    #[test]
    fn is_safe_http_url_rejects_control_chars_and_non_http() {
        assert!(is_safe_http_url("https://linear.app/acme/issue/CORE-101"));
        assert!(is_safe_http_url("http://localhost:3000/pr/1"));
        assert!(!is_safe_http_url("javascript:alert(1)"));
        assert!(!is_safe_http_url("https://example.com/a\x1b]8;;evil"));
        assert!(!is_safe_http_url("https://example.com/a\x07b"));
        assert!(!is_safe_http_url(""));
    }

    #[test]
    fn resolve_matches_issue_keys_with_word_boundaries_and_scoped_prs() {
        let engine = KuraEngine::with_demo_data();
        let state = engine.state();
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 4));
        buf.set_string(
            2,
            0,
            "CORE-101  ·  PR #412",
            ratatui::style::Style::default(),
        );
        buf.set_string(
            2,
            1,
            "CORE-1010 should not match CORE-101, and kura/core-101 stays plain",
            ratatui::style::Style::default(),
        );
        buf.set_string(
            2,
            2,
            "https://linear.app/acme/issue/CORE-101",
            ratatui::style::Style::default(),
        );

        let links = LinkMap::default();
        links.push_scoped(
            Rect::new(0, 0, 80, 1),
            "PR #412",
            "https://github.com/acme/api-server/pull/412",
        );
        links.resolve(&buf, state);
        let spans = links.spans();

        assert!(spans.contains(&HyperlinkSpan {
            x: 2,
            y: 0,
            width: 8,
            url: "https://linear.app/acme/issue/CORE-101".into(),
        }));
        assert!(spans.contains(&HyperlinkSpan {
            x: 15,
            y: 0,
            width: 7,
            url: "https://github.com/acme/api-server/pull/412".into(),
        }));
        // Row 1: "CORE-1010" is NOT matched, only the standalone "CORE-101" after "match ".
        let row1: Vec<_> = spans.iter().filter(|s| s.y == 1).collect();
        assert_eq!(row1.len(), 1);
        assert_eq!(row1[0].x, 2 + "CORE-1010 should not match ".len() as u16);
        // Row 2: whole URL is a single span (not shadowed by its trailing CORE-101).
        let row2: Vec<_> = spans.iter().filter(|s| s.y == 2).collect();
        assert_eq!(row2.len(), 1);
        assert_eq!(row2[0].x, 2);
        assert_eq!(
            row2[0].width,
            "https://linear.app/acme/issue/CORE-101".len() as u16
        );
    }

    #[test]
    fn hyperlink_writer_emits_osc8_and_clears_removed_spans() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 40, 2));
        buf.set_string(4, 0, "CORE-101", ratatui::style::Style::default());

        let mut writer = HyperlinkWriter::default();
        let span = HyperlinkSpan {
            x: 4,
            y: 0,
            width: 8,
            url: "https://linear.app/acme/issue/CORE-101".into(),
        };

        let mut out = Vec::new();
        writer
            .apply(&mut out, &buf, std::slice::from_ref(&span))
            .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("\x1b]8;;https://linear.app/acme/issue/CORE-101\x1b\\"));
        assert!(text.contains(OSC8_CLOSE));
        assert!(text.contains('C') && text.contains('1'));

        // Next frame removes the link -> writer clears OSC 8 over the old region.
        let mut out2 = Vec::new();
        writer.apply(&mut out2, &buf, &[]).unwrap();
        let text2 = String::from_utf8(out2).unwrap();
        assert!(!text2.contains("https://linear.app/acme/issue/CORE-101"));
        assert!(text2.contains(OSC8_CLOSE));
    }

    #[test]
    fn clearing_stale_span_over_wide_grapheme_steps_back_to_grapheme_origin() {
        let mut buf1 = Buffer::empty(Rect::new(0, 0, 20, 1));
        buf1.set_string(3, 0, "CORE-101", ratatui::style::Style::default());

        let mut writer = HyperlinkWriter::default();
        let span = HyperlinkSpan {
            x: 3,
            y: 0,
            width: 8,
            url: "https://linear.app/acme/issue/CORE-101".into(),
        };
        let mut out1 = Vec::new();
        writer
            .apply(&mut out1, &buf1, std::slice::from_ref(&span))
            .unwrap();

        // Next frame places a 2-cell CJK char at x=2..4 so x=3 is its trailing continuation cell.
        let mut buf2 = Buffer::empty(Rect::new(0, 0, 20, 1));
        buf2.set_string(2, 0, "日本語", ratatui::style::Style::default());

        let mut out2 = Vec::new();
        writer.apply(&mut out2, &buf2, &[]).unwrap();
        let text2 = String::from_utf8(out2).unwrap();
        // Cursor must move to column 3 (1-based for x=2) and print '日', '本', '語' without
        // emitting extra spaces for their trailing continuation cells.
        assert!(text2.contains("\x1b[1;3H"));
        assert!(text2.contains('日') && text2.contains('本') && text2.contains('語'));
    }

    #[test]
    fn rendered_views_resolve_linear_and_pr_hyperlinks_and_respect_modals() {
        use crate::app::{App, ViewMode};
        use crate::ui::render;
        use ratatui::Terminal;
        use ratatui::backend::TestBackend;

        let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());

        // Find a demo issue that has a PR URL and select it in Tree view.
        let pr_issue = app
            .state()
            .issues
            .iter()
            .find(|i| i.pr_url.is_some())
            .cloned()
            .expect("demo data includes an issue with a PR URL");
        let pr_url = pr_issue.pr_url.clone().unwrap();
        let pr_idx = app
            .tree_rows()
            .iter()
            .position(|r| r.issue_id() == &pr_issue.id)
            .expect("issue with PR is in tree rows");
        app.tree_idx = pr_idx;

        terminal.draw(|f| render(f, &app)).unwrap();
        let tree_spans = app.link_map.spans();
        assert!(
            tree_spans.iter().any(|s| s.url == pr_issue.linear_url),
            "Tree view should link issue key / Linear URL"
        );
        assert!(
            tree_spans.iter().any(|s| s.url == pr_url),
            "Tree view should link PR label in detail pane"
        );

        // Inbox view should link the PR badge / PR URL on review items.
        app.set_view(ViewMode::Inbox);
        terminal.draw(|f| render(f, &app)).unwrap();
        let inbox_spans = app.link_map.spans();
        assert!(
            inbox_spans.iter().any(|s| s.url == pr_url),
            "Inbox view should link PR on review card/details"
        );

        // Board view should link the PR label on review cards.
        app.set_view(ViewMode::Board);
        terminal.draw(|f| render(f, &app)).unwrap();
        let board_spans = app.link_map.spans();
        assert!(
            board_spans.iter().any(|s| s.url == pr_url),
            "Board view should link PR on board card"
        );

        // Opening the help modal obscures centered links so they are not emitted on top of it.
        app.set_view(ViewMode::Tree);
        app.show_help = true;
        terminal.draw(|f| render(f, &app)).unwrap();
        let help_spans = app.link_map.spans();
        assert!(
            help_spans.len() < tree_spans.len(),
            "Help modal should suppress underlying obscured hyperlink spans"
        );
    }

    #[test]
    fn resolve_skips_continuation_cells_without_hanging() {
        let engine = KuraEngine::with_demo_data();
        let state = engine.state();
        let mut buf = Buffer::empty(Rect::new(0, 0, 30, 1));
        buf.set_string(4, 0, "CORE-101", ratatui::style::Style::default());
        // Simulate a skipped continuation cell whose symbol happens to be a key-word character.
        buf[(1, 0)].set_symbol("A");
        buf[(1, 0)].set_skip(true);

        let links = LinkMap::default();
        links.resolve(&buf, state);
        let spans = links.spans();
        assert_eq!(
            spans,
            vec![HyperlinkSpan {
                x: 4,
                y: 0,
                width: 8,
                url: "https://linear.app/acme/issue/CORE-101".into(),
            }]
        );
    }
}
