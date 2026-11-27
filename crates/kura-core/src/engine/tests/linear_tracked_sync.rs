use super::*;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn spawn_mock_linear_graphql(
    responses: Vec<(u16, Value)>,
) -> (String, Arc<Mutex<Vec<Value>>>, std::thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let recorded_clone = Arc::clone(&recorded);
    let handle = std::thread::spawn(move || {
        for (status_code, response) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let header_end = loop {
                let n = stream.read(&mut tmp).unwrap();
                if n == 0 {
                    break 0;
                }
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let headers = String::from_utf8_lossy(&buf[..header_end]);
            let content_len: usize = headers
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    k.eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);
            while buf.len() < header_end + content_len {
                let n = stream.read(&mut tmp).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }
            let body_json: Value =
                serde_json::from_slice(&buf[header_end..header_end + content_len]).unwrap();
            recorded_clone.lock().unwrap().push(body_json);

            let resp_body = serde_json::to_string(&response).unwrap();
            let reason = if status_code == 200 { "OK" } else { "Error" };
            let resp = format!(
                "HTTP/1.1 {status_code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_body.len(),
                resp_body
            );
            stream.write_all(resp.as_bytes()).unwrap();
        }
    });
    (format!("http://{addr}/graphql"), recorded, handle)
}

fn wait_for_sync_complete(engine: &mut KuraEngine) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while engine.is_syncing() && Instant::now() < deadline {
        engine.dispatch(Command::Tick).unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!engine.is_syncing(), "Linear sync did not finish in time");
}

#[test]
fn live_sync_refreshes_currently_synced_issues_moved_to_done_or_canceled_on_linear() {
    let (mut engine, push_rx) = linear_push_test_engine();

    let mut parent = linear_test_issue("p-1", IssueStatus::InReview);
    parent.key = "ENG-1".into();
    parent.title = "Old parent title".into();
    parent.linear_fields = Some(LinearFields {
        state_name: "In Review".into(),
        priority: 3,
        assignee: Some("Alice".into()),
        labels: vec!["kura".into()],
    });

    let mut sub = linear_test_issue("s-1", IssueStatus::InProgress);
    sub.key = "ENG-2".into();
    sub.kind = IssueKind::Sub {
        parent_id: IssueId("p-1".into()),
    };
    sub.linear_fields = Some(LinearFields {
        state_name: "In Progress".into(),
        priority: 3,
        assignee: None,
        labels: vec![],
    });

    let mut already_archived = linear_test_issue("p-old", IssueStatus::Archived);
    already_archived.key = "ENG-0".into();

    engine.state.issues.push(parent);
    engine.state.issues.push(sub);
    engine.state.issues.push(already_archived);
    engine.state.parent_contexts.push(ParentContext {
        issue_id: IssueId("p-1".into()),
        state: ParentState::Sleeping,
        summary: "working".into(),
        plan: vec![],
        decisions: vec![],
        messages: vec![],
        wake_count: 1,
        total_tokens: 0,
        last_woke_reason: None,
        last_woke_at: None,
        awake_ticks_remaining: 0,
    });
    engine.state.attentions.push(AttentionRequest {
        id: AttentionId("att-1".into()),
        issue_id: IssueId("s-1".into()),
        session_id: SessionId("sess-1".into()),
        repo_id: RepoId("repo-1".into()),
        role: SessionRole::SubWorker,
        severity: AttentionSeverity::Decision,
        title: "Need input".into(),
        question: "Proceed?".into(),
        context: String::new(),
        options: vec!["Yes".into()],
        created_at: Utc::now(),
        status: AttentionStatus::Pending,
    });

    // Establish status baseline before sync
    engine.dispatch(Command::Tick).unwrap();
    assert!(push_rx.try_recv().is_err());

    let open_resp = json!({
        "data": {
            "issues": {
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": []
            }
        }
    });
    let tracked_resp = json!({
        "data": {
            "issues": {
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [
                    {
                        "id": "p-1",
                        "identifier": "ENG-1",
                        "title": "Completed parent title",
                        "description": "Merged in Linear",
                        "url": "https://linear.app/acme/issue/ENG-1",
                        "branchName": "feat/eng-1",
                        "priority": 1,
                        "archivedAt": null,
                        "trashed": false,
                        "parent": null,
                        "assignee": { "name": "Bob" },
                        "team": { "key": "ENG" },
                        "state": { "name": "Done", "type": "completed" },
                        "labels": { "nodes": [{ "name": "kura" }, { "name": "released" }] }
                    },
                    {
                        "id": "s-1",
                        "identifier": "ENG-2",
                        "title": "Canceled sub",
                        "description": "Superseded",
                        "url": "https://linear.app/acme/issue/ENG-2",
                        "branchName": null,
                        "priority": 4,
                        "archivedAt": null,
                        "trashed": false,
                        "parent": {
                            "id": "p-1",
                            "team": { "key": "ENG" },
                            "labels": { "nodes": [{ "name": "kura" }] }
                        },
                        "assignee": null,
                        "team": { "key": "ENG" },
                        "state": { "name": "Canceled", "type": "canceled" },
                        "labels": { "nodes": [] }
                    }
                ]
            }
        }
    });
    // Subsequent sync after archiving must only make the open query (no tracked IDs left).
    let second_open_resp = open_resp.clone();

    let (endpoint, recorded, handle) = spawn_mock_linear_graphql(vec![
        (200, open_resp),
        (200, tracked_resp),
        (200, second_open_resp),
    ]);
    if let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear.by_workspace.insert(
            None,
            LinearClient::with_endpoint("test-key".into(), endpoint).unwrap(),
        );
    }

    engine.dispatch(Command::SyncLinear).unwrap();
    wait_for_sync_complete(&mut engine);

    let updated_parent = engine.state().issue_by_id(&IssueId("p-1".into())).unwrap();
    assert_eq!(updated_parent.status, IssueStatus::Archived);
    assert_eq!(updated_parent.title, "Completed parent title");
    assert_eq!(updated_parent.description, "Merged in Linear");
    assert_eq!(
        updated_parent.linear_fields,
        Some(LinearFields {
            state_name: "Done".into(),
            priority: 1,
            assignee: Some("Bob".into()),
            labels: vec!["kura".into(), "released".into()],
        })
    );
    assert_eq!(
        engine
            .state()
            .parent_context(&IssueId("p-1".into()))
            .unwrap()
            .state,
        ParentState::Completed
    );

    let updated_sub = engine.state().issue_by_id(&IssueId("s-1".into())).unwrap();
    assert_eq!(updated_sub.status, IssueStatus::Archived);
    assert_eq!(updated_sub.title, "Canceled sub");
    assert_eq!(
        updated_sub
            .linear_fields
            .as_ref()
            .map(|f| f.state_name.as_str()),
        Some("Canceled")
    );
    assert!(
        engine
            .state()
            .pending_attention_for_issue(&IssueId("s-1".into()))
            .is_none()
    );
    assert!(
        push_rx.try_recv().is_err(),
        "syncing Done/Canceled from Linear must not echo a status push back"
    );

    // Second sync should NOT re-query already-archived issues (p-old, p-1, s-1).
    engine.dispatch(Command::SyncLinear).unwrap();
    wait_for_sync_complete(&mut engine);
    handle.join().unwrap();

    let requests = recorded.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[1]["variables"]["filter"],
        json!({ "id": { "in": ["p-1", "s-1"] } })
    );
}

#[test]
fn failed_tracked_refresh_preserves_existing_issues_without_archiving() {
    let (mut engine, _push_rx) = linear_push_test_engine();
    let mut parent = linear_test_issue("p-1", IssueStatus::InProgress);
    parent.linear_fields = Some(LinearFields {
        state_name: "In Progress".into(),
        ..Default::default()
    });
    engine.state.issues.push(parent);

    let open_resp = json!({
        "data": {
            "issues": {
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": []
            }
        }
    });
    let error_resp = json!({
        "errors": [{ "message": "transient Linear failure" }]
    });

    let (endpoint, _recorded, handle) =
        spawn_mock_linear_graphql(vec![(200, open_resp), (200, error_resp)]);
    if let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear.by_workspace.insert(
            None,
            LinearClient::with_endpoint("test-key".into(), endpoint).unwrap(),
        );
    }

    engine.dispatch(Command::SyncLinear).unwrap();
    wait_for_sync_complete(&mut engine);
    handle.join().unwrap();

    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|e| e.message.contains("transient Linear failure"))
    );
}

#[test]
fn multi_workspace_sync_queries_only_each_workspaces_tracked_issue_ids() {
    let cfg: KuraConfig = toml::from_str(
        r#"
[linear]
api_key_env = "KURA_TEST_UNSET_KEY"
sync_interval_secs = 0

[linear.workspaces.work]
api_key_env = "KURA_TEST_UNSET_WORK_KEY"

[[repos]]
id = "personal"
name = "personal"
path = "/tmp/personal"
linear_team = "SIX"

[[repos]]
id = "company"
name = "company"
path = "/tmp/company"
linear_workspace = "work"
linear_team = "ENG"
"#,
    )
    .unwrap();
    let store = SqliteStore::open_in_memory().unwrap();
    let mut engine =
        KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(WorkspaceTestRunner))
            .unwrap();

    let mut personal_issue = linear_test_issue("six-1", IssueStatus::InProgress);
    personal_issue.repo_id = RepoId("personal".into());
    let mut work_issue = linear_test_issue("eng-1", IssueStatus::InReview);
    work_issue.repo_id = RepoId("company".into());
    engine.state.issues.push(personal_issue);
    engine.state.issues.push(work_issue);

    let empty_open = json!({
        "data": {
            "issues": {
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": []
            }
        }
    });
    let personal_tracked = json!({
        "data": {
            "issues": {
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [{
                    "id": "six-1",
                    "identifier": "SIX-1",
                    "title": "Done personal",
                    "description": null,
                    "url": "https://linear.app/p/SIX-1",
                    "branchName": null,
                    "priority": 0,
                    "archivedAt": null,
                    "trashed": false,
                    "parent": null,
                    "assignee": null,
                    "team": { "key": "SIX" },
                    "state": { "name": "Done", "type": "completed" },
                    "labels": { "nodes": [] }
                }]
            }
        }
    });
    let work_tracked = json!({
        "data": {
            "issues": {
                "pageInfo": { "hasNextPage": false, "endCursor": null },
                "nodes": [{
                    "id": "eng-1",
                    "identifier": "ENG-1",
                    "title": "Released work",
                    "description": null,
                    "url": "https://linear.app/w/ENG-1",
                    "branchName": null,
                    "priority": 0,
                    "archivedAt": null,
                    "trashed": false,
                    "parent": null,
                    "assignee": null,
                    "team": { "key": "ENG" },
                    "state": { "name": "Released", "type": "completed" },
                    "labels": { "nodes": [] }
                }]
            }
        }
    });

    let (personal_url, personal_reqs, personal_handle) =
        spawn_mock_linear_graphql(vec![(200, empty_open.clone()), (200, personal_tracked)]);
    let (work_url, work_reqs, work_handle) =
        spawn_mock_linear_graphql(vec![(200, empty_open), (200, work_tracked)]);

    if let EngineMode::Live { linear, .. } = &mut engine.mode {
        linear.by_workspace.insert(
            None,
            LinearClient::with_endpoint("key-default".into(), personal_url).unwrap(),
        );
        linear.by_workspace.insert(
            Some("work".into()),
            LinearClient::with_endpoint("key-work".into(), work_url).unwrap(),
        );
    }

    engine.dispatch(Command::SyncLinear).unwrap();
    wait_for_sync_complete(&mut engine);
    personal_handle.join().unwrap();
    work_handle.join().unwrap();

    assert_eq!(
        personal_reqs.lock().unwrap()[1]["variables"]["filter"],
        json!({ "id": { "in": ["six-1"] } })
    );
    assert_eq!(
        work_reqs.lock().unwrap()[1]["variables"]["filter"],
        json!({ "id": { "in": ["eng-1"] } })
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("six-1".into()))
            .unwrap()
            .linear_fields
            .as_ref()
            .map(|f| f.state_name.as_str()),
        Some("Done")
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("eng-1".into()))
            .unwrap()
            .linear_fields
            .as_ref()
            .map(|f| f.state_name.as_str()),
        Some("Released")
    );
}

#[test]
fn idle_in_progress_issues_follow_linear_status_instead_of_staying_stuck_in_running() {
    let (mut engine, push_rx) = linear_push_test_engine();

    let mut parent_review = linear_test_issue("p-rev", IssueStatus::InProgress);
    parent_review.key = "PF-1067".into();
    let mut parent_todo = linear_test_issue("p-todo", IssueStatus::InProgress);
    parent_todo.key = "PF-898".into();
    let mut parent_backlog = linear_test_issue("p-back", IssueStatus::InProgress);
    parent_backlog.key = "PF-1042".into();
    let mut sub_review = linear_test_issue("s-rev", IssueStatus::InProgress);
    sub_review.key = "TDA-3352".into();
    sub_review.kind = IssueKind::Sub {
        parent_id: IssueId("p-rev".into()),
    };

    engine.state.issues.extend([
        parent_review.clone(),
        parent_todo.clone(),
        parent_backlog.clone(),
        sub_review.clone(),
    ]);
    // Sleeping parent with no active workers must still follow Linear when moved back to Backlog.
    engine.state.parent_contexts.push(ParentContext {
        issue_id: IssueId("p-back".into()),
        state: ParentState::Sleeping,
        summary: "idle".into(),
        plan: vec![],
        decisions: vec![],
        messages: vec![],
        wake_count: 1,
        total_tokens: 0,
        last_woke_reason: None,
        last_woke_at: None,
        awake_ticks_remaining: 0,
    });
    engine.dispatch(Command::Tick).unwrap();
    assert!(push_rx.try_recv().is_err());

    let sync_tx = match &engine.mode {
        EngineMode::Live { sync_tx, .. } => sync_tx.clone(),
        _ => unreachable!(),
    };
    sync_tx
        .send(LinearSyncOutcome {
            issues: vec![
                Issue {
                    status: IssueStatus::InReview,
                    linear_fields: Some(LinearFields {
                        state_name: "In Review".into(),
                        ..Default::default()
                    }),
                    ..parent_review
                },
                Issue {
                    status: IssueStatus::Ready,
                    linear_fields: Some(LinearFields {
                        state_name: "Todo".into(),
                        ..Default::default()
                    }),
                    ..parent_todo
                },
                Issue {
                    status: IssueStatus::Backlog,
                    linear_fields: Some(LinearFields {
                        state_name: "Backlog".into(),
                        ..Default::default()
                    }),
                    ..parent_backlog
                },
                Issue {
                    status: IssueStatus::InReview,
                    linear_fields: Some(LinearFields {
                        state_name: "In Review".into(),
                        ..Default::default()
                    }),
                    ..sub_review
                },
            ],
            synced_repo_ids: HashSet::from([RepoId("repo-1".into())]),
            errors: Vec::new(),
        })
        .unwrap();
    engine.dispatch(Command::Tick).unwrap();

    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-rev".into()))
            .unwrap()
            .status,
        IssueStatus::InReview
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-todo".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-back".into()))
            .unwrap()
            .status,
        IssueStatus::Backlog
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("s-rev".into()))
            .unwrap()
            .status,
        IssueStatus::InReview
    );
    assert!(
        push_rx.try_recv().is_err(),
        "Linear-originated status transitions must not echo back to Linear"
    );
}

#[test]
fn active_local_runtime_status_is_still_preserved_during_linear_sync() {
    let (mut engine, _push_rx) = linear_push_test_engine();
    let now = Utc::now();

    // 1) Sub-issue with an active Running worker stays InProgress even when Linear says Todo.
    let worker_issue = linear_test_issue("w-1", IssueStatus::InProgress);
    // 2) Parent with an Awake ParentOrchestrator stays InProgress even when Linear says Todo.
    let awake_parent = linear_test_issue("p-awake", IssueStatus::InProgress);
    // 3) Local InReview issue with review_summary stays InReview when Linear still says InProgress,
    //    but follows Linear if moved back to Todo.
    let mut local_review = linear_test_issue("r-local", IssueStatus::InReview);
    local_review.review_summary = Some(ReviewSummary::default());
    // 4) Linear-only InReview issue (no local review/PR) follows Linear back to InProgress.
    let linear_review = linear_test_issue("r-linear", IssueStatus::InReview);

    engine.state.issues.extend([
        worker_issue.clone(),
        awake_parent.clone(),
        local_review.clone(),
        linear_review.clone(),
    ]);
    engine.state.sessions.push(AgentSession {
        id: SessionId("sess-w1".into()),
        issue_id: IssueId("w-1".into()),
        repo_id: RepoId("repo-1".into()),
        role: SessionRole::SubWorker,
        status: SessionStatus::Running,
        backend: AgentBackend::Simulated,
        model: "test".into(),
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
        progress: SessionProgress::default(),
    });
    engine.state.parent_contexts.push(ParentContext {
        issue_id: IssueId("p-awake".into()),
        state: ParentState::Awake,
        summary: "deciding".into(),
        plan: vec![],
        decisions: vec![],
        messages: vec![],
        wake_count: 1,
        total_tokens: 0,
        last_woke_reason: None,
        last_woke_at: None,
        awake_ticks_remaining: 3,
    });

    engine.merge_synced_issues(vec![
        Issue {
            status: IssueStatus::Ready,
            ..worker_issue.clone()
        },
        Issue {
            status: IssueStatus::Ready,
            ..awake_parent.clone()
        },
        Issue {
            status: IssueStatus::InProgress,
            ..local_review.clone()
        },
        Issue {
            status: IssueStatus::InProgress,
            ..linear_review.clone()
        },
    ]);

    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("w-1".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("p-awake".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("r-local".into()))
            .unwrap()
            .status,
        IssueStatus::InReview
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("r-linear".into()))
            .unwrap()
            .status,
        IssueStatus::InProgress
    );

    // Moving local_review explicitly back to Todo in Linear updates its status to Ready.
    engine.merge_synced_issues(vec![
        worker_issue,
        awake_parent,
        Issue {
            status: IssueStatus::Ready,
            ..local_review
        },
        linear_review,
    ]);
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("r-local".into()))
            .unwrap()
            .status,
        IssueStatus::Ready
    );
}
