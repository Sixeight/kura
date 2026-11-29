use super::*;
use crate::desktop_notification;

const MAX_EXTERNAL_SESSION_LOGS: usize = 200;

impl KuraEngine {
    /// Applies a lifecycle event reported by an externally launched agent (e.g. standalone `claude`
    /// via `kura hook claude`). Returns `true` when state changed and should be persisted.
    pub(super) fn apply_external_hook(&mut self, payload: ExternalHookPayload) -> bool {
        let now = Utc::now();
        let ext_id = payload.external_session_id.trim().to_string();
        if ext_id.is_empty() {
            return false;
        }

        let repo_id = self.resolve_external_repo_id(
            &payload.cwd,
            payload.git_common_dir.as_deref(),
        );
        let matched_issue_id = self
            .resolve_external_issue_id(payload.branch.as_deref(), &payload.cwd)
            .unwrap_or_default();

        let existing_idx = self.state.sessions.iter().position(|s| {
            s.role == SessionRole::External && s.external_session_id.as_deref() == Some(&ext_id)
        });

        let session_id = if let Some(idx) = existing_idx {
            let sess = &mut self.state.sessions[idx];
            if !matched_issue_id.0.is_empty() && sess.issue_id.0.is_empty() {
                sess.issue_id = matched_issue_id.clone();
            }
            if !payload.cwd.is_empty() {
                sess.worktree_path = Some(payload.cwd.clone());
            }
            if let Some(model) = payload.model.as_deref().filter(|m| !m.trim().is_empty()) {
                sess.model = model.to_string();
            }
            sess.updated_at = now;
            sess.id.clone()
        } else {
            let sid = self.next_id("ext");
            let session_id = SessionId(sid);
            let mut progress = SessionProgress::default();
            progress.record_phase(SessionPhase::Starting, now, "External session started");
            self.state.sessions.push(AgentSession {
                id: session_id.clone(),
                issue_id: matched_issue_id.clone(),
                repo_id: repo_id.clone(),
                role: SessionRole::External,
                status: SessionStatus::Running,
                backend: payload.backend,
                model: payload.model.clone().unwrap_or_default(),
                effort: None,
                external_session_id: Some(ext_id.clone()),
                worktree_path: (!payload.cwd.is_empty()).then(|| payload.cwd.clone()),
                progress_pct: 5,
                tokens_used: 0,
                token_usage: TokenUsage::default(),
                started_at: now,
                updated_at: now,
                logs: Vec::new(),
                final_report: None,
                progress,
            });
            session_id
        };

        // Upsert external metadata record
        let meta = if let Some(m) = self
            .state
            .external_session_meta
            .iter_mut()
            .find(|m| m.session_id == session_id)
        {
            m
        } else {
            self.state.external_session_meta.push(ExternalSessionMeta {
                session_id: session_id.clone(),
                source: payload.backend.label().to_string(),
                cwd: payload.cwd.clone(),
                ..Default::default()
            });
            self.state.external_session_meta.last_mut().unwrap()
        };

        meta.source = payload.backend.label().to_string();
        if !payload.cwd.is_empty() {
            meta.cwd = payload.cwd.clone();
        }
        if payload.branch.is_some() {
            meta.branch = payload.branch.clone();
        }
        if payload.transcript_path.is_some() {
            meta.transcript_path = payload.transcript_path.clone();
        }
        if payload.pid.is_some() {
            meta.pid = payload.pid;
        }
        if payload.rex_block_id.is_some() {
            meta.rex_block_id = payload.rex_block_id.clone();
        }
        if payload.rex_session_id.is_some() {
            meta.rex_session_id = payload.rex_session_id.clone();
        }
        if payload.tmux_pane.is_some() {
            meta.tmux_pane = payload.tmux_pane.clone();
        }

        let dir_label = meta.dir_name().to_string();
        let branch_label = meta.branch.clone();

        let Some(sess_idx) = self.state.sessions.iter().position(|s| s.id == session_id) else {
            return false;
        };
        let prev_status = self.state.sessions[sess_idx].status;
        let (issue_key_for_event, issue_title_for_event) = self
            .state
            .issue_by_id(&self.state.sessions[sess_idx].issue_id)
            .map(|i| (i.key.clone(), Some(i.title.clone())))
            .unwrap_or_else(|| (format!("EXT:{dir_label}"), None));

        let mut desktop_notif: Option<(String, String)> = None;
        let mut system_event_msg: Option<String> = None;

        {
            let sess = &mut self.state.sessions[sess_idx];
            if let Some(usage) = payload.token_usage
                && !usage.is_zero()
            {
                sess.token_usage = usage;
                sess.tokens_used = usage.total_tokens();
            }

            let meta = self
                .state
                .external_session_meta
                .iter_mut()
                .find(|m| m.session_id == session_id)
                .unwrap();

            match payload.event {
                ExternalHookEventKind::SessionStart => {
                    sess.status = SessionStatus::Paused;
                    sess.progress.blocker_note = None;
                    meta.idle = true;
                    let branch_suffix = branch_label
                        .as_deref()
                        .map(|b| format!(" ({b})"))
                        .unwrap_or_default();
                    let msg = format!("External {} attached in {dir_label}{branch_suffix}", payload.backend.short_label());
                    push_external_log(sess, now, LogLevel::Info, msg.clone());
                    if existing_idx.is_none() {
                        system_event_msg = Some(msg);
                    }
                }
                ExternalHookEventKind::UserPromptSubmit => {
                    sess.status = SessionStatus::Running;
                    sess.progress.blocker_note = None;
                    meta.idle = false;
                    sess.progress.window_events = sess.progress.window_events.saturating_add(1);
                    if let Some(prompt) = payload.prompt.as_deref() {
                        let first_line = prompt.lines().next().unwrap_or(prompt).trim();
                        if !first_line.is_empty() {
                            meta.prompt_summary = Some(first_line.to_string());
                            sess.progress.current_summary = Some(first_line.to_string());
                        }
                        push_external_log(sess, now, LogLevel::Info, format!("Prompt: {first_line}"));
                    }
                    if sess.progress_pct < 15 {
                        sess.progress_pct = 15;
                    }
                }
                ExternalHookEventKind::PreToolUse | ExternalHookEventKind::PostToolUse => {
                    sess.status = SessionStatus::Running;
                    sess.progress.blocker_note = None;
                    meta.idle = false;
                    sess.progress.window_events = sess.progress.window_events.saturating_add(1);
                    let summary = payload
                        .tool_summary
                        .clone()
                        .or_else(|| payload.tool_name.clone())
                        .unwrap_or_else(|| "tool".into());
                    if let Some(phase) =
                        SessionProgress::infer_phase_from_log(LogLevel::Tool, &summary)
                    {
                        sess.progress.record_phase(phase, now, summary.clone());
                    }
                    if payload.event == ExternalHookEventKind::PreToolUse {
                        push_external_log(sess, now, LogLevel::Tool, summary);
                        if sess.progress_pct < 85 {
                            sess.progress_pct = (sess.progress_pct + 2).min(85);
                        }
                    }
                }
                ExternalHookEventKind::PermissionRequest => {
                    sess.status = SessionStatus::WaitingHuman;
                    meta.idle = false;
                    let detail = payload
                        .tool_summary
                        .clone()
                        .or_else(|| payload.message.clone())
                        .or_else(|| payload.tool_name.clone())
                        .unwrap_or_else(|| "Permission approval required".into());
                    sess.progress.blocker_note = Some(detail.clone());
                    push_external_log(
                        sess,
                        now,
                        LogLevel::Warn,
                        format!("Waiting for approval: {detail}"),
                    );
                    if prev_status != SessionStatus::WaitingHuman {
                        system_event_msg = Some(format!(
                            "External {} waiting for approval: {detail}",
                            payload.backend.short_label()
                        ));
                        desktop_notif = Some((
                            desktop_notification::format_issue_summary(
                                "EXTERNAL",
                                &issue_key_for_event,
                                issue_title_for_event.as_deref(),
                            ),
                            format!("Approval needed: {detail}"),
                        ));
                    }
                }
                ExternalHookEventKind::Notification => {
                    let ntype = payload.notification_type.as_deref().unwrap_or_default();
                    let detail = payload
                        .message
                        .clone()
                        .unwrap_or_else(|| "Attention needed".into());
                    if ntype == "idle_prompt" {
                        sess.status = SessionStatus::Paused;
                        sess.progress.blocker_note = None;
                        meta.idle = true;
                        push_external_log(sess, now, LogLevel::Info, format!("Idle: {detail}"));
                    } else {
                        sess.status = SessionStatus::WaitingHuman;
                        meta.idle = false;
                        sess.progress.blocker_note = Some(detail.clone());
                        push_external_log(sess, now, LogLevel::Warn, detail.clone());
                        if prev_status != SessionStatus::WaitingHuman {
                            system_event_msg = Some(format!(
                                "External {} needs attention: {detail}",
                                payload.backend.short_label()
                            ));
                            desktop_notif = Some((
                                desktop_notification::format_issue_summary(
                                    "EXTERNAL",
                                    &issue_key_for_event,
                                    issue_title_for_event.as_deref(),
                                ),
                                detail,
                            ));
                        }
                    }
                }
                ExternalHookEventKind::Stop => {
                    sess.status = SessionStatus::Paused;
                    sess.progress.blocker_note = None;
                    meta.idle = true;
                    sess.progress
                        .record_phase(SessionPhase::WrappingUp, now, "Turn finished");
                    if let Some(msg) = payload.message.as_deref() {
                        sess.final_report = Some(msg.to_string());
                        let snippet = msg.lines().next().unwrap_or(msg).trim();
                        if !snippet.is_empty() {
                            sess.progress.current_summary = Some(snippet.to_string());
                            push_external_log(sess, now, LogLevel::Success, snippet.to_string());
                        }
                    } else {
                        push_external_log(
                            sess,
                            now,
                            LogLevel::Success,
                            "Turn finished (waiting for next prompt)".into(),
                        );
                    }
                    if sess.progress_pct < 90 {
                        sess.progress_pct = 90;
                    }
                }
                ExternalHookEventKind::SessionEnd => {
                    sess.status = SessionStatus::Completed;
                    sess.progress.blocker_note = None;
                    meta.idle = false;
                    sess.progress_pct = 100;
                    push_external_log(sess, now, LogLevel::Success, "External session ended".into());
                    system_event_msg = Some(format!(
                        "External {} session ended",
                        payload.backend.short_label()
                    ));
                }
            }
        }

        if let Some(msg) = system_event_msg {
            let repo_opt = self
                .state
                .repo_by_id(&repo_id)
                .map(|r| r.id.clone());
            self.push_event(repo_opt, Some(issue_key_for_event), msg);
        }

        if let Some((title, body)) = desktop_notif
            && !self.is_demo()
        {
            desktop_notification::notify(title, body);
        }

        true
    }

    /// Removes an external session (and its metadata) from kura's tracked state.
    pub(super) fn dismiss_external_session(&mut self, session_id: &SessionId) -> Result<()> {
        let Some(pos) = self
            .state
            .sessions
            .iter()
            .position(|s| &s.id == session_id && s.role == SessionRole::External)
        else {
            bail!("External session not found");
        };
        let sess = self.state.sessions.remove(pos);
        self.state
            .external_session_meta
            .retain(|m| &m.session_id != session_id);
        let key = self.state.session_display_key(&sess);
        self.push_event(
            self.state.repo_by_id(&sess.repo_id).map(|r| r.id.clone()),
            Some(key),
            "External session dismissed from kura".into(),
        );
        Ok(())
    }

    /// Marks external sessions as `Completed` if their recorded OS PID no longer exists
    /// (handles abrupt terminal closes where `SessionEnd` never fires).
    pub(super) fn reap_dead_external_sessions(&mut self) -> bool {
        let dead_ids: Vec<SessionId> = self
            .state
            .sessions
            .iter()
            .filter(|s| {
                s.role == SessionRole::External
                    && matches!(
                        s.status,
                        SessionStatus::Running | SessionStatus::WaitingHuman | SessionStatus::Paused
                    )
            })
            .filter_map(|s| {
                let pid = self.state.external_meta(&s.id).and_then(|m| m.pid)?;
                (!is_pid_alive(pid)).then(|| s.id.clone())
            })
            .collect();

        if dead_ids.is_empty() {
            return false;
        }

        let now = Utc::now();
        for sid in &dead_ids {
            if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == sid) {
                sess.status = SessionStatus::Completed;
                sess.progress.blocker_note = None;
                sess.progress_pct = 100;
                sess.updated_at = now;
                push_external_log(
                    sess,
                    now,
                    LogLevel::Info,
                    "External process exited".into(),
                );
            }
            if let Some(meta) = self
                .state
                .external_session_meta
                .iter_mut()
                .find(|m| &m.session_id == sid)
            {
                meta.idle = false;
            }
        }
        true
    }

    fn resolve_external_repo_id(&self, cwd: &str, git_common_dir: Option<&str>) -> RepoId {
        let cwd_path = Path::new(cwd);
        let cwd_canon = fs::canonicalize(cwd_path).unwrap_or_else(|_| cwd_path.to_path_buf());
        let common_repo_root = git_common_dir.and_then(|d| {
            let p = Path::new(d);
            let canon = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            if canon.file_name().and_then(|n| n.to_str()) == Some(".git") {
                canon.parent().map(Path::to_path_buf)
            } else {
                Some(canon)
            }
        });

        for repo in &self.state.repos {
            let repo_path = Path::new(&repo.local_path);
            let repo_canon =
                fs::canonicalize(repo_path).unwrap_or_else(|_| repo_path.to_path_buf());
            if cwd_canon.starts_with(&repo_canon) {
                return repo.id.clone();
            }
            if let Some(common) = &common_repo_root
                && (common == &repo_canon || common.starts_with(&repo_canon))
            {
                return repo.id.clone();
            }
        }

        let fallback = cwd_path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("external");
        RepoId(format!("external:{fallback}"))
    }

    fn resolve_external_issue_id(
        &self,
        branch: Option<&str>,
        cwd: &str,
    ) -> Option<IssueId> {
        let mut candidates: Vec<&Issue> = self
            .state
            .issues
            .iter()
            .filter(|i| !self.state.is_issue_archived(i) && !i.key.trim().is_empty())
            .collect();
        // Match longer issue keys first so `ENG-100` wins over `ENG-10`.
        candidates.sort_by_key(|i| std::cmp::Reverse(i.key.len()));

        let search_haystacks: Vec<&str> = branch
            .into_iter()
            .chain(Path::new(cwd).file_name().and_then(|n| n.to_str()))
            .collect();

        for haystack in search_haystacks {
            let lower = haystack.to_ascii_lowercase();
            for issue in &candidates {
                let needle = issue.key.to_ascii_lowercase();
                if contains_issue_key_token(&lower, &needle) {
                    return Some(issue.id.clone());
                }
            }
        }
        None
    }
}

fn push_external_log(
    sess: &mut AgentSession,
    timestamp: chrono::DateTime<Utc>,
    level: LogLevel,
    message: String,
) {
    sess.logs.push(LogEntry {
        timestamp,
        level,
        message,
    });
    if sess.logs.len() > MAX_EXTERNAL_SESSION_LOGS {
        let overflow = sess.logs.len() - MAX_EXTERNAL_SESSION_LOGS;
        sess.logs.drain(0..overflow);
    }
}

/// Checks whether `needle` (e.g. `"six-12"`) appears in `haystack` bounded by non-alphanumeric
/// characters so `"six-12"` does not match `"six-123"`.
pub(super) fn contains_issue_key_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(needle) {
        let idx = start + offset;
        let end = idx + needle.len();
        let before_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let after_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Returns `true` when OS process `pid` still exists.
pub(super) fn is_pid_alive(pid: u32) -> bool {
    let Ok(raw_pid) = i32::try_from(pid) else {
        return false;
    };
    if raw_pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 performs only an existence/permission check without delivering a signal.
    let rc = unsafe { libc::kill(raw_pid, 0) };
    if rc == 0 {
        return true;
    }
    std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}
