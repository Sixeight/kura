mod attach;
mod browser;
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
