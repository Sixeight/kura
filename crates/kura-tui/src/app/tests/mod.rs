mod attach;
mod browser;
mod pr_viewer;
mod tree_sort;
mod ui_config;

use super::*;
use chrono::Utc;
use kura_core::{SessionId, SessionRole};

use super::actions::browser_open_command_in;

pub(super) fn worker_with_backend(
    backend: AgentBackend,
    status: SessionStatus,
    ext: Option<&str>,
    wt: Option<String>,
) -> AgentSession {
    let now = Utc::now();
    AgentSession {
        id: SessionId("worker-1".into()),
        issue_id: IssueId("sub-1".into()),
        repo_id: RepoId("repo-1".into()),
        role: SessionRole::SubWorker,
        status,
        backend,
        model: "opus".into(),
        effort: None,
        external_session_id: ext.map(String::from),
        worktree_path: wt,
        progress_pct: 40,
        tokens_used: 0,
        token_usage: TokenUsage::default(),
        started_at: now,
        updated_at: now,
        logs: vec![],
        final_report: None,
        progress: kura_core::SessionProgress::default(),
    }
}

pub(super) fn worker(status: SessionStatus, ext: Option<&str>, wt: Option<String>) -> AgentSession {
    worker_with_backend(AgentBackend::ClaudeCode, status, ext, wt)
}

pub(super) fn custom_binaries() -> AgentBinaries {
    AgentBinaries {
        claude: "/opt/bin/claude".into(),
        antigravity: "/opt/bin/antigravity".into(),
        codex: "/opt/bin/codex".into(),
        grok: "/opt/bin/grok".into(),
    }
}

pub(super) fn existing_dir() -> Option<String> {
    Some(std::env::temp_dir().to_string_lossy().to_string())
}

struct TempBinDir(std::path::PathBuf);

impl TempBinDir {
    fn new(tag: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kura-browser-open-{tag}-{}-{n}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn add_file(&self, name: &str, executable: bool) -> std::path::PathBuf {
        let file = self.0.join(name);
        std::fs::write(&file, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if executable { 0o755 } else { 0o644 };
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        file
    }
}

impl Drop for TempBinDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn stale_diff_and_conflict_results_after_invalidation_are_ignored() {
    let mut app = App::new(kura_core::KuraEngine::with_demo_data());
    let issue_id = IssueId("sub-1".into());

    let (c_req_tx, _c_req_rx) = mpsc::channel();
    let (c_res_tx, c_res_rx) = mpsc::channel();
    app.conflict_worker = Some(ConflictWorker {
        req_tx: c_req_tx,
        res_rx: c_res_rx,
        next_generation: 1,
        in_flight: Some((issue_id.clone(), 1)),
    });

    let (d_req_tx, _d_req_rx) = mpsc::channel();
    let (d_res_tx, d_res_rx) = mpsc::channel();
    app.diff_worker = Some(DiffWorker {
        req_tx: d_req_tx,
        res_rx: d_res_rx,
        next_generation: 1,
        in_flight: Some((issue_id.clone(), 1)),
    });

    // Invalidate cache and simulate a newer generation-3 job in flight for the same issue.
    app.invalidate_diff_cache();
    app.conflict_worker.as_mut().unwrap().next_generation = 3;
    app.conflict_worker.as_mut().unwrap().in_flight = Some((issue_id.clone(), 3));
    app.diff_worker.as_mut().unwrap().next_generation = 3;
    app.diff_worker.as_mut().unwrap().in_flight = Some((issue_id.clone(), 3));

    // Pre-invalidation results (generation 1) arrive for the same IssueId.
    c_res_tx
        .send(ConflictCheckResult {
            issue_id: issue_id.clone(),
            conflicts: vec!["stale.rs".into()],
            tick: 1,
            generation: 1,
        })
        .unwrap();
    d_res_tx
        .send(DiffFetchResult {
            issue_id: issue_id.clone(),
            tick: 1,
            generation: 1,
            result: Ok(IssueDiff {
                issue_id: issue_id.clone(),
                unified_diff: "stale diff".into(),
                ..Default::default()
            }),
        })
        .unwrap();

    assert!(!app.drain_conflict_results());
    assert!(!app.drain_diff_results());
    assert!(app.conflict_cache.is_none());
    assert!(app.cached_diff.is_none());
    assert!(app.has_async_work_in_flight());

    // Matching generation-3 results are accepted and clear in_flight.
    c_res_tx
        .send(ConflictCheckResult {
            issue_id: issue_id.clone(),
            conflicts: vec!["fresh.rs".into()],
            tick: 5,
            generation: 3,
        })
        .unwrap();
    d_res_tx
        .send(DiffFetchResult {
            issue_id: issue_id.clone(),
            tick: 5,
            generation: 3,
            result: Ok(IssueDiff {
                issue_id: issue_id.clone(),
                unified_diff: "fresh diff".into(),
                ..Default::default()
            }),
        })
        .unwrap();

    assert!(app.drain_conflict_results());
    assert!(app.drain_diff_results());
    assert_eq!(app.conflicts_for_issue(&issue_id), vec!["fresh.rs"]);
    assert_eq!(
        app.cached_diff.as_ref().map(|d| d.unified_diff.as_str()),
        Some("fresh diff")
    );
    assert!(!app.has_async_work_in_flight());
}
