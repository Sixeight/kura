use super::*;
use crate::config::KnowledgeConfig;
use crate::knowledge::{InboxEntry, KnowledgeScope, KnowledgeStore};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempKnowledgeDir(PathBuf);

impl TempKnowledgeDir {
    fn new(tag: &str) -> Self {
        let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kura-engine-knowledge-{tag}-{}-{seq}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path_str(&self) -> String {
        self.0.to_string_lossy().to_string()
    }

    fn store(&self) -> KnowledgeStore {
        KnowledgeStore::new(&self.0)
    }
}

impl Drop for TempKnowledgeDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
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

fn knowledge_config(dir: &TempKnowledgeDir, interval_secs: u64, min_entries: usize) -> KuraConfig {
    let mut cfg = KuraConfig {
        knowledge: KnowledgeConfig {
            enabled: true,
            dir: dir.path_str(),
            consolidate_enabled: true,
            consolidate_interval_secs: interval_secs,
            consolidate_min_entries: min_entries,
            ..Default::default()
        },
        ..Default::default()
    };
    cfg.linear.api_key_env = "KURA_TEST_UNSET_KEY".into();
    cfg.linear.sync_interval_secs = 0;
    cfg
}

#[test]
fn startup_recovers_running_knowledge_to_idle_and_syncs_config() {
    let dir = TempKnowledgeDir::new("startup");
    let store_fs = dir.store();
    store_fs
        .append_inbox_entry(&KnowledgeScope::Global, &InboxEntry::new("Entry 1"))
        .unwrap();

    let mut db = SqliteStore::open_in_memory().unwrap();
    let initial = StateSnapshot {
        knowledge: KnowledgeContext {
            enabled: false,
            interval_secs: 86_400,
            min_entries: 3,
            state: KnowledgeState::Running,
            consolidation_count: 2,
            total_tokens: 500,
            ..Default::default()
        },
        ..Default::default()
    };
    db.save(&initial).unwrap();

    let cfg = knowledge_config(&dir, 3600, 5);
    let (runner, _, _) = RecordingRunner::new();
    let engine = KuraEngine::live_with_backends(cfg, Box::new(db), Box::new(runner)).unwrap();

    assert_eq!(engine.state().knowledge.state, KnowledgeState::Idle);
    assert!(engine.state().knowledge.enabled);
    assert_eq!(engine.state().knowledge.interval_secs, 3600);
    assert_eq!(engine.state().knowledge.min_entries, 5);
    assert_eq!(engine.state().knowledge.consolidation_count, 2);
    assert_eq!(engine.state().knowledge.pending_inbox_count, 1);
    assert!(engine.state().knowledge.next_consolidation_at.is_some());
}

#[test]
fn periodic_consolidation_skips_when_pending_below_min_entries_and_advances_schedule() {
    let dir = TempKnowledgeDir::new("skip-min");
    let store_fs = dir.store();
    store_fs
        .append_inbox_entry(&KnowledgeScope::Global, &InboxEntry::new("Only one"))
        .unwrap();

    let past = Utc::now() - chrono::Duration::seconds(60);
    let mut db = SqliteStore::open_in_memory().unwrap();
    db.save(&StateSnapshot {
        knowledge: KnowledgeContext {
            next_consolidation_at: Some(past),
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();

    let cfg = knowledge_config(&dir, 1800, 3);
    let (runner, launched, _) = RecordingRunner::new();
    let mut engine = KuraEngine::live_with_backends(cfg, Box::new(db), Box::new(runner)).unwrap();

    engine.dispatch(Command::Tick).unwrap();

    assert!(
        launched.lock().unwrap().is_empty(),
        "must not launch when pending entries < min_entries"
    );
    assert_eq!(engine.state().knowledge.state, KnowledgeState::Idle);
    assert_eq!(engine.state().knowledge.pending_inbox_count, 1);
    assert!(
        engine.state().knowledge.next_consolidation_at.unwrap() > Utc::now(),
        "next_consolidation_at must advance after skipping"
    );
}

#[test]
fn periodic_consolidation_launches_when_due_and_uses_effective_model_and_effort() {
    let dir = TempKnowledgeDir::new("periodic-launch");
    let store_fs = dir.store();
    store_fs
        .write_scope_atomic(&KnowledgeScope::Global, "- Existing rule")
        .unwrap();
    for i in 1..=3 {
        store_fs
            .append_inbox_entry(
                &KnowledgeScope::Global,
                &InboxEntry::new(format!("Learning {i}")),
            )
            .unwrap();
    }

    let past = Utc::now() - chrono::Duration::seconds(30);
    let mut db = SqliteStore::open_in_memory().unwrap();
    db.save(&StateSnapshot {
        knowledge: KnowledgeContext {
            next_consolidation_at: Some(past),
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();

    let mut cfg = knowledge_config(&dir, 3600, 3);
    cfg.knowledge.model = Some("claude-sonnet-4-6".into());
    cfg.knowledge.effort = Some("high".into());

    let (runner, launched, _) = RecordingRunner::new();
    let mut engine = KuraEngine::live_with_backends(cfg, Box::new(db), Box::new(runner)).unwrap();

    engine.dispatch(Command::Tick).unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 1);
    let spec = &specs[0];
    assert_eq!(spec.role, SessionRole::Knowledge);
    assert!(spec.one_shot);
    assert_eq!(spec.model, "claude-sonnet-4-6");
    assert_eq!(spec.effort.as_deref(), Some("high"));
    assert_eq!(
        spec.json_schema.as_deref(),
        Some(KNOWLEDGE_CONSOLIDATION_SCHEMA)
    );
    assert!(spec.prompt.contains("Existing rule"));
    assert!(spec.prompt.contains("Learning 1"));
    assert!(spec.prompt.contains("Learning 3"));
    assert_eq!(engine.state().knowledge.state, KnowledgeState::Running);
}

#[test]
fn consolidation_finished_applies_structured_json_atomically_and_clears_inboxes() {
    let dir = TempKnowledgeDir::new("apply-json");
    let store_fs = dir.store();
    store_fs
        .append_inbox_entry(&KnowledgeScope::Global, &InboxEntry::new("Global note"))
        .unwrap();
    store_fs
        .append_inbox_entry(
            &KnowledgeScope::Repo("kura".into()),
            &InboxEntry::new("Repo note"),
        )
        .unwrap();

    let cfg = knowledge_config(&dir, 3600, 5);
    let db = SqliteStore::open_in_memory().unwrap();
    let (runner, launched, events) = RecordingRunner::new();
    let mut engine = KuraEngine::live_with_backends(cfg, Box::new(db), Box::new(runner)).unwrap();

    // Manual trigger runs even though 2 < min_entries (5).
    engine
        .dispatch(Command::TriggerKnowledgeConsolidation)
        .unwrap();
    let session_id = launched.lock().unwrap()[0].session_id.clone();

    events.lock().unwrap().push(RunnerEvent::Tokens {
        session_id: session_id.clone(),
        tokens_used: 420,
        usage: TokenUsage::default(),
    });
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "Consolidated global and kura notes",
            "global": "## Global\n- Global note\n",
            "repos": [
                { "repo_id": "kura", "content": "## kura\n- Repo note\n" }
            ],
            "processed_inboxes": ["global", "kura"]
        })),
        error: None,
    });

    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(engine.state().knowledge.state, KnowledgeState::Idle);
    assert_eq!(engine.state().knowledge.consolidation_count, 1);
    assert_eq!(engine.state().knowledge.total_tokens, 420);
    assert_eq!(engine.state().knowledge.pending_inbox_count, 0);
    assert_eq!(
        engine.state().knowledge.latest_summary.as_deref(),
        Some("Consolidated global and kura notes")
    );
    assert!(engine.state().knowledge.last_consolidated_at.is_some());
    assert!(engine.state().knowledge.last_error.is_none());

    assert_eq!(
        store_fs.read_scope(&KnowledgeScope::Global).unwrap(),
        "## Global\n- Global note\n"
    );
    assert_eq!(
        store_fs
            .read_scope(&KnowledgeScope::Repo("kura".into()))
            .unwrap(),
        "## kura\n- Repo note\n"
    );
    assert_eq!(store_fs.count_all_inbox_entries().unwrap(), 0);
}

#[test]
fn consolidation_finished_rejects_invalid_output_without_modifying_files() {
    let dir = TempKnowledgeDir::new("reject-invalid");
    let store_fs = dir.store();
    store_fs
        .write_scope_atomic(&KnowledgeScope::Global, "- Original\n")
        .unwrap();
    store_fs
        .append_inbox_entry(&KnowledgeScope::Global, &InboxEntry::new("Pending entry"))
        .unwrap();

    let cfg = knowledge_config(&dir, 3600, 1);
    let db = SqliteStore::open_in_memory().unwrap();
    let (runner, launched, events) = RecordingRunner::new();
    let mut engine = KuraEngine::live_with_backends(cfg, Box::new(db), Box::new(runner)).unwrap();

    engine
        .dispatch(Command::TriggerKnowledgeConsolidation)
        .unwrap();
    let session_id = launched.lock().unwrap()[0].session_id.clone();

    // Invalid repo_id (`../escape`) must be rejected before writing anything or clearing inbox.
    events.lock().unwrap().push(RunnerEvent::Finished {
        session_id,
        success: true,
        final_text: String::new(),
        structured_output: Some(serde_json::json!({
            "summary": "Bad output",
            "global": "- Overwritten",
            "repos": [
                { "repo_id": "../escape", "content": "bad" }
            ],
            "processed_inboxes": ["global"]
        })),
        error: None,
    });

    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(engine.state().knowledge.state, KnowledgeState::Error);
    assert!(engine.state().knowledge.last_error.is_some());
    assert_eq!(engine.state().knowledge.consolidation_count, 0);
    assert_eq!(
        store_fs.read_scope(&KnowledgeScope::Global).unwrap(),
        "- Original\n"
    );
    assert_eq!(store_fs.count_all_inbox_entries().unwrap(), 1);
}

#[test]
fn manual_trigger_rejects_empty_store_and_concurrent_runs() {
    let dir = TempKnowledgeDir::new("manual-guards");
    let cfg = knowledge_config(&dir, 3600, 3);
    let db = SqliteStore::open_in_memory().unwrap();
    let (runner, _, _) = RecordingRunner::new();
    let mut engine = KuraEngine::live_with_backends(cfg, Box::new(db), Box::new(runner)).unwrap();

    // Empty store -> error
    assert!(
        engine
            .dispatch(Command::TriggerKnowledgeConsolidation)
            .is_err()
    );

    // Add 1 entry -> manual trigger succeeds, second concurrent trigger fails
    dir.store()
        .append_inbox_entry(&KnowledgeScope::Global, &InboxEntry::new("One entry"))
        .unwrap();
    engine
        .dispatch(Command::TriggerKnowledgeConsolidation)
        .unwrap();
    assert_eq!(engine.state().knowledge.state, KnowledgeState::Running);
    assert!(
        engine
            .dispatch(Command::TriggerKnowledgeConsolidation)
            .is_err()
    );
}

#[test]
fn set_knowledge_consolidation_enabled_toggles_runtime_schedule() {
    let dir = TempKnowledgeDir::new("toggle-enabled");
    let cfg = knowledge_config(&dir, 1800, 3);
    let db = SqliteStore::open_in_memory().unwrap();
    let (runner, _, _) = RecordingRunner::new();
    let mut engine = KuraEngine::live_with_backends(cfg, Box::new(db), Box::new(runner)).unwrap();

    assert!(engine.state().knowledge.enabled);
    assert!(engine.state().knowledge.next_consolidation_at.is_some());

    engine
        .dispatch(Command::SetKnowledgeConsolidationEnabled { enabled: false })
        .unwrap();
    assert!(!engine.state().knowledge.enabled);
    assert!(engine.state().knowledge.next_consolidation_at.is_none());

    engine
        .dispatch(Command::SetKnowledgeConsolidationEnabled { enabled: true })
        .unwrap();
    assert!(engine.state().knowledge.enabled);
    assert!(engine.state().knowledge.next_consolidation_at.is_some());
}

#[test]
fn demo_mode_manual_knowledge_consolidation_and_toggle() {
    let mut engine = KuraEngine::with_demo_data();
    assert!(engine.state().knowledge.enabled);
    assert_eq!(engine.state().knowledge.consolidation_count, 0);
    assert!(engine.state().knowledge.pending_inbox_count > 0);

    engine
        .dispatch(Command::TriggerKnowledgeConsolidation)
        .unwrap();
    assert_eq!(engine.state().knowledge.consolidation_count, 1);
    assert_eq!(engine.state().knowledge.pending_inbox_count, 0);
    assert!(engine.state().knowledge.latest_summary.is_some());
    assert!(engine.state().knowledge.last_consolidated_at.is_some());

    engine
        .dispatch(Command::SetKnowledgeConsolidationEnabled { enabled: false })
        .unwrap();
    assert!(!engine.state().knowledge.enabled);
    assert!(engine.state().knowledge.next_consolidation_at.is_none());
}
