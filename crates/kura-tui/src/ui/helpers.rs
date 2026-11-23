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
