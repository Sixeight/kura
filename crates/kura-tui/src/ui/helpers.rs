use crate::app::App;
use crate::mouse::MouseTarget;
use kura_core::{IssueStatus, ParentState, SessionStatus};
use ratatui::layout::Rect;
use ratatui::style::Color;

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
