use super::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::time::Duration;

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

fn temp_rui_socket(label: &str) -> (PathBuf, PathBuf) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kr-{label}-{}-{n}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("c.sock");
    (dir, sock)
}

fn rui_test_engine(rui_enabled: bool, sock_path: &Path, pr_url: Option<&str>) -> KuraEngine {
    let cfg = KuraConfig {
        linear: crate::config::LinearConfig {
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        review: crate::config::ReviewConfig {
            rui_enabled,
            rui_socket_path: Some(sock_path.to_string_lossy().into_owned()),
            ..Default::default()
        },
        repos: vec![crate::config::RepoConfig {
            id: "repo-1".into(),
            name: "kura".into(),
            path: ".".into(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "ENG".into(),
            linear_label: None,
            review_mode: None,
            ..Default::default()
        }],
        ..Default::default()
    };

    let mut store = SqliteStore::open_in_memory().unwrap();
    let mut issue = linear_test_issue("sub-1", IssueStatus::InReview);
    issue.key = "ENG-42".into();
    issue.pr_url = pr_url.map(String::from);
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![issue],
            ..Default::default()
        })
        .unwrap();

    KuraEngine::live_with_backends(cfg, Box::new(store), Box::new(NoopRunner)).unwrap()
}

fn spawn_mock_rui_multi_server(
    sock_path: PathBuf,
    expected_requests: usize,
) -> (mpsc::Receiver<Value>, thread::JoinHandle<()>) {
    let listener = UnixListener::bind(&sock_path).unwrap();
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        for _ in 0..expected_requests {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let parsed: Value = serde_json::from_str(&line).unwrap();
            tx.send(parsed).unwrap();

            let mut reply = serde_json::to_vec(&json!({"done": {"message": "ok"}})).unwrap();
            reply.push(b'\n');
            stream.write_all(&reply).unwrap();
            stream.flush().unwrap();
        }
    });
    (rx, handle)
}

#[test]
fn pr_created_sends_refresh_and_notify_to_running_rui() {
    let (dir, sock) = temp_rui_socket("pr-created");
    let (rx, handle) = spawn_mock_rui_multi_server(sock.clone(), 2);

    let mut engine = rui_test_engine(true, &sock, None);
    let pr_url = "https://github.com/Sixeight/kura/pull/42";
    engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("sub-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "ENG-42".into(),
        result: Ok(pr_url.into()),
    });

    let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let second = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(first, json!("refresh"));
    assert_eq!(
        second,
        json!({"notify": {"message": "kura: PR #42 created (ENG-42)"}})
    );
    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("sub-1".into()))
            .unwrap()
            .pr_url
            .as_deref(),
        Some(pr_url)
    );

    handle.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn branch_pushed_sends_refresh_and_notify_to_running_rui() {
    let (dir, sock) = temp_rui_socket("branch-pushed");
    let (rx, handle) = spawn_mock_rui_multi_server(sock.clone(), 2);

    let pr_url = "https://github.com/Sixeight/kura/pull/99";
    let mut engine = rui_test_engine(true, &sock, Some(pr_url));
    engine.apply_review_job_result(ReviewJobResult::BranchPushed {
        issue_id: IssueId("sub-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "ENG-42".into(),
        result: Ok(()),
    });

    let first = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    let second = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(first, json!("refresh"));
    assert_eq!(
        second,
        json!({"notify": {"message": "kura: PR #99 updated (ENG-42)"}})
    );

    handle.join().unwrap();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn pr_created_and_branch_pushed_do_not_error_when_rui_is_not_running() {
    let (dir, missing_sock) = temp_rui_socket("missing");
    let mut engine = rui_test_engine(true, &missing_sock, None);
    let pr_url = "https://github.com/Sixeight/kura/pull/77";

    engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("sub-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "ENG-42".into(),
        result: Ok(pr_url.into()),
    });
    engine.apply_review_job_result(ReviewJobResult::BranchPushed {
        issue_id: IssueId("sub-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "ENG-42".into(),
        result: Ok(()),
    });

    assert_eq!(
        engine
            .state()
            .issue_by_id(&IssueId("sub-1".into()))
            .unwrap()
            .pr_url
            .as_deref(),
        Some(pr_url)
    );
    assert!(
        engine
            .state()
            .events
            .iter()
            .any(|e| e.message.contains("Updated PR branch for ENG-42"))
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rui_notifications_are_skipped_when_rui_disabled() {
    let (dir, sock) = temp_rui_socket("disabled");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();

    let mut engine = rui_test_engine(
        false,
        &sock,
        Some("https://github.com/Sixeight/kura/pull/55"),
    );
    engine.apply_review_job_result(ReviewJobResult::PrCreated {
        issue_id: IssueId("sub-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "ENG-42".into(),
        result: Ok("https://github.com/Sixeight/kura/pull/55".into()),
    });
    engine.apply_review_job_result(ReviewJobResult::BranchPushed {
        issue_id: IssueId("sub-1".into()),
        repo_id: RepoId("repo-1".into()),
        issue_key: "ENG-42".into(),
        result: Ok(()),
    });

    thread::sleep(Duration::from_millis(50));
    let err = listener.accept().unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::WouldBlock);

    let _ = fs::remove_dir_all(&dir);
}
