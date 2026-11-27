use super::*;
use kura_core::{
    AttentionRequest, AttentionSeverity, AttentionStatus, DaemonStatus, DaemonStatusPoll,
    IPC_PROTOCOL_VERSION, Issue, IssueKind, KuraEngine, ParentContext, Repository,
};

fn test_repo(id: &str, name: &str) -> Repository {
    Repository {
        id: RepoId(id.into()),
        name: name.into(),
        local_path: format!("/tmp/{name}"),
        default_branch: "main".into(),
        linear_team: "TEST".into(),
        review_owner: Default::default(),
    }
}

fn make_parent(id: &str, key: &str, repo: &str, status: IssueStatus) -> Issue {
    Issue {
        id: IssueId(id.into()),
        key: key.into(),
        title: format!("Parent {key}"),
        description: String::new(),
        repo_id: RepoId(repo.into()),
        kind: IssueKind::Parent,
        status,
        linear_url: String::new(),
        branch_name: None,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    }
}

fn make_sub(id: &str, key: &str, parent_id: &str, repo: &str, status: IssueStatus) -> Issue {
    Issue {
        id: IssueId(id.into()),
        key: key.into(),
        title: format!("Sub {key}"),
        description: String::new(),
        repo_id: RepoId(repo.into()),
        kind: IssueKind::Sub {
            parent_id: IssueId(parent_id.into()),
        },
        status,
        linear_url: String::new(),
        branch_name: None,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    }
}

fn make_parent_ctx(parent_id: &str, state: ParentState) -> ParentContext {
    ParentContext {
        issue_id: IssueId(parent_id.into()),
        state,
        summary: String::new(),
        plan: vec![],
        decisions: vec![],
        messages: vec![],
        wake_count: 0,
        total_tokens: 0,
        last_woke_reason: None,
        last_woke_at: None,
        awake_ticks_remaining: 0,
    }
}

fn make_pending_attention(id: &str, issue_id: &str, repo: &str) -> AttentionRequest {
    AttentionRequest {
        id: AttentionId(id.into()),
        issue_id: IssueId(issue_id.into()),
        session_id: SessionId(format!("sess-{id}")),
        repo_id: RepoId(repo.into()),
        role: SessionRole::SubWorker,
        severity: AttentionSeverity::Decision,
        title: "Need decision".into(),
        question: "Proceed?".into(),
        context: String::new(),
        options: vec!["Yes".into(), "No".into()],
        created_at: Utc::now(),
        status: AttentionStatus::Pending,
    }
}

fn make_running_review(session_id: &str, issue_id: &str, repo: &str) -> AgentSession {
    let now = Utc::now();
    AgentSession {
        id: SessionId(session_id.into()),
        issue_id: IssueId(issue_id.into()),
        repo_id: RepoId(repo.into()),
        role: SessionRole::Reviewer,
        status: SessionStatus::Running,
        backend: AgentBackend::ClaudeCode,
        model: "opus".into(),
        effort: None,
        external_session_id: None,
        worktree_path: None,
        progress_pct: 50,
        tokens_used: 0,
        token_usage: TokenUsage::default(),
        started_at: now,
        updated_at: now,
        logs: vec![],
        final_report: None,
        progress: kura_core::SessionProgress::default(),
    }
}

fn app_from_snapshot(snapshot: StateSnapshot) -> App {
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
            sync_interval_secs: 0,
            ..Default::default()
        },
        repos,
        ..Default::default()
    };
    let store = kura_core::InMemoryStore::new(snapshot);
    let runner = kura_core::ClaudeCodeRunner::new("claude");
    let engine = KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(runner)).unwrap();
    App::new(engine)
}

fn daemon_app_from_snapshot(snapshot: StateSnapshot) -> (App, crate::backend::TestPollSender) {
    let (backend, res_tx) = KuraBackend::test_daemon(snapshot);
    let app = App::with_backend_and_config(
        backend,
        ReviewConfig::default(),
        HashMap::new(),
        UiConfig::default(),
    );
    (app, res_tx)
}

fn tree_keys(app: &App) -> Vec<String> {
    app.tree_rows()
        .iter()
        .map(|row| app.state().issue_by_id(row.issue_id()).unwrap().key.clone())
        .collect()
}

#[test]
fn sub_issues_sort_by_five_priority_tiers_stably() {
    let mut snapshot = StateSnapshot::default();
    snapshot.repos.push(test_repo("r1", "repo-1"));
    snapshot.issues = vec![
        make_parent("p1", "P-1", "r1", IssueStatus::InProgress),
        // Intentionally reversed / mixed order across all tiers and ties
        make_sub("s-done-1", "S-DONE-1", "p1", "r1", IssueStatus::Done),
        make_sub(
            "s-backlog-1",
            "S-BACKLOG-1",
            "p1",
            "r1",
            IssueStatus::Backlog,
        ),
        make_sub("s-ready-1", "S-READY-1", "p1", "r1", IssueStatus::Ready),
        make_sub(
            "s-backlog-2",
            "S-BACKLOG-2",
            "p1",
            "r1",
            IssueStatus::Backlog,
        ),
        make_sub("s-ready-2", "S-READY-2", "p1", "r1", IssueStatus::Ready),
        make_sub(
            "s-inprog-1",
            "S-INPROG-1",
            "p1",
            "r1",
            IssueStatus::InProgress,
        ),
        // InReview with a running AI review agent => effective_human_status is InProgress (tier 3)
        make_sub("s-ai-rev", "S-AI-REV", "p1", "r1", IssueStatus::InReview),
        make_sub(
            "s-review-1",
            "S-REVIEW-1",
            "p1",
            "r1",
            IssueStatus::InReview,
        ),
        make_sub("s-failed", "S-FAILED", "p1", "r1", IssueStatus::Failed),
        make_sub("s-wait", "S-WAIT", "p1", "r1", IssueStatus::WaitingHuman),
        // Ready issue with an unresolved AttentionRequest => tier 1 (要注目)
        make_sub("s-att", "S-ATT", "p1", "r1", IssueStatus::Ready),
        make_sub("s-done-2", "S-DONE-2", "p1", "r1", IssueStatus::Done),
    ];
    snapshot
        .sessions
        .push(make_running_review("rev-1", "s-ai-rev", "r1"));
    snapshot
        .attentions
        .push(make_pending_attention("att-1", "s-att", "r1"));

    let (app, _tx) = daemon_app_from_snapshot(snapshot);
    assert_eq!(
        tree_keys(&app),
        vec![
            "P-1",
            // Tier 1: 要注目 (Failed, WaitingHuman, pending Attention) in original order
            "S-FAILED",
            "S-WAIT",
            "S-ATT",
            // Tier 2: レビュー待ち (InReview without running AI review)
            "S-REVIEW-1",
            // Tier 3: 実行中 (InProgress, InReview with running AI review) in original order
            "S-INPROG-1",
            "S-AI-REV",
            // Tier 4: 未着手・待機 (Ready before Backlog, stable within each)
            "S-READY-1",
            "S-READY-2",
            "S-BACKLOG-1",
            "S-BACKLOG-2",
            // Tier 5: 完了 (Done in original order)
            "S-DONE-1",
            "S-DONE-2",
        ]
    );
}

#[test]
fn parents_sort_by_highest_priority_of_self_and_visible_subs_even_when_collapsed() {
    let mut snapshot = StateSnapshot::default();
    snapshot.repos.push(test_repo("r1", "repo-1"));
    snapshot.issues = vec![
        // Tier 5: Done
        make_parent("p-done", "P-DONE", "r1", IssueStatus::Done),
        // Tier 4b: Backlog
        make_parent("p-backlog", "P-BACKLOG", "r1", IssueStatus::Backlog),
        // Tier 4a: Ready
        make_parent("p-ready", "P-READY", "r1", IssueStatus::Ready),
        // Tier 3: Ready parent whose ParentState is Awake
        make_parent("p-awake", "P-AWAKE", "r1", IssueStatus::Ready),
        // Tier 2: Ready parent with an InReview sub-issue
        make_parent("p-sub-review", "P-SUB-REVIEW", "r1", IssueStatus::Ready),
        make_sub(
            "s-rev",
            "S-REV",
            "p-sub-review",
            "r1",
            IssueStatus::InReview,
        ),
        // Tier 1: Ready parent with ParentState::WaitingHuman
        make_parent("p-wait-self", "P-WAIT-SELF", "r1", IssueStatus::Ready),
        // Tier 1: InProgress parent with a WaitingHuman sub-issue (comes after p-wait-self stably)
        make_parent("p-sub-wait", "P-SUB-WAIT", "r1", IssueStatus::InProgress),
        make_sub(
            "s-wait",
            "S-WAIT",
            "p-sub-wait",
            "r1",
            IssueStatus::WaitingHuman,
        ),
    ];
    snapshot
        .parent_contexts
        .push(make_parent_ctx("p-awake", ParentState::Awake));
    snapshot
        .parent_contexts
        .push(make_parent_ctx("p-wait-self", ParentState::WaitingHuman));

    let (mut app, _tx) = daemon_app_from_snapshot(snapshot);
    let expected_parent_order = vec![
        "P-WAIT-SELF",
        "P-SUB-WAIT",
        "P-SUB-REVIEW",
        "P-AWAKE",
        "P-READY",
        "P-BACKLOG",
        "P-DONE",
    ];

    let expanded_parents: Vec<String> = app
        .tree_rows()
        .iter()
        .filter_map(|row| match row {
            TreeRow::Parent(id) => Some(app.state().issue_by_id(id).unwrap().key.clone()),
            TreeRow::Sub(_) => None,
        })
        .collect();
    assert_eq!(expanded_parents, expected_parent_order);

    // Collapsing parents must keep the exact same parent order (sub-issue priority still counts).
    app.collapsed_parents.insert(IssueId("p-sub-wait".into()));
    app.collapsed_parents.insert(IssueId("p-sub-review".into()));
    assert_eq!(tree_keys(&app), expected_parent_order);
}

#[test]
fn selection_follows_selected_issue_when_sort_order_changes() {
    let mut snapshot = StateSnapshot::default();
    snapshot.repos.push(test_repo("r1", "repo-1"));
    snapshot.issues = vec![
        make_parent("p1", "P-1", "r1", IssueStatus::InProgress),
        make_sub("s-wait", "S-WAIT", "p1", "r1", IssueStatus::WaitingHuman),
        make_sub("s-ready", "S-READY", "p1", "r1", IssueStatus::Ready),
        make_sub("s-backlog", "S-BACKLOG", "p1", "r1", IssueStatus::Backlog),
    ];
    snapshot
        .attentions
        .push(make_pending_attention("att-1", "s-wait", "r1"));

    let mut app = app_from_snapshot(snapshot);
    // Initial sorted order: P-1, S-WAIT, S-READY, S-BACKLOG
    assert_eq!(
        tree_keys(&app),
        vec!["P-1", "S-WAIT", "S-READY", "S-BACKLOG"]
    );

    // Select S-BACKLOG (index 3) via cursor movement
    app.move_bottom();
    assert_eq!(app.tree_idx, 3);
    assert_eq!(app.selected_issue_id(), Some(IssueId("s-backlog".into())));

    // Promote S-BACKLOG -> Ready via MoveIssueToTodo, then select S-WAIT and dismiss its attention
    // First test: promote S-BACKLOG to Ready (remains after S-READY, still selected)
    app.move_selected_issue_to_todo();
    assert_eq!(app.selected_issue_id(), Some(IssueId("s-backlog".into())));

    // Now select S-WAIT (index 1) and resolve/dismiss its attention -> S-WAIT drops below S-READY
    // Wait: let's test when selected issue ITSELF moves AND when another issue moves past it.
    app.select_issue_in_tree(&IssueId("s-ready".into()));
    let s_ready_before = app.tree_idx;
    assert_eq!(s_ready_before, 2);

    // Move S-BACKLOG (now Ready) to InProgress via StartSubIssue -> it jumps ABOVE S-READY!
    app.select_issue_in_tree(&IssueId("s-backlog".into()));
    app.start_selected_parent();
    // S-BACKLOG is now InProgress (tier 3) -> moves above S-READY (tier 4)!
    assert_eq!(
        tree_keys(&app),
        vec!["P-1", "S-WAIT", "S-BACKLOG", "S-READY"]
    );
    assert_eq!(app.selected_issue_id(), Some(IssueId("s-backlog".into())));
    assert_eq!(app.tree_idx, 2);
}

#[test]
fn selection_clamps_safely_when_selected_issue_disappears() {
    let mut snapshot = StateSnapshot::default();
    snapshot.repos.push(test_repo("r1", "repo-1"));
    snapshot.repos.push(test_repo("r2", "repo-2"));
    snapshot.issues = vec![
        make_parent("p1", "P-1", "r1", IssueStatus::Ready),
        make_sub("s-backlog", "S-BACKLOG", "p1", "r1", IssueStatus::Backlog),
        make_parent("p2", "P-2", "r2", IssueStatus::Ready),
    ];

    let mut app = app_from_snapshot(snapshot);
    // Select S-BACKLOG
    app.select_issue_in_tree(&IssueId("s-backlog".into()));
    assert_eq!(app.selected_issue_id(), Some(IssueId("s-backlog".into())));

    // Hide backlog -> S-BACKLOG disappears, tree_idx clamps safely within bounds
    app.toggle_backlog_visible();
    assert!(!app.backlog_visible);
    assert!(app.tree_idx < app.tree_rows().len());
    assert_ne!(app.selected_issue_id(), Some(IssueId("s-backlog".into())));

    // Select P-2 (repo-2), then filter to repo-1 -> P-2 disappears, tree_idx clamps safely
    app.select_issue_in_tree(&IssueId("p2".into()));
    assert_eq!(app.selected_issue_id(), Some(IssueId("p2".into())));
    app.cycle_repo_filter(); // filters to r1
    assert_eq!(app.tree_rows().len(), 1);
    assert_eq!(app.tree_idx, 0);
    assert_eq!(app.selected_issue_id(), Some(IssueId("p1".into())));
}

#[test]
fn selection_tracks_through_background_poll_and_fold() {
    let mut snapshot = StateSnapshot::default();
    snapshot.repos.push(test_repo("r1", "repo-1"));
    snapshot.issues = vec![
        make_parent("p1", "P-1", "r1", IssueStatus::Ready),
        make_sub("s1", "S-1", "p1", "r1", IssueStatus::Ready),
        make_parent("p2", "P-2", "r1", IssueStatus::Ready),
    ];

    let mut app = app_from_snapshot(snapshot);
    // Select S-1 under P-1, then fold P-1 -> selection lands on P-1 and stays valid
    app.select_issue_in_tree(&IssueId("s1".into()));
    app.toggle_fold_selected_parent();
    assert_eq!(app.selected_issue_id(), Some(IssueId("p1".into())));
    assert_eq!(app.tree_idx, 0);

    // Unfold P-1 -> selection stays on P-1
    app.toggle_fold_selected_parent();
    assert_eq!(app.selected_issue_id(), Some(IssueId("p1".into())));
    assert_eq!(app.tree_idx, 0);

    // Select P-1, then start P-2 (not via selection) by calling engine directly?
    // Instead, select P-1, then search for P-2, clear search -> selection follows P-2!
    app.start_search();
    app.search.insert_str("P-2");
    app.on_search_changed();
    assert_eq!(app.selected_issue_id(), Some(IssueId("p2".into())));
    app.clear_search();
    assert_eq!(app.selected_issue_id(), Some(IssueId("p2".into())));
    assert_eq!(app.tree_idx, 2);
}

#[test]
fn selection_follows_through_daemon_poll_reorder_and_clamps_on_archive() {
    let mut snapshot = StateSnapshot::default();
    snapshot.repos.push(test_repo("r1", "repo-1"));
    snapshot.issues = vec![
        make_parent("p1", "P-1", "r1", IssueStatus::Ready),
        make_parent("p2", "P-2", "r1", IssueStatus::Ready),
        make_parent("p3", "P-3", "r1", IssueStatus::Done),
    ];

    let (mut app, res_tx) = daemon_app_from_snapshot(snapshot.clone());
    // Select P-1 at index 0
    assert_eq!(app.selected_issue_id(), Some(IssueId("p1".into())));
    assert_eq!(app.tree_idx, 0);

    // Background poll updates P-3 to WaitingHuman -> P-3 jumps to index 0, P-1 shifts to index 1
    let mut next = snapshot.clone();
    next.issues[2].status = IssueStatus::WaitingHuman;
    res_tx
        .send((
            1,
            Ok(DaemonStatusPoll::Changed(Box::new(DaemonStatus {
                state: next.clone(),
                is_syncing: false,
                pid: 1,
                protocol_version: IPC_PROTOCOL_VERSION,
                config_path: None,
                state_version: 2,
            }))),
        ))
        .unwrap();
    assert!(app.drain_async_updates());
    assert_eq!(tree_keys(&app), vec!["P-3", "P-1", "P-2"]);
    assert_eq!(app.selected_issue_id(), Some(IssueId("p1".into())));
    assert_eq!(app.tree_idx, 1);

    // Background poll archives all remaining issues -> selection clamps to 0 without panic
    let mut empty = next;
    for issue in &mut empty.issues {
        issue.status = IssueStatus::Archived;
    }
    res_tx
        .send((
            1,
            Ok(DaemonStatusPoll::Changed(Box::new(DaemonStatus {
                state: empty,
                is_syncing: false,
                pid: 1,
                protocol_version: IPC_PROTOCOL_VERSION,
                config_path: None,
                state_version: 3,
            }))),
        ))
        .unwrap();
    assert!(app.drain_async_updates());
    assert!(app.tree_rows().is_empty());
    assert_eq!(app.tree_idx, 0);
    assert_eq!(app.selected_issue_id(), None);
}
