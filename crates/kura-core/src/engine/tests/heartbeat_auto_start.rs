use super::*;
use crate::config::HeartbeatConfig;
use std::sync::{Arc, Mutex};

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

fn make_worker_session(sid: &str, iid: &str, status: SessionStatus) -> AgentSession {
    let now = Utc::now();
    AgentSession {
        id: SessionId(sid.into()),
        issue_id: IssueId(iid.into()),
        repo_id: RepoId("repo-1".into()),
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

fn make_issue(
    id: &str,
    key: &str,
    title: &str,
    description: &str,
    kind: IssueKind,
    status: IssueStatus,
    linear_fields: Option<LinearFields>,
) -> Issue {
    Issue {
        id: IssueId(id.into()),
        key: key.into(),
        title: title.into(),
        description: description.into(),
        repo_id: RepoId("repo-1".into()),
        kind,
        status,
        linear_url: format!("https://linear.app/test/issue/{key}"),
        branch_name: None,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields,
        review_muted: false,
    }
}

fn test_repo() -> Repository {
    Repository {
        id: RepoId("repo-1".into()),
        name: "kura".into(),
        local_path: ".".into(),
        default_branch: "main".into(),
        linear_team: "SIX".into(),
        review_owner: Default::default(),
    }
}

fn build_engine(
    initial: StateSnapshot,
    auto_start_todo: bool,
    max_concurrent_workers: usize,
) -> (KuraEngine, LaunchedSpecs, QueuedEvents) {
    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(&initial).unwrap();
    let cfg = KuraConfig {
        max_concurrent_workers: Some(max_concurrent_workers),
        heartbeat: HeartbeatConfig {
            enabled: true,
            interval_secs: 60,
            skip_when_idle: true,
            auto_start_todo,
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "repo-1".into(),
            name: "kura".into(),
            path: ".".into(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "SIX".into(),
            linear_label: None,
            review_mode: None,
            ..Default::default()
        }],
        ..Default::default()
    };
    let (runner, launched, events) = RecordingRunner::new();
    let engine = KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
    (engine, launched, events)
}

#[test]
fn skip_when_idle_runs_heartbeat_only_when_auto_start_todo_has_capacity_and_ready_issue() {
    let past = Utc::now() - chrono::Duration::seconds(600);
    let base_hb = HeartbeatContext {
        enabled: true,
        interval_secs: 60,
        state: HeartbeatState::Idle,
        last_beat_at: Some(past),
        ..Default::default()
    };

    // 1. auto_start_todo = true + available slot + Ready issue -> HB runs
    let ready_state = StateSnapshot {
        repos: vec![test_repo()],
        issues: vec![make_issue(
            "p-1",
            "SIX-1",
            "Ready task",
            "Detailed spec",
            IssueKind::Parent,
            IssueStatus::Ready,
            None,
        )],
        heartbeat: base_hb.clone(),
        ..Default::default()
    };
    let (mut engine, launched, _) = build_engine(ready_state.clone(), true, 2);
    engine.dispatch(Command::Tick).unwrap();
    assert_eq!(launched.lock().unwrap().len(), 1);
    assert_eq!(launched.lock().unwrap()[0].role, SessionRole::Supervisor);

    // 2. auto_start_todo = false + Ready issue -> HB skipped
    let (mut engine_off, launched_off, _) = build_engine(ready_state.clone(), false, 2);
    engine_off.dispatch(Command::Tick).unwrap();
    assert!(launched_off.lock().unwrap().is_empty());

    // 3. auto_start_todo = true + Backlog only -> HB skipped
    let backlog_state = StateSnapshot {
        repos: vec![test_repo()],
        issues: vec![make_issue(
            "p-2",
            "SIX-2",
            "Backlog task",
            "Spec",
            IssueKind::Parent,
            IssueStatus::Backlog,
            None,
        )],
        heartbeat: base_hb.clone(),
        ..Default::default()
    };
    let (mut engine_backlog, launched_backlog, _) = build_engine(backlog_state, true, 2);
    engine_backlog.dispatch(Command::Tick).unwrap();
    assert!(launched_backlog.lock().unwrap().is_empty());

    // 4. auto_start_todo = true + Archived parent with Ready sub -> HB skipped
    let archived_state = StateSnapshot {
        repos: vec![test_repo()],
        issues: vec![
            make_issue(
                "p-arch",
                "SIX-3",
                "Archived parent",
                "",
                IssueKind::Parent,
                IssueStatus::Archived,
                None,
            ),
            make_issue(
                "s-arch",
                "SIX-4",
                "Sub under archived parent",
                "Spec",
                IssueKind::Sub {
                    parent_id: IssueId("p-arch".into()),
                },
                IssueStatus::Ready,
                None,
            ),
        ],
        heartbeat: base_hb.clone(),
        ..Default::default()
    };
    let (mut engine_arch, launched_arch, _) = build_engine(archived_state, true, 2);
    engine_arch.dispatch(Command::Tick).unwrap();
    assert!(launched_arch.lock().unwrap().is_empty());

    // 5. auto_start_todo = true + no available worker slots (max = 0) -> HB skipped
    let (mut engine_no_slot, launched_no_slot, _) = build_engine(ready_state, true, 0);
    engine_no_slot.dispatch(Command::Tick).unwrap();
    assert!(launched_no_slot.lock().unwrap().is_empty());
}

#[test]
fn overview_and_prompt_include_auto_start_capacity_and_startable_ready_issues() {
    let parent_done = make_issue(
        "p-1",
        "SIX-10",
        "Parent with sub",
        "Parent desc",
        IssueKind::Parent,
        IssueStatus::InProgress,
        None,
    );
    let ready_sub = make_issue(
        "s-1",
        "SIX-11",
        "High priority sub",
        "Implement feature",
        IssueKind::Sub {
            parent_id: IssueId("p-1".into()),
        },
        IssueStatus::Ready,
        Some(LinearFields {
            state_name: "Todo".into(),
            priority: 2,
            assignee: None,
            labels: vec!["backend".into(), "kura".into()],
        }),
    );
    let ready_parent = make_issue(
        "p-2",
        "SIX-12",
        "Urgent parent",
        "",
        IssueKind::Parent,
        IssueStatus::Ready,
        Some(LinearFields {
            state_name: "Todo".into(),
            priority: 1,
            assignee: None,
            labels: vec!["urgent".into()],
        }),
    );
    let ready_with_queued = make_issue(
        "p-3",
        "SIX-13",
        "Already queued",
        "desc",
        IssueKind::Parent,
        IssueStatus::Ready,
        None,
    );
    let backlog_parent = make_issue(
        "p-4",
        "SIX-14",
        "Backlog item",
        "desc",
        IssueKind::Parent,
        IssueStatus::Backlog,
        None,
    );

    let initial = StateSnapshot {
        repos: vec![test_repo()],
        issues: vec![
            parent_done,
            ready_sub,
            ready_parent,
            ready_with_queued,
            backlog_parent,
        ],
        sessions: vec![make_worker_session("w-q", "p-3", SessionStatus::Queued)],
        ..Default::default()
    };

    let (mut engine, _, _) = build_engine(initial, true, 3);

    let overview = engine
        .handle_supervisor_mcp_call("kura_supervisor_overview", serde_json::json!({}))
        .unwrap();
    assert_eq!(overview["heartbeat"]["auto_start_todo"], true);
    assert_eq!(overview["capacity"]["max_concurrent_workers"], 3);
    assert_eq!(overview["capacity"]["available_worker_slots"], 2);

    let startable = overview["startable_ready_issues"].as_array().unwrap();
    assert_eq!(startable.len(), 2);
    // Sorted by Linear priority: Urgent (SIX-12) before High (SIX-11)
    assert_eq!(startable[0]["key"], "SIX-12");
    assert_eq!(startable[0]["kind"], "parent");
    assert_eq!(startable[0]["priority"], 1);
    assert_eq!(startable[0]["priority_label"], "Urgent");
    assert_eq!(startable[0]["labels"], serde_json::json!(["urgent"]));
    assert_eq!(startable[0]["has_description"], false);

    assert_eq!(startable[1]["key"], "SIX-11");
    assert_eq!(startable[1]["kind"], "sub");
    assert_eq!(startable[1]["parent_key"], "SIX-10");
    assert_eq!(startable[1]["repo_name"], "kura");
    assert_eq!(startable[1]["priority"], 2);
    assert_eq!(startable[1]["priority_label"], "High");
    assert_eq!(
        startable[1]["labels"],
        serde_json::json!(["backend", "kura"])
    );
    assert_eq!(startable[1]["has_description"], true);

    let prompt = engine.build_heartbeat_prompt("Periodic heartbeat");
    assert!(prompt.contains("Auto-Start Todo: enabled"));
    assert!(prompt.contains("2 available slot(s)"));
    assert!(prompt.contains("Startable Ready (Todo) Issues (2):"));
    assert!(prompt.contains("SIX-12 (parent, repo=kura, priority=Urgent"));
    assert!(prompt.contains("has_description=false"));
    assert!(prompt.contains("SIX-11 (sub of SIX-10, repo=kura, priority=High"));
    assert!(prompt.contains("has_description=true"));
    assert!(prompt.contains("kura_supervisor_start_issue"));
    assert!(!prompt.contains("SIX-13 (parent"));
    assert!(!prompt.contains("SIX-14 (parent"));
}

#[test]
fn supervisor_mcp_start_issue_starts_ready_parent_and_sub_and_enforces_guardrails() {
    let parent_ready = make_issue(
        "p-1",
        "SIX-20",
        "Ready parent",
        "Detailed spec",
        IssueKind::Parent,
        IssueStatus::Ready,
        None,
    );
    let parent_active = make_issue(
        "p-2",
        "SIX-21",
        "Active parent",
        "Spec",
        IssueKind::Parent,
        IssueStatus::InProgress,
        None,
    );
    let sub_ready = make_issue(
        "s-1",
        "SIX-22",
        "Ready sub",
        "Sub spec",
        IssueKind::Sub {
            parent_id: IssueId("p-2".into()),
        },
        IssueStatus::Ready,
        None,
    );
    let backlog_issue = make_issue(
        "p-3",
        "SIX-23",
        "Backlog parent",
        "Spec",
        IssueKind::Parent,
        IssueStatus::Backlog,
        None,
    );
    let queued_ready = make_issue(
        "p-4",
        "SIX-24",
        "Ready with queued worker",
        "Spec",
        IssueKind::Parent,
        IssueStatus::Ready,
        None,
    );

    let initial = StateSnapshot {
        repos: vec![test_repo()],
        issues: vec![
            parent_ready,
            parent_active,
            sub_ready,
            backlog_issue,
            queued_ready,
        ],
        sessions: vec![make_worker_session("w-q", "p-4", SessionStatus::Queued)],
        ..Default::default()
    };

    // 1. Disabled config rejects start_issue
    let (mut engine_off, _, _) = build_engine(initial.clone(), false, 3);
    let err = engine_off
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-20" }),
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains("auto_start_todo"), "unexpected error: {err}");

    // 2. No available worker slots (1 queued, max 1) rejects start_issue
    let (mut engine_full, _, _) = build_engine(initial.clone(), true, 1);
    let err = engine_full
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-20" }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("No available worker slots"),
        "unexpected error: {err}"
    );

    // 3. Enabled with capacity: rejects Backlog / InProgress / queued-worker Ready, accepts Ready parent & sub
    let (mut engine, launched, _) = build_engine(initial, true, 3);

    let err_backlog = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-23" }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        err_backlog.contains("only Ready"),
        "unexpected error: {err_backlog}"
    );

    let err_in_progress = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-21" }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        err_in_progress.contains("only Ready"),
        "unexpected error: {err_in_progress}"
    );

    let err_queued = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-24" }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        err_queued.contains("active or queued worker"),
        "unexpected error: {err_queued}"
    );

    // Start Ready parent
    let res_parent = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-20", "reason": "Top priority ready task" }),
        )
        .unwrap();
    assert_eq!(res_parent["ok"], true);
    assert_eq!(res_parent["issue_key"], "SIX-20");
    assert_eq!(res_parent["kind"], "parent");
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert!(
        launched
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.role == SessionRole::ParentOrchestrator
                && s.issue_id == IssueId("p-1".into()))
    );

    // Start Ready sub-issue
    let res_sub = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-22" }),
        )
        .unwrap();
    assert_eq!(res_sub["ok"], true);
    assert_eq!(res_sub["issue_key"], "SIX-22");
    assert_eq!(res_sub["kind"], "sub");
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("s-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert!(
        launched
            .lock()
            .unwrap()
            .iter()
            .any(|s| s.role == SessionRole::ParentOrchestrator
                && s.issue_id == IssueId("p-2".into()))
    );
}

#[test]
fn heartbeat_fallback_start_issues_respects_guardrails_and_available_slots() {
    let initial = StateSnapshot {
        repos: vec![test_repo()],
        issues: vec![
            make_issue(
                "p-1",
                "SIX-30",
                "First ready parent",
                "Spec 1",
                IssueKind::Parent,
                IssueStatus::Ready,
                None,
            ),
            make_issue(
                "p-2",
                "SIX-31",
                "Second ready parent",
                "Spec 2",
                IssueKind::Parent,
                IssueStatus::Ready,
                None,
            ),
            make_issue(
                "p-3",
                "SIX-32",
                "Backlog parent",
                "Spec 3",
                IssueKind::Parent,
                IssueStatus::Backlog,
                None,
            ),
        ],
        ..Default::default()
    };

    // 1. auto_start_todo = false -> start_issues ignored
    let (mut engine_off, launched_off, events_off) = build_engine(initial.clone(), false, 2);
    engine_off.dispatch(Command::TriggerHeartbeat).unwrap();
    let sup_sid = launched_off.lock().unwrap()[0].session_id.clone();
    events_off.lock().unwrap().push(RunnerEvent::Finished {
        session_id: sup_sid,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "No auto-start expected",
            "notes_to_record": [],
            "inbox_priorities": [],
            "actions_taken": [],
            "start_issues": ["SIX-30"]
        })),
        error: None,
    });
    engine_off.dispatch(Command::Tick).unwrap();
    assert_eq!(
        engine_off
            .state()
            .issue_by_id(&IssueId("p-1".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );

    // 2. auto_start_todo = true with 1 slot -> starts only SIX-30, skips SIX-32 (Backlog) and SIX-31 (over slot limit)
    let (mut engine, launched, events) = build_engine(initial, true, 1);
    engine.dispatch(Command::TriggerHeartbeat).unwrap();
    let sup_sid = launched.lock().unwrap()[0].session_id.clone();
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: sup_sid,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "Starting top ready issue",
            "notes_to_record": [],
            "inbox_priorities": [],
            "actions_taken": [],
            "start_issues": ["SIX-32", "SIX-30", "SIX-30", "SIX-31"]
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-2".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-3".into()))
            .unwrap()
            .status,
        IssueStatus::Backlog
    );
    let report = engine.state().heartbeat.recent_reports.last().unwrap();
    assert!(
        report
            .actions_taken
            .iter()
            .any(|a| a == "Started issue SIX-30")
    );
    assert!(
        !report
            .actions_taken
            .iter()
            .any(|a| a.contains("SIX-31") || a.contains("SIX-32"))
    );
}

#[test]
fn active_heartbeat_enforces_worker_slots_across_mcp_and_fallback_calls() {
    let initial = StateSnapshot {
        repos: vec![test_repo()],
        issues: vec![
            make_issue(
                "p-1",
                "SIX-40",
                "Ready parent 1",
                "Spec 1",
                IssueKind::Parent,
                IssueStatus::Ready,
                None,
            ),
            make_issue(
                "p-2",
                "SIX-41",
                "Ready parent 2",
                "Spec 2",
                IssueKind::Parent,
                IssueStatus::Ready,
                None,
            ),
            make_issue(
                "p-3",
                "SIX-42",
                "Ready parent 3",
                "Spec 3",
                IssueKind::Parent,
                IssueStatus::Ready,
                None,
            ),
        ],
        ..Default::default()
    };

    let (mut engine, launched, events) = build_engine(initial, true, 1);
    engine.dispatch(Command::TriggerHeartbeat).unwrap();
    let sup_sid = launched.lock().unwrap()[0].session_id.clone();

    let overview_before = engine
        .handle_supervisor_mcp_call("kura_supervisor_overview", serde_json::json!({}))
        .unwrap();
    assert_eq!(overview_before["capacity"]["available_worker_slots"], 1);

    // 1st MCP start succeeds and consumes the single available slot
    let first = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-40", "reason": "Highest priority" }),
        )
        .unwrap();
    assert_eq!(first["ok"], true);
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );

    // Overview immediately reflects 0 remaining slots even before a SubWorker is spawned
    let overview_after = engine
        .handle_supervisor_mcp_call("kura_supervisor_overview", serde_json::json!({}))
        .unwrap();
    assert_eq!(overview_after["capacity"]["available_worker_slots"], 0);

    // 2nd MCP start in the same heartbeat must be rejected due to slot exhaustion
    let second_err = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-41" }),
        )
        .unwrap_err()
        .to_string();
    assert!(
        second_err.contains("No available worker slots"),
        "unexpected error: {second_err}"
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-2".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );

    // Fallback `start_issues` in the same heartbeat's decision output must also be rejected
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: sup_sid,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "Started SIX-40 via MCP; trying SIX-42 via fallback",
            "notes_to_record": [],
            "inbox_priorities": [],
            "actions_taken": ["Started SIX-40 via MCP"],
            "start_issues": ["SIX-42"]
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-3".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );
    let report = engine.state().heartbeat.recent_reports.last().unwrap();
    assert!(!report.actions_taken.iter().any(|a| a.contains("SIX-42")));
}

#[test]
fn waiting_human_ready_parent_is_excluded_from_startable_and_rejected() {
    let past = Utc::now() - chrono::Duration::seconds(600);
    let initial = StateSnapshot {
        repos: vec![test_repo()],
        issues: vec![make_issue(
            "p-refine",
            "SIX-50",
            "Refining spec parent",
            "",
            IssueKind::Parent,
            IssueStatus::Ready,
            None,
        )],
        parent_contexts: vec![ParentContext {
            issue_id: IssueId("p-refine".into()),
            state: ParentState::WaitingHuman,
            summary: "Awaiting operator spec approval".into(),
            plan: vec![],
            decisions: vec![],
            messages: vec![],
            wake_count: 1,
            total_tokens: 100,
            last_woke_reason: Some("Refine specification".into()),
            last_woke_at: Some(past),
            awake_ticks_remaining: 0,
        }],
        heartbeat: HeartbeatContext {
            enabled: true,
            interval_secs: 60,
            state: HeartbeatState::Idle,
            last_beat_at: Some(past),
            ..Default::default()
        },
        ..Default::default()
    };

    let (mut engine, launched, _) = build_engine(initial, true, 2);

    // Excluded from overview & prompt
    let overview = engine
        .handle_supervisor_mcp_call("kura_supervisor_overview", serde_json::json!({}))
        .unwrap();
    assert!(
        overview["startable_ready_issues"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let prompt = engine.build_heartbeat_prompt("Periodic heartbeat");
    assert!(prompt.contains("Startable Ready (Todo) Issues (0):"));
    assert!(!prompt.contains("SIX-50 (parent"));

    // Periodic tick treats system as idle (no startable Ready issue)
    engine.dispatch(Command::Tick).unwrap();
    assert!(launched.lock().unwrap().is_empty());

    // Rejected by kura_supervisor_start_issue
    let err = engine
        .handle_supervisor_mcp_call(
            "kura_supervisor_start_issue",
            serde_json::json!({ "issue_key": "SIX-50" }),
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains("Waiting Human"), "unexpected error: {err}");
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-refine".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );
}
