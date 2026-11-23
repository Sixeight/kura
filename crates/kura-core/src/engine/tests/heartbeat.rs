use super::*;
use crate::config::HeartbeatConfig;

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
fn heartbeat_commands_and_supervisor_mcp_dispatch() {
    let mut engine = KuraEngine::with_demo_data();
    assert!(!engine.state().heartbeat.enabled);

    engine
        .dispatch(Command::SetHeartbeatEnabled { enabled: true })
        .unwrap();
    assert!(engine.state().heartbeat.enabled);

    engine.dispatch(Command::TriggerHeartbeat).unwrap();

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
    let now = Utc::now();
    let make_queued = |sid: &str, iid: &str| AgentSession {
        id: SessionId(sid.into()),
        issue_id: IssueId(iid.into()),
        repo_id: RepoId("r1".into()),
        role: SessionRole::SubWorker,
        status: SessionStatus::Queued,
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
    };
    let running = AgentSession {
        status: SessionStatus::Running,
        ..make_queued("sess-run", "iss-run")
    };

    let initial = StateSnapshot {
        sessions: vec![
            running,
            make_queued("sess-1", "iss-1"),
            make_queued("sess-2", "iss-2"),
            make_queued("sess-3", "iss-3"),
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
