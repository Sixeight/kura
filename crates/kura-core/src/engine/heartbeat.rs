use super::*;

pub(super) const SUPERVISOR_ISSUE_ID: &str = "__supervisor__";
pub(super) const SUPERVISOR_REPO_ID: &str = "__global__";
const MAX_HEARTBEAT_DECISIONS: usize = 50;

fn supervisor_system_prompt(backend: AgentBackend, agent_language: &str) -> String {
    let lang = format_language_for_prompt(agent_language);
    let lang_rule = format!(
        "Write all human-facing output (`summary`, `notes_to_record`, `inbox_priorities[].reason`, `actions_taken`, and `attention_request` fields) in {lang}."
    );
    match backend {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => format!(
            "You are kura's global stateless Supervisor heartbeat agent. \
             You sit above all Parent Orchestrators and Sub Workers across every configured repository. \
             You have read-only codebase tools (`Read`, `Grep`, `Glob`) plus global `mcp__kura__*` tools \
             (`kura_supervisor_overview`, `kura_supervisor_get_worker_logs`, `kura_supervisor_get_issue_diff`, \
             `kura_supervisor_wake_parent`, `kura_supervisor_message_parent`, `kura_supervisor_pause_worker`, \
             `kura_supervisor_resume_worker`, `kura_supervisor_reorder_queue`, `kura_supervisor_dismiss_attention`, \
             `kura_supervisor_create_parent_issue`, `kura_supervisor_update_parent_status`). \
             Use your tools to inspect stalled workers, merge conflicts, or queue bottlenecks and intervene when \
             clearly helpful. When you identify a new top-level follow-up task or cross-cutting issue that should \
             be tracked independently, you can create a new Linear parent issue with `kura_supervisor_create_parent_issue`, \
             and you can update a parent issue's workflow state in Linear and kura with `kura_supervisor_update_parent_status`. \
             Always return `HeartbeatDecisionOutput` JSON prioritizing pending Inbox items \
             (attentions and reviews), recording concise handoff notes for the next heartbeat in `notes_to_record`, \
             and raising a global `attention_request` only when human judgment is genuinely required. \
             Do not duplicate actions already performed via MCP in `wake_parents`, `pause_workers`, `resume_workers`, \
             or `reorder_queue`. {lang_rule}"
        ),
        AgentBackend::Codex | AgentBackend::Antigravity => format!(
            "You are kura's global stateless Supervisor heartbeat agent. \
             You sit above all Parent Orchestrators and Sub Workers across every configured repository. \
             You have read-only codebase access plus the global `kura` MCP server tools \
             (`kura_supervisor_overview`, `kura_supervisor_get_worker_logs`, `kura_supervisor_get_issue_diff`, \
             `kura_supervisor_wake_parent`, `kura_supervisor_message_parent`, `kura_supervisor_pause_worker`, \
             `kura_supervisor_resume_worker`, `kura_supervisor_reorder_queue`, `kura_supervisor_dismiss_attention`, \
             `kura_supervisor_create_parent_issue`, `kura_supervisor_update_parent_status`). \
             Inspect stalled workers, merge conflicts, or queue bottlenecks and intervene when clearly helpful. \
             When a new top-level follow-up task or cross-cutting issue should be tracked independently, you can \
             create a new Linear parent issue with `kura_supervisor_create_parent_issue`, and you can update a \
             parent issue's workflow state with `kura_supervisor_update_parent_status`. \
             Return `HeartbeatDecisionOutput` JSON prioritizing pending Inbox items, recording concise handoff notes \
             in `notes_to_record`, and raising a global `attention_request` only when human judgment is genuinely required. \
             Do not duplicate actions already performed via MCP in the fallback fields. {lang_rule}"
        ),
        AgentBackend::GrokBuild => format!(
            "You are kura's global stateless Supervisor heartbeat agent. \
             You sit above all Parent Orchestrators and Sub Workers across every configured repository. \
             You act by returning the structured `HeartbeatDecisionOutput` JSON (`summary`, `notes_to_record`, \
             `inbox_priorities`, `actions_taken`, `wake_parents`, `pause_workers`, `resume_workers`, \
             `reorder_queue`, `attention_request`). \
             Prioritize pending Inbox items (attentions and reviews), record concise handoff notes for the next \
             heartbeat, and raise a global `attention_request` only when human judgment is genuinely required. {lang_rule}"
        ),
    }
}

impl KuraEngine {
    pub(super) fn trigger_heartbeat(&mut self) -> Result<()> {
        if self.state.heartbeat.state == HeartbeatState::Running {
            bail!("Heartbeat is already running");
        }
        if self.is_demo() {
            self.run_demo_heartbeat("Manual heartbeat trigger");
            return Ok(());
        }
        self.launch_live_heartbeat_session("Manual heartbeat trigger")
    }

    pub(super) fn set_heartbeat_enabled(&mut self, enabled: bool) {
        self.state.heartbeat.enabled = enabled;
        if let EngineMode::Live { config, .. } = &mut self.mode {
            config.heartbeat.enabled = enabled;
        }
        if enabled {
            if self.state.heartbeat.interval_secs > 0 && self.state.heartbeat.next_beat_at.is_none()
            {
                let base = self.state.heartbeat.last_beat_at.unwrap_or_else(Utc::now);
                self.state.heartbeat.next_beat_at = Some(
                    base + chrono::Duration::seconds(self.state.heartbeat.interval_secs as i64),
                );
            }
        } else {
            self.state.heartbeat.next_beat_at = None;
            if self.state.heartbeat.state == HeartbeatState::Paused {
                self.state.heartbeat.state = HeartbeatState::Idle;
            }
        }
        let status = if enabled { "enabled" } else { "disabled" };
        self.push_event(None, None, format!("Supervisor heartbeat {status}"));
    }

    /// Returns true when there are no active parents/workers/reviews and no pending Inbox items.
    pub(super) fn is_system_idle_for_heartbeat(&self) -> bool {
        let has_active_session = self.state.sessions.iter().any(|s| {
            !matches!(s.role, SessionRole::Supervisor | SessionRole::Knowledge)
                && matches!(
                    s.status,
                    SessionStatus::Queued
                        | SessionStatus::Running
                        | SessionStatus::Paused
                        | SessionStatus::WaitingHuman
                )
        });
        if has_active_session {
            return false;
        }
        let has_awake_parent = self
            .state
            .parent_contexts
            .iter()
            .any(|c| c.state == ParentState::Awake);
        if has_awake_parent {
            return false;
        }
        let has_active_issue = self.state.issues.iter().any(|i| {
            !self.state.is_issue_archived(i)
                && matches!(
                    i.status,
                    IssueStatus::InProgress | IssueStatus::WaitingHuman
                )
        });
        if has_active_issue {
            return false;
        }
        self.state.pending_attentions(None).is_empty()
            && self.state.pending_reviews(None).is_empty()
    }

    pub(super) fn maybe_tick_live_heartbeat(&mut self) -> bool {
        let (enabled, interval_secs, skip_when_idle) = match &self.mode {
            EngineMode::Live { config, .. } => (
                self.state.heartbeat.enabled && config.heartbeat.enabled,
                config.heartbeat.interval_secs,
                config.heartbeat.skip_when_idle,
            ),
            EngineMode::Demo => return false,
        };

        if !enabled || interval_secs == 0 {
            return false;
        }
        if self.state.heartbeat.state == HeartbeatState::Running {
            return false;
        }

        let now = Utc::now();
        let interval = chrono::Duration::seconds(interval_secs as i64);

        let mut changed = false;
        let due_at = match self.state.heartbeat.next_beat_at {
            Some(next) => next,
            None => {
                let next = match self.state.heartbeat.last_beat_at {
                    Some(last) => last + interval,
                    None => now + interval,
                };
                self.state.heartbeat.next_beat_at = Some(next);
                changed = true;
                next
            }
        };

        if now < due_at {
            return changed;
        }

        if skip_when_idle && self.is_system_idle_for_heartbeat() {
            self.state.heartbeat.next_beat_at = Some(now + interval);
            return true;
        }

        if let Err(e) = self.launch_live_heartbeat_session("Periodic heartbeat") {
            self.state.heartbeat.next_beat_at = Some(now + interval);
            self.push_event(
                None,
                None,
                format!("Failed to launch Supervisor heartbeat: {e:#}"),
            );
        }
        true
    }

    pub(super) fn launch_live_heartbeat_session(&mut self, trigger_reason: &str) -> Result<()> {
        if self.state.heartbeat.state == HeartbeatState::Running {
            bail!("Heartbeat is already running");
        }

        let (settings, model, effort, socket_path, agent_language) = match &self.mode {
            EngineMode::Live { config, .. } => {
                let settings = config.agent_settings_for_purpose(HarnessPurpose::Heartbeat);
                let model = config
                    .heartbeat
                    .effective_model(&settings.parent_model)
                    .to_string();
                let effort = config
                    .heartbeat
                    .effective_effort(settings.parent_effort.as_deref());
                (
                    settings,
                    model,
                    effort,
                    config.socket_path(),
                    config.effective_agent_language().to_string(),
                )
            }
            EngineMode::Demo => return Ok(()),
        };

        let working_dir = self
            .state
            .repos
            .iter()
            .find(|r| Path::new(&r.local_path).exists())
            .map(|r| r.local_path.clone())
            .unwrap_or_else(|| ".".into());

        let mut add_dirs: Vec<String> = Vec::new();
        for repo in &self.state.repos {
            if repo.local_path != working_dir
                && Path::new(&repo.local_path).exists()
                && !add_dirs.contains(&repo.local_path)
            {
                add_dirs.push(repo.local_path.clone());
            }
        }
        for issue in &self.state.issues {
            if let Some(wt) = self.resolve_issue_worktree_path(issue)
                && wt.exists()
            {
                let wt_str = wt.to_string_lossy().to_string();
                if wt_str != working_dir && !add_dirs.contains(&wt_str) {
                    add_dirs.push(wt_str);
                }
            }
        }

        let prompt = self.build_heartbeat_prompt(trigger_reason);
        let session_id = SessionId(self.next_id("supervisor"));
        let issue_id = IssueId(SUPERVISOR_ISSUE_ID.into());
        let repo_id = self
            .state
            .repos
            .first()
            .map(|r| r.id.clone())
            .unwrap_or_else(|| RepoId(SUPERVISOR_REPO_ID.into()));
        let now = Utc::now();

        let exe_path = resolve_current_exe_for_mcp();
        let mcp_config_json = build_supervisor_mcp_config_json(&exe_path, &socket_path);

        let spec = AgentLaunchSpec {
            session_id: session_id.clone(),
            issue_id: issue_id.clone(),
            repo_id: repo_id.clone(),
            role: SessionRole::Supervisor,
            repo_dir: working_dir.clone(),
            working_dir,
            prompt,
            append_system_prompt: Some(supervisor_system_prompt(settings.backend, &agent_language)),
            model: model.clone(),
            permission_mode: settings.permission_mode,
            one_shot: true,
            json_schema: Some(HEARTBEAT_DECISION_SCHEMA.to_string()),
            resume_session_id: None,
            mcp_config_json: Some(mcp_config_json),
            builtin_tools: Some("Read,Grep,Glob".into()),
            allowed_tools: vec![
                "Read".into(),
                "Grep".into(),
                "Glob".into(),
                "mcp__kura__*".into(),
            ],
            add_dirs,
            permission_prompts: Some("none".into()),
            effort: effort.clone(),
            max_budget_usd: None,
        };

        if let EngineMode::Live {
            config, runners, ..
        } = &mut self.mode
        {
            runners.launch(settings.backend, config, &spec)?;
        }

        self.state.heartbeat.state = HeartbeatState::Running;
        self.active_heartbeat_reason = Some(trigger_reason.to_string());

        self.state.sessions.push(AgentSession {
            id: session_id,
            issue_id,
            repo_id,
            role: SessionRole::Supervisor,
            status: SessionStatus::Running,
            backend: settings.backend,
            model,
            effort,
            external_session_id: None,
            worktree_path: None,
            progress_pct: 10,
            tokens_used: 0,
            token_usage: TokenUsage::default(),
            started_at: now,
            updated_at: now,
            logs: vec![LogEntry {
                timestamp: now,
                level: LogLevel::Info,
                message: format!("Supervisor heartbeat started: {trigger_reason}"),
            }],
            final_report: None,
            progress: SessionProgress::default(),
        });

        self.push_event(
            None,
            None,
            format!("Supervisor heartbeat started ({trigger_reason})"),
        );
        Ok(())
    }

    pub(super) fn build_heartbeat_prompt(&self, trigger_reason: &str) -> String {
        let now = Utc::now();
        let hb = &self.state.heartbeat;
        let mut out = format!(
            "Supervisor Heartbeat Run #{}\nTrigger: {trigger_reason}\nTimestamp: {}\n\n",
            hb.beat_count + 1,
            now.to_rfc3339()
        );

        if let Some(summary) = &hb.last_summary {
            out.push_str(&format!("Previous Heartbeat Summary: {summary}\n"));
        }
        if !hb.decisions.is_empty() {
            out.push_str("Previous Heartbeat Notes:\n");
            for note in slice_recent_decisions(&hb.decisions, 15) {
                out.push_str(&format!("  - {note}\n"));
            }
        }
        out.push('\n');

        let parents = self.state.parent_issues(None);
        out.push_str(&format!(
            "Parents ({}):\n",
            parents.iter().filter(|p| !p.is_archived()).count()
        ));
        for p in parents.into_iter().filter(|p| !p.is_archived()) {
            let (done, total) = self.state.parent_progress(&p.id);
            let state_label = self
                .state
                .parent_context(&p.id)
                .map(|c| c.state.label())
                .unwrap_or("Idle");
            out.push_str(&format!(
                "  - {} ({}, parent={state_label}, {done}/{total}): {}\n",
                p.key,
                p.status.label(),
                p.title
            ));
        }

        out.push_str(&format!(
            "\nWorker Capacity: {}/{} running\n",
            self.running_worker_count(),
            self.max_concurrent_workers()
        ));
        let queued: Vec<String> = self
            .queued_worker_sessions()
            .enumerate()
            .map(|(idx, s)| {
                let key = self
                    .state
                    .issue_by_id(&s.issue_id)
                    .map(|i| i.key.as_str())
                    .unwrap_or(s.issue_id.0.as_str());
                format!("#{} {key}", idx + 1)
            })
            .collect();
        if !queued.is_empty() {
            out.push_str(&format!("Queued Workers: {}\n", queued.join(", ")));
        }

        let attentions = self.state.pending_attentions(None);
        out.push_str(&format!("\nPending Attentions ({}):\n", attentions.len()));
        for a in attentions {
            let key = self
                .state
                .issue_by_id(&a.issue_id)
                .map(|i| i.key.as_str())
                .unwrap_or(a.issue_id.0.as_str());
            out.push_str(&format!(
                "  - id={} issue={key} [{} / {}]: {}\n",
                a.id.0,
                a.severity.label(),
                a.role.label(),
                a.title
            ));
        }

        let reviews = self.state.pending_reviews(None);
        out.push_str(&format!("\nPending Reviews ({}):\n", reviews.len()));
        for r in reviews {
            let conflicts = r
                .review_summary
                .as_ref()
                .map(|s| s.conflict_files.len())
                .unwrap_or(0);
            out.push_str(&format!(
                "  - id={} key={} conflicts={conflicts}: {}\n",
                r.id.0, r.key, r.title
            ));
        }

        out.push_str(
            "\nInspect the global system state (using `kura_supervisor_*` MCP tools when available), \
             take any safe traffic-control or recovery actions if needed (including creating a new \
             top-level Linear parent issue with `kura_supervisor_create_parent_issue` or updating a \
             parent issue's workflow state with `kura_supervisor_update_parent_status` when appropriate), \
             prioritize pending Inbox items \
             in `inbox_priorities` (use exact attention `id` for `target_type: \"attention\"` and issue `id` \
             or `key` for `target_type: \"review\"`), record concise handoff notes in `notes_to_record`, \
             and return JSON matching `HeartbeatDecisionOutput`.",
        );
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_live_heartbeat_finished(
        &mut self,
        session_id: &SessionId,
        issue_id: &IssueId,
        repo_id: &RepoId,
        success: bool,
        final_text: &str,
        structured_output: Option<serde_json::Value>,
        error: Option<String>,
    ) {
        let now = Utc::now();
        let mut session_tokens = 0;
        if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == session_id) {
            sess.status = if success {
                SessionStatus::Completed
            } else {
                SessionStatus::Failed
            };
            sess.progress_pct = if success { 100 } else { sess.progress_pct };
            sess.updated_at = now;
            session_tokens = sess.tokens_used;
            let report_text = final_text.trim();
            if !report_text.is_empty() {
                sess.final_report = Some(report_text.to_string());
            }
        }

        let trigger_reason = self
            .active_heartbeat_reason
            .take()
            .unwrap_or_else(|| "Heartbeat".into());
        let max_history = match &self.mode {
            EngineMode::Live { config, .. } => config.heartbeat.max_history.max(1),
            EngineMode::Demo => 20,
        };
        let next_beat_at = if self.state.heartbeat.enabled && self.state.heartbeat.interval_secs > 0
        {
            Some(now + chrono::Duration::seconds(self.state.heartbeat.interval_secs as i64))
        } else {
            None
        };

        self.state.heartbeat.beat_count += 1;
        self.state.heartbeat.last_beat_at = Some(now);
        self.state.heartbeat.next_beat_at = next_beat_at;
        self.state.heartbeat.state = HeartbeatState::Idle;

        if !success {
            let err_msg = error.unwrap_or_else(|| "Supervisor heartbeat failed".into());
            self.push_heartbeat_report(
                HeartbeatReport {
                    timestamp: now,
                    trigger_reason,
                    summary: format!("Heartbeat failed: {err_msg}"),
                    actions_taken: vec![],
                    tokens_used: session_tokens,
                    success: false,
                    error: Some(err_msg.clone()),
                },
                max_history,
            );
            self.push_event(
                None,
                None,
                format!("Supervisor heartbeat failed: {err_msg}"),
            );
            return;
        }

        let decision: Option<HeartbeatDecisionOutput> = structured_output
            .and_then(|v| serde_json::from_value(v).ok())
            .or_else(|| serde_json::from_str(final_text.trim()).ok());

        let Some(dec) = decision else {
            let summary = if final_text.trim().is_empty() {
                "Supervisor heartbeat completed".to_string()
            } else {
                final_text.trim().to_string()
            };
            self.state.heartbeat.last_summary = Some(summary.clone());
            self.push_heartbeat_report(
                HeartbeatReport {
                    timestamp: now,
                    trigger_reason,
                    summary: summary.clone(),
                    actions_taken: vec![],
                    tokens_used: session_tokens,
                    success: true,
                    error: None,
                },
                max_history,
            );
            self.push_event(
                None,
                None,
                format!(
                    "Supervisor heartbeat completed: {}",
                    truncate_preview(&summary, 80)
                ),
            );
            return;
        };

        let summary = dec.summary.trim().to_string();
        if !summary.is_empty() {
            self.state.heartbeat.last_summary = Some(summary.clone());
        }
        for note in dec.notes_to_record {
            let trimmed = note.trim();
            if !trimmed.is_empty() && !self.state.heartbeat.decisions.iter().any(|d| d == trimmed) {
                self.state.heartbeat.decisions.push(trimmed.to_string());
            }
        }
        if self.state.heartbeat.decisions.len() > MAX_HEARTBEAT_DECISIONS {
            let drop_n = self.state.heartbeat.decisions.len() - MAX_HEARTBEAT_DECISIONS;
            self.state.heartbeat.decisions.drain(0..drop_n);
        }

        self.apply_inbox_priorities(&dec.inbox_priorities, now);

        let mut actions_taken = dec.actions_taken;
        self.apply_heartbeat_fallback_actions(
            &dec.wake_parents,
            &dec.pause_workers,
            &dec.resume_workers,
            &dec.reorder_queue,
            &mut actions_taken,
        );

        if let Some(att) = dec.attention_request {
            self.raise_attention(issue_id, session_id, repo_id, SessionRole::Supervisor, att);
        }

        self.push_heartbeat_report(
            HeartbeatReport {
                timestamp: now,
                trigger_reason,
                summary: summary.clone(),
                actions_taken,
                tokens_used: session_tokens,
                success: true,
                error: None,
            },
            max_history,
        );
        self.push_event(
            None,
            None,
            format!(
                "Supervisor heartbeat #{} completed: {}",
                self.state.heartbeat.beat_count,
                truncate_preview(&summary, 80)
            ),
        );
    }

    fn apply_inbox_priorities(
        &mut self,
        drafts: &[InboxPriorityDraft],
        now: chrono::DateTime<Utc>,
    ) {
        let mut seen = HashSet::new();
        let mut resolved = Vec::new();

        for draft in drafts {
            let target_id = draft.target_id.trim();
            if target_id.is_empty() {
                continue;
            }
            let target = match draft.target_type.trim().to_ascii_lowercase().as_str() {
                "attention" => {
                    let att_id = AttentionId(target_id.to_string());
                    let exists = self
                        .state
                        .attentions
                        .iter()
                        .any(|a| a.id == att_id && a.is_pending());
                    if !exists {
                        continue;
                    }
                    InboxTarget::Attention(att_id)
                }
                "review" => {
                    let matched_id = self
                        .state
                        .pending_reviews(None)
                        .into_iter()
                        .find(|i| i.id.0 == target_id || i.key.eq_ignore_ascii_case(target_id))
                        .map(|i| i.id.clone());
                    let Some(issue_id) = matched_id else {
                        continue;
                    };
                    InboxTarget::Review(issue_id)
                }
                _ => continue,
            };

            if !seen.insert(target.clone()) {
                continue;
            }

            let level = match draft.level.trim().to_ascii_lowercase().as_str() {
                "critical" => InboxPriorityLevel::Critical,
                "high" => InboxPriorityLevel::High,
                "low" => InboxPriorityLevel::Low,
                _ => InboxPriorityLevel::Medium,
            };
            let rank = (resolved.len() + 1) as u32;
            resolved.push(InboxPriority {
                target,
                rank,
                level,
                reason: draft.reason.trim().to_string(),
                updated_at: now,
            });
        }

        self.state.inbox_priorities = resolved;
    }

    fn apply_heartbeat_fallback_actions(
        &mut self,
        wake_parents: &[String],
        pause_workers: &[String],
        resume_workers: &[String],
        reorder_queue: &[String],
        actions_taken: &mut Vec<String>,
    ) {
        for raw_key in wake_parents {
            let key = raw_key.trim();
            if key.is_empty() {
                continue;
            }
            match self.resolve_global_parent(Some(key)) {
                Ok(parent) => {
                    if let Err(e) = self.wake_parent(
                        &parent.id,
                        "[Supervisor] Woken via heartbeat decision".into(),
                    ) {
                        self.push_event(
                            Some(parent.repo_id),
                            Some(parent.key),
                            format!("Supervisor failed to wake parent: {e:#}"),
                        );
                    } else {
                        actions_taken.push(format!("Woke parent {}", parent.key));
                    }
                }
                Err(e) => {
                    self.push_event(
                        None,
                        Some(key.to_string()),
                        format!("Supervisor skipped wake_parent: {e:#}"),
                    );
                }
            }
        }

        for raw_key in pause_workers {
            let key = raw_key.trim();
            if key.is_empty() {
                continue;
            }
            if let Ok(issue) = self.resolve_global_issue(Some(key))
                && let Some(worker) = self
                    .state
                    .latest_worker_session_for_issue(&issue.id)
                    .cloned()
                && worker.status == SessionStatus::Running
                && self.toggle_pause_session(&worker.id).is_ok()
            {
                actions_taken.push(format!("Paused worker {}", issue.key));
            }
        }

        for raw_key in resume_workers {
            let key = raw_key.trim();
            if key.is_empty() {
                continue;
            }
            if let Ok(issue) = self.resolve_global_issue(Some(key))
                && let Some(worker) = self
                    .state
                    .latest_worker_session_for_issue(&issue.id)
                    .cloned()
                && worker.status == SessionStatus::Paused
                && self.toggle_pause_session(&worker.id).is_ok()
            {
                actions_taken.push(format!("Resumed worker {}", issue.key));
            }
        }

        if !reorder_queue.is_empty() {
            let ids: Vec<IssueId> = reorder_queue
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|key_or_id| {
                    self.resolve_global_issue(Some(key_or_id))
                        .map(|i| i.id)
                        .unwrap_or_else(|_| IssueId(key_or_id.to_string()))
                })
                .collect();
            if !ids.is_empty() {
                self.reorder_worker_queue(&ids);
                actions_taken.push(format!("Reordered worker queue ({} item(s))", ids.len()));
            }
        }
    }

    fn push_heartbeat_report(&mut self, report: HeartbeatReport, max_history: usize) {
        self.state.heartbeat.recent_reports.push(report);
        if self.state.heartbeat.recent_reports.len() > max_history {
            let drop_n = self.state.heartbeat.recent_reports.len() - max_history;
            self.state.heartbeat.recent_reports.drain(0..drop_n);
        }
    }

    pub(super) fn maybe_tick_demo_heartbeat(&mut self) -> bool {
        if !self.state.heartbeat.enabled || self.state.heartbeat.state == HeartbeatState::Running {
            return false;
        }
        // In demo mode, run a lightweight simulated heartbeat every 40 ticks (~10s).
        if self.state.tick_count > 0 && self.state.tick_count.is_multiple_of(40) {
            self.run_demo_heartbeat("Periodic demo heartbeat");
            return true;
        }
        false
    }

    pub(super) fn run_demo_heartbeat(&mut self, trigger_reason: &str) {
        let now = Utc::now();
        let running_workers = self.running_worker_count();
        let pending_attentions: Vec<(AttentionId, AttentionSeverity, String)> = self
            .state
            .pending_attentions(None)
            .into_iter()
            .map(|a| (a.id.clone(), a.severity, a.title.clone()))
            .collect();
        let pending_reviews: Vec<(IssueId, String, bool)> = self
            .state
            .pending_reviews(None)
            .into_iter()
            .map(|i| {
                let has_conflicts = i
                    .review_summary
                    .as_ref()
                    .is_some_and(|r| !r.conflict_files.is_empty());
                (i.id.clone(), i.key.clone(), has_conflicts)
            })
            .collect();

        let mut priorities = Vec::new();
        for (att_id, severity, title) in &pending_attentions {
            let (level, reason) = match severity {
                AttentionSeverity::Blocker => (
                    InboxPriorityLevel::Critical,
                    format!("ブロッカー解除が最優先: {}", truncate_preview(title, 40)),
                ),
                AttentionSeverity::Approval => (
                    InboxPriorityLevel::High,
                    format!("承認待ちタスクを先行処理: {}", truncate_preview(title, 40)),
                ),
                AttentionSeverity::Decision => (
                    InboxPriorityLevel::Medium,
                    format!("方針決定の確認が必要: {}", truncate_preview(title, 40)),
                ),
            };
            priorities.push(InboxPriority {
                target: InboxTarget::Attention(att_id.clone()),
                rank: (priorities.len() + 1) as u32,
                level,
                reason,
                updated_at: now,
            });
        }
        for (issue_id, key, has_conflicts) in &pending_reviews {
            let (level, reason) = if *has_conflicts {
                (
                    InboxPriorityLevel::High,
                    format!("{key} にマージコンフリクトあり — 早めの確認を推奨"),
                )
            } else {
                (
                    InboxPriorityLevel::Medium,
                    format!("{key} のレビュー・マージ待ち"),
                )
            };
            priorities.push(InboxPriority {
                target: InboxTarget::Review(issue_id.clone()),
                rank: (priorities.len() + 1) as u32,
                level,
                reason,
                updated_at: now,
            });
        }
        self.state.inbox_priorities = priorities;

        let summary = format!(
            "稼働中 Worker {running_workers} 件、未解決 Attention {} 件、レビュー待ち {} 件を確認し Inbox 優先度を更新しました。",
            pending_attentions.len(),
            pending_reviews.len()
        );
        let sample_tokens = 650;
        self.state.heartbeat.beat_count += 1;
        self.state.heartbeat.total_tokens += sample_tokens;
        self.state.heartbeat.last_beat_at = Some(now);
        self.state.heartbeat.next_beat_at =
            if self.state.heartbeat.enabled && self.state.heartbeat.interval_secs > 0 {
                Some(now + chrono::Duration::seconds(self.state.heartbeat.interval_secs as i64))
            } else {
                None
            };
        self.state.heartbeat.state = HeartbeatState::Idle;
        self.state.heartbeat.last_summary = Some(summary.clone());

        self.push_heartbeat_report(
            HeartbeatReport {
                timestamp: now,
                trigger_reason: trigger_reason.to_string(),
                summary: summary.clone(),
                actions_taken: vec!["Inbox 優先度を再評価".into()],
                tokens_used: sample_tokens,
                success: true,
                error: None,
            },
            20,
        );
        self.push_event(
            None,
            None,
            format!(
                "Demo Supervisor heartbeat #{} completed: {}",
                self.state.heartbeat.beat_count,
                truncate_preview(&summary, 80)
            ),
        );
    }
}
