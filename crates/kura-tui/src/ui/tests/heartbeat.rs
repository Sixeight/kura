use super::*;
use crate::app::InboxItem;
use chrono::Utc;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kura_core::{
    AttentionId, AttentionRequest, AttentionSeverity, AttentionStatus, HeartbeatContext,
    HeartbeatReport, HeartbeatState, InboxPriority, InboxPriorityLevel, InboxTarget, IssueId,
    KuraConfig, RepoId, SessionId, SessionRole,
};

struct NoopRunner;

impl kura_core::AgentRunner for NoopRunner {
    fn launch(&self, spec: &kura_core::AgentLaunchSpec) -> anyhow::Result<kura_core::RunnerHandle> {
        Ok(kura_core::RunnerHandle {
            session_id: spec.session_id.clone(),
            external_session_id: None,
            pid: None,
        })
    }

    fn stop(&self, _session_id: &SessionId) -> anyhow::Result<()> {
        Ok(())
    }

    fn drain_events(&self) -> Vec<kura_core::RunnerEvent> {
        Vec::new()
    }
}

fn build_live_app_from_snapshot(snapshot: kura_core::StateSnapshot) -> App {
    let repos = snapshot
        .repos
        .iter()
        .map(|r| kura_core::config::RepoConfig {
            id: r.id.0.clone(),
            name: r.name.clone(),
            path: r.local_path.clone(),
            default_branch: r.default_branch.clone(),
            linear_workspace: None,
            linear_team: r.linear_team.clone(),
            linear_label: None,
            review_mode: None,
            ..Default::default()
        })
        .collect();
    let cfg = KuraConfig {
        linear: kura_core::config::LinearConfig {
            api_key: None,
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            label: None,
            assignee: vec![],
            sync_interval_secs: 0,
            workspaces: Default::default(),
            ..Default::default()
        },
        heartbeat: kura_core::HeartbeatConfig {
            enabled: snapshot.heartbeat.enabled,
            interval_secs: snapshot.heartbeat.interval_secs,
            ..Default::default()
        },
        repos,
        ..Default::default()
    };
    let store = kura_core::InMemoryStore::new(snapshot);
    let engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(NoopRunner)).unwrap();
    App::new(engine)
}

#[test]
fn inbox_sorts_by_supervisor_priority_rank_and_renders_badge_and_reason() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    let now = Utc::now();
    // Demo data has 2 pending attentions + 1 pending review (CORE-101).
    let pending_att_ids: Vec<AttentionId> = snapshot
        .pending_attentions(None)
        .into_iter()
        .map(|a| a.id.clone())
        .collect();
    assert_eq!(pending_att_ids.len(), 2);
    let review_id = snapshot
        .issues
        .iter()
        .find(|i| i.key == "CORE-101")
        .unwrap()
        .id
        .clone();

    // Rank review #1 (Critical) and second attention #2 (High); leave first attention unranked.
    snapshot.inbox_priorities = vec![
        InboxPriority {
            target: InboxTarget::Review(review_id.clone()),
            rank: 1,
            level: InboxPriorityLevel::Critical,
            reason: "Blocks release train — review first".into(),
            updated_at: now,
        },
        InboxPriority {
            target: InboxTarget::Attention(pending_att_ids[1].clone()),
            rank: 2,
            level: InboxPriorityLevel::High,
            reason: "Worker waiting on API decision".into(),
            updated_at: now,
        },
    ];

    let mut app = build_live_app_from_snapshot(snapshot);
    app.set_view(ViewMode::Inbox);

    let items = app.inbox_items();
    assert_eq!(
        items,
        vec![
            InboxItem::Review(review_id),
            InboxItem::Attention(pending_att_ids[1].clone()),
            InboxItem::Attention(pending_att_ids[0].clone()),
        ]
    );

    let mut terminal = Terminal::new(TestBackend::new(160, 44)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text(&terminal);
    assert!(
        screen.contains("[#1 CRITICAL]"),
        "expected critical priority badge on card/details:\n{screen}"
    );
    assert!(
        screen.contains("Blocks release train"),
        "expected priority reason for ranked review:\n{screen}"
    );
    assert!(
        screen.contains("[#2 HIGH]"),
        "expected high priority badge on ranked attention card:\n{screen}"
    );
    assert!(
        screen.contains("Worker waiting on API decision"),
        "expected priority reason on ranked attention card:\n{screen}"
    );

    // Selecting the ranked attention shows its priority reason in Decision Details too.
    app.inbox_idx = 1;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let att_screen = screen_text(&terminal);
    assert!(
        att_screen.contains("Supervisor Priority"),
        "expected Supervisor Priority heading in Decision Details:\n{att_screen}"
    );
    assert!(
        att_screen.contains("Worker waiting on API decision"),
        "expected priority reason in Decision Details:\n{att_screen}"
    );
}

#[test]
fn supervisor_global_attention_renders_as_supervisor_and_can_be_resolved() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    snapshot.attentions.clear();
    snapshot.attentions.push(AttentionRequest {
        id: AttentionId("att-sup-1".into()),
        issue_id: IssueId(String::new()),
        session_id: SessionId("sup-sess-1".into()),
        repo_id: RepoId("__global__".into()),
        role: SessionRole::Supervisor,
        severity: AttentionSeverity::Decision,
        title: "Cross-repo queue rebalance".into(),
        question: "Prioritize repo-a over repo-b?".into(),
        context: "Both repositories have queued workers.".into(),
        options: vec!["Yes, prioritize repo-a".into(), "Keep current order".into()],
        created_at: Utc::now(),
        status: AttentionStatus::Pending,
    });

    let mut app = build_live_app_from_snapshot(snapshot);
    app.set_view(ViewMode::Inbox);

    let mut terminal = Terminal::new(TestBackend::new(150, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text(&terminal);
    assert!(
        screen.contains("SUPERVISOR"),
        "expected SUPERVISOR label for global supervisor attention:\n{screen}"
    );
    assert!(
        screen.contains("Cross-repo queue rebalance"),
        "expected supervisor attention title:\n{screen}"
    );

    // Open AttentionModal and confirm it renders SUPERVISOR and resolves cleanly.
    app.open_attention_for_selection();
    assert!(matches!(app.modal, Some(ActiveModal::Attention(_))));
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let modal_screen = screen_text(&terminal);
    assert!(
        modal_screen.contains("SUPERVISOR"),
        "expected SUPERVISOR label inside AttentionModal:\n{modal_screen}"
    );

    app.handle_modal_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.modal.is_none());
    assert!(app.state().pending_attentions(None).is_empty());
}

#[test]
fn header_shows_heartbeat_indicator_only_when_running_or_error() {
    // Idle/OFF states stay silent in the minimal exception-first header.
    for enabled in [false, true] {
        let mut snapshot = kura_core::seed::demo_snapshot();
        snapshot.heartbeat.enabled = enabled;
        snapshot.heartbeat.state = HeartbeatState::Idle;
        let app = build_live_app_from_snapshot(snapshot);

        let mut terminal = Terminal::new(TestBackend::new(150, 36)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let header = &buffer_rows(&terminal)[1];
        assert!(
            !header.contains("HB:"),
            "idle heartbeat (enabled={enabled}) should stay hidden from header, got: {header}"
        );
    }

    // Error state surfaces `HB: ERR`.
    {
        let mut snapshot = kura_core::seed::demo_snapshot();
        snapshot.heartbeat.enabled = true;
        snapshot.heartbeat.state = HeartbeatState::Error;
        let app = build_live_app_from_snapshot(snapshot);

        let mut terminal = Terminal::new(TestBackend::new(150, 36)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let header = &buffer_rows(&terminal)[1];
        assert!(
            header.contains("HB: ERR"),
            "expected `HB: ERR` in header on error, got: {header}"
        );
    }

    // Triggering a live heartbeat transitions state to Running and renders `HB: RUN`.
    let mut snapshot = kura_core::seed::demo_snapshot();
    snapshot.heartbeat.enabled = true;
    let mut app = build_live_app_from_snapshot(snapshot);
    app.trigger_heartbeat();
    assert_eq!(app.state().heartbeat.state, HeartbeatState::Running);

    let mut terminal = Terminal::new(TestBackend::new(150, 36)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let header = &buffer_rows(&terminal)[1];
    assert!(
        header.contains("HB: RUN"),
        "expected `HB: RUN` in header while running, got: {header}"
    );
}

#[test]
fn heartbeat_modal_renders_telemetry_summary_notes_and_history() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    let now = Utc::now();
    snapshot.heartbeat = HeartbeatContext {
        enabled: true,
        interval_secs: 300,
        state: HeartbeatState::Idle,
        beat_count: 4,
        total_tokens: 12_500,
        last_beat_at: Some(now),
        next_beat_at: Some(now + chrono::Duration::seconds(300)),
        last_summary: Some("All workers healthy; ranked 2 Inbox items.".into()),
        decisions: vec!["Keep CORE-101 at top of review queue".into()],
        recent_reports: vec![HeartbeatReport {
            timestamp: now,
            trigger_reason: "Scheduled heartbeat".into(),
            summary: "All workers healthy; ranked 2 Inbox items.".into(),
            actions_taken: vec!["Reordered Inbox priorities".into()],
            tokens_used: 3_200,
            success: true,
            error: None,
        }],
    };

    let mut app = build_live_app_from_snapshot(snapshot);
    app.open_heartbeat_modal();
    assert!(matches!(app.modal, Some(ActiveModal::Heartbeat(_))));

    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text(&terminal);
    let expected_last_beat = crate::ui::format_local_datetime(now);
    let expected_next_beat = crate::ui::format_local_datetime(now + chrono::Duration::seconds(300));
    let expected_report_time = crate::ui::format_local_hms(now);
    assert!(screen.contains("Supervisor Heartbeat"), "{screen}");
    assert!(screen.contains("300s"), "{screen}");
    assert!(screen.contains(&expected_last_beat), "{screen}");
    assert!(screen.contains(&expected_next_beat), "{screen}");
    assert!(screen.contains(&expected_report_time), "{screen}");
    assert!(!screen.contains("UTC"), "{screen}");
    assert!(screen.contains("All workers healthy"), "{screen}");
    assert!(screen.contains("Reordered Inbox priorities"), "{screen}");
    assert!(
        screen.contains("Keep CORE-101 at top of review queue"),
        "{screen}"
    );
    assert!(screen.contains("Scheduled heartbeat"), "{screen}");
}
