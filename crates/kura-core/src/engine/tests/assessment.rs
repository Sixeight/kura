use super::*;
use crate::pr_poll::{
    GhPrFeedbackItem, GhPrFeedbackKind, GhPrSnapshot, GhPrState, PR_FEEDBACK_APPROVE_OPTION,
    PR_FEEDBACK_IGNORE_OPTION,
};
use serde_json::json;
use std::process::Command as ProcessCommand;
use std::sync::{Arc, Mutex};

struct ScriptedAssessmentRunner {
    launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
    events: Arc<Mutex<Vec<RunnerEvent>>>,
    stopped: Arc<Mutex<Vec<SessionId>>>,
    fail_launch_prefix: Arc<Mutex<Option<String>>>,
}

impl ScriptedAssessmentRunner {
    fn new() -> Self {
        Self {
            launched: Arc::new(Mutex::new(Vec::new())),
            events: Arc::new(Mutex::new(Vec::new())),
            stopped: Arc::new(Mutex::new(Vec::new())),
            fail_launch_prefix: Arc::new(Mutex::new(None)),
        }
    }
}

impl AgentRunner for ScriptedAssessmentRunner {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<crate::runner::RunnerHandle> {
        if let Some(prefix) = self.fail_launch_prefix.lock().unwrap().as_deref()
            && spec.session_id.0.starts_with(prefix)
        {
            bail!("simulated launch failure for {}", spec.session_id.0);
        }
        self.launched.lock().unwrap().push(spec.clone());
        Ok(crate::runner::RunnerHandle {
            session_id: spec.session_id.clone(),
            external_session_id: spec.resume_session_id.clone(),
            pid: None,
        })
    }

    fn stop(&self, session_id: &SessionId) -> Result<()> {
        self.stopped.lock().unwrap().push(session_id.clone());
        Ok(())
    }

    fn drain_events(&self) -> Vec<RunnerEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }
}

struct AssessmentFixture {
    base: PathBuf,
    parent_id: IssueId,
    sub_id: IssueId,
    repo_id: RepoId,
    worker_session_id: SessionId,
    pr_url: String,
    launched: Arc<Mutex<Vec<AgentLaunchSpec>>>,
    events: Arc<Mutex<Vec<RunnerEvent>>>,
    stopped: Arc<Mutex<Vec<SessionId>>>,
    fail_launch_prefix: Arc<Mutex<Option<String>>>,
}

impl Drop for AssessmentFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn setup_assessment_fixture(label: &str, status: IssueStatus) -> (AssessmentFixture, KuraEngine) {
    let base = std::env::temp_dir().join(format!(
        "kura-assess-{label}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo_dir = base.join("repo");
    let wt_root = base.join("worktrees");
    fs::create_dir_all(&repo_dir).unwrap();

    let git = |args: &[&str]| {
        let out = ProcessCommand::new("git")
            .current_dir(&repo_dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-b", "main"]);
    git(&["config", "user.email", "test@kura.dev"]);
    git(&["config", "user.name", "Kura Test"]);
    fs::write(repo_dir.join("README.md"), "init\n").unwrap();
    git(&["add", "README.md"]);
    git(&["commit", "-m", "Initial commit"]);

    let (worktree_path, branch_name) =
        ensure_worktree(&repo_dir, "main", &wt_root, "kura", "SIX-99").unwrap();

    let cfg = KuraConfig {
        linear: crate::config::LinearConfig {
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        storage: crate::config::StorageConfig {
            worktree_root: wt_root.to_string_lossy().to_string(),
            ..Default::default()
        },
        review: crate::config::ReviewConfig {
            auto_review: false,
            pr_poll_interval_secs: 0,
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "repo-1".into(),
            name: "kura".into(),
            path: repo_dir.to_string_lossy().to_string(),
            default_branch: "main".into(),
            linear_team: "SIX".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    assert!(
        cfg.assess_before_human,
        "assess_before_human must default to true"
    );

    let parent_id = IssueId("parent-99".into());
    let sub_id = IssueId("sub-99".into());
    let repo_id = RepoId("repo-1".into());
    let worker_session_id = SessionId("worker-99".into());
    let pr_url = "https://github.com/Sixeight/kura/pull/99".to_string();
    let now = Utc::now();

    let worker_status = match status {
        IssueStatus::InProgress => SessionStatus::Running,
        _ => SessionStatus::Completed,
    };

    let mut store = SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![
                Issue {
                    id: parent_id.clone(),
                    key: "SIX-90".into(),
                    title: "Parent issue".into(),
                    description: "Parent specification".into(),
                    repo_id: repo_id.clone(),
                    kind: IssueKind::Parent,
                    status: IssueStatus::InProgress,
                    linear_url: "https://linear.app/sixeight/issue/SIX-90".into(),
                    branch_name: None,
                    pr_url: None,
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
                Issue {
                    id: sub_id.clone(),
                    key: "SIX-99".into(),
                    title: "Pre-human assessment".into(),
                    description: "Implement pre-human assessment gate".into(),
                    repo_id: repo_id.clone(),
                    kind: IssueKind::Sub {
                        parent_id: parent_id.clone(),
                    },
                    status,
                    linear_url: "https://linear.app/sixeight/issue/SIX-99".into(),
                    branch_name: Some(branch_name),
                    pr_url: Some(pr_url.clone()),
                    review_summary: None,
                    agent_review: None,
                    linear_fields: None,
                    review_muted: false,
                },
            ],
            parent_contexts: vec![ParentContext {
                issue_id: parent_id.clone(),
                state: ParentState::Sleeping,
                summary: "Tracking SIX-99".into(),
                plan: vec![],
                decisions: vec!["Use snake_case for config keys".into()],
                messages: vec![],
                wake_count: 1,
                total_tokens: 0,
                last_woke_reason: None,
                last_woke_at: None,
                awake_ticks_remaining: 0,
            }],
            sessions: vec![AgentSession {
                id: worker_session_id.clone(),
                issue_id: sub_id.clone(),
                repo_id: repo_id.clone(),
                role: SessionRole::SubWorker,
                status: worker_status,
                backend: AgentBackend::ClaudeCode,
                model: "opus".into(),
                effort: None,
                external_session_id: Some("ext-worker-99".into()),
                worktree_path: Some(worktree_path.to_string_lossy().to_string()),
                progress_pct: 50,
                tokens_used: 0,
                token_usage: TokenUsage::default(),
                started_at: now,
                updated_at: now,
                logs: vec![LogEntry {
                    timestamp: now,
                    level: LogLevel::Tool,
                    message: "Ran cargo test".into(),
                }],
                final_report: None,
                progress: SessionProgress::default(),
            }],
            ..Default::default()
        })
        .unwrap();

    let runner = ScriptedAssessmentRunner::new();
    let launched = Arc::clone(&runner.launched);
    let events = Arc::clone(&runner.events);
    let stopped = Arc::clone(&runner.stopped);
    let fail_launch_prefix = Arc::clone(&runner.fail_launch_prefix);

    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
    if status == IssueStatus::InProgress
        && let Some(sess) = engine
            .state
            .sessions
            .iter_mut()
            .find(|s| s.id == worker_session_id)
    {
        sess.status = SessionStatus::Running;
    }

    let fx = AssessmentFixture {
        base,
        parent_id,
        sub_id,
        repo_id,
        worker_session_id,
        pr_url,
        launched,
        events,
        stopped,
        fail_launch_prefix,
    };
    (fx, engine)
}

#[test]
fn human_assessment_schema_is_strict_and_requires_every_property() {
    let schema: serde_json::Value = serde_json::from_str(HUMAN_ASSESSMENT_SCHEMA).unwrap();
    assert_eq!(schema["additionalProperties"], false);
    let props = schema["properties"].as_object().unwrap();
    let req: Vec<&str> = schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for key in props.keys() {
        assert!(
            req.contains(&key.as_str()),
            "HUMAN_ASSESSMENT_SCHEMA required must include `{key}` for strict structured-output backends"
        );
    }
    let att_props = schema["properties"]["attention_request"]["properties"]
        .as_object()
        .unwrap();
    let att_req: Vec<&str> = schema["properties"]["attention_request"]["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for key in att_props.keys() {
        assert!(
            att_req.contains(&key.as_str()),
            "nested attention_request required must include `{key}`"
        );
    }
}

#[test]
fn pr_feedback_assessment_ignore_marks_processed_without_calling_human_or_worker() {
    let (fx, mut engine) = setup_assessment_fixture("pr-ignore", IssueStatus::InReview);

    let snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![GhPrFeedbackItem {
            id: "comment:IC_BOT_1".into(),
            kind: GhPrFeedbackKind::IssueComment,
            author: "vercel[bot]".into(),
            body: "Preview deployed at https://preview.example.com".into(),
            path: None,
            line: None,
            created_at: None,
        }],
    };

    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-99",
        &fx.pr_url,
        snap.clone()
    ));

    // Must NOT raise a human attention while assessing.
    assert!(engine.state().pending_attentions(None).is_empty());
    let assess_spec = {
        let specs = fx.launched.lock().unwrap();
        assert_eq!(specs.len(), 1);
        specs[0].clone()
    };
    assert!(assess_spec.one_shot);
    assert_eq!(
        assess_spec.json_schema.as_deref(),
        Some(HUMAN_ASSESSMENT_SCHEMA)
    );
    assert_eq!(assess_spec.builtin_tools.as_deref(), Some("Read,Grep,Glob"));
    assert!(assess_spec.prompt.contains("vercel[bot]"));

    // A duplicate poll while assessment is still in flight must NOT launch a second assessment.
    assert!(!engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-99",
        &fx.pr_url,
        snap.clone()
    ));
    assert_eq!(fx.launched.lock().unwrap().len(), 1);

    // Assessor decides "ignore"
    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_spec.session_id.clone(),
        success: true,
        final_text: String::new(),
        structured_output: Some(json!({
            "decision": "ignore",
            "reason": "Automated Vercel deployment preview status comment; no code change or human decision needed.",
            "worker_instruction": null,
            "decision_to_record": null,
            "attention_request": null
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    assert!(engine.state().pending_attentions(None).is_empty());
    assert!(engine.state().pending_pr_feedback_attentions.is_empty());
    assert_eq!(
        fx.launched.lock().unwrap().len(),
        1,
        "worker must not be launched when PR comment is ignored"
    );
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::InReview
    );

    // Subsequent poll with the same comment must be deduplicated cleanly.
    assert!(!engine.apply_pr_poll_snapshot(&fx.sub_id, &fx.repo_id, "SIX-99", &fx.pr_url, snap));
    assert_eq!(fx.launched.lock().unwrap().len(), 1);
}

#[test]
fn pr_feedback_assessment_handle_forwards_directly_to_worker_without_human() {
    let (fx, mut engine) = setup_assessment_fixture("pr-handle", IssueStatus::InReview);

    let snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![GhPrFeedbackItem {
            id: "inline:IN_42".into(),
            kind: GhPrFeedbackKind::InlineComment,
            author: "reviewer".into(),
            body: "Handle empty string before indexing slice".into(),
            path: Some("src/lib.rs".into()),
            line: Some(42),
            created_at: None,
        }],
    };

    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-99",
        &fx.pr_url,
        snap.clone()
    ));
    let assess_sid = fx.launched.lock().unwrap()[0].session_id.clone();

    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_sid,
        success: true,
        final_text: String::new(),
        structured_output: Some(json!({
            "decision": "handle",
            "reason": "Clear, unambiguous bounds-check bug fix on src/lib.rs:42.",
            "worker_instruction": "In src/lib.rs:42, guard against empty string input before slicing and add a unit test.",
            "decision_to_record": "Add empty-string guard at src/lib.rs:42 per PR review",
            "attention_request": null
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    // Human was never interrupted.
    assert!(engine.state().pending_attentions(None).is_empty());
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::InProgress
    );

    // Worker was resumed directly with the assessor's actionable instruction.
    let specs = fx.launched.lock().unwrap();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[1].role, SessionRole::SubWorker);
    assert_eq!(specs[1].resume_session_id.as_deref(), Some("ext-worker-99"));
    assert!(specs[1].prompt.contains("guard against empty string input"));
    drop(specs);

    // Decision was recorded in ParentContext.
    assert!(
        engine
            .state()
            .parent_context(&fx.parent_id)
            .unwrap()
            .decisions
            .iter()
            .any(|d| d.contains("empty-string guard"))
    );
}

#[test]
fn pr_feedback_assessment_ask_human_enriches_attention_and_preserves_approve_ignore_flow() {
    let (fx, mut engine) = setup_assessment_fixture("pr-ask-human", IssueStatus::InReview);

    let snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![GhPrFeedbackItem {
            id: "review:PRR_ARCH".into(),
            kind: GhPrFeedbackKind::ChangesRequested,
            author: "lead".into(),
            body: "Should we drop v1 compatibility or keep a fallback adapter?".into(),
            path: None,
            line: None,
            created_at: None,
        }],
    };

    assert!(engine.apply_pr_poll_snapshot(&fx.sub_id, &fx.repo_id, "SIX-99", &fx.pr_url, snap));
    let assess_sid = fx.launched.lock().unwrap()[0].session_id.clone();

    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_sid,
        success: true,
        final_text: String::new(),
        structured_output: Some(json!({
            "decision": "ask_human",
            "reason": "Reviewer is asking a product/compatibility decision that requires human judgment.",
            "worker_instruction": null,
            "decision_to_record": null,
            "attention_request": {
                "severity": "decision",
                "title": "SIX-99: Keep v1 compatibility adapter?",
                "question": "Should we drop v1 compatibility or keep a fallback adapter as asked by @lead?",
                "context": "Dropping v1 breaks existing config files.",
                "options": ["Keep v1 fallback adapter", "Drop v1 compatibility"]
            }
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    let pending = engine.state().pending_attentions(None);
    assert_eq!(pending.len(), 1);
    let att = pending[0].clone();
    assert_eq!(att.severity, AttentionSeverity::Decision);
    assert_eq!(att.title, "SIX-99: Keep v1 compatibility adapter?");
    assert!(att.context.contains("product/compatibility decision"));
    assert!(
        att.context.contains("Should we drop v1 compatibility"),
        "original PR comment must be preserved in context"
    );
    assert!(
        att.options
            .contains(&"Keep v1 fallback adapter".to_string())
    );
    assert!(
        att.options.contains(&PR_FEEDBACK_IGNORE_OPTION.to_string()),
        "ignore option must always be offered for PR feedback attentions"
    );

    // Selecting one of the decision options forwards it as Operator note alongside PR feedback.
    engine
        .dispatch(Command::ResolveAttention {
            attention_id: att.id,
            answer: "Keep v1 fallback adapter".into(),
        })
        .unwrap();

    let specs = fx.launched.lock().unwrap();
    assert_eq!(specs.len(), 2);
    assert_eq!(specs[1].role, SessionRole::SubWorker);
    assert!(specs[1].prompt.contains("Keep v1 fallback adapter"));
    assert!(specs[1].prompt.contains("Should we drop v1 compatibility"));
}

#[test]
fn pr_feedback_assessment_failure_falls_back_safely_to_human_confirmation() {
    let (fx, mut engine) = setup_assessment_fixture("pr-fallback", IssueStatus::InReview);

    let snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![GhPrFeedbackItem {
            id: "comment:IC_FALLBACK".into(),
            kind: GhPrFeedbackKind::IssueComment,
            author: "teammate".into(),
            body: "Please check edge case".into(),
            path: None,
            line: None,
            created_at: None,
        }],
    };

    assert!(engine.apply_pr_poll_snapshot(&fx.sub_id, &fx.repo_id, "SIX-99", &fx.pr_url, snap));
    let assess_sid = fx.launched.lock().unwrap()[0].session_id.clone();

    // Simulate assessor exiting with error -> must fall back to raising PR feedback AttentionRequest.
    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_sid,
        success: false,
        final_text: String::new(),
        structured_output: None,
        error: Some("network timeout".into()),
    });
    engine.dispatch(Command::Tick).unwrap();

    let pending = engine.state().pending_attentions(None);
    assert_eq!(pending.len(), 1);
    assert!(pending[0].context.contains("Please check edge case"));
    assert!(
        pending[0]
            .options
            .contains(&PR_FEEDBACK_APPROVE_OPTION.to_string())
    );
}

#[test]
fn pr_merge_while_assessment_running_cancels_assessment_without_parent_failure() {
    let (fx, mut engine) = setup_assessment_fixture("pr-merge-cancel", IssueStatus::InReview);

    let open_snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![GhPrFeedbackItem {
            id: "comment:IC_1".into(),
            kind: GhPrFeedbackKind::IssueComment,
            author: "teammate".into(),
            body: "Looks good!".into(),
            path: None,
            line: None,
            created_at: None,
        }],
    };
    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-99",
        &fx.pr_url,
        open_snap
    ));
    let assess_sid = fx.launched.lock().unwrap()[0].session_id.clone();

    // PR is merged before assessment finishes.
    let merged_snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Merged,
        feedback: vec![],
    };
    assert!(engine.apply_pr_poll_snapshot(
        &fx.sub_id,
        &fx.repo_id,
        "SIX-99",
        &fx.pr_url,
        merged_snap
    ));
    assert!(fx.stopped.lock().unwrap().contains(&assess_sid));

    // Late Finished(success=false) from the killed assessment must NOT raise a Parent wake failure!
    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_sid,
        success: false,
        final_text: String::new(),
        structured_output: None,
        error: Some("killed".into()),
    });
    engine.dispatch(Command::Tick).unwrap();

    assert!(engine.state().pending_attentions(None).is_empty());
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::Done
    );
}

#[test]
fn worker_attention_assessment_answers_autonomously_and_respects_loop_cap() {
    let (fx, mut engine) = setup_assessment_fixture("worker-att-handle", IssueStatus::InProgress);

    let worker_att_text = format!(
        "Need guidance.\n{ATTENTION_START_MARKER}{{\"severity\":\"decision\",\"title\":\"Config key naming\",\"question\":\"Should the TOML key be snake_case or camelCase?\",\"context\":\"Adding new option\",\"options\":[\"snake_case\",\"camelCase\"]}}{ATTENTION_END_MARKER}"
    );

    // Round 1: worker emits attention block -> assessed -> answered autonomously.
    engine.handle_live_worker_finished(
        &fx.worker_session_id,
        &fx.sub_id,
        &fx.repo_id,
        true,
        &worker_att_text,
        None,
    );

    assert!(
        engine.state().pending_attentions(None).is_empty(),
        "must not bother human while assessing worker attention"
    );
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::InProgress
    );

    let assess_sid_1 = fx.launched.lock().unwrap()[0].session_id.clone();
    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_sid_1,
        success: true,
        final_text: String::new(),
        structured_output: Some(json!({
            "decision": "handle",
            "reason": "Recorded decisions already specify snake_case for config keys.",
            "worker_instruction": "Use snake_case per repository convention and recorded decisions.",
            "decision_to_record": "Answered worker to use snake_case for new TOML key",
            "attention_request": null
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    assert!(engine.state().pending_attentions(None).is_empty());
    {
        let specs = fx.launched.lock().unwrap();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[1].role, SessionRole::SubWorker);
        assert!(specs[1].prompt.contains("Use snake_case"));
    }

    // Round 2: worker asks again -> still within cap (2nd autonomous answer).
    engine.handle_live_worker_finished(
        &fx.worker_session_id,
        &fx.sub_id,
        &fx.repo_id,
        true,
        &worker_att_text,
        None,
    );
    let assess_sid_2 = fx.launched.lock().unwrap()[2].session_id.clone();
    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_sid_2,
        success: true,
        final_text: String::new(),
        structured_output: Some(json!({
            "decision": "handle",
            "reason": "Clarified detail from repo conventions.",
            "worker_instruction": "Use snake_case and add a default helper.",
            "decision_to_record": null,
            "attention_request": null
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();
    assert!(engine.state().pending_attentions(None).is_empty());
    assert_eq!(fx.launched.lock().unwrap().len(), 4);

    // Round 3: cap reached (2 auto-handles) -> escalates directly to human without launching assessment!
    engine.handle_live_worker_finished(
        &fx.worker_session_id,
        &fx.sub_id,
        &fx.repo_id,
        true,
        &worker_att_text,
        None,
    );
    assert_eq!(
        fx.launched.lock().unwrap().len(),
        4,
        "must not launch another assessment once auto-handle cap is reached"
    );
    assert_eq!(engine.state().pending_attentions(None).len(), 1);
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::WaitingHuman
    );
}

#[test]
fn worker_attention_assessment_ask_human_escalates_with_refined_context() {
    let (fx, mut engine) = setup_assessment_fixture("worker-att-ask", IssueStatus::InProgress);

    let worker_att_text = format!(
        "{ATTENTION_START_MARKER}{{\"severity\":\"approval\",\"title\":\"Drop legacy table\",\"question\":\"Can we drop old_records table?\",\"context\":\"Migration 004\",\"options\":[\"Drop it\",\"Keep it\"]}}{ATTENTION_END_MARKER}"
    );

    engine.handle_live_worker_finished(
        &fx.worker_session_id,
        &fx.sub_id,
        &fx.repo_id,
        true,
        &worker_att_text,
        None,
    );
    let assess_sid = fx.launched.lock().unwrap()[0].session_id.clone();

    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_sid,
        success: true,
        final_text: String::new(),
        structured_output: Some(json!({
            "decision": "ask_human",
            "reason": "Destructive schema change requires operator approval.",
            "worker_instruction": null,
            "decision_to_record": null,
            "attention_request": {
                "severity": "approval",
                "title": "SIX-99: Approve dropping legacy table?",
                "question": "Approve destructive migration dropping `old_records`?",
                "context": "Verified `old_records` is still referenced by backup scripts.",
                "options": ["Keep table for now", "Approve dropping table"]
            }
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    let pending = engine.state().pending_attentions(None);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].title, "SIX-99: Approve dropping legacy table?");
    assert!(pending[0].context.contains("Destructive schema change"));
    assert!(pending[0].context.contains("Migration 004"));
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::WaitingHuman
    );
}

#[test]
fn worker_failure_assessment_auto_recovers_transient_error_and_escalates_env_error() {
    let (fx, mut engine) = setup_assessment_fixture("worker-fail", IssueStatus::InProgress);

    // 1) Transient failure -> assessor returns "handle" -> worker auto-resumes without human attention.
    engine.handle_live_worker_finished(
        &fx.worker_session_id,
        &fx.sub_id,
        &fx.repo_id,
        false,
        "",
        Some("temporary lock contention on target/debug".into()),
    );
    assert!(engine.state().pending_attentions(None).is_empty());
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::InProgress
    );

    let assess_sid_1 = fx.launched.lock().unwrap()[0].session_id.clone();
    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_sid_1,
        success: true,
        final_text: String::new(),
        structured_output: Some(json!({
            "decision": "handle",
            "reason": "Transient cargo build lock contention; safe to resume.",
            "worker_instruction": "Retry `cargo test` now that the lock cleared and finish committing.",
            "decision_to_record": null,
            "attention_request": null
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    assert!(engine.state().pending_attentions(None).is_empty());
    {
        let specs = fx.launched.lock().unwrap();
        assert_eq!(specs.len(), 2);
        assert_eq!(specs[1].role, SessionRole::SubWorker);
        assert!(specs[1].prompt.contains("Retry `cargo test`"));
    }

    // 2) Environmental error (auth expired) -> assessor returns "ask_human" -> WaitingHuman + AttentionRequest.
    engine.handle_live_worker_finished(
        &fx.worker_session_id,
        &fx.sub_id,
        &fx.repo_id,
        false,
        "",
        Some("401 Unauthorized: API key expired".into()),
    );
    let assess_sid_2 = fx.launched.lock().unwrap()[2].session_id.clone();
    fx.events.lock().unwrap().push(RunnerEvent::Finished {
        session_id: assess_sid_2,
        success: true,
        final_text: String::new(),
        structured_output: Some(json!({
            "decision": "ask_human",
            "reason": "Authentication error requires the operator to refresh credentials.",
            "worker_instruction": null,
            "decision_to_record": null,
            "attention_request": {
                "severity": "blocker",
                "title": "SIX-99: API credentials expired",
                "question": "Refresh API credentials and resume the worker?",
                "context": "Worker failed with 401 Unauthorized.",
                "options": ["Resume after refreshing credentials"]
            }
        })),
        error: None,
    });
    engine.dispatch(Command::Tick).unwrap();

    let pending = engine.state().pending_attentions(None);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].title, "SIX-99: API credentials expired");
    assert!(pending[0].context.contains("401 Unauthorized"));
    assert_eq!(
        engine.state().issue_by_id(&fx.sub_id).unwrap().status,
        IssueStatus::WaitingHuman
    );
}

#[test]
fn assessment_launch_failure_immediately_falls_back_to_human() {
    let (fx, mut engine) = setup_assessment_fixture("launch-fail", IssueStatus::InReview);
    *fx.fail_launch_prefix.lock().unwrap() = Some("assess-".into());

    let snap = GhPrSnapshot {
        url: fx.pr_url.clone(),
        state: GhPrState::Open,
        feedback: vec![GhPrFeedbackItem {
            id: "comment:IC_LAUNCH_FAIL".into(),
            kind: GhPrFeedbackKind::IssueComment,
            author: "reviewer".into(),
            body: "Please rename variable".into(),
            path: None,
            line: None,
            created_at: None,
        }],
    };
    assert!(engine.apply_pr_poll_snapshot(&fx.sub_id, &fx.repo_id, "SIX-99", &fx.pr_url, snap));

    // When launching the assessment agent fails synchronously, kura falls back directly to human.
    let pending = engine.state().pending_attentions(None);
    assert_eq!(pending.len(), 1);
    assert!(pending[0].context.contains("Please rename variable"));
}
