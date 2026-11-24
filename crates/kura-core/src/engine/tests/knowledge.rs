use super::super::knowledge::SHARED_KNOWLEDGE_SECTION_HEADER;
use super::*;
use crate::config::KnowledgeConfig;
use crate::knowledge::{InboxEntry, KnowledgeScope, KnowledgeStore};
use std::process::Command as ProcessCommand;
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

fn setup_knowledge_fixture(
    name: &str,
    harness: AgentBackend,
    knowledge_cfg: KnowledgeConfig,
) -> (
    QueueFixture,
    KuraEngine,
    Arc<Mutex<Vec<AgentLaunchSpec>>>,
    KnowledgeStore,
) {
    let mut fx = worker_queue_fixture(name);
    fx.cfg.harness = harness;
    fx.cfg.knowledge = knowledge_cfg;
    // Disable auto_review by default so worker-completion tests don't spawn extra review sessions
    // unless explicitly requested.
    fx.cfg.review.auto_review = false;
    let store = KnowledgeStore::from_config(&fx.cfg.knowledge);
    let (engine, launched) =
        queue_test_engine(&fx, Box::new(InMemoryStore::new(fx.initial.clone())));
    (fx, engine, launched, store)
}

fn commit_change_in_worktree(wt_path: &Path, filename: &str, content: &str) {
    fs::write(wt_path.join(filename), content).unwrap();
    for args in [
        &["add", "."][..],
        &["commit", "-m", "feat: implement change"][..],
    ] {
        assert!(
            ProcessCommand::new("git")
                .args(args)
                .current_dir(wt_path)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}

#[test]
fn worker_parent_review_inject_shared_knowledge_across_all_four_harnesses() {
    for harness in AgentBackend::LIVE_HARNESSES {
        let tag = format!("inject-{}", harness.short_label());
        let mut fx = worker_queue_fixture(&tag);
        let knowledge_dir = fx.base.join("knowledge");
        fx.cfg.harness = harness;
        fx.cfg.review.auto_review = false;
        fx.cfg.knowledge = KnowledgeConfig {
            enabled: true,
            dir: knowledge_dir.to_string_lossy().to_string(),
            inject_max_chars: 4000,
            ..Default::default()
        };

        let store = KnowledgeStore::from_config(&fx.cfg.knowledge);
        store
            .write_scope_atomic(
                &KnowledgeScope::Global,
                "- Always use `..Default::default()` in config struct literals.",
            )
            .unwrap();
        store
            .write_scope_atomic(
                &KnowledgeScope::Repo("r1".into()),
                "- Run `cargo test --workspace` before finishing any sub-issue.",
            )
            .unwrap();

        let (mut engine, launched) =
            queue_test_engine(&fx, Box::new(InMemoryStore::new(fx.initial.clone())));

        // 1. Sub Worker initial launch
        engine
            .launch_live_worker_session(&IssueId("s-1".into()), None)
            .unwrap();
        let worker_spec = launched
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.role == SessionRole::SubWorker && s.issue_id == IssueId("s-1".into()))
            .cloned()
            .expect("worker launch spec");
        assert!(
            worker_spec.prompt.contains(SHARED_KNOWLEDGE_SECTION_HEADER),
            "worker prompt missing shared knowledge header for {harness:?}"
        );
        assert!(
            worker_spec.prompt.contains("## Global Knowledge"),
            "worker prompt missing global knowledge for {harness:?}"
        );
        assert!(
            worker_spec
                .prompt
                .contains("Always use `..Default::default()`"),
            "worker prompt missing global knowledge body for {harness:?}"
        );
        assert!(
            worker_spec.prompt.contains("## Repository Knowledge (r1)"),
            "worker prompt missing repo knowledge header for {harness:?}"
        );
        assert!(
            worker_spec.prompt.contains("cargo test --workspace"),
            "worker prompt missing repo knowledge body for {harness:?}"
        );

        // 2. Parent Orchestrator launch
        engine
            .launch_live_parent_session(
                &IssueId("p-1".into()),
                "initial planning",
                ParentWakeMode::Standard,
            )
            .unwrap();
        let parent_spec = launched
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.role == SessionRole::ParentOrchestrator)
            .cloned()
            .expect("parent launch spec");
        assert!(
            parent_spec.prompt.contains(SHARED_KNOWLEDGE_SECTION_HEADER),
            "parent prompt missing shared knowledge header for {harness:?}"
        );
        assert!(
            parent_spec
                .prompt
                .contains("Always use `..Default::default()`"),
            "parent prompt missing global knowledge for {harness:?}"
        );
        assert!(
            parent_spec.prompt.contains("cargo test --workspace"),
            "parent prompt missing repo knowledge for {harness:?}"
        );

        // 3. Review Agent launch (commit a change in the worker's worktree first)
        let wt_path = PathBuf::from(&worker_spec.working_dir);
        commit_change_in_worktree(&wt_path, "feature.txt", "new feature\n");
        engine
            .launch_live_review_session(&IssueId("s-1".into()))
            .unwrap();
        let review_spec = launched
            .lock()
            .unwrap()
            .iter()
            .find(|s| s.role == SessionRole::Reviewer)
            .cloned()
            .expect("review launch spec");
        assert!(
            review_spec.prompt.contains(SHARED_KNOWLEDGE_SECTION_HEADER),
            "review prompt missing shared knowledge header for {harness:?}"
        );
        assert!(
            review_spec
                .prompt
                .contains("Always use `..Default::default()`"),
            "review prompt missing global knowledge for {harness:?}"
        );
        assert!(
            review_spec.prompt.contains("cargo test --workspace"),
            "review prompt missing repo knowledge for {harness:?}"
        );
    }
}

#[test]
fn prompt_injection_respects_inject_max_chars_budget() {
    let mut fx = worker_queue_fixture("inject-budget");
    let knowledge_dir = fx.base.join("knowledge");
    let budget = 180;
    fx.cfg.knowledge = KnowledgeConfig {
        enabled: true,
        dir: knowledge_dir.to_string_lossy().to_string(),
        inject_max_chars: budget,
        ..Default::default()
    };

    let store = KnowledgeStore::from_config(&fx.cfg.knowledge);
    store
        .write_scope_atomic(
            &KnowledgeScope::Global,
            &"共通ルール: 日本語知見のトランケーション検証。".repeat(30),
        )
        .unwrap();
    store
        .write_scope_atomic(
            &KnowledgeScope::Repo("r1".into()),
            &"リポジトリ知見: kura-core のモジュール分割規約。".repeat(30),
        )
        .unwrap();

    let (engine, _) = queue_test_engine(&fx, Box::new(InMemoryStore::new(fx.initial.clone())));
    let section = engine
        .format_shared_knowledge_prompt_section(Some("r1"))
        .expect("non-empty knowledge section");
    let body = section
        .strip_prefix(&format!("{SHARED_KNOWLEDGE_SECTION_HEADER}\n\n"))
        .expect("section starts with header");
    assert!(
        body.chars().count() <= budget,
        "injected knowledge body ({} chars) exceeded budget ({budget})",
        body.chars().count()
    );
    assert!(body.contains("## Global Knowledge"));
    assert!(body.contains("## Repository Knowledge (r1)"));
}

#[test]
fn disabled_knowledge_does_not_inject_into_worker_parent_or_review() {
    let mut fx = worker_queue_fixture("inject-disabled");
    let knowledge_dir = fx.base.join("knowledge");
    fx.cfg.review.auto_review = false;
    fx.cfg.knowledge = KnowledgeConfig {
        enabled: false,
        dir: knowledge_dir.to_string_lossy().to_string(),
        inject_max_chars: 4000,
        ..Default::default()
    };

    let store = KnowledgeStore::from_config(&fx.cfg.knowledge);
    store
        .write_scope_atomic(&KnowledgeScope::Global, "Secret global tip")
        .unwrap();
    store
        .write_scope_atomic(&KnowledgeScope::Repo("r1".into()), "Secret repo tip")
        .unwrap();

    let (mut engine, launched) =
        queue_test_engine(&fx, Box::new(InMemoryStore::new(fx.initial.clone())));

    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    let wt_path = PathBuf::from(&launched.lock().unwrap()[0].working_dir);
    commit_change_in_worktree(&wt_path, "disabled.txt", "ok\n");

    engine
        .launch_live_parent_session(&IssueId("p-1".into()), "check", ParentWakeMode::Standard)
        .unwrap();
    engine
        .launch_live_review_session(&IssueId("s-1".into()))
        .unwrap();

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 3);
    for spec in specs.iter() {
        assert!(
            !spec.prompt.contains(SHARED_KNOWLEDGE_SECTION_HEADER),
            "role {:?} unexpectedly injected knowledge when disabled",
            spec.role
        );
        assert!(!spec.prompt.contains("Secret global tip"));
        assert!(!spec.prompt.contains("Secret repo tip"));
    }
}

#[test]
fn worker_resume_does_not_duplicate_shared_knowledge_injection() {
    let mut fx = worker_queue_fixture("resume-no-dup");
    let knowledge_dir = fx.base.join("knowledge");
    fx.cfg.review.auto_review = false;
    fx.cfg.knowledge = KnowledgeConfig {
        enabled: true,
        dir: knowledge_dir.to_string_lossy().to_string(),
        inject_max_chars: 4000,
        ..Default::default()
    };

    let store = KnowledgeStore::from_config(&fx.cfg.knowledge);
    store
        .write_scope_atomic(&KnowledgeScope::Global, "Unique global knowledge marker")
        .unwrap();

    let (mut engine, launched) =
        queue_test_engine(&fx, Box::new(InMemoryStore::new(fx.initial.clone())));

    // Initial launch injects knowledge
    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    let initial_spec = launched.lock().unwrap()[0].clone();
    assert!(
        initial_spec
            .prompt
            .contains("Unique global knowledge marker")
    );
    let session_id = initial_spec.session_id.clone();

    // Bind external_session_id so resume uses --resume
    if let Some(sess) = engine
        .state
        .sessions
        .iter_mut()
        .find(|s| s.id == session_id)
    {
        sess.external_session_id = Some("ext-sess-123".into());
        sess.status = SessionStatus::Paused;
    }

    // Resume via ContinueWork, ReviewFeedback, AttentionAnswer, ParentMessage
    let resume_cases = [
        WorkerResumePrompt::ContinueWork {
            session_id: session_id.clone(),
            external_session_id: "ext-sess-123".into(),
            reason: "Continue task".into(),
        },
        WorkerResumePrompt::ReviewFeedback {
            session_id: session_id.clone(),
            external_session_id: "ext-sess-123".into(),
            feedback: "Fix edge case".into(),
        },
        WorkerResumePrompt::AttentionAnswer {
            session_id: session_id.clone(),
            external_session_id: "ext-sess-123".into(),
            answer: "Proceed with option A".into(),
        },
        WorkerResumePrompt::ParentMessage {
            session_id: session_id.clone(),
            external_session_id: "ext-sess-123".into(),
            message: "Also check docs".into(),
        },
    ];

    for resume in resume_cases {
        if let Some(sess) = engine
            .state
            .sessions
            .iter_mut()
            .find(|s| s.id == session_id)
        {
            sess.status = SessionStatus::Paused;
        }
        engine
            .launch_live_worker_session(&IssueId("s-1".into()), Some(resume))
            .unwrap();
    }

    let specs = launched.lock().unwrap();
    assert_eq!(specs.len(), 5);
    for resumed_spec in &specs[1..] {
        assert_eq!(
            resumed_spec.resume_session_id.as_deref(),
            Some("ext-sess-123")
        );
        assert!(
            !resumed_spec
                .prompt
                .contains(SHARED_KNOWLEDGE_SECTION_HEADER),
            "resumed worker prompt must not re-inject shared knowledge: {}",
            resumed_spec.prompt
        );
        assert!(
            !resumed_spec
                .prompt
                .contains("Unique global knowledge marker")
        );
    }
}

#[test]
fn worker_completion_extracts_knowledge_with_provenance_metadata() {
    let (_fx, mut engine, launched, store) = setup_knowledge_fixture(
        "extract-worker",
        AgentBackend::Codex,
        KnowledgeConfig {
            enabled: true,
            auto_extract: true,
            dir: std::env::temp_dir()
                .join(format!(
                    "kura-extract-worker-kb-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap()
                        .as_nanos()
                ))
                .to_string_lossy()
                .to_string(),
            ..Default::default()
        },
    );

    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    let session_id = launched.lock().unwrap()[0].session_id.clone();

    engine.handle_live_worker_finished(
        &session_id,
        &IssueId("s-1".into()),
        &RepoId("r1".into()),
        true,
        "Implemented prompt injection. Caveat: always run `cargo test --workspace` and use `..Default::default()` in config tests.",
        None,
    );

    let inbox_content = store
        .read_inbox(&KnowledgeScope::Repo("r1".into()))
        .unwrap();
    assert_eq!(
        store
            .count_inbox_entries(&KnowledgeScope::Repo("r1".into()))
            .unwrap(),
        1
    );
    assert!(inbox_content.contains("issue: ENG-11"));
    assert!(inbox_content.contains("harness: codex"));
    assert!(inbox_content.contains("worker"));
    assert!(inbox_content.contains("cargo test --workspace"));
    assert!(inbox_content.contains("..Default::default()"));

    let _ = fs::remove_dir_all(store.root());
}

#[test]
fn worker_completion_skips_extraction_when_auto_extract_disabled_or_trivial() {
    let kb_dir = std::env::temp_dir().join(format!(
        "kura-extract-skip-kb-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));

    // Case 1: auto_extract = false
    let (_fx1, mut engine1, launched1, store1) = setup_knowledge_fixture(
        "extract-skip-disabled",
        AgentBackend::ClaudeCode,
        KnowledgeConfig {
            enabled: true,
            auto_extract: false,
            dir: kb_dir.join("disabled").to_string_lossy().to_string(),
            ..Default::default()
        },
    );
    engine1
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    let sid1 = launched1.lock().unwrap()[0].session_id.clone();
    engine1.handle_live_worker_finished(
        &sid1,
        &IssueId("s-1".into()),
        &RepoId("r1".into()),
        true,
        "Important design convention: split modules by domain.",
        None,
    );
    assert_eq!(store1.count_all_inbox_entries().unwrap(), 0);

    // Case 2: trivial acknowledgement report
    let (_fx2, mut engine2, launched2, store2) = setup_knowledge_fixture(
        "extract-skip-trivial",
        AgentBackend::ClaudeCode,
        KnowledgeConfig {
            enabled: true,
            auto_extract: true,
            dir: kb_dir.join("trivial").to_string_lossy().to_string(),
            ..Default::default()
        },
    );
    engine2
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    let sid2 = launched2.lock().unwrap()[0].session_id.clone();
    engine2.handle_live_worker_finished(
        &sid2,
        &IssueId("s-1".into()),
        &RepoId("r1".into()),
        true,
        "Done.",
        None,
    );
    assert_eq!(store2.count_all_inbox_entries().unwrap(), 0);

    let _ = fs::remove_dir_all(&kb_dir);
}

#[test]
fn review_completion_extracts_findings_and_feedback_into_inbox() {
    let kb_dir = std::env::temp_dir().join(format!(
        "kura-extract-review-kb-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let (_fx, mut engine, launched, store) = setup_knowledge_fixture(
        "extract-review",
        AgentBackend::Antigravity,
        KnowledgeConfig {
            enabled: true,
            auto_extract: true,
            dir: kb_dir.to_string_lossy().to_string(),
            ..Default::default()
        },
    );

    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    let worker_spec = launched.lock().unwrap()[0].clone();
    commit_change_in_worktree(Path::new(&worker_spec.working_dir), "a.rs", "fn a() {}\n");

    // Mark issue InReview and launch Review Agent
    if let Some(issue) = engine
        .state
        .issues
        .iter_mut()
        .find(|i| i.id == IssueId("s-1".into()))
    {
        issue.status = IssueStatus::InReview;
    }
    engine
        .launch_live_review_session(&IssueId("s-1".into()))
        .unwrap();
    let review_sid = launched
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.role == SessionRole::Reviewer)
        .unwrap()
        .session_id
        .clone();

    let review_json = serde_json::json!({
        "verdict": "approve",
        "summary": "Implementation looks solid and adheres to module boundaries.",
        "findings": [
            {
                "severity": "suggestion",
                "file": "crates/kura-core/src/engine/knowledge.rs",
                "message": "Keep UTF-8 truncation char-based so multibyte Japanese text never panics."
            }
        ],
        "feedback_for_worker": null
    });

    engine.handle_live_review_finished(
        &review_sid,
        &IssueId("s-1".into()),
        &RepoId("r1".into()),
        true,
        "",
        Some(review_json),
        None,
    );

    let inbox_content = store
        .read_inbox(&KnowledgeScope::Repo("r1".into()))
        .unwrap();
    assert_eq!(
        store
            .count_inbox_entries(&KnowledgeScope::Repo("r1".into()))
            .unwrap(),
        1
    );
    assert!(inbox_content.contains("issue: ENG-11"));
    assert!(inbox_content.contains("harness: antigravity"));
    assert!(inbox_content.contains("review"));
    assert!(inbox_content.contains("UTF-8 truncation char-based"));

    let _ = fs::remove_dir_all(&kb_dir);
}

#[test]
fn extraction_failure_does_not_block_worker_or_review_completion_and_logs_event() {
    let mut fx = worker_queue_fixture("extract-error-nonblocking");
    // Point knowledge.dir to a regular file so inbox creation fails with an I/O error.
    let blocking_file = fx.base.join("not-a-directory");
    fs::write(&blocking_file, "blocker").unwrap();

    fx.cfg.harness = AgentBackend::GrokBuild;
    fx.cfg.review.auto_review = false;
    fx.cfg.knowledge = KnowledgeConfig {
        enabled: true,
        auto_extract: true,
        dir: blocking_file.to_string_lossy().to_string(),
        ..Default::default()
    };

    let (mut engine, launched) =
        queue_test_engine(&fx, Box::new(InMemoryStore::new(fx.initial.clone())));

    // 1. Worker completion still succeeds even though knowledge extraction fails
    engine
        .launch_live_worker_session(&IssueId("s-1".into()), None)
        .unwrap();
    let worker_spec = launched.lock().unwrap()[0].clone();
    commit_change_in_worktree(Path::new(&worker_spec.working_dir), "b.rs", "fn b() {}\n");

    engine.handle_live_worker_finished(
        &worker_spec.session_id,
        &IssueId("s-1".into()),
        &RepoId("r1".into()),
        true,
        "Implemented feature B with unit tests and verified `cargo test --workspace`.",
        None,
    );

    let issue = engine.state().issue_by_id(&IssueId("s-1".into())).unwrap();
    assert_eq!(
        issue.status,
        IssueStatus::InReview,
        "worker completion status transition must not be blocked by knowledge extraction error"
    );
    assert_eq!(
        worker_status(&engine, "s-1"),
        Some(SessionStatus::Completed)
    );
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|ev| ev.message.contains("failed to extract worker knowledge")),
        "worker extraction failure should be logged in events"
    );

    // 2. Review completion still succeeds even though knowledge extraction fails
    engine
        .launch_live_review_session(&IssueId("s-1".into()))
        .unwrap();
    let review_sid = launched
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.role == SessionRole::Reviewer)
        .unwrap()
        .session_id
        .clone();

    let review_json = serde_json::json!({
        "verdict": "approve",
        "summary": "Verified changes and tests pass.",
        "findings": [
            {
                "severity": "warning",
                "file": "b.rs",
                "message": "Remember to handle empty inputs cleanly."
            }
        ],
        "feedback_for_worker": null
    });

    engine.handle_live_review_finished(
        &review_sid,
        &IssueId("s-1".into()),
        &RepoId("r1".into()),
        true,
        "",
        Some(review_json),
        None,
    );

    let issue = engine.state().issue_by_id(&IssueId("s-1".into())).unwrap();
    assert_eq!(
        issue.agent_review.as_ref().map(|r| r.verdict),
        Some(ReviewVerdict::Approved),
        "review verdict must not be blocked by knowledge extraction error"
    );
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|ev| ev.message.contains("failed to extract review knowledge")),
        "review extraction failure should be logged in events"
    );
}
