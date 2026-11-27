use super::*;
use crate::sandbox::{AgentSandbox, KURA_MANAGED_ENV};

fn sample_hook(
    session_id: &str,
    event: ExternalHookEventKind,
    cwd: &str,
) -> ExternalHookPayload {
    ExternalHookPayload {
        backend: AgentBackend::ClaudeCode,
        external_session_id: session_id.into(),
        event,
        cwd: cwd.into(),
        branch: None,
        git_common_dir: None,
        transcript_path: None,
        model: None,
        prompt: None,
        tool_name: None,
        tool_summary: None,
        message: None,
        notification_type: None,
        pid: Some(std::process::id()),
        rex_block_id: Some("block:ext-1".into()),
        rex_session_id: Some("session:rex-1".into()),
        tmux_pane: None,
        token_usage: None,
    }
}

#[test]
fn external_hook_lifecycle_links_issue_tracks_phases_and_usage() {
    let mut engine = KuraEngine::with_demo_data();
    let target_issue = engine
        .state()
        .issues
        .iter()
        .find(|i| !i.is_archived())
        .cloned()
        .unwrap();
    let repo_path = engine
        .state()
        .repo_by_id(&target_issue.repo_id)
        .unwrap()
        .local_path
        .clone();

    // 1. SessionStart -> registered as External & idle (Paused)
    let mut start = sample_hook("claude-ext-1", ExternalHookEventKind::SessionStart, &repo_path);
    start.branch = Some(format!("feat/{}-refactor", target_issue.key.to_lowercase()));
    engine
        .dispatch(Command::ReportExternalHook(Box::new(start)))
        .unwrap();

    let sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.external_session_id.as_deref() == Some("claude-ext-1"))
        .expect("external session created");
    assert_eq!(sess.role, SessionRole::External);
    assert_eq!(sess.issue_id, target_issue.id);
    assert_eq!(sess.repo_id, target_issue.repo_id);
    assert_eq!(sess.status, SessionStatus::Paused);
    assert!(engine.state().is_external_session_idle(sess));
    assert!(
        engine
            .state()
            .active_external_session_for_issue(&target_issue.id)
            .is_some()
    );
    let meta = engine.state().external_meta(&sess.id).unwrap();
    assert_eq!(meta.rex_block_id.as_deref(), Some("block:ext-1"));
    assert_eq!(meta.rex_session_id.as_deref(), Some("session:rex-1"));

    // 2. UserPromptSubmit -> Running, summary captured
    let mut prompt = sample_hook(
        "claude-ext-1",
        ExternalHookEventKind::UserPromptSubmit,
        &repo_path,
    );
    prompt.prompt = Some("Fix flaky webhook retry logic\nwith extra details".into());
    engine
        .dispatch(Command::ReportExternalHook(Box::new(prompt)))
        .unwrap();

    let sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.external_session_id.as_deref() == Some("claude-ext-1"))
        .unwrap();
    assert_eq!(sess.status, SessionStatus::Running);
    assert!(!engine.state().is_external_session_idle(sess));
    assert_eq!(
        sess.progress.current_summary.as_deref(),
        Some("Fix flaky webhook retry logic")
    );

    // 3. PreToolUse (Edit) -> Implementing phase
    let mut tool = sample_hook("claude-ext-1", ExternalHookEventKind::PreToolUse, &repo_path);
    tool.tool_name = Some("Edit".into());
    tool.tool_summary = Some("Edit: src/webhook.rs".into());
    engine
        .dispatch(Command::ReportExternalHook(Box::new(tool)))
        .unwrap();
    let sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.external_session_id.as_deref() == Some("claude-ext-1"))
        .unwrap();
    assert_eq!(sess.progress.phase, SessionPhase::Implementing);

    // 4. PermissionRequest -> WaitingHuman with blocker note
    let mut perm = sample_hook(
        "claude-ext-1",
        ExternalHookEventKind::PermissionRequest,
        &repo_path,
    );
    perm.tool_name = Some("Bash".into());
    perm.tool_summary = Some("Bash: cargo test".into());
    engine
        .dispatch(Command::ReportExternalHook(Box::new(perm)))
        .unwrap();
    let sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.external_session_id.as_deref() == Some("claude-ext-1"))
        .unwrap();
    assert_eq!(sess.status, SessionStatus::WaitingHuman);
    assert_eq!(
        sess.progress.blocker_note.as_deref(),
        Some("Bash: cargo test")
    );

    // 5. Stop -> Idle (Paused) + token usage & final report captured
    let mut stop = sample_hook("claude-ext-1", ExternalHookEventKind::Stop, &repo_path);
    stop.model = Some("claude-opus-4-6".into());
    stop.message = Some("All webhook tests pass.".into());
    stop.token_usage = Some(TokenUsage {
        input_tokens: 1_000,
        output_tokens: 500,
        cache_creation_input_tokens: 200,
        cache_read_input_tokens: 3_000,
        cost_usd: 0.0,
    });
    engine
        .dispatch(Command::ReportExternalHook(Box::new(stop)))
        .unwrap();
    let sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.external_session_id.as_deref() == Some("claude-ext-1"))
        .unwrap();
    assert_eq!(sess.status, SessionStatus::Paused);
    assert!(engine.state().is_external_session_idle(sess));
    assert_eq!(sess.model, "claude-opus-4-6");
    assert_eq!(sess.tokens_used, 4_700);
    assert_eq!(sess.final_report.as_deref(), Some("All webhook tests pass."));

    // 6. SessionEnd -> Completed
    let end = sample_hook("claude-ext-1", ExternalHookEventKind::SessionEnd, &repo_path);
    engine
        .dispatch(Command::ReportExternalHook(Box::new(end)))
        .unwrap();
    let sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.external_session_id.as_deref() == Some("claude-ext-1"))
        .unwrap();
    assert_eq!(sess.status, SessionStatus::Completed);
    assert!(!engine.state().is_external_session_idle(sess));
    assert_eq!(sess.progress_pct, 100);
}

#[test]
fn external_issue_key_matching_respects_token_boundaries() {
    assert!(super::super::external::contains_issue_key_token(
        "feat/six-123-auth",
        "six-123"
    ));
    assert!(!super::super::external::contains_issue_key_token(
        "feat/six-123-auth",
        "six-12"
    ));
    assert!(!super::super::external::contains_issue_key_token(
        "prefixsix-123",
        "six-123"
    ));
}

#[test]
fn unlinked_external_session_dismiss_and_dead_pid_reaping() {
    let mut engine = KuraEngine::with_demo_data();
    let mut hook = sample_hook(
        "ext-unlinked-1",
        ExternalHookEventKind::UserPromptSubmit,
        "/tmp/unregistered-project",
    );
    hook.branch = Some("main".into());
    hook.prompt = Some("Inspect logs".into());
    // Use an unreachable PID to exercise dead-process reaping.
    hook.pid = Some(999_999_999);
    engine
        .dispatch(Command::ReportExternalHook(Box::new(hook)))
        .unwrap();

    let sess = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.external_session_id.as_deref() == Some("ext-unlinked-1"))
        .unwrap()
        .clone();
    assert!(sess.issue_id.0.is_empty());
    assert_eq!(sess.repo_id, RepoId("external:unregistered-project".into()));
    assert_eq!(
        engine.state().session_display_key(&sess),
        "EXT:unregistered-project"
    );
    assert_eq!(sess.status, SessionStatus::Running);

    // Dead PID is reaped into Completed.
    assert!(engine.reap_dead_external_sessions());
    let reaped = engine
        .state()
        .sessions
        .iter()
        .find(|s| s.id == sess.id)
        .unwrap();
    assert_eq!(reaped.status, SessionStatus::Completed);

    // Dismiss removes both session and metadata.
    engine
        .dispatch(Command::DismissExternalSession {
            session_id: sess.id.clone(),
        })
        .unwrap();
    assert!(engine.state().sessions.iter().all(|s| s.id != sess.id));
    assert!(engine.state().external_meta(&sess.id).is_none());
}

#[test]
fn sqlite_store_persists_external_session_meta_round_trip() {
    let mut engine = KuraEngine::with_demo_data();
    let mut hook = sample_hook("ext-persist-1", ExternalHookEventKind::Stop, "/tmp/demo-app");
    hook.branch = Some("feat/experiment".into());
    hook.tmux_pane = Some("%42".into());
    engine
        .dispatch(Command::ReportExternalHook(Box::new(hook)))
        .unwrap();

    let mut store = SqliteStore::open_in_memory().unwrap();
    store.save(engine.state()).unwrap();
    let loaded = store.load().unwrap();

    let sess = loaded
        .sessions
        .iter()
        .find(|s| s.external_session_id.as_deref() == Some("ext-persist-1"))
        .expect("external session persisted");
    let meta = loaded.external_meta(&sess.id).expect("external meta persisted");
    assert_eq!(meta.cwd, "/tmp/demo-app");
    assert_eq!(meta.branch.as_deref(), Some("feat/experiment"));
    assert_eq!(meta.rex_block_id.as_deref(), Some("block:ext-1"));
    assert_eq!(meta.tmux_pane.as_deref(), Some("%42"));
    assert!(meta.idle);
}

#[test]
fn sandbox_command_marks_managed_agents_with_kura_managed_env() {
    let sandbox = AgentSandbox::new(crate::SandboxConfig::default());
    let spec = AgentLaunchSpec {
        session_id: SessionId("s-1".into()),
        issue_id: IssueId("i-1".into()),
        repo_id: RepoId("r-1".into()),
        role: SessionRole::SubWorker,
        working_dir: ".".into(),
        repo_dir: ".".into(),
        model: "opus".into(),
        effort: None,
        permission_mode: "acceptEdits".into(),
        prompt: "hi".into(),
        one_shot: false,
        json_schema: None,
        append_system_prompt: None,
        resume_session_id: None,
        max_budget_usd: None,
        builtin_tools: None,
        mcp_config_json: None,
        allowed_tools: vec![],
        permission_prompts: None,
        add_dirs: vec![],
        skill: None,
    };
    let cmd = sandbox.command("claude", vec![], &spec);
    let has_managed_env = cmd.get_envs().any(|(k, v)| {
        k == KURA_MANAGED_ENV && v.and_then(|s| s.to_str()) == Some("1")
    });
    assert!(has_managed_env);
}
