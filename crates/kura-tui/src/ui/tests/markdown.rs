use super::*;
use chrono::Utc;
use kura_core::{
    AgentReview, AttentionId, AttentionRequest, AttentionSeverity, AttentionStatus,
    HeartbeatContext, HeartbeatReport, HeartbeatState, InboxPriority, InboxPriorityLevel,
    InboxTarget, KuraConfig, ReviewFinding, ReviewVerdict, SessionId, SessionRole,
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

fn build_app(snapshot: kura_core::StateSnapshot) -> App {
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
        repos,
        ..Default::default()
    };
    let store = kura_core::InMemoryStore::new(snapshot);
    let engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(NoopRunner)).unwrap();
    App::new(engine)
}

fn wait_for_pending_markdown() {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while std::time::Instant::now() < deadline && crate::ui::has_pending_markdown() {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let _ = crate::ui::take_markdown_dirty();
}

fn buffer_has_rgb_fg_in_rect(terminal: &Terminal<TestBackend>, rect: Rect) -> bool {
    let buf = terminal.backend().buffer();
    for y in rect.y..rect.bottom().min(buf.area.height) {
        for x in rect.x..rect.right().min(buf.area.width) {
            if matches!(buf[(x, y)].fg, Color::Rgb(_, _, _)) {
                return true;
            }
        }
    }
    false
}

#[test]
fn attention_modal_and_inbox_decision_details_render_markdown() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    let issue_id = snapshot.issues[0].id.clone();
    let repo_id = snapshot.issues[0].repo_id.clone();
    let att_id = AttentionId("att-md-1".into());
    snapshot.attentions = vec![AttentionRequest {
        id: att_id.clone(),
        issue_id,
        session_id: SessionId("sess-md-1".into()),
        repo_id,
        role: SessionRole::ParentOrchestrator,
        severity: AttentionSeverity::Decision,
        title: "Storage format decision".into(),
        question: "Choose **storage**: `~/.local/share/kura/memory/` vs `SQLite`?".into(),
        context: "Existing `[heartbeat]` config already uses **TOML**.".into(),
        options: vec![
            "**Option A**: `Markdown` files".into(),
            "**Option B**: `SQLite` database".into(),
        ],
        created_at: Utc::now(),
        status: AttentionStatus::Pending,
    }];
    snapshot.inbox_priorities = vec![InboxPriority {
        target: InboxTarget::Attention(att_id),
        rank: 1,
        level: InboxPriorityLevel::High,
        reason: "Blocks **SIX-71** (`memory` epic)".into(),
        updated_at: Utc::now(),
    }];

    let mut app = build_app(snapshot);
    app.set_view(ViewMode::Inbox);
    let mut terminal = Terminal::new(TestBackend::new(150, 40)).unwrap();

    // 1) Inbox Decision Details (initial fallback + warmed mat pass)
    terminal.draw(|f| render(f, &app)).unwrap();
    wait_for_pending_markdown();
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let inbox_screen = screen_text(&terminal);
    assert!(
        !inbox_screen.contains("**storage**"),
        "bold markers should be rendered in Inbox Decision Details:\n{inbox_screen}"
    );
    assert!(
        !inbox_screen.contains("`~/.local/share/kura/memory/`"),
        "inline code backticks should be rendered in Inbox Decision Details:\n{inbox_screen}"
    );
    assert!(
        !inbox_screen.contains("`[heartbeat]`"),
        "context backticks should be rendered in Inbox Decision Details:\n{inbox_screen}"
    );
    assert!(
        !inbox_screen.contains("**Option A**"),
        "option bold markers should be rendered in Inbox Decision Details:\n{inbox_screen}"
    );
    assert!(
        !inbox_screen.contains("**SIX-71**"),
        "priority reason bold markers should be rendered:\n{inbox_screen}"
    );
    assert!(inbox_screen.contains("storage") && inbox_screen.contains("TOML"));
    assert!(inbox_screen.contains("Option A") && inbox_screen.contains("Option B"));

    // 2) AttentionModal (initial fallback + warmed mat pass)
    app.open_attention_for_selection();
    assert!(matches!(app.modal, Some(ActiveModal::Attention(_))));
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    wait_for_pending_markdown();
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let modal_screen = screen_text(&terminal);
    assert!(
        !modal_screen.contains("**storage**"),
        "bold markers should be rendered in AttentionModal:\n{modal_screen}"
    );
    assert!(
        !modal_screen.contains("`~/.local/share/kura/memory/`"),
        "code backticks should be rendered in AttentionModal:\n{modal_screen}"
    );
    assert!(
        !modal_screen.contains("`[heartbeat]`"),
        "context backticks should be rendered in AttentionModal:\n{modal_screen}"
    );
    assert!(
        !modal_screen.contains("**Option A**"),
        "selected option bold markers should be rendered in AttentionModal:\n{modal_screen}"
    );
    assert!(
        !modal_screen.contains("**Option B**"),
        "unselected option bold markers should be rendered in AttentionModal:\n{modal_screen}"
    );
    assert!(modal_screen.contains("Option A") && modal_screen.contains("Option B"));

    if kura_core::binary_in_path("mat") {
        // Center region inside the AttentionModal should contain mat's RGB-styled cells.
        assert!(
            buffer_has_rgb_fg_in_rect(&terminal, Rect::new(25, 8, 100, 22)),
            "expected mat RGB styling inside AttentionModal:\n{modal_screen}"
        );
    }
}

#[test]
fn inbox_review_details_and_tree_overview_render_markdown() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    // Clear attentions so the InReview issue (CORE-101) is first in Inbox.
    snapshot.attentions.clear();
    let review_issue = snapshot
        .issues
        .iter_mut()
        .find(|i| i.key == "CORE-101")
        .expect("CORE-101 exists");
    let review_id = review_issue.id.clone();
    review_issue.description = "## Goal\nImplement **OIDC** via `auth::oidc`.".into();
    review_issue.agent_review = Some(AgentReview {
        verdict: ReviewVerdict::ChangesRequested,
        round: 1,
        summary: "Found **1 issue** in `token.rs`.".into(),
        findings: vec![ReviewFinding {
            severity: "warning".into(),
            file: Some("src/token.rs".into()),
            message: "Avoid **unwrap()** on `parse_claims()`".into(),
        }],
        reviewed_at: Utc::now(),
        auto_fix_dispatched: false,
        auto_fix_limit_reached: false,
    });
    // Clear worker final_report on CORE-101 so Inbox Review Details falls back to issue.description.
    for s in &mut snapshot.sessions {
        if s.issue_id == review_id {
            s.final_report = None;
        }
    }

    // Add a pending attention with Markdown on CORE-100 for Tree Overview banner test.
    let parent_id = snapshot.issues[0].id.clone();
    let parent_repo = snapshot.issues[0].repo_id.clone();
    snapshot.attentions.push(AttentionRequest {
        id: AttentionId("att-tree-1".into()),
        issue_id: parent_id.clone(),
        session_id: SessionId("sess-tree-1".into()),
        repo_id: parent_repo,
        role: SessionRole::ParentOrchestrator,
        severity: AttentionSeverity::Decision,
        title: "Tree banner markdown".into(),
        question: "Confirm **rollout** for `kura-tui`\n- Enable `mat` rendering".into(),
        context: String::new(),
        options: vec!["Proceed".into()],
        created_at: Utc::now(),
        status: AttentionStatus::Pending,
    });

    let mut app = build_app(snapshot);
    let mut terminal = Terminal::new(TestBackend::new(150, 44)).unwrap();

    // 1) Inbox Review Details for CORE-101 (index 1 because att-tree-1 is index 0)
    app.set_view(ViewMode::Inbox);
    app.inbox_idx = 1;
    terminal.draw(|f| render(f, &app)).unwrap();
    wait_for_pending_markdown();
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let inbox_screen = screen_text(&terminal);
    assert!(
        !inbox_screen.contains("**1 issue**") && !inbox_screen.contains("`token.rs`"),
        "AI review summary should render markdown in Inbox:\n{inbox_screen}"
    );
    assert!(
        !inbox_screen.contains("**unwrap()**") && !inbox_screen.contains("`parse_claims()`"),
        "AI review finding should render markdown in Inbox:\n{inbox_screen}"
    );
    assert!(
        !inbox_screen.contains("## Goal") && !inbox_screen.contains("**OIDC**"),
        "issue description should render markdown in Inbox:\n{inbox_screen}"
    );
    assert!(inbox_screen.contains("1 issue") && inbox_screen.contains("OIDC"));

    // 2) Tree Overview for CORE-100 (pending attention banner)
    app.set_view(ViewMode::Tree);
    app.select_issue_in_tree(&parent_id);
    app.detail_tab = DetailTab::Overview;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    wait_for_pending_markdown();
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let parent_screen = screen_text(&terminal);
    assert!(
        !parent_screen.contains("**rollout**") && !parent_screen.contains("`kura-tui`"),
        "Tree Overview attention banner should render markdown:\n{parent_screen}"
    );
    assert!(parent_screen.contains("rollout") && parent_screen.contains("kura-tui"));

    // 3) Tree Overview for CORE-101 (AI review finding markdown)
    app.select_issue_in_tree(&review_id);
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    wait_for_pending_markdown();
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let review_tree = screen_text(&terminal);
    assert!(
        !review_tree.contains("**unwrap()**") && !review_tree.contains("`parse_claims()`"),
        "Tree Overview AI review finding should render markdown:\n{review_tree}"
    );
    assert!(review_tree.contains("unwrap()") && review_tree.contains("parse_claims()"));
}

#[test]
fn heartbeat_modal_renders_markdown_in_summary_actions_decisions_and_history() {
    let mut snapshot = kura_core::seed::demo_snapshot();
    let now = Utc::now();
    snapshot.heartbeat = HeartbeatContext {
        enabled: true,
        interval_secs: 300,
        state: HeartbeatState::Idle,
        beat_count: 2,
        total_tokens: 4_200,
        last_beat_at: Some(now),
        next_beat_at: Some(now + chrono::Duration::seconds(300)),
        last_summary: Some("All **workers** healthy; inspected `CORE-101`.".into()),
        decisions: vec!["Pin **CORE-101** in `Inbox`".into()],
        recent_reports: vec![HeartbeatReport {
            timestamp: now,
            trigger_reason: "Scheduled".into(),
            summary: "Ranked **2 items** via `kura-core`".into(),
            actions_taken: vec!["Updated **priorities** for `kura-tui`".into()],
            tokens_used: 2_100,
            success: true,
            error: None,
        }],
    };
    let mut app = build_app(snapshot);
    app.open_heartbeat_modal();

    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    wait_for_pending_markdown();
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let screen = screen_text(&terminal);
    assert!(
        !screen.contains("**workers**") && !screen.contains("`CORE-101`"),
        "heartbeat summary should render markdown:\n{screen}"
    );
    assert!(
        !screen.contains("**priorities**") && !screen.contains("`kura-tui`"),
        "heartbeat actions should render markdown:\n{screen}"
    );
    assert!(
        !screen.contains("**CORE-101**") && !screen.contains("`Inbox`"),
        "heartbeat decisions should render markdown:\n{screen}"
    );
    assert!(
        !screen.contains("**2 items**") && !screen.contains("`kura-core`"),
        "heartbeat history summary should render markdown:\n{screen}"
    );
    assert!(screen.contains("workers") && screen.contains("CORE-101"));
    assert!(screen.contains("priorities") && screen.contains("kura-core"));
}
