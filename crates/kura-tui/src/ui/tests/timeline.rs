use super::*;
use crate::app::{CompactTimelineTab, TimelineSortMode};
use crate::ui::timeline_view::{
    SegmentKind, compute_phase_segments, render_progress_track, stage_nodes,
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
    progress_pct: u8,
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
        progress_pct,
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
fn timeline_view_renders_progress_pipeline_and_inspector_in_en_and_ja() {
    for lang in [kura_core::Language::En, kura_core::Language::Ja] {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.language = lang;
        app.set_view(ViewMode::Timeline);

        let mut terminal = Terminal::new(TestBackend::new(150, 38)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = screen_text_wide_aware(&terminal);

        // Parallel agents visible simultaneously at a glance
        assert!(
            text.contains("CORE-103")
                && text.contains("CORE-122")
                && text.contains("CORE-102")
                && text.contains("CORE-101"),
            "Timeline should show active, waiting, and completed agents at once:\n{text}"
        );

        // Visual progress pipeline glyphs: active (━/▸), waiting (╌/!), completed (━/✓), remaining (○/─)
        assert!(text.contains('━'), "Progress bar glyph missing:\n{text}");
        assert!(text.contains('▸'), "Active head glyph missing:\n{text}");
        assert!(text.contains('╌'), "Waiting dashed bar glyph missing:\n{text}");
        assert!(text.contains('○'), "Remaining stage node missing:\n{text}");
        assert!(
            !text.contains('█') && !text.contains('▓'),
            "Minimal timeline track should not render heavy solid block bars:\n{text}"
        );

        // Stage headers & Inspector panel (no wall-clock NOW axis)
        assert!(!text.contains("NOW"), "Progress timeline should not render clock NOW axis:\n{text}");
        match lang {
            kura_core::Language::En => {
                assert!(
                    text.contains("Agent Progress Timeline ("),
                    "EN title missing:\n{text}"
                );
                assert!(
                    text.contains("Progress Timeline"),
                    "EN vertical Progress Timeline missing:\n{text}"
                );
                assert!(text.contains("Checklist"), "EN Checklist missing:\n{text}");
                assert!(
                    text.contains("Explore")
                        && text.contains("Implement")
                        && text.contains("Verify")
                        && text.contains("Finish"),
                    "EN 4-stage pipeline header missing:\n{text}"
                );
            }
            kura_core::Language::Ja => {
                assert!(
                    text.contains("エージェント進捗タイムライン ("),
                    "JA title missing:\n{text}"
                );
                assert!(
                    text.contains("進捗タイムライン"),
                    "JA vertical Progress Timeline missing:\n{text}"
                );
                assert!(text.contains("チェックリスト"), "JA Checklist missing:\n{text}");
                assert!(
                    text.contains("調査")
                        && text.contains("実装")
                        && text.contains("検査")
                        && text.contains("完了"),
                    "JA 4-stage pipeline header missing:\n{text}"
                );
            }
        }
    }
}

#[test]
fn timeline_sort_and_active_only_filter_work_via_keyboard_and_mouse() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Timeline);
    let total = app.timeline_sessions().len();
    assert!(total >= 5, "demo data should have multiple sessions");

    let mut terminal = Terminal::new(TestBackend::new(150, 38)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    // Keyboard h/l cycles sort order on desktop: Status -> Progress -> Recent
    assert_eq!(app.timeline_sort, TimelineSortMode::Status);
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert_eq!(app.timeline_sort, TimelineSortMode::Progress);
    // In Progress sort, Completed 100% session (CORE-101) comes first
    let first_by_progress = app.timeline_sessions()[0];
    assert_eq!(first_by_progress.progress_pct, 100);

    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert_eq!(app.timeline_sort, TimelineSortMode::Recent);
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('h'), KeyModifiers::NONE));
    assert_eq!(app.timeline_sort, TimelineSortMode::Progress);

    // Clicking the sort chip cycles forward
    terminal.draw(|f| render(f, &app)).unwrap();
    let sort_rect = app
        .hit_map
        .rect_for(MouseTarget::TimelineCycleSort)
        .expect("sort chip hitbox should exist");
    tap(&mut app, sort_rect);
    assert_eq!(app.timeline_sort, TimelineSortMode::Recent);

    // Clicking the active-only filter chip hides Completed sessions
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
    let detail_text = screen_text_wide_aware(&terminal);
    assert!(
        detail_text.contains("Progress Timeline"),
        "Compact detail tab should render Progress Timeline:\n{detail_text}"
    );

    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(app.compact_timeline_tab, CompactTimelineTab::Lanes);
}

#[test]
fn compute_phase_segments_builds_milestones_waiting_tail_and_log_fallback() {
    let now = Utc::now();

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
        55,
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

    // Empty milestones fall back to inferring phase transitions from tool logs
    let log_sess = make_session(
        "s-logs",
        SessionStatus::Running,
        70,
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
fn render_progress_track_aligns_stage_nodes_for_running_waiting_and_completed() {
    let now = Utc::now();
    let track_w = 41;
    let nodes = stage_nodes(track_w);
    assert_eq!(nodes, [0, 10, 20, 30, 40]);

    // Running in Verify (stage 2, 68%) -> stages 0 & 1 done (✓), stage 2 active (●..▸), stage 3 pending (○)
    let running = make_session(
        "s-run",
        SessionStatus::Running,
        68,
        now - Duration::minutes(10),
        now,
        SessionProgress {
            phase: SessionPhase::Testing,
            ..Default::default()
        },
        vec![],
    );
    let run_chars: Vec<char> = render_progress_track(&running, track_w, false)
        .iter()
        .flat_map(|s| s.content.chars())
        .collect();
    assert_eq!(run_chars.len(), track_w);
    assert_eq!(run_chars[nodes[0]], '✓');
    assert_eq!(run_chars[nodes[1]], '✓');
    assert_eq!(run_chars[nodes[2]], '●');
    assert_eq!(run_chars[nodes[3]], '○');
    assert_eq!(run_chars[nodes[4]], '○');
    assert!(run_chars[nodes[2]..nodes[3]].contains(&'▸'));

    // WaitingHuman in Implementing (stage 1, 55%) -> stage 0 done (✓), stage 1 blocked (!..╌..!), stages 2-3 pending (○)
    let waiting = make_session(
        "s-wait",
        SessionStatus::WaitingHuman,
        55,
        now - Duration::minutes(10),
        now - Duration::minutes(2),
        SessionProgress {
            phase: SessionPhase::Implementing,
            ..Default::default()
        },
        vec![],
    );
    let wait_chars: Vec<char> = render_progress_track(&waiting, track_w, false)
        .iter()
        .flat_map(|s| s.content.chars())
        .collect();
    assert_eq!(wait_chars[nodes[0]], '✓');
    assert_eq!(wait_chars[nodes[1]], '!');
    assert_eq!(wait_chars[nodes[2]], '○');
    assert!(wait_chars[nodes[1]..nodes[2]].contains(&'╌'));

    // Completed -> every milestone node is ✓ connected by ━
    let completed = make_session(
        "s-done",
        SessionStatus::Completed,
        100,
        now - Duration::minutes(15),
        now - Duration::minutes(5),
        SessionProgress {
            phase: SessionPhase::WrappingUp,
            ..Default::default()
        },
        vec![],
    );
    let done_chars: Vec<char> = render_progress_track(&completed, track_w, false)
        .iter()
        .flat_map(|s| s.content.chars())
        .collect();
    for &n in &nodes {
        assert_eq!(done_chars[n], '✓');
    }
    assert!(done_chars.contains(&'━'));
}

#[test]
fn view_order_places_timeline_fourth_usage_fifth_and_settings_last() {
    let mut app = App::new(KuraEngine::with_demo_data());

    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('4'), KeyModifiers::NONE));
    assert_eq!(app.view, ViewMode::Timeline);
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('5'), KeyModifiers::NONE));
    assert_eq!(app.view, ViewMode::Usage);
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('6'), KeyModifiers::NONE));
    assert_eq!(app.view, ViewMode::Settings);

    app.set_view(ViewMode::Board);
    app.cycle_view();
    assert_eq!(app.view, ViewMode::Timeline);
    app.cycle_view();
    assert_eq!(app.view, ViewMode::Usage);
    app.cycle_view();
    assert_eq!(app.view, ViewMode::Settings);
    app.cycle_view();
    assert_eq!(app.view, ViewMode::Tree);
    app.cycle_view_prev();
    assert_eq!(app.view, ViewMode::Settings);
    app.cycle_view_prev();
    assert_eq!(app.view, ViewMode::Usage);
    app.cycle_view_prev();
    assert_eq!(app.view, ViewMode::Timeline);

    let mut terminal = Terminal::new(TestBackend::new(180, 38)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let header = buffer_rows(&terminal)
        .into_iter()
        .find(|row| row.contains("kura"))
        .expect("header row exists");
    let tl_pos = header.find("4 Timeline").expect("4 Timeline in header");
    let use_pos = header.find("5 Usage").expect("5 Usage in header");
    let cfg_pos = header.find("6 Settings").expect("6 Settings in header");
    assert!(tl_pos < use_pos && use_pos < cfg_pos, "header: {header}");
}
