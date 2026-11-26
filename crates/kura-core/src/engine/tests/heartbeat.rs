use super::*;
use crate::config::HeartbeatConfig;
use std::sync::{Arc, Mutex};

struct NoopRunner;

impl AgentRunner for NoopRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
        Ok(crate::runner::RunnerHandle {
            session_id: spec.session_id.clone(),
            external_session_id: None,
            pid: None,
        })
    }
    fn stop(&self, _session_id: &SessionId) -> Result<()> {
        Ok(())
    }
    fn drain_events(&self) -> Vec<RunnerEvent> {
        vec![]
    }
}

type LaunchedSpecs = Arc<Mutex<Vec<AgentLaunchSpec>>>;
type QueuedEvents = Arc<Mutex<Vec<RunnerEvent>>>;

#[derive(Default)]
struct RecordingRunner {
    launched: LaunchedSpecs,
    events: QueuedEvents,
}

impl RecordingRunner {
    fn new() -> (Self, LaunchedSpecs, QueuedEvents) {
        let launched = Arc::new(Mutex::new(Vec::new()));
        let events = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                launched: Arc::clone(&launched),
                events: Arc::clone(&events),
            },
            launched,
            events,
        )
    }
}

impl AgentRunner for RecordingRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
        self.launched.lock().unwrap().push(spec.clone());
        Ok(crate::runner::RunnerHandle {
            session_id: spec.session_id.clone(),
            external_session_id: None,
            pid: None,
        })
    }
    fn stop(&self, _session_id: &SessionId) -> Result<()> {
        Ok(())
    }
    fn drain_events(&self) -> Vec<RunnerEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

fn make_session(sid: &str, iid: &str, status: SessionStatus) -> AgentSession {
    let now = Utc::now();
    AgentSession {
        id: SessionId(sid.into()),
        issue_id: IssueId(iid.into()),
        repo_id: RepoId("r1".into()),
        role: SessionRole::SubWorker,
        status,
        backend: AgentBackend::ClaudeCode,
        model: "opus".into(),
        effort: None,
        external_session_id: None,
        worktree_path: None,
        progress_pct: 0,
        tokens_used: 0,
        token_usage: TokenUsage::default(),
        started_at: now,
        updated_at: now,
        logs: vec![],
        final_report: None,
        progress: SessionProgress::default(),
    }
}

#[test]
fn startup_recovers_running_heartbeat_to_idle_and_syncs_config() {
    let mut store = SqliteStore::open_in_memory().unwrap();
    let initial = StateSnapshot {
        heartbeat: HeartbeatContext {
            enabled: false,
            interval_secs: 300,
            state: HeartbeatState::Running,
            beat_count: 3,
            total_tokens: 1200,
            ..Default::default()
        },
        ..Default::default()
    };
    store.save(&initial).unwrap();

    let cfg = KuraConfig {
        heartbeat: HeartbeatConfig {
            enabled: true,
            interval_secs: 120,
            ..Default::default()
        },
        ..Default::default()
    };

    let engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(NoopRunner)).unwrap();
    assert_eq!(engine.state().heartbeat.state, HeartbeatState::Idle);
    assert!(engine.state().heartbeat.enabled);
    assert_eq!(engine.state().heartbeat.interval_secs, 120);
    assert_eq!(engine.state().heartbeat.beat_count, 3);
}

#[test]
fn heartbeat_commands_and_demo_tick_update_reports_and_priorities() {
    let mut engine = KuraEngine::with_demo_data();
    assert!(!engine.state().heartbeat.enabled);
    assert_eq!(engine.state().heartbeat.beat_count, 0);

    engine
        .dispatch(Command::SetHeartbeatEnabled { enabled: true })
        .unwrap();
    assert!(engine.state().heartbeat.enabled);

    engine.dispatch(Command::TriggerHeartbeat).unwrap();
    assert_eq!(engine.state().heartbeat.beat_count, 1);
    assert!(!engine.state().heartbeat.recent_reports.is_empty());
    assert!(!engine.state().inbox_priorities.is_empty());

    // Demo periodic heartbeat fires on tick 40
    for _ in 0..40 {
        engine.dispatch(Command::Tick).unwrap();
    }
    assert!(engine.state().heartbeat.beat_count >= 2);

    engine
        .dispatch(Command::SetHeartbeatEnabled { enabled: false })
        .unwrap();
    assert!(!engine.state().heartbeat.enabled);
    assert_eq!(engine.state().heartbeat.next_beat_at, None);

    let err = engine.handle_supervisor_mcp_call("unknown_tool", serde_json::json!({}));
    assert!(err.is_err());
}

#[test]
fn reorder_worker_queue_updates_queued_session_order() {
    let mut store = SqliteStore::open_in_memory().unwrap();
    let initial = StateSnapshot {
        sessions: vec![
            make_session("sess-run", "iss-run", SessionStatus::Running),
            make_session("sess-1", "iss-1", SessionStatus::Queued),
            make_session("sess-2", "iss-2", SessionStatus::Queued),
            make_session("sess-3", "iss-3", SessionStatus::Queued),
        ],
        ..Default::default()
    };
    store.save(&initial).unwrap();

    let mut engine = KuraEngine::live_with_backends(
        KuraConfig::default(),
        Box::new(store),
        Box::new(NoopRunner),
    )
    .unwrap();

    engine
        .dispatch(Command::ReorderWorkerQueue {
            issue_ids: vec![IssueId("iss-3".into()), IssueId("iss-1".into())],
        })
        .unwrap();

    let queued_order: Vec<&str> = engine
        .state()
        .sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Queued)
        .map(|s| s.issue_id.0.as_str())
        .collect();
    assert_eq!(queued_order, vec!["iss-3", "iss-1", "iss-2"]);
}

#[test]
fn reorder_worker_queue_changes_which_queued_worker_starts_next() {
    let fx = worker_queue_fixture("heartbeat-queue-order");
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&fx.initial).unwrap();
    let (mut engine, launched) = queue_test_engine(&fx, Box::new(store));

    // Dispatch ENG-11 (runs), then ENG-12 and ENG-13 (queued)
    engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_dispatch_worker",
            serde_json::json!({ "issue_key": "ENG-11" }),
        )
        .unwrap();
    engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_dispatch_worker",
            serde_json::json!({ "issue_key": "ENG-12" }),
        )
        .unwrap();
    engine
        .handle_mcp_call(
            &IssueId("p-1".into()),
            "kura_dispatch_worker",
            serde_json::json!({ "issue_key": "ENG-13" }),
        )
        .unwrap();
    assert_eq!(launched_keys(&launched), vec!["s-1"]);

    // Promote ENG-13 ahead of ENG-12 via Command::ReorderWorkerQueue
    engine
        .dispatch(Command::ReorderWorkerQueue {
            issue_ids: vec![IssueId("s-3".into())],
        })
        .unwrap();

    // Free slot by pausing ENG-11 and ticking
    let run_sid = engine
        .state()
        .latest_worker_session_for_issue(&IssueId("s-1".into()))
        .unwrap()
        .id
        .clone();
    engine
        .dispatch(Command::TogglePauseSession {
            session_id: run_sid,
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(launched_keys(&launched), vec!["s-1", "s-3"]);
    assert_eq!(worker_status(&engine, "s-3"), Some(SessionStatus::Running));
    assert_eq!(worker_status(&engine, "s-2"), Some(SessionStatus::Queued));
}

#[test]
fn periodic_heartbeat_respects_skip_when_idle_and_prevents_concurrent_runs() {
    let past = Utc::now() - chrono::Duration::seconds(600);
    let mut store = SqliteStore::open_in_memory().unwrap();
    let initial = StateSnapshot {
        heartbeat: HeartbeatContext {
            enabled: true,
            interval_secs: 300,
            state: HeartbeatState::Idle,
            last_beat_at: Some(past),
            ..Default::default()
        },
        ..Default::default()
    };
    store.save(&initial).unwrap();

    let cfg = KuraConfig {
        heartbeat: HeartbeatConfig {
            enabled: true,
            interval_secs: 300,
            skip_when_idle: true,
            model: Some("haiku".into()),
            effort: Some("low".into()),
            ..Default::default()
        },
        ..Default::default()
    };

    let (runner, launched, _) = RecordingRunner::new();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    // System is idle -> periodic tick skips launching Supervisor
    engine.dispatch(Command::Tick).unwrap();
    assert!(launched.lock().unwrap().is_empty());
    assert_eq!(engine.state().heartbeat.state, HeartbeatState::Idle);
    assert!(engine.state().heartbeat.next_beat_at.is_some());

    // Manual trigger always runs even when idle
    engine.dispatch(Command::TriggerHeartbeat).unwrap();
    assert_eq!(launched.lock().unwrap().len(), 1);
    assert_eq!(engine.state().heartbeat.state, HeartbeatState::Running);

    let spec = launched.lock().unwrap()[0].clone();
    assert_eq!(spec.role, SessionRole::Supervisor);
    assert!(spec.one_shot);
    assert_eq!(spec.model, "haiku");
    assert_eq!(spec.effort.as_deref(), Some("low"));
    assert_eq!(spec.builtin_tools.as_deref(), Some("Read,Grep,Glob"));
    assert!(spec.allowed_tools.iter().any(|t| t == "mcp__kura__*"));
    assert_eq!(spec.json_schema.as_deref(), Some(HEARTBEAT_DECISION_SCHEMA));
    let mcp_val: serde_json::Value =
        serde_json::from_str(spec.mcp_config_json.as_deref().unwrap()).unwrap();
    assert_eq!(mcp_val["mcpServers"]["kura"]["args"][0], "mcp");
    assert_eq!(mcp_val["mcpServers"]["kura"]["args"][1], "--supervisor");

    // Concurrent manual trigger and tick must not launch a second run
    assert!(engine.dispatch(Command::TriggerHeartbeat).is_err());
    engine.dispatch(Command::Tick).unwrap();
    assert_eq!(launched.lock().unwrap().len(), 1);
}

#[test]
fn periodic_heartbeat_fires_when_active_work_exists_and_uses_parent_model_fallback() {
    let past = Utc::now() - chrono::Duration::seconds(600);
    let mut store = SqliteStore::open_in_memory().unwrap();
    let initial = StateSnapshot {
        issues: vec![linear_test_issue("p-1", IssueStatus::InProgress)],
        heartbeat: HeartbeatContext {
            enabled: true,
            interval_secs: 60,
            state: HeartbeatState::Idle,
            last_beat_at: Some(past),
            ..Default::default()
        },
        ..Default::default()
    };
    store.save(&initial).unwrap();

    let cfg = KuraConfig {
        heartbeat: HeartbeatConfig {
            enabled: true,
            interval_secs: 60,
            skip_when_idle: true,
            model: None,
            effort: None,
            ..Default::default()
        },
        ..Default::default()
    };
    let expected_model = cfg.agent_settings().parent_model;
    let expected_effort = cfg.agent_settings().parent_effort;

    let (runner, launched, _) = RecordingRunner::new();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();

    engine.dispatch(Command::Tick).unwrap();
    assert_eq!(launched.lock().unwrap().len(), 1);
    let spec = &launched.lock().unwrap()[0];
    assert_eq!(spec.role, SessionRole::Supervisor);
    assert_eq!(spec.model, expected_model);
    assert_eq!(spec.effort, expected_effort);
}

#[test]
fn heartbeat_finished_applies_structured_output_priorities_attention_notes_and_fallbacks() {
    let now = Utc::now();
    let mut store = SqliteStore::open_in_memory().unwrap();
    let parent = linear_test_issue("p-1", IssueStatus::InProgress);
    let review_issue = Issue {
        id: IssueId("rev-1".into()),
        key: "ENG-20".into(),
        title: "Review target".into(),
        description: String::new(),
        repo_id: RepoId("repo-1".into()),
        kind: IssueKind::Sub {
            parent_id: IssueId("p-1".into()),
        },
        status: IssueStatus::InReview,
        linear_url: String::new(),
        branch_name: Some("kura/eng-20".into()),
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    };
    let att_pending = AttentionRequest {
        id: AttentionId("att-live".into()),
        issue_id: IssueId("p-1".into()),
        session_id: SessionId("sess-p".into()),
        repo_id: RepoId("repo-1".into()),
        role: SessionRole::ParentOrchestrator,
        severity: AttentionSeverity::Blocker,
        title: "Need DB choice".into(),
        question: "Which DB?".into(),
        context: "ctx".into(),
        options: vec!["Postgres".into()],
        created_at: now,
        status: AttentionStatus::Pending,
    };
    let initial = StateSnapshot {
        issues: vec![parent, review_issue],
        attentions: vec![att_pending],
        sessions: vec![
            make_session("w-run", "iss-run", SessionStatus::Running),
            make_session("w-q1", "iss-q1", SessionStatus::Queued),
            make_session("w-q2", "iss-q2", SessionStatus::Queued),
        ],
        ..Default::default()
    };
    store.save(&initial).unwrap();

    let cfg = KuraConfig {
        max_concurrent_workers: Some(1),
        heartbeat: HeartbeatConfig {
            enabled: false,
            interval_secs: 300,
            ..Default::default()
        },
        ..Default::default()
    };

    let (runner, launched, events) = RecordingRunner::new();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
    // Startup recovers previously Running sessions to Paused; mark the slot holder Running.
    engine
        .state
        .sessions
        .iter_mut()
        .find(|s| s.id == SessionId("w-run".into()))
        .unwrap()
        .status = SessionStatus::Running;

    engine.dispatch(Command::TriggerHeartbeat).unwrap();
    let sup_sid = launched.lock().unwrap()[0].session_id.clone();

    events.lock().unwrap().push(RunnerEvent::Tokens {
        session_id: sup_sid.clone(),
        tokens_used: 420,
        usage: TokenUsage {
            input_tokens: 300,
            output_tokens: 120,
            ..Default::default()
        },
    });
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: sup_sid,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "全体正常。att-live が最優先です。",
            "notes_to_record": ["ENG-20 のレビュー待ちを継続監視", "ENG-20 のレビュー待ちを継続監視"],
            "inbox_priorities": [
                {
                    "target_type": "attention",
                    "target_id": "att-live",
                    "level": "critical",
                    "reason": "ブロッカーのため最優先"
                },
                {
                    "target_type": "review",
                    "target_id": "ENG-20",
                    "level": "high",
                    "reason": "マージ準備完了"
                },
                {
                    "target_type": "attention",
                    "target_id": "att-nonexistent",
                    "level": "low",
                    "reason": "存在しないため除外されるべき"
                },
                {
                    "target_type": "review",
                    "target_id": "NO-SUCH-ISSUE",
                    "level": "medium",
                    "reason": "存在しないため除外されるべき"
                }
            ],
            "actions_taken": ["全リポジトリの稼働状況を確認"],
            "wake_parents": ["P-1"],
            "pause_workers": [],
            "resume_workers": [],
            "reorder_queue": ["iss-q2", "iss-q1"],
            "attention_request": {
                "severity": "decision",
                "title": "統括からの確認事項",
                "question": "キュー優先方針を切り替えますか？",
                "context": "複数リポジトリで待機が発生中",
                "options": ["このまま継続", "優先度重視へ切替"]
            }
        })),
        error: None,
    });

    engine.dispatch(Command::Tick).unwrap();

    let hb = &engine.state().heartbeat;
    assert_eq!(hb.state, HeartbeatState::Idle);
    assert_eq!(hb.beat_count, 1);
    assert_eq!(hb.total_tokens, 420);
    assert_eq!(
        hb.last_summary.as_deref(),
        Some("全体正常。att-live が最優先です。")
    );
    assert_eq!(hb.decisions, vec!["ENG-20 のレビュー待ちを継続監視"]);
    assert_eq!(hb.recent_reports.len(), 1);
    assert!(hb.recent_reports[0].success);
    assert_eq!(hb.recent_reports[0].tokens_used, 420);

    // Valid inbox priorities applied, nonexistent targets filtered out
    assert_eq!(engine.state().inbox_priorities.len(), 2);
    let att_prio = engine
        .state()
        .inbox_priority_for_attention(&AttentionId("att-live".into()))
        .unwrap();
    assert_eq!(att_prio.rank, 1);
    assert_eq!(att_prio.level, InboxPriorityLevel::Critical);
    let rev_prio = engine
        .state()
        .inbox_priority_for_review(&IssueId("rev-1".into()))
        .unwrap();
    assert_eq!(rev_prio.rank, 2);
    assert_eq!(rev_prio.level, InboxPriorityLevel::High);

    // Fallback reorder_queue applied
    let queued_order: Vec<&str> = engine
        .state()
        .sessions
        .iter()
        .filter(|s| s.status == SessionStatus::Queued)
        .map(|s| s.issue_id.0.as_str())
        .collect();
    assert_eq!(queued_order, vec!["iss-q2", "iss-q1"]);

    // Fallback wake_parents woke P-1
    assert!(
        launched
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.role == SessionRole::ParentOrchestrator
                && s.issue_id == IssueId("p-1".into()))
    );

    // Global Supervisor attention was raised and can be resolved cleanly
    let sup_att = engine
        .state()
        .attentions
        .iter()
        .find(|a| a.role == SessionRole::Supervisor && a.is_pending())
        .unwrap()
        .clone();
    assert_eq!(sup_att.title, "統括からの確認事項");
    engine
        .dispatch(Command::ResolveAttention {
            attention_id: sup_att.id.clone(),
            answer: "優先度重視へ切替".into(),
        })
        .unwrap();
    assert!(
        engine
            .state()
            .heartbeat
            .decisions
            .iter()
            .any(|d| d.contains("優先度重視へ切替"))
    );
}

#[test]
fn supervisor_mcp_tools_observe_and_control_across_all_repos() {
    let mut engine = KuraEngine::with_demo_data();

    // 1. Overview
    let overview = engine
        .handle_supervisor_mcp_call("kura_supervisor_overview", serde_json::json!({}))
        .unwrap();
    assert!(!overview["parents"].as_array().unwrap().is_empty());
    assert!(!overview["workers"].as_array().unwrap().is_empty());
    assert!(
        !overview["pending_attentions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        overview["capacity"]["max_concurrent_workers"]
            .as_u64()
            .is_some()
    );
    assert!(overview["heartbeat"]["beat_count"].is_number());

    // 2. Get worker logs & diff for a running worker issue
    let running_worker_issue_key = overview["workers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["status"] == "Running")
        .unwrap()["issue_key"]
        .as_str()
        .unwrap()
        .to_string();

    let logs = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_get_worker_logs",
            serde_json::json!({ "issue_key": running_worker_issue_key, "limit": 5 }),
        )
        .unwrap();
    assert_eq!(logs["has_worker"], true);
    assert!(logs["logs"].as_array().unwrap().len() <= 5);

    let diff = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_get_issue_diff",
            serde_json::json!({ "issue_key": running_worker_issue_key }),
        )
        .unwrap();
    assert!(diff["issue_id"].is_string());
    assert!(diff["unified_diff"].is_string());

    // 3. Pause and resume worker
    let paused = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_pause_worker",
            serde_json::json!({ "issue_key": running_worker_issue_key }),
        )
        .unwrap();
    assert_eq!(paused["status"], "Paused");

    let resumed = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_resume_worker",
            serde_json::json!({ "issue_key": running_worker_issue_key }),
        )
        .unwrap();
    assert_eq!(resumed["status"], "Running");

    // 4. Wake & message parent
    let parent_key = overview["parents"][0]["key"].as_str().unwrap().to_string();
    let woke = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_wake_parent",
            serde_json::json!({ "issue_key": parent_key, "reason": "Check stalled progress" }),
        )
        .unwrap();
    assert_eq!(woke["ok"], true);

    let msg_res = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_message_parent",
            serde_json::json!({ "issue_key": parent_key, "message": "Prioritize blocker resolution" }),
        )
        .unwrap();
    assert_eq!(msg_res["ok"], true);

    // 5. Reorder queued workers
    engine
        .state
        .sessions
        .push(make_session("q-a", "qa-id", SessionStatus::Queued));
    engine
        .state
        .sessions
        .push(make_session("q-b", "qb-id", SessionStatus::Queued));
    let reorder = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_reorder_queue",
            serde_json::json!({ "issue_keys": ["qb-id", "qa-id"] }),
        )
        .unwrap();
    assert_eq!(reorder["ok"], true);
    assert_eq!(
        reorder["queued_order"],
        serde_json::json!(["qb-id", "qa-id"])
    );

    // 6. Dismiss pending attention
    let att_id = overview["pending_attentions"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let dismissed = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_dismiss_attention",
            serde_json::json!({ "attention_id": att_id }),
        )
        .unwrap();
    assert_eq!(dismissed["ok"], true);
    assert!(
        !engine
            .state()
            .attentions
            .iter()
            .find(|a| a.id.0 == att_id)
            .unwrap()
            .is_pending()
    );

    // 7. Create parent issue fails consistently in demo mode (matching kura_linear_* tools)
    let demo_err = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_create_parent_issue",
            serde_json::json!({ "title": "New parent task" }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        demo_err.contains("demo mode"),
        "unexpected demo mode error: {demo_err}"
    );
}

#[test]
fn supervisor_create_parent_issue_resolves_workspace_team_labels_and_registers_state() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
label = "kura"
sync_interval_secs = 0

[linear.workspaces.work]
api_key_env = "KURA_TEST_UNSET_WORK_KEY"
label = "work-kura"

[[repos]]
id = "personal"
name = "personal"
path = "/tmp/personal"
linear_team = "SIX"
linear_label = "repo:personal"

[[repos]]
id = "work-api"
name = "work-api"
path = "/tmp/work-api"
linear_workspace = "work"
linear_team = "CORE"
linear_label = "repo:api"
"#,
    )
    .unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(NoopRunner)).unwrap();

    // Missing Linear API key fails clearly before any network call
    let no_key_err = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_create_parent_issue",
            serde_json::json!({ "title": "Needs API key" }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        no_key_err.contains("Linear API key"),
        "unexpected error without API key: {no_key_err}"
    );

    // Missing / blank title fails validation
    assert!(
        engine
            .handle_supervisor_mcp_call(
                "kura_supervisor_create_parent_issue",
                serde_json::json!({ "title": "   " }),
            )
            .is_err()
    );

    if let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear
            .by_workspace
            .insert(None, LinearClient::new("key-default".into()).unwrap());
        linear.by_workspace.insert(
            Some("work".into()),
            LinearClient::new("key-work".into()).unwrap(),
        );
    }

    // Unknown repo_id fails
    assert!(
        engine
            .resolve_supervisor_parent_creation_target(&serde_json::json!({
                "title": "Task",
                "repo_id": "nonexistent"
            }))
            .is_err()
    );

    // Invalid priority fails
    assert!(
        engine
            .resolve_supervisor_parent_creation_target(&serde_json::json!({
                "title": "Task",
                "priority": 5
            }))
            .is_err()
    );

    // Default target resolves first repo, its workspace/team, and attaches repo + workspace labels
    let (default_client, default_repo, default_repos, default_input) = engine
        .resolve_supervisor_parent_creation_target(&serde_json::json!({
            "title": "Follow-up cleanup",
            "description": "Clean up stale flags",
            "priority": 3,
            "state": "Backlog",
            "labels": ["KURA", "tech-debt"]
        }))
        .unwrap();
    assert_eq!(default_client.api_key(), "key-default");
    assert_eq!(default_repo, Some(RepoId("personal".into())));
    assert_eq!(default_repos.len(), 1);
    assert_eq!(default_input.team_key.as_deref(), Some("SIX"));
    assert_eq!(default_input.state_name.as_deref(), Some("Backlog"));
    assert_eq!(default_input.priority, Some(3));
    assert_eq!(
        default_input.labels,
        vec!["KURA", "tech-debt", "repo:personal"]
    );

    // Explicit repo_id routes to named workspace and attaches workspace + repo labels
    let (work_client, work_repo, _, work_input) = engine
        .resolve_supervisor_parent_creation_target(&serde_json::json!({
            "title": "API rate limit audit",
            "repo_id": "work-api",
            "team_id": "team-uuid-123"
        }))
        .unwrap();
    assert_eq!(work_client.api_key(), "key-work");
    assert_eq!(work_repo, Some(RepoId("work-api".into())));
    assert_eq!(work_input.team_id.as_deref(), Some("team-uuid-123"));
    assert_eq!(work_input.team_key.as_deref(), Some("CORE"));
    assert_eq!(work_input.labels, vec!["repo:api", "work-kura"]);

    // Matching by team_key without repo_id resolves the repo configured for that team
    let (by_team_client, by_team_repo, _, by_team_input) = engine
        .resolve_supervisor_parent_creation_target(&serde_json::json!({
            "title": "Core refactor",
            "team_key": "core"
        }))
        .unwrap();
    assert_eq!(by_team_client.api_key(), "key-work");
    assert_eq!(by_team_repo, Some(RepoId("work-api".into())));
    assert_eq!(by_team_input.team_key.as_deref(), Some("core"));

    // Registering a created parent issue updates engine state, baseline, parent_context, and events
    let created_issue = Issue {
        id: IssueId("parent-new".into()),
        key: "SIX-120".into(),
        title: "Follow-up cleanup".into(),
        description: "Clean up stale flags".into(),
        repo_id: RepoId("personal".into()),
        kind: IssueKind::Parent,
        status: IssueStatus::Ready,
        linear_url: "https://linear.app/sixeight/issue/SIX-120".into(),
        branch_name: None,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    };
    let resp = engine.register_created_parent_issue(created_issue);
    assert_eq!(resp["ok"], true);
    assert_eq!(resp["id"], "parent-new");
    assert_eq!(resp["key"], "SIX-120");
    assert_eq!(resp["repo_id"], "personal");
    assert_eq!(resp["status"], "Ready");
    assert_eq!(
        resp["linear_url"],
        "https://linear.app/sixeight/issue/SIX-120"
    );
    assert!(
        engine
            .state()
            .issue_by_id(&IssueId("parent-new".into()))
            .is_some_and(|i| i.is_parent())
    );
    let ctx = engine
        .state()
        .parent_context(&IssueId("parent-new".into()))
        .expect("ParentContext should be initialized for newly created parent issue");
    assert_eq!(ctx.state, ParentState::Idle);
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|e| e.message.contains("SIX-120"))
    );
}

#[test]
fn supervisor_prompt_advertises_parent_issue_creation_tool() {
    let store = SqliteStore::open_in_memory().unwrap();
    let (runner, launched, _) = RecordingRunner::new();
    let mut engine =
        KuraEngine::live_with_backends(KuraConfig::default(), Box::new(store), Box::new(runner))
            .unwrap();

    engine.dispatch(Command::TriggerHeartbeat).unwrap();
    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 1);
    let spec = &specs[0];
    assert!(
        spec.append_system_prompt
            .as_deref()
            .unwrap_or("")
            .contains("kura_supervisor_create_parent_issue")
    );
    assert!(spec.prompt.contains("kura_supervisor_create_parent_issue"));
}
