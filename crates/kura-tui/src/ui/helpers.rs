use crate::app::App;
use crate::model_picker::{ModelPickerItem, ModelPickerState};
use crate::mouse::MouseTarget;
use kura_core::{IssueStatus, ModelCatalog, ParentState, SessionStatus};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

/// Records `target` for the part of `area` that lies inside `bounds` (what is actually drawn).
pub(crate) fn push_hit(app: &App, bounds: Rect, area: Rect, target: MouseTarget) {
    let visible = area.intersection(bounds);
    if !visible.is_empty() {
        app.hit_map.push(visible, target);
    }
}

/// First visible item of a `len`-item list with `visible` slots: keep the last render's
/// position unless that would hide the selection or leave slots empty after the list shrank.
pub(crate) fn sticky_scroll(prev: usize, selected: usize, visible: usize, len: usize) -> usize {
    let visible = visible.max(1);
    prev.min(len.saturating_sub(visible))
        .min(selected)
        .max((selected + 1).saturating_sub(visible))
}

/// Renders a scrollable list of selectable model options for a [`ModelPickerState`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_model_picker_list(
    frame: &mut Frame,
    area: Rect,
    picker: &ModelPickerState,
    input_value: &str,
    catalog: Option<&ModelCatalog>,
    loading: bool,
    focused: bool,
    accent: Color,
) {
    if area.height == 0 || area.width < 10 {
        return;
    }
    let items = picker.items(input_value, catalog);
    if items.is_empty() {
        let msg = if loading {
            "  Loading latest models..."
        } else {
            "  No matching models (type a custom model ID)"
        };
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                msg,
                Style::default().fg(Color::DarkGray),
            ))),
            area,
        );
        return;
    }

    let visible = usize::from(area.height).max(1);
    let selected = picker.selected_idx.min(items.len().saturating_sub(1));
    let first = sticky_scroll(picker.scroll.get(), selected, visible, items.len());
    picker.scroll.set(first);

    let mut lines = Vec::with_capacity(visible);
    for (idx, item) in items.iter().enumerate().skip(first).take(visible) {
        let is_selected = idx == selected;
        let prefix = if is_selected && focused {
            "❯ "
        } else if is_selected {
            "· "
        } else {
            "  "
        };
        let primary_style = if is_selected && focused {
            Style::default().fg(accent).add_modifier(Modifier::BOLD)
        } else if is_selected {
            Style::default().add_modifier(Modifier::BOLD)
        } else {
            Style::default()
        };

        let mut spans = vec![Span::styled(
            prefix,
            if is_selected && focused {
                Style::default().fg(accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::DarkGray)
            },
        )];

        match item {
            ModelPickerItem::Default => {
                spans.push(Span::styled("(default)", primary_style));
                spans.push(Span::styled(
                    "  Use harness / role default model",
                    Style::default().fg(Color::DarkGray),
                ));
            }
            ModelPickerItem::Catalog(opt) => {
                spans.push(Span::styled(opt.id.clone(), primary_style));
                if let Some(name) = &opt.display_name
                    && !name.eq_ignore_ascii_case(&opt.id)
                {
                    spans.push(Span::styled(
                        format!("  {name}"),
                        Style::default().fg(Color::DarkGray),
                    ));
                }
                if opt.is_default {
                    spans.push(Span::styled(
                        "  [default]",
                        Style::default().fg(Color::Green),
                    ));
                }
                if let Some(desc) = &opt.description {
                    spans.push(Span::styled(
                        format!("  — {desc}"),
                        Style::default().fg(Color::DarkGray),
                    ));
                }
            }
            ModelPickerItem::Custom(val) => {
                spans.push(Span::styled(format!("Use custom: {val}"), primary_style));
            }
        }
        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), area);
}

pub fn status_color(status: IssueStatus) -> Color {
    match status {
        IssueStatus::WaitingHuman => Color::Yellow,
        IssueStatus::InProgress => Color::Cyan,
        IssueStatus::Done | IssueStatus::InReview => Color::Green,
        IssueStatus::Failed => Color::Red,
        IssueStatus::Ready => Color::Reset,
        IssueStatus::Backlog | IssueStatus::Archived => Color::DarkGray,
    }
}

pub fn session_status_color(status: SessionStatus) -> Color {
    match status {
        SessionStatus::Running => Color::Cyan,
        SessionStatus::WaitingHuman => Color::Yellow,
        SessionStatus::Paused => Color::Magenta,
        SessionStatus::Completed => Color::Green,
        SessionStatus::Failed => Color::Red,
        SessionStatus::Queued => Color::DarkGray,
    }
}

pub fn parent_state_color(state: ParentState) -> Color {
    match state {
        ParentState::Awake => Color::Magenta,
        ParentState::Sleeping => Color::DarkGray,
        ParentState::WaitingHuman => Color::Yellow,
        ParentState::Completed => Color::Green,
        ParentState::Idle => Color::DarkGray,
    }
}

pub fn spinner_char(tick: u64) -> &'static str {
    const FRAMES: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];
    FRAMES[(tick as usize) % FRAMES.len()]
}

pub fn progress_bar(pct: u8, width: usize) -> (String, String) {
    let filled = ((pct as usize) * width + 50) / 100;
    let filled = filled.min(width);
    ("━".repeat(filled), "─".repeat(width - filled))
}

pub fn format_tokens(n: u64) -> String {
    if n >= 10_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000_000 {
        format!("{:.2}M", n as f64 / 1_000_000.0)
    } else if n >= 100_000 {
        format!("{}k", n / 1_000)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

pub fn format_usd(cost: f64) -> String {
    if cost <= 0.0 || !cost.is_finite() {
        "-".into()
    } else if cost < 0.01 {
        "<$0.01".into()
    } else {
        format!("${cost:.2}")
    }
}

pub fn format_duration_secs(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{}h{:02}m", secs / 3600, (secs % 3600) / 60)
    }
}

pub fn format_elapsed(
    started_at: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
) -> String {
    format_duration_secs((now - started_at).num_seconds())
}

pub fn format_activity_age(
    updated_at: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
    t: crate::i18n::Text,
) -> String {
    let secs = (now - updated_at).num_seconds().max(0);
    if secs < 5 {
        t.activity_age_live().to_string()
    } else {
        t.activity_age_ago(&format_duration_secs(secs))
    }
}

fn format_datetime_in_tz<Tz: chrono::TimeZone>(ts: chrono::DateTime<chrono::Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    ts.with_timezone(tz)
        .format("%Y-%m-%d %H:%M:%S %:z")
        .to_string()
}

fn format_hms_in_tz<Tz: chrono::TimeZone>(ts: chrono::DateTime<chrono::Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    ts.with_timezone(tz).format("%H:%M:%S").to_string()
}

fn format_hm_in_tz<Tz: chrono::TimeZone>(ts: chrono::DateTime<chrono::Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    ts.with_timezone(tz).format("%H:%M").to_string()
}

fn format_md_hm_in_tz<Tz: chrono::TimeZone>(ts: chrono::DateTime<chrono::Utc>, tz: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    ts.with_timezone(tz).format("%m/%d %H:%M").to_string()
}

pub fn format_local_datetime(ts: chrono::DateTime<chrono::Utc>) -> String {
    format_datetime_in_tz(ts, &chrono::Local)
}

pub fn format_local_hms(ts: chrono::DateTime<chrono::Utc>) -> String {
    format_hms_in_tz(ts, &chrono::Local)
}

pub fn format_local_hm(ts: chrono::DateTime<chrono::Utc>) -> String {
    format_hm_in_tz(ts, &chrono::Local)
}

pub fn format_local_md_hm(ts: chrono::DateTime<chrono::Utc>) -> String {
    format_md_hm_in_tz(ts, &chrono::Local)
}

pub fn latest_activity_text(sess: &kura_core::AgentSession) -> Option<&str> {
    sess.logs
        .iter()
        .rev()
        .map(|l| l.message.trim())
        .find(|m| !m.is_empty())
}

pub fn tool_call_count(sess: &kura_core::AgentSession) -> usize {
    sess.logs
        .iter()
        .filter(|l| l.level == kura_core::LogLevel::Tool)
        .count()
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{head}…")
    } else {
        head
    }
}

/// Truncates `s` to fit within `max_width` display columns (wide-character aware).
pub fn fit_display_width(s: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if Span::raw(s).width() <= max_width {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0usize;
    let limit = max_width.saturating_sub(1);
    for ch in s.chars() {
        let mut tmp = [0u8; 4];
        let cw = Span::raw(&*ch.encode_utf8(&mut tmp)).width();
        if w + cw > limit {
            break;
        }
        out.push(ch);
        w += cw;
    }
    out.push('…');
    out
}

/// Formats an issue reference as `KEY (Title…)` when `title` is non-empty and fits,
/// or falls back to `KEY` alone. Useful for single-line toasts, banners, and event streams.
pub fn format_issue_with_title(key: &str, title: Option<&str>, max_title_width: usize) -> String {
    let Some(title) = title.map(str::trim).filter(|t| !t.is_empty()) else {
        return key.to_string();
    };
    if max_title_width < 4 {
        return key.to_string();
    }
    format!("{key} ({})", fit_display_width(title, max_title_width))
}

pub fn phase_color(phase: kura_core::SessionPhase) -> Color {
    match phase {
        kura_core::SessionPhase::Starting => Color::DarkGray,
        kura_core::SessionPhase::Exploring => Color::Blue,
        kura_core::SessionPhase::Implementing => Color::Cyan,
        kura_core::SessionPhase::Testing => Color::Yellow,
        kura_core::SessionPhase::Reviewing => Color::Magenta,
        kura_core::SessionPhase::WrappingUp => Color::Green,
    }
}

/// Renders the 4-stage pipeline stepper: `✓ Explore ── ● Implement ── ○ Test ── ○ Finish`.
pub fn phase_stepper_spans(
    phase: kura_core::SessionPhase,
    status: SessionStatus,
    t: crate::i18n::Text,
) -> Vec<ratatui::text::Span<'static>> {
    use ratatui::style::{Modifier, Style};
    use ratatui::text::Span;

    let steps = t.phase_steps();
    let current = if status == SessionStatus::Completed {
        4
    } else {
        phase.step_index()
    };
    let mut spans = Vec::new();
    for (idx, label) in steps.iter().enumerate() {
        if idx > 0 {
            let link_color = if idx <= current {
                Color::Green
            } else {
                Color::DarkGray
            };
            spans.push(Span::styled(" ── ", Style::default().fg(link_color)));
        }
        if idx < current {
            spans.push(Span::styled(
                format!("✓ {label}"),
                Style::default().fg(Color::Green),
            ));
        } else if idx == current {
            let active_color = match status {
                SessionStatus::WaitingHuman => Color::Yellow,
                SessionStatus::Failed => Color::Red,
                SessionStatus::Paused => Color::Magenta,
                _ => phase_color(phase),
            };
            spans.push(Span::styled(
                format!("● {label}"),
                Style::default()
                    .fg(active_color)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                format!("○ {label}"),
                Style::default().fg(Color::DarkGray),
            ));
        }
    }
    spans
}

/// Renders a compact Unicode block sparkline for recent activity velocity.
pub fn sparkline_str(samples: &[u16]) -> String {
    const BARS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if samples.is_empty() {
        return String::new();
    }
    let max = samples.iter().copied().max().unwrap_or(1).max(1);
    samples
        .iter()
        .map(|&v| {
            let idx = ((u32::from(v) * 7) / u32::from(max)).min(7) as usize;
            BARS[idx]
        })
        .collect()
}

/// Human-readable intent/status summary for a session, avoiding raw tool invocations.
pub fn human_summary_text(sess: &kura_core::AgentSession) -> Option<&str> {
    if let Some(summary) = sess
        .progress
        .current_summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(summary);
    }
    if let Some(active_todo) = sess.progress.active_todo_label() {
        return Some(active_todo);
    }
    sess.logs
        .iter()
        .rev()
        .filter(|l| l.level != kura_core::LogLevel::Tool)
        .map(|l| l.message.trim())
        .find(|m| {
            !m.is_empty()
                && !m.starts_with("Agent session initialized")
                && !m.starts_with("Codex thread started")
                && !m.starts_with("Antigravity session initialized")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone, Utc};

    #[test]
    fn time_format_helpers_convert_utc_to_positive_offset_crossing_midnight() {
        let ts = Utc.with_ymd_and_hms(2026, 11, 23, 18, 3, 27).unwrap();
        let jst = FixedOffset::east_opt(9 * 3600).unwrap();

        assert_eq!(
            format_datetime_in_tz(ts, &jst),
            "2026-11-24 03:03:27 +09:00"
        );
        assert_eq!(format_hms_in_tz(ts, &jst), "03:03:27");
        assert_eq!(format_hm_in_tz(ts, &jst), "03:03");
        assert_eq!(format_md_hm_in_tz(ts, &jst), "11/24 03:03");
    }

    #[test]
    fn time_format_helpers_convert_utc_to_negative_and_zero_offsets() {
        let ts = Utc.with_ymd_and_hms(2026, 11, 24, 0, 3, 27).unwrap();
        let est = FixedOffset::west_opt(5 * 3600).unwrap();
        let utc_offset = FixedOffset::east_opt(0).unwrap();

        assert_eq!(
            format_datetime_in_tz(ts, &est),
            "2026-11-23 19:03:27 -05:00"
        );
        assert_eq!(format_hms_in_tz(ts, &est), "19:03:27");
        assert_eq!(format_hm_in_tz(ts, &est), "19:03");
        assert_eq!(format_md_hm_in_tz(ts, &est), "11/23 19:03");

        assert_eq!(
            format_datetime_in_tz(ts, &utc_offset),
            "2026-11-24 00:03:27 +00:00"
        );
    }
}
