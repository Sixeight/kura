use super::*;
use crate::app::{CompactTimelineTab, TimelineWindow};
use crate::ui::timeline_view::{
    SegmentKind, compute_phase_segments, compute_time_window, render_lane_track,
};
use chrono::{Duration, Utc};
use crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use kura_core::{
    AgentBackend, AgentSession, IssueId, LogEntry, LogLevel, RepoId, SessionId, SessionMilestone,
    SessionPhase, SessionProgress, SessionRole, SessionStatus, TokenUsage,
};

fn tap(app: &mut App, rect: Rect) {
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x,
        row: rect.y,
        modifiers: KeyModifiers::NONE,
    });
}

fn make_session(
    id: &str,
    status: SessionStatus,
    started_at: chrono::DateTime<Utc>,
    updated_at: chrono::DateTime<Utc>,
    progress: SessionProgress,
    logs: Vec<LogEntry>,
) -> AgentSession {
    AgentSession {
        id: SessionId(id.into()),
        issue_id: IssueId("issue-1".into()),
        repo_id: RepoId("repo-1".into()),
        role: SessionRole::SubWorker,
        status,
        backend: AgentBackend::ClaudeCode,
        model: "claude-opus-4-6".into(),
        effort: None,
        external_session_id: None,
        worktree_path: None,
        progress_pct: 50,
        tokens_used: 1_000,
        token_usage: TokenUsage::default(),
        started_at,
        updated_at,
        logs,
        final_report: None,
        progress,
    }
}

fn screen_text_wide_aware(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let area = buf.area;
    (0..area.height)
        .map(|y| {
            let mut row = String::new();
            let mut x = 0u16;
            while x < area.width {
                let sym = buf[(x, y)].symbol();
                row.push_str(sym);
                let step = Span::raw(sym).width().max(1) as u16;
                x = x.saturating_add(step);
            }
            row
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn timeline_view_renders_swimlanes_axis_legend_and_inspector_in_en_and_ja() {
    for lang in [kura_core::Language::En, kura_core::Language::Ja] {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.language = lang;
        app.set_view(ViewMode::Timeline);

        let mut terminal = Terminal::new(TestBackend::new(150, 38)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = screen_text_wide_aware(&terminal);

        // Shared time axis & NOW playhead
        assert!(text.contains("NOW"), "Timeline should render NOW axis marker:\n{text}");
        assert!(text.contains("▼"), "Timeline should render NOW indicator:\n{text}");

        // Parallel agents visible simultaneously at a glance
        assert!(
            text.contains("CORE-103")
                && text.contains("CORE-122")
                && text.contains("CORE-102")
                && text.contains("CORE-101"),
            "Timeline should show active, waiting, and completed agents at once:\n{text}"
        );

        // Visual bar glyphs for active (█), waiting (░), and completed (━ / ✓)
        assert!(text.contains('█'), "Active bar glyph missing:\n{text}");
        assert!(text.contains('░'), "WaitingHuman tail glyph missing:\n{text}");
        assert!(text.contains('━'), "Completed bar glyph missing:\n{text}");

        // Inspector panel (phase stepper + checklist + phase trail)
        match lang {
            kura_core::Language::En => {
                assert!(text.contains("Agent Timeline ("), "EN title missing:\n{text}");
                assert!(text.contains("Phase Trail"), "EN Phase Trail missing:\n{text}");
                assert!(text.contains("Checklist"), "EN Checklist missing:\n{text}");
                assert!(text.contains("Explore") && text.contains("Implement"), "EN stepper missing:\n{text}");
            }
            kura_core::Language::Ja => {
                assert!(
                    text.contains("エージェント・タイムライン ("),
                    "JA title missing:\n{text}"
                );
                assert!(text.contains("フェーズ履歴"), "JA Phase Trail missing:\n{text}");
                assert!(text.contains("チェックリスト"), "JA Checklist missing:\n{text}");
                assert!(text.contains("調査") && text.contains("実装"), "JA stepper missing:\n{text}");
            }
        }
    }
}

#[test]
fn timeline_zoom_and_active_only_filter_work_via_keyboard_and_mouse() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Timeline);
    let total = app.timeline_sessions().len();
    assert!(total >= 5, "demo data should have multiple sessions");

    let mut terminal = Terminal::new(TestBackend::new(150, 38)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    // Keyboard h/l cycles time window on desktop
    assert_eq!(app.timeline_window, TimelineWindow::Auto);
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert_eq!(app.timeline_window, TimelineWindow::Min15);
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert_eq!(app.timeline_window, TimelineWindow::Min30);
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE));
    assert_eq!(app.timeline_window, TimelineWindow::Min15);

    // Clicking the zoom chip cycles window forward
    terminal.draw(|f| render(f, &app)).unwrap();
    let zoom_rect = app
        .hit_map
        .rect_for(MouseTarget::TimelineCycleWindow)
        .expect("zoom chip hitbox should exist");
    tap(&mut app, zoom_rect);
    assert_eq!(app.timeline_window, TimelineWindow::Min30);

    // Clicking the active-only filter chip hides Completed sessions (CORE-101)
    let filter_rect = app
        .hit_map
        .rect_for(MouseTarget::TimelineToggleActive)
        .expect("filter chip hitbox should exist");
    tap(&mut app, filter_rect);
    assert!(app.timeline_active_only);
    let active_only = app.timeline_sessions();
    assert!(active_only.len() < total);
    assert!(
        active_only
            .iter()
            .all(|s| s.status != SessionStatus::Completed && s.status != SessionStatus::Failed)
    );

    // `f a` toggles active-only back off
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE));
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
    assert!(!app.timeline_active_only);
    assert_eq!(app.timeline_sessions().len(), total);

    // Clicking another lane selects it, and clicking the selected lane opens it in Tree
    terminal.draw(|f| render(f, &app)).unwrap();
    let lane1 = app
        .hit_map
        .rect_for(MouseTarget::TimelineLane(1))
        .expect("lane 1 hitbox should exist");
    tap(&mut app, lane1);
    assert_eq!(app.timeline_idx, 1);
    let expected_issue = app.timeline_sessions()[1].issue_id.clone();

    terminal.draw(|f| render(f, &app)).unwrap();
    let lane1_again = app.hit_map.rect_for(MouseTarget::TimelineLane(1)).unwrap();
    tap(&mut app, lane1_again);
    assert_eq!(app.view, ViewMode::Tree);
    assert_eq!(app.selected_issue_id(), Some(expected_issue));
}

#[test]
fn timeline_compact_tap_selected_lane_opens_detail_and_esc_returns() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Timeline);

    let mut terminal = Terminal::new(TestBackend::new(52, 34)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    assert!(app.is_compact());
    assert_eq!(app.compact_timeline_tab, CompactTimelineTab::Lanes);

    let lane0 = app
        .hit_map
        .rect_for(MouseTarget::TimelineLane(0))
        .expect("compact lane 0 hitbox should exist");
    tap(&mut app, lane0);
    assert_eq!(app.compact_timeline_tab, CompactTimelineTab::Detail);

    terminal.draw(|f| render(f, &app)).unwrap();
    let detail_text = screen_text(&terminal);
    assert!(
        detail_text.contains("Phase Trail"),
        "Compact detail tab should render Phase Trail:\n{detail_text}"
    );

    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(app.compact_timeline_tab, CompactTimelineTab::Lanes);
}

#[test]
fn compute_phase_segments_builds_milestones_waiting_tail_and_log_fallback() {
    let now = Utc::now();

    // 1. Multi-phase session in WaitingHuman appends a Waiting tail from updated_at to now
    let progress = SessionProgress {
        phase: SessionPhase::Implementing,
        blocker_note: Some("Need DB approval".into()),
        milestones: vec![
            SessionMilestone {
                timestamp: now - Duration::minutes(10),
                phase: SessionPhase::Exploring,
                label: "Read schema".into(),
            },
            SessionMilestone {
                timestamp: now - Duration::minutes(6),
                phase: SessionPhase::Implementing,
                label: "Edit migration".into(),
            },
        ],
        ..Default::default()
    };
    let waiting_sess = make_session(
        "s-wait",
        SessionStatus::WaitingHuman,
        now - Duration::minutes(12),
        now - Duration::minutes(3),
        progress,
        vec![],
    );
    let segs = compute_phase_segments(&waiting_sess, now);
    assert_eq!(segs.len(), 4);
    assert_eq!(segs[0].kind, SegmentKind::Phase(SessionPhase::Starting));
    assert_eq!(segs[1].kind, SegmentKind::Phase(SessionPhase::Exploring));
    assert_eq!(segs[2].kind, SegmentKind::Phase(SessionPhase::Implementing));
    assert_eq!(segs[3].kind, SegmentKind::Waiting);
    assert_eq!(segs[3].start, now - Duration::minutes(3));
    assert_eq!(segs[3].end, now);

    // 2. Empty milestones fall back to inferring phase transitions from tool logs
    let log_sess = make_session(
        "s-logs",
        SessionStatus::Running,
        now - Duration::minutes(8),
        now - Duration::minutes(1),
        SessionProgress::default(),
        vec![
            LogEntry {
                timestamp: now - Duration::minutes(7),
                level: LogLevel::Tool,
                message: "Read src/lib.rs".into(),
            },
            LogEntry {
                timestamp: now - Duration::minutes(4),
                level: LogLevel::Tool,
                message: "Edit src/lib.rs".into(),
            },
            LogEntry {
                timestamp: now - Duration::minutes(1),
                level: LogLevel::Tool,
                message: "Run cargo test".into(),
            },
        ],
    );
    let log_segs = compute_phase_segments(&log_sess, now);
    let kinds: Vec<SegmentKind> = log_segs.iter().map(|s| s.kind).collect();
    assert_eq!(
        kinds,
        vec![
            SegmentKind::Phase(SessionPhase::Starting),
            SegmentKind::Phase(SessionPhase::Exploring),
            SegmentKind::Phase(SessionPhase::Implementing),
            SegmentKind::Phase(SessionPhase::Testing),
        ]
    );
}

#[test]
fn render_lane_track_handles_offscreen_left_and_auto_window() {
    let now = Utc::now();
    let long_sess = make_session(
        "s-long",
        SessionStatus::Running,
        now - Duration::minutes(45),
        now,
        SessionProgress {
            phase: SessionPhase::Implementing,
            milestones: vec![SessionMilestone {
                timestamp: now - Duration::minutes(45),
                phase: SessionPhase::Implementing,
                label: "Implementing".into(),
            }],
            ..Default::default()
        },
        vec![],
    );
    let segs = compute_phase_segments(&long_sess, now);

    // Narrow 15m window -> session started before window_start, so col 0 shows `◀` and end shows `▸`
    let (w_start, w_end) = compute_time_window(&[&long_sess], TimelineWindow::Min15, now);
    let spans = render_lane_track(&long_sess, &segs, w_start, w_end, 30, &[15], false);
    let rendered: String = spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(rendered.chars().count(), 30);
    assert!(rendered.starts_with('◀'), "rendered: {rendered}");
    assert!(rendered.ends_with('▸'), "rendered: {rendered}");

    // Auto window expands cleanly past the 45m session start
    let (auto_start, auto_end) = compute_time_window(&[&long_sess], TimelineWindow::Auto, now);
    assert!(auto_start < long_sess.started_at);
    assert_eq!(auto_end, now);
}
