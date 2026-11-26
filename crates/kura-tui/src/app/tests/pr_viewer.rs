use super::actions::{PrViewerResolution, resolve_pr_viewer_in};
use super::*;
use kura_core::StateStore;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::time::Duration;

fn temp_sock_path(label: &str) -> (PathBuf, PathBuf) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kt-{label}-{}-{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let sock = dir.join("c.sock");
    (dir, sock)
}

fn spawn_mock_rui_open_pr(
    sock_path: PathBuf,
    reply: Value,
) -> (mpsc::Receiver<Value>, thread::JoinHandle<()>) {
    let listener = UnixListener::bind(&sock_path).unwrap();
    let (tx, rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        tx.send(serde_json::from_str(&line).unwrap()).unwrap();

        let mut payload = serde_json::to_vec(&reply).unwrap();
        payload.push(b'\n');
        stream.write_all(&payload).unwrap();
        stream.flush().unwrap();
    });
    (rx, handle)
}

#[test]
fn pr_viewer_command_takes_precedence_over_running_rui_and_fallbacks() {
    let (dir, sock) = temp_sock_path("cmd-priority");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();

    let bin_dir = TempBinDir::new("cmd-priority");
    bin_dir.add_file("rui", true);
    bin_dir.add_file("xdg-open", true);
    bin_dir.add_file("gh", true);

    let cfg = ReviewConfig {
        pr_viewer_command: Some("custom-viewer {pr_url}".into()),
        rui_enabled: true,
        rui_socket_path: Some(sock.to_string_lossy().into_owned()),
        ..Default::default()
    };

    let pr_url = "https://github.com/Sixeight/kura/pull/42";
    let res = resolve_pr_viewer_in(
        &cfg,
        "/tmp/wt",
        "/tmp/repo",
        "main",
        "feat/x",
        pr_url,
        "SIX-62",
        Some(bin_dir.0.as_os_str()),
    );

    match res {
        PrViewerResolution::Launch(launch) => {
            assert_eq!(launch.program, "sh");
            assert_eq!(launch.args[0], "-c");
            assert!(launch.args[1].contains("custom-viewer"));
            assert!(launch.args[1].contains(pr_url));
            assert!(launch.interactive);
        }
        other => panic!("expected Launch, got {other:?}"),
    }

    // Running rui socket must not have been contacted.
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn running_rui_receives_open_pr_without_launching_external_viewer() {
    let (dir, sock) = temp_sock_path("running-rui");
    let (rx, handle) =
        spawn_mock_rui_open_pr(sock.clone(), json!({"done": {"message": "Opened PR #42"}}));

    let bin_dir = TempBinDir::new("running-rui");
    bin_dir.add_file("rui", true);
    bin_dir.add_file("xdg-open", true);

    let cfg = ReviewConfig {
        rui_enabled: true,
        rui_socket_path: Some(sock.to_string_lossy().into_owned()),
        ..Default::default()
    };

    let pr_url = "https://github.com/Sixeight/kura/pull/42";
    let res = resolve_pr_viewer_in(
        &cfg,
        "/tmp/wt",
        "/tmp/repo",
        "main",
        "feat/x",
        pr_url,
        "SIX-62",
        Some(bin_dir.0.as_os_str()),
    );

    match res {
        PrViewerResolution::OpenedInRunningRui(msg) => assert_eq!(msg, "Opened PR #42"),
        other => panic!("expected OpenedInRunningRui, got {other:?}"),
    }
    let req = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(req, json!({"open_pr": {"pr": 42}}));

    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn not_running_rui_falls_back_to_launching_rui_binary_from_path() {
    let (dir, missing_sock) = temp_sock_path("rui-fallback-launch");
    let bin_dir = TempBinDir::new("rui-fallback-launch");
    bin_dir.add_file("rui", true);
    bin_dir.add_file("xdg-open", true);
    bin_dir.add_file("gh", true);

    let cfg = ReviewConfig {
        rui_enabled: true,
        rui_socket_path: Some(missing_sock.to_string_lossy().into_owned()),
        ..Default::default()
    };

    let pr_url = "https://github.com/Sixeight/kura/pull/42";
    let res = resolve_pr_viewer_in(
        &cfg,
        "/tmp/wt",
        "/tmp/repo",
        "main",
        "feat/x",
        pr_url,
        "SIX-62",
        Some(bin_dir.0.as_os_str()),
    );

    match res {
        PrViewerResolution::Launch(launch) => {
            assert_eq!(launch.program, "rui");
            assert_eq!(launch.args, vec![pr_url]);
            assert!(launch.interactive);
            assert_eq!(launch.working_dir, "/tmp/wt");
        }
        other => panic!("expected rui Launch, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_rui_binary_falls_back_to_browser_opener() {
    let (dir, missing_sock) = temp_sock_path("browser-fallback");
    let bin_dir = TempBinDir::new("browser-fallback");
    #[cfg(target_os = "macos")]
    bin_dir.add_file("open", true);
    #[cfg(not(target_os = "macos"))]
    bin_dir.add_file("xdg-open", true);
    bin_dir.add_file("gh", true);

    let cfg = ReviewConfig {
        rui_enabled: true,
        rui_socket_path: Some(missing_sock.to_string_lossy().into_owned()),
        ..Default::default()
    };

    let pr_url = "https://github.com/Sixeight/kura/pull/42";
    let res = resolve_pr_viewer_in(
        &cfg,
        "/tmp/wt",
        "/tmp/repo",
        "main",
        "feat/x",
        pr_url,
        "SIX-62",
        Some(bin_dir.0.as_os_str()),
    );

    match res {
        PrViewerResolution::Launch(launch) => {
            #[cfg(target_os = "macos")]
            assert_eq!(launch.program, "open");
            #[cfg(not(target_os = "macos"))]
            assert_eq!(launch.program, "xdg-open");
            assert_eq!(launch.args, vec![pr_url]);
            assert!(!launch.interactive);
        }
        other => panic!("expected browser Launch, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn missing_rui_and_browser_falls_back_to_gh_pr_view_web() {
    let (dir, missing_sock) = temp_sock_path("gh-fallback");
    let bin_dir = TempBinDir::new("gh-fallback");
    bin_dir.add_file("gh", true);

    let cfg = ReviewConfig {
        rui_enabled: true,
        rui_socket_path: Some(missing_sock.to_string_lossy().into_owned()),
        ..Default::default()
    };

    let pr_url = "https://github.com/Sixeight/kura/pull/42";
    let res = resolve_pr_viewer_in(
        &cfg,
        "/tmp/wt",
        "/tmp/repo",
        "main",
        "feat/x",
        pr_url,
        "SIX-62",
        Some(bin_dir.0.as_os_str()),
    );

    match res {
        PrViewerResolution::Launch(launch) => {
            assert_eq!(launch.program, "gh");
            assert_eq!(launch.args, vec!["pr", "view", "--web", pr_url]);
            assert!(!launch.interactive);
        }
        other => panic!("expected gh Launch, got {other:?}"),
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rui_disabled_skips_running_rui_and_rui_binary_falling_back_to_browser() {
    let (dir, sock) = temp_sock_path("rui-disabled");
    let listener = UnixListener::bind(&sock).unwrap();
    listener.set_nonblocking(true).unwrap();

    let bin_dir = TempBinDir::new("rui-disabled");
    bin_dir.add_file("rui", true);
    #[cfg(target_os = "macos")]
    bin_dir.add_file("open", true);
    #[cfg(not(target_os = "macos"))]
    bin_dir.add_file("xdg-open", true);

    let cfg = ReviewConfig {
        rui_enabled: false,
        rui_socket_path: Some(sock.to_string_lossy().into_owned()),
        ..Default::default()
    };

    let pr_url = "https://github.com/Sixeight/kura/pull/42";
    let res = resolve_pr_viewer_in(
        &cfg,
        "/tmp/wt",
        "/tmp/repo",
        "main",
        "feat/x",
        pr_url,
        "SIX-62",
        Some(bin_dir.0.as_os_str()),
    );

    match res {
        PrViewerResolution::Launch(launch) => {
            #[cfg(target_os = "macos")]
            assert_eq!(launch.program, "open");
            #[cfg(not(target_os = "macos"))]
            assert_eq!(launch.program, "xdg-open");
            assert_eq!(launch.args, vec![pr_url]);
            assert!(!launch.interactive);
        }
        other => panic!("expected browser Launch when rui disabled, got {other:?}"),
    }

    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn returns_unavailable_when_no_viewer_or_opener_exists() {
    let (dir, missing_sock) = temp_sock_path("unavailable");
    let empty_dir = TempBinDir::new("unavailable");

    let cfg = ReviewConfig {
        rui_enabled: true,
        rui_socket_path: Some(missing_sock.to_string_lossy().into_owned()),
        ..Default::default()
    };

    let res = resolve_pr_viewer_in(
        &cfg,
        "/tmp/wt",
        "/tmp/repo",
        "main",
        "feat/x",
        "https://github.com/Sixeight/kura/pull/42",
        "SIX-62",
        Some(empty_dir.0.as_os_str()),
    );
    assert!(matches!(res, PrViewerResolution::Unavailable));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn open_external_viewer_sends_open_pr_to_running_rui_and_sets_toast() {
    struct NoopRunner;
    impl kura_core::AgentRunner for NoopRunner {
        fn launch(
            &self,
            spec: &kura_core::AgentLaunchSpec,
        ) -> anyhow::Result<kura_core::RunnerHandle> {
            Ok(kura_core::RunnerHandle {
                session_id: spec.session_id.clone(),
                external_session_id: None,
                pid: None,
            })
        }
        fn stop(&self, _session_id: &SessionId) -> anyhow::Result<()> {
            Ok(())
        }
        fn drain_events(&self) -> Vec<kura_core::RunnerEvent> {
            vec![]
        }
    }

    let (dir, sock) = temp_sock_path("app-open-viewer");
    let (rx, handle) =
        spawn_mock_rui_open_pr(sock.clone(), json!({"done": {"message": "Opened PR #42"}}));

    let cfg = KuraConfig {
        linear: kura_core::config::LinearConfig {
            api_key_env: "KURA_TEST_UNSET_KEY".into(),
            sync_interval_secs: 0,
            ..Default::default()
        },
        review: ReviewConfig {
            rui_enabled: true,
            rui_socket_path: Some(sock.to_string_lossy().into_owned()),
            ..Default::default()
        },
        repos: vec![kura_core::RepoConfig {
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

    let mut store = kura_core::SqliteStore::open_in_memory().unwrap();
    store
        .save(&StateSnapshot {
            repos: cfg.repositories(),
            issues: vec![kura_core::Issue {
                id: IssueId("sub-62".into()),
                key: "SIX-62".into(),
                title: "rui integration".into(),
                description: String::new(),
                repo_id: RepoId("repo-1".into()),
                kind: kura_core::IssueKind::Parent,
                status: IssueStatus::InReview,
                linear_url: "https://linear.app/sixeight/issue/SIX-62".into(),
                branch_name: Some("kura/six-62".into()),
                pr_url: Some("https://github.com/Sixeight/kura/pull/42".into()),
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            }],
            ..Default::default()
        })
        .unwrap();

    let engine = kura_core::KuraEngine::live_with_backends(
        cfg.clone(),
        Box::new(store),
        Box::new(NoopRunner),
    )
    .unwrap();
    let mut app = App::with_backend_and_config(
        KuraBackend::local(engine),
        cfg.review,
        HashMap::new(),
        UiConfig::default(),
    );
    app.tree_idx = 0;

    app.open_external_viewer();

    assert!(app.pending_viewer.is_none());
    let (toast, _) = app.toast.as_ref().expect("toast should be set");
    assert!(toast.contains("SIX-62"), "{toast}");
    assert!(toast.contains("rui"), "{toast}");

    let req = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(req, json!({"open_pr": {"pr": 42}}));

    handle.join().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
