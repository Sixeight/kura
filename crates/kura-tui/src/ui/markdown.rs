mod fallback;

use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

const MAT_BIN: &str = "mat";
const MAX_CACHE_ENTRIES: usize = 512;

type RenderKey = (u16, String);
type RenderCache = HashMap<RenderKey, Vec<Line<'static>>>;

static RENDER_CACHE: OnceLock<Mutex<RenderCache>> = OnceLock::new();
static MAT_AVAILABLE: OnceLock<bool> = OnceLock::new();
static IN_FLIGHT: OnceLock<Mutex<HashSet<RenderKey>>> = OnceLock::new();
static MAT_WORKER_TX: OnceLock<mpsc::Sender<RenderKey>> = OnceLock::new();
static MARKDOWN_DIRTY: AtomicBool = AtomicBool::new(false);
static PENDING_JOBS: AtomicUsize = AtomicUsize::new(0);

fn mat_available() -> bool {
    *MAT_AVAILABLE.get_or_init(|| kura_core::binary_in_path(MAT_BIN))
}

fn cache_store() -> &'static Mutex<RenderCache> {
    RENDER_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn in_flight_store() -> &'static Mutex<HashSet<RenderKey>> {
    IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

fn mat_worker_sender() -> &'static mpsc::Sender<RenderKey> {
    MAT_WORKER_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<RenderKey>();
        std::thread::spawn(move || {
            while let Ok(key) = rx.recv() {
                let (width, ref input) = key;
                let rendered = render_markdown_with_bin(MAT_BIN, input, width);
                if let Ok(mut guard) = cache_store().lock() {
                    if guard.len() >= MAX_CACHE_ENTRIES {
                        guard.clear();
                    }
                    guard.insert(key.clone(), rendered);
                }
                if let Ok(mut guard) = in_flight_store().lock() {
                    guard.remove(&key);
                }
                MARKDOWN_DIRTY.store(true, Ordering::Release);
                PENDING_JOBS.fetch_sub(1, Ordering::AcqRel);
            }
        });
        tx
    })
}

/// Returns `true` if a background `mat` render finished since the last check, clearing the flag.
pub fn take_markdown_dirty() -> bool {
    MARKDOWN_DIRTY.swap(false, Ordering::AcqRel)
}

/// Returns `true` while any background `mat` render is still running.
pub fn has_pending_markdown() -> bool {
    PENDING_JOBS.load(Ordering::Acquire) > 0
}

/// Renders Markdown text into styled ratatui lines using the external `mat` CLI,
/// falling back to the built-in renderer when `mat` is unavailable.
pub fn render_markdown(input: &str, width: u16) -> Vec<Line<'static>> {
    if input.trim().is_empty() {
        return vec![Line::from("")];
    }

    let effective_width = width.max(1);
    let cache = cache_store();
    let key = (effective_width, input.to_string());

    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(&key)
    {
        return cached.clone();
    }

    let rendered = if mat_available() {
        render_markdown_with_bin(MAT_BIN, input, effective_width)
    } else {
        fallback::render_markdown_fallback(input)
    };

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= MAX_CACHE_ENTRIES {
            guard.clear();
        }
        guard.insert(key, rendered.clone());
    }

    rendered
}

/// Non-blocking variant for TUI frame rendering: returns cached `mat` output immediately on hit,
/// or renders via the built-in fallback immediately on miss while warming `mat` in the background.
pub fn render_markdown_nonblocking(input: &str, width: u16) -> Vec<Line<'static>> {
    if input.trim().is_empty() {
        return vec![Line::from("")];
    }

    let effective_width = width.max(1);
    let cache = cache_store();
    let key = (effective_width, input.to_string());

    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(&key)
    {
        return cached.clone();
    }

    let fallback_lines = fallback::render_markdown_fallback(input);
    if !mat_available() {
        if let Ok(mut guard) = cache.lock() {
            if guard.len() >= MAX_CACHE_ENTRIES {
                guard.clear();
            }
            guard.insert(key, fallback_lines.clone());
        }
        return fallback_lines;
    }

    if let Ok(mut inflight) = in_flight_store().lock()
        && inflight.insert(key.clone())
    {
        PENDING_JOBS.fetch_add(1, Ordering::AcqRel);
        if mat_worker_sender().send(key.clone()).is_err() {
            inflight.remove(&key);
            PENDING_JOBS.fetch_sub(1, Ordering::AcqRel);
        }
    }

    fallback_lines
}

/// Renders Markdown text with a fixed prefix prepended to every non-empty line (non-blocking).
pub fn render_markdown_indented_nonblocking(
    input: &str,
    indent: &str,
    width: u16,
) -> Vec<Line<'static>> {
    let indent_width = Span::raw(indent).width() as u16;
    let content_width = width.saturating_sub(indent_width).max(1);
    let lines = render_markdown_nonblocking(input, content_width);
    indent_lines(lines, indent)
}

/// Renders Markdown text (non-blocking via `mat`) and prepends `first_prefix` to the first line
/// and `cont_prefix` to subsequent lines.
pub fn render_markdown_prefixed_nonblocking(
    input: &str,
    first_prefix: Vec<Span<'static>>,
    cont_prefix: Vec<Span<'static>>,
    width: u16,
) -> Vec<Line<'static>> {
    let content_width = prefixed_content_width(&first_prefix, &cont_prefix, width);
    let lines = render_markdown_nonblocking(input, content_width);
    prefix_lines(lines, first_prefix, cont_prefix)
}

/// Computes the Markdown layout width for `render_markdown_nonblocking` when prepending prefixes.
pub fn prefixed_content_width(
    first_prefix: &[Span<'_>],
    cont_prefix: &[Span<'_>],
    total_width: u16,
) -> u16 {
    let first_w: u16 = first_prefix.iter().map(|s| s.width() as u16).sum();
    let cont_w: u16 = cont_prefix.iter().map(|s| s.width() as u16).sum();
    let subtract = if first_w <= cont_w {
        cont_w
    } else if first_w.saturating_mul(3) <= total_width {
        first_w
    } else {
        cont_w
    };
    total_width.saturating_sub(subtract).max(1)
}

/// Prepends `first_prefix` to the first line and `cont_prefix` to every subsequent line.
/// When `cont_prefix` is purely whitespace, empty continuation lines remain blank.
pub fn prefix_lines(
    lines: Vec<Line<'static>>,
    first_prefix: Vec<Span<'static>>,
    cont_prefix: Vec<Span<'static>>,
) -> Vec<Line<'static>> {
    let cont_is_whitespace = cont_prefix.iter().all(|s| s.content.trim().is_empty());
    let mut iter = lines.into_iter();
    let mut out = Vec::new();
    if let Some(first) = iter.next() {
        let mut spans = Vec::with_capacity(first_prefix.len() + first.spans.len());
        spans.extend(first_prefix);
        spans.extend(first.spans);
        out.push(Line::from(spans));
    } else {
        out.push(Line::from(first_prefix));
        return out;
    }
    for line in iter {
        let is_empty = line.spans.iter().all(|s| s.content.is_empty());
        if is_empty && cont_is_whitespace {
            out.push(line);
        } else {
            let mut spans = Vec::with_capacity(cont_prefix.len() + line.spans.len());
            spans.extend(cont_prefix.iter().cloned());
            spans.extend(line.spans);
            out.push(Line::from(spans));
        }
    }
    out
}

/// Adds a ratatui `Modifier` (e.g. `Modifier::DIM`) to every span in `lines`.
pub fn add_modifier_to_lines(lines: Vec<Line<'static>>, modifier: Modifier) -> Vec<Line<'static>> {
    if modifier.is_empty() {
        return lines;
    }
    lines
        .into_iter()
        .map(|line| {
            let spans = line
                .spans
                .into_iter()
                .map(|span| Span::styled(span.content, span.style.add_modifier(modifier)))
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect()
}

/// Tints prose spans (spans without a background color, preserving inline code pills)
/// with `fg` and adds `extra_modifier` to all spans.
pub fn tint_plain_spans(
    lines: Vec<Line<'static>>,
    fg: Color,
    extra_modifier: Modifier,
) -> Vec<Line<'static>> {
    lines
        .into_iter()
        .map(|line| {
            let spans = line
                .spans
                .into_iter()
                .map(|span| {
                    let mut style = span.style.add_modifier(extra_modifier);
                    if style.bg.is_none() {
                        style = style.fg(fg);
                    }
                    Span::styled(span.content, style)
                })
                .collect::<Vec<_>>();
            Line::from(spans)
        })
        .collect()
}

/// Renders Markdown text with a fixed prefix prepended to every non-empty line.
#[cfg_attr(not(test), allow(dead_code))]
pub fn render_markdown_indented(input: &str, indent: &str, width: u16) -> Vec<Line<'static>> {
    let indent_width = Span::raw(indent).width() as u16;
    let content_width = width.saturating_sub(indent_width).max(1);
    let lines = render_markdown(input, content_width);
    indent_lines(lines, indent)
}

fn indent_lines(lines: Vec<Line<'static>>, indent: &str) -> Vec<Line<'static>> {
    if indent.is_empty() {
        return lines;
    }

    lines
        .into_iter()
        .map(|line| {
            let is_empty = line.spans.iter().all(|s| s.content.is_empty());
            if is_empty {
                line
            } else {
                let mut spans = Vec::with_capacity(line.spans.len() + 1);
                spans.push(Span::raw(indent.to_string()));
                spans.extend(line.spans);
                Line::from(spans)
            }
        })
        .collect()
}

fn render_markdown_with_bin(bin: &str, input: &str, width: u16) -> Vec<Line<'static>> {
    match run_mat(bin, input, width) {
        Some(ansi) => parse_ansi_lines(&ansi),
        None => fallback::render_markdown_fallback(input),
    }
}

fn run_mat(bin: &str, input: &str, width: u16) -> Option<String> {
    let mut child = Command::new(bin)
        .args([
            "--color",
            "always",
            "--images",
            "never",
            "--width",
            &width.max(1).to_string(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let stdin = child.stdin.take();
    // Write stdin on a scoped thread so large inputs cannot deadlock against stdout pipe buffering.
    let output = std::thread::scope(|s| {
        let writer = s.spawn(move || {
            if let Some(mut stdin) = stdin {
                let _ = stdin.write_all(input.as_bytes());
            }
        });
        let out = child.wait_with_output();
        let _ = writer.join();
        out
    })
    .ok()?;

    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

/// Converts ANSI-styled terminal output (such as from `mat --color always`) into ratatui lines.
fn parse_ansi_lines(input: &str) -> Vec<Line<'static>> {
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut style = Style::default();

    for raw_line in input.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let mut spans: Vec<Span<'static>> = Vec::new();
        let mut buf = String::new();
        let bytes = line.as_bytes();
        let len = bytes.len();
        let mut i = 0;

        while i < len {
            if bytes[i] == 0x1b {
                if !buf.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut buf), style));
                }
                i = consume_escape_sequence(bytes, i, &mut style);
                continue;
            }

            let Some(ch) = line[i..].chars().next() else {
                break;
            };
            buf.push(ch);
            i += ch.len_utf8();
        }

        if !buf.is_empty() {
            spans.push(Span::styled(buf, style));
        }

        lines.push(Line::from(spans));
    }

    while lines
        .last()
        .is_some_and(|l| l.spans.iter().all(|s| s.content.is_empty()))
    {
        lines.pop();
    }

    if lines.is_empty() {
        lines.push(Line::from(""));
    }

    lines
}

fn consume_escape_sequence(bytes: &[u8], start: usize, style: &mut Style) -> usize {
    let len = bytes.len();
    if start + 1 >= len {
        return len;
    }

    match bytes[start + 1] {
        // CSI: ESC [ params intermediates final_byte
        b'[' => {
            let mut j = start + 2;
            let param_start = j;
            while j < len && (0x30..=0x3f).contains(&bytes[j]) {
                j += 1;
            }
            let param_end = j;
            while j < len && (0x20..=0x2f).contains(&bytes[j]) {
                j += 1;
            }
            if j < len && (0x40..=0x7e).contains(&bytes[j]) {
                if bytes[j] == b'm'
                    && let Ok(params) = std::str::from_utf8(&bytes[param_start..param_end])
                {
                    apply_sgr(params, style);
                }
                j + 1
            } else {
                j
            }
        }
        // OSC: ESC ] ... (BEL | ST)
        b']' => {
            let mut j = start + 2;
            while j < len {
                if bytes[j] == 0x07 {
                    return j + 1;
                }
                if bytes[j] == 0x1b && j + 1 < len && bytes[j + 1] == b'\\' {
                    return j + 2;
                }
                j += 1;
            }
            len
        }
        // Other 2-byte escape sequence
        _ => start + 2,
    }
}

fn apply_sgr(params_str: &str, style: &mut Style) {
    if params_str.is_empty() {
        *style = Style::default();
        return;
    }

    let params: Vec<u16> = params_str
        .split(';')
        .map(|p| {
            if p.is_empty() {
                0
            } else {
                p.parse().unwrap_or(0)
            }
        })
        .collect();

    let mut i = 0;
    while i < params.len() {
        match params[i] {
            0 => *style = Style::default(),
            1 => *style = style.add_modifier(Modifier::BOLD),
            2 => *style = style.add_modifier(Modifier::DIM),
            3 => *style = style.add_modifier(Modifier::ITALIC),
            4 => *style = style.add_modifier(Modifier::UNDERLINED),
            5 => *style = style.add_modifier(Modifier::SLOW_BLINK),
            7 => *style = style.add_modifier(Modifier::REVERSED),
            8 => *style = style.add_modifier(Modifier::HIDDEN),
            9 => *style = style.add_modifier(Modifier::CROSSED_OUT),
            22 => *style = style.remove_modifier(Modifier::BOLD | Modifier::DIM),
            23 => *style = style.remove_modifier(Modifier::ITALIC),
            24 => *style = style.remove_modifier(Modifier::UNDERLINED),
            25 => *style = style.remove_modifier(Modifier::SLOW_BLINK),
            27 => *style = style.remove_modifier(Modifier::REVERSED),
            28 => *style = style.remove_modifier(Modifier::HIDDEN),
            29 => *style = style.remove_modifier(Modifier::CROSSED_OUT),
            30..=37 => style.fg = Some(ansi_basic_color(params[i] - 30, false)),
            38 => {
                if let Some((color, consumed)) = parse_extended_color(&params[i + 1..]) {
                    style.fg = Some(color);
                    i += consumed;
                }
            }
            39 => style.fg = None,
            40..=47 => style.bg = Some(ansi_basic_color(params[i] - 40, false)),
            48 => {
                if let Some((color, consumed)) = parse_extended_color(&params[i + 1..]) {
                    style.bg = Some(color);
                    i += consumed;
                }
            }
            49 => style.bg = None,
            90..=97 => style.fg = Some(ansi_basic_color(params[i] - 90, true)),
            100..=107 => style.bg = Some(ansi_basic_color(params[i] - 100, true)),
            _ => {}
        }
        i += 1;
    }
}

fn parse_extended_color(rest: &[u16]) -> Option<(Color, usize)> {
    match rest.first().copied()? {
        5 if rest.len() >= 2 => Some((Color::Indexed(rest[1] as u8), 2)),
        2 if rest.len() >= 4 => Some((Color::Rgb(rest[1] as u8, rest[2] as u8, rest[3] as u8), 4)),
        _ => None,
    }
}

fn ansi_basic_color(code: u16, bright: bool) -> Color {
    match (code, bright) {
        (0, false) => Color::Black,
        (1, false) => Color::Red,
        (2, false) => Color::Green,
        (3, false) => Color::Yellow,
        (4, false) => Color::Blue,
        (5, false) => Color::Magenta,
        (6, false) => Color::Cyan,
        (7, false) => Color::Gray,
        (0, true) => Color::DarkGray,
        (1, true) => Color::LightRed,
        (2, true) => Color::LightGreen,
        (3, true) => Color::LightYellow,
        (4, true) => Color::LightBlue,
        (5, true) => Color::LightMagenta,
        (6, true) => Color::LightCyan,
        (7, true) => Color::White,
        _ => Color::Reset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_text(line: &Line<'_>) -> String {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn parses_ansi_truecolor_indexed_basic_and_modifiers() {
        let ansi = "\x1b[0;38;2;255;166;87;48;2;33;38;45;1mcode\x1b[0m \x1b[90mdim\x1b[0m \x1b[38;5;208;3;4;9mstyled\x1b[0m\n";
        let lines = parse_ansi_lines(ansi);
        assert_eq!(lines.len(), 1);
        assert_eq!(line_text(&lines[0]), "code dim styled");

        let code = lines[0].spans.iter().find(|s| s.content == "code").unwrap();
        assert_eq!(code.style.fg, Some(Color::Rgb(255, 166, 87)));
        assert_eq!(code.style.bg, Some(Color::Rgb(33, 38, 45)));
        assert!(code.style.add_modifier.contains(Modifier::BOLD));

        let dim = lines[0].spans.iter().find(|s| s.content == "dim").unwrap();
        assert_eq!(dim.style.fg, Some(Color::DarkGray));

        let styled = lines[0]
            .spans
            .iter()
            .find(|s| s.content == "styled")
            .unwrap();
        assert_eq!(styled.style.fg, Some(Color::Indexed(208)));
        assert!(styled.style.add_modifier.contains(Modifier::ITALIC));
        assert!(styled.style.add_modifier.contains(Modifier::UNDERLINED));
        assert!(styled.style.add_modifier.contains(Modifier::CROSSED_OUT));
    }

    #[test]
    fn strips_osc_and_non_sgr_csi_sequences() {
        let ansi = "\x1b]8;;https://example.com\x07link\x1b]8;;\x07\x1b[2K plain\n";
        let lines = parse_ansi_lines(ansi);
        assert_eq!(lines.len(), 1);
        assert_eq!(line_text(&lines[0]), "link plain");
    }

    #[test]
    fn falls_back_when_mat_binary_is_missing() {
        let lines = render_markdown_with_bin(
            "kura-nonexistent-mat-binary-for-test",
            "## Heading\n- **bold** and `code`",
            80,
        );
        let texts: Vec<String> = lines.iter().map(line_text).collect();
        assert_eq!(texts[0], "Heading");
        assert_eq!(texts[1], "• bold and code");
    }

    #[test]
    fn renders_markdown_via_mat_when_available() {
        let input = "## Summary\n\n- **bold** and `code`\n\n| A | B |\n|---|---|\n| 1 | 2 |\n";
        let lines = render_markdown(input, 72);
        let joined: String = lines.iter().map(line_text).collect::<Vec<_>>().join("\n");

        assert!(joined.contains("Summary"), "{joined}");
        assert!(!joined.contains("## "), "{joined}");
        assert!(!joined.contains("**"), "{joined}");
        assert!(!joined.contains('`'), "{joined}");
        assert!(joined.contains("bold"), "{joined}");
        assert!(joined.contains("code"), "{joined}");

        // When `mat` is installed, tables are rendered with box-drawing borders and RGB styles.
        if run_mat(MAT_BIN, "hi", 40).is_some() {
            assert!(
                joined.contains('┌') && joined.contains('│'),
                "expected mat table box drawing:\n{joined}"
            );
            let has_rgb = lines
                .iter()
                .flat_map(|l| l.spans.iter())
                .any(|s| matches!(s.style.fg, Some(Color::Rgb(_, _, _))));
            assert!(has_rgb, "expected RGB styles from mat");
        }
    }

    #[test]
    fn indents_non_empty_lines_only() {
        let lines = render_markdown_indented("line 1\n\nline 2", "  ", 60);
        assert!(lines.len() >= 3);
        assert!(line_text(&lines[0]).starts_with("  "));
        assert!(line_text(&lines[1]).is_empty());
        assert!(line_text(lines.last().unwrap()).starts_with("  "));
    }

    #[test]
    fn nonblocking_markdown_returns_immediately_and_warms_cache() {
        let input = "## Nonblocking\n\n- **fast** item `42`";
        let lines = render_markdown_nonblocking(input, 68);
        let joined: String = lines.iter().map(line_text).collect::<Vec<_>>().join("\n");
        assert!(joined.contains("Nonblocking"), "{joined}");
        assert!(joined.contains("fast"), "{joined}");

        if mat_available() {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while std::time::Instant::now() < deadline && has_pending_markdown() {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(!has_pending_markdown());
            let _ = take_markdown_dirty();
            let cached = render_markdown_nonblocking(input, 68);
            assert!(!cached.is_empty());
        }
    }
}
