use super::*;

impl KuraEngine {
    pub(super) fn start_sub_issue(&mut self, issue_id: &IssueId) -> Result<()> {
        let (key, repo_id, parent_id, prev_sub_status, is_archived) =
            match self.state.issue_by_id(issue_id) {
                Some(i) => (
                    i.key.clone(),
                    i.repo_id.clone(),
                    i.parent_id().cloned(),
                    i.status,
                    i.is_archived(),
                ),
                None => bail!("Issue not found"),
            };
        let Some(parent_id) = parent_id else {
            bail!("Issue {key} is not a sub-issue");
        };
        if is_archived {
            bail!("{key} is archived");
        }
        if self.has_active_or_queued_worker(issue_id) {
            bail!("{key} already has an active or queued worker");
        }
        if !matches!(
            prev_sub_status,
            IssueStatus::Backlog | IssueStatus::Ready | IssueStatus::InProgress
        ) {
            bail!("{key} is {} and cannot be started", prev_sub_status.label());
        }

        let (parent_key, prev_parent_status, parent_archived) =
            match self.state.issue_by_id(&parent_id) {
                Some(p) => (p.key.clone(), p.status, p.is_archived()),
                None => bail!("Parent issue not found"),
            };
        if parent_archived {
            bail!("Parent issue {parent_key} is archived");
        }

        if let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == issue_id) {
            issue.status = IssueStatus::InProgress;
        }
        let parent_promoted = matches!(
            prev_parent_status,
            IssueStatus::Ready | IssueStatus::Backlog
        );
        if parent_promoted
            && let Some(parent) = self.state.issues.iter_mut().find(|i| i.id == parent_id)
        {
            parent.status = IssueStatus::InProgress;
        }

        let parent_awake = self
            .state
            .parent_context(&parent_id)
            .is_some_and(|c| c.state == ParentState::Awake);
        if parent_awake && !self.is_demo() {
            if !self.parents_to_rewake.contains(&parent_id) {
                self.parents_to_rewake.push(parent_id);
            }
            self.push_event(
                Some(repo_id),
                Some(key.clone()),
                format!(
                    "Sub-issue {key} started -> queued parent {parent_key} wake (currently awake)"
                ),
            );
            return Ok(());
        }

        if let Err(e) = self.wake_parent(&parent_id, format!("Operator started sub-issue {key}")) {
            if let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == issue_id) {
                issue.status = prev_sub_status;
            }
            if parent_promoted
                && let Some(parent) = self.state.issues.iter_mut().find(|i| i.id == parent_id)
            {
                parent.status = prev_parent_status;
            }
            return Err(e);
        }

        self.push_event(
            Some(repo_id),
            Some(key.clone()),
            format!(
                "Sub-issue {key} started -> waking Parent Orchestrator {parent_key} (one-shot)"
            ),
        );
        Ok(())
    }

    pub(super) fn launch_live_worker_session(
        &mut self,
        sub_id: &IssueId,
        resume: Option<WorkerResumePrompt>,
    ) -> Result<()> {
        self.launch_live_worker_session_with_options(sub_id, resume, None, None)
    }

    pub(super) fn launch_live_worker_session_with_note(
        &mut self,
        sub_id: &IssueId,
        resume: Option<WorkerResumePrompt>,
        extra_prompt_note: Option<String>,
    ) -> Result<()> {
        self.launch_live_worker_session_with_options(sub_id, resume, extra_prompt_note, None)
    }

    pub(super) fn launch_live_worker_session_with_options(
        &mut self,
        sub_id: &IssueId,
        resume: Option<WorkerResumePrompt>,
        extra_prompt_note: Option<String>,
        effort_override: Option<String>,
    ) -> Result<()> {
        let sub = self
            .state
            .issue_by_id(sub_id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Sub issue not found"))?;
        let repo = self
            .state
            .repo_by_id(&sub.repo_id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Repository not found for sub issue {}", sub.key))?;

        let (worktree_root, max_decisions, agent_language) = match &self.mode {
            EngineMode::Live { config, .. } => (
                config.worktree_root(),
                config.parent_max_decisions(),
                config.effective_agent_language().to_string(),
            ),
            EngineMode::Demo => return Ok(()),
        };
        let custom_prompt = self.resolve_custom_prompt(&sub.repo_id, PromptRole::Worker)?;
        let conflict_context_update = match &resume {
            Some(
                WorkerResumePrompt::ResolveConflicts {
                    base_ref,
                    conflict_files,
                    has_pr,
                    ..
                }
                | WorkerResumePrompt::ResolveConflictsFresh {
                    base_ref,
                    conflict_files,
                    has_pr,
                    ..
                },
            ) => Some((base_ref.clone(), conflict_files.clone(), *has_pr)),
            _ => None,
        };
        let is_conflict_resolution = conflict_context_update.is_some();
        let (
            mut backend,
            mut model,
            mut worker_effort,
            mut permission_mode,
            mut worker_max_budget_usd,
        ) = if is_conflict_resolution {
            self.effective_conflict_settings(&sub.repo_id)
        } else {
            self.effective_worker_settings(&sub.repo_id)
        };

        // Resuming an existing external session ID must stay on the backend that created it
        // so `--resume` / `--conversation` / `exec resume` finds the session.
        if let Some(resume_sid) = resume.as_ref().and_then(|r| match r {
            WorkerResumePrompt::AttentionAnswer { session_id, .. }
            | WorkerResumePrompt::ContinueWork { session_id, .. }
            | WorkerResumePrompt::ReviewFeedback { session_id, .. }
            | WorkerResumePrompt::ResolveConflicts { session_id, .. }
            | WorkerResumePrompt::ParentMessage { session_id, .. } => Some(session_id),
            WorkerResumePrompt::ResolveConflictsFresh { .. }
            | WorkerResumePrompt::RestartInWorktree { .. } => None,
        }) && let Some(orig) = self.state.sessions.iter().find(|s| &s.id == resume_sid)
            && orig.backend != backend
            && let EngineMode::Live { config, .. } = &self.mode
        {
            let orig_settings = config.agent_settings_for(orig.backend);
            backend = orig.backend;
            model = if is_conflict_resolution {
                orig_settings.conflict_model
            } else {
                orig.model.clone()
            };
            worker_effort = if is_conflict_resolution {
                orig_settings.conflict_effort
            } else {
                orig.effort.clone()
            };
            permission_mode = orig_settings.permission_mode;
            worker_max_budget_usd = (backend == AgentBackend::ClaudeCode)
                .then_some(config.claude.worker_max_budget_usd)
                .flatten();
        }

        let (wt_path, branch_name) = ensure_worktree(
            Path::new(&repo.local_path),
            &repo.default_branch,
            &worktree_root,
            &repo.name,
            &sub.key,
        )?;
        let wt_str = wt_path.to_string_lossy().to_string();

        let skill_purpose = if is_conflict_resolution {
            HarnessPurpose::Conflict
        } else {
            HarnessPurpose::Worker
        };
        let skill = self.resolve_skill(&sub.repo_id, skill_purpose);
        let skill_suffix = skill
            .as_deref()
            .map(|s| format!(" (skill: {s})"))
            .unwrap_or_default();

        let worker_sys = append_custom_instructions(
            append_skill_instructions(
                worker_system_prompt(&sub.key, &agent_language),
                skill.as_deref(),
                skill_purpose,
                backend,
            ),
            custom_prompt.as_deref(),
        );

        let shared_knowledge = self
            .format_shared_knowledge_prompt_section(Some(&sub.repo_id.0))
            .map(|k| format!("\n\n{k}"))
            .unwrap_or_default();

        let now = Utc::now();
        let build_fresh_prompt = |state: &StateSnapshot| {
            let parent_decisions = state
                .parent_context(sub.parent_id().unwrap_or(&sub.id))
                .map(|ctx| {
                    let recent = slice_recent_decisions(&ctx.decisions, max_decisions);
                    if recent.is_empty() {
                        String::new()
                    } else {
                        format!("\n\nRecorded Parent Decisions:\n- {}", recent.join("\n- "))
                    }
                })
                .unwrap_or_default();

            let extra = extra_prompt_note
                .as_deref()
                .map(|note| format!("\n\nOperator Review Feedback:\n{note}"))
                .unwrap_or_default();

            format!(
                "Implement Linear {} {} ({}):\n\n{}\n\nLinear URL: {}{parent_decisions}{shared_knowledge}{extra}",
                if sub.is_parent() {
                    "issue"
                } else {
                    "sub-issue"
                },
                sub.key,
                sub.title,
                sub.description,
                sub.linear_url
            )
        };

        let (session_id, prompt, resume_id, new_session) = match resume {
            Some(WorkerResumePrompt::AttentionAnswer {
                session_id,
                external_session_id,
                answer,
            }) => {
                let p = format!(
                    "The operator answered your attention request:\n\n{answer}\n\n\
                     Please continue implementing {} accordingly.",
                    sub.key
                );
                (session_id, p, Some(external_session_id), None)
            }
            Some(WorkerResumePrompt::ContinueWork {
                session_id,
                external_session_id,
                reason,
            }) => {
                let p = format!(
                    "{reason}\n\nPlease continue implementing {} from where you left off in this worktree.",
                    sub.key
                );
                (session_id, p, Some(external_session_id), None)
            }
            Some(WorkerResumePrompt::ReviewFeedback {
                session_id,
                external_session_id,
                feedback,
            }) => {
                let p = format!(
                    "The operator reviewed your changes for {} and requested changes:\n\n{feedback}\n\n\
                     Please address this feedback in the worktree, verify tests, and commit your updates cleanly.",
                    sub.key
                );
                (session_id, p, Some(external_session_id), None)
            }
            Some(WorkerResumePrompt::ResolveConflicts {
                session_id,
                external_session_id,
                base_ref,
                conflict_files,
                has_pr,
                operator_note,
            }) => {
                let mut p =
                    build_conflict_resolution_prompt(&sub.key, &base_ref, &conflict_files, has_pr);
                if let Some(note) = operator_note
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    p.push_str(&format!("\n\nAdditional operator guidance:\n{note}"));
                }
                (session_id, p, Some(external_session_id), None)
            }
            Some(WorkerResumePrompt::ResolveConflictsFresh {
                reuse_session_id,
                base_ref,
                conflict_files,
                has_pr,
                operator_note,
            }) => {
                let mut p =
                    build_conflict_resolution_prompt(&sub.key, &base_ref, &conflict_files, has_pr);
                if let Some(note) = operator_note
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    p.push_str(&format!("\n\nAdditional operator guidance:\n{note}"));
                }
                if let Some(sid) = reuse_session_id {
                    (sid, p, None, None)
                } else {
                    let sid = SessionId(self.next_id("worker"));
                    let sess = AgentSession {
                        id: sid.clone(),
                        issue_id: sub_id.clone(),
                        repo_id: sub.repo_id.clone(),
                        role: SessionRole::SubWorker,
                        status: SessionStatus::Running,
                        backend,
                        model: model.clone(),
                        effort: worker_effort.clone(),
                        external_session_id: None,
                        worktree_path: Some(wt_str.clone()),
                        progress_pct: 5,
                        tokens_used: 0,
                        token_usage: TokenUsage::default(),
                        started_at: now,
                        updated_at: now,
                        logs: vec![LogEntry {
                            timestamp: now,
                            level: LogLevel::Info,
                            message: format!(
                                "Spawned {} conflict resolver{skill_suffix} in worktree {wt_str}",
                                backend.label()
                            ),
                        }],
                        final_report: None,
                        progress: SessionProgress::default(),
                    };
                    (sid, p, None, Some(sess))
                }
            }
            Some(WorkerResumePrompt::ParentMessage {
                session_id,
                external_session_id,
                message,
            }) => {
                let p = format!(
                    "Message from the Parent Orchestrator regarding {}:\n\n{message}\n\n\
                     Please act on this in your worktree, verify tests, and commit any updates cleanly.",
                    sub.key
                );
                (session_id, p, Some(external_session_id), None)
            }
            Some(WorkerResumePrompt::RestartInWorktree { session_id }) => {
                let p = format!(
                    "{}\n\nNote: A previous worker session was interrupted before completion. \
                     Inspect the current git worktree state and continue from where it left off.",
                    build_fresh_prompt(&self.state)
                );
                (session_id, p, None, None)
            }
            None => {
                let sid = SessionId(self.next_id("worker"));
                let p = build_fresh_prompt(&self.state);
                let sess = AgentSession {
                    id: sid.clone(),
                    issue_id: sub_id.clone(),
                    repo_id: sub.repo_id.clone(),
                    role: SessionRole::SubWorker,
                    status: SessionStatus::Running,
                    backend,
                    model: model.clone(),
                    effort: worker_effort.clone(),
                    external_session_id: None,
                    worktree_path: Some(wt_str.clone()),
                    progress_pct: 5,
                    tokens_used: 0,
                    token_usage: TokenUsage::default(),
                    started_at: now,
                    updated_at: now,
                    logs: vec![LogEntry {
                        timestamp: now,
                        level: LogLevel::Info,
                        message: format!(
                            "Spawned {} worker{skill_suffix} in worktree {wt_str}",
                            backend.label()
                        ),
                    }],
                    final_report: None,
                    progress: SessionProgress::default(),
                };
                (sid, p, None, Some(sess))
            }
        };

        let effort = effort_override.or(worker_effort);
        let new_session = new_session.map(|mut sess| {
            sess.effort = effort.clone();
            sess
        });

        let spec = AgentLaunchSpec {
            session_id: session_id.clone(),
            issue_id: sub_id.clone(),
            repo_id: sub.repo_id.clone(),
            role: SessionRole::SubWorker,
            working_dir: wt_str,
            repo_dir: repo.local_path.clone(),
            prompt,
            append_system_prompt: Some(worker_sys),
            model: model.clone(),
            permission_mode,
            one_shot: false,
            json_schema: None,
            resume_session_id: resume_id,
            mcp_config_json: None,
            builtin_tools: None,
            allowed_tools: vec![],
            add_dirs: vec![],
            permission_prompts: None,
            effort: effort.clone(),
            max_budget_usd: worker_max_budget_usd,
            skill,
        };

        if let EngineMode::Live {
            config, runners, ..
        } = &mut self.mode
        {
            runners.launch(backend, config, &spec)?;
        }

        if let Some((base_ref, conflict_files, has_pr)) = conflict_context_update {
            self.active_conflict_resolutions
                .entry(sub_id.clone())
                .and_modify(|ctx| {
                    ctx.base_ref = base_ref.clone();
                    ctx.conflict_files = conflict_files.clone();
                    ctx.has_pr = has_pr;
                })
                .or_insert_with(|| {
                    ConflictResolutionContext::new(base_ref, conflict_files, has_pr)
                });
        } else {
            self.active_conflict_resolutions.remove(sub_id);
        }

        if let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == sub_id) {
            issue.status = IssueStatus::InProgress;
            issue.branch_name = Some(branch_name);
        }
        if let Some(sess) = new_session {
            self.state.sessions.push(sess);
        } else if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id) {
            sess.backend = backend;
            sess.model = model;
            sess.effort = effort;
        }
        self.resolve_pending_attentions_for_issue(
            sub_id,
            Some(SessionRole::SubWorker),
            "Superseded by worker relaunch",
        );

        self.push_event(
            Some(sub.repo_id),
            Some(sub.key.clone()),
            format!(
                "{} worker running for {} ({})",
                backend.label(),
                sub.key,
                repo.name
            ),
        );
        Ok(())
    }

    pub(super) fn has_active_worker(&self, issue_id: &IssueId) -> bool {
        self.state.sessions.iter().any(|s| {
            &s.issue_id == issue_id
                && s.role == SessionRole::SubWorker
                && matches!(
                    s.status,
                    SessionStatus::Running | SessionStatus::WaitingHuman | SessionStatus::Paused
                )
        })
    }

    pub(super) fn has_active_or_queued_worker(&self, issue_id: &IssueId) -> bool {
        self.state.sessions.iter().any(|s| {
            &s.issue_id == issue_id
                && s.role == SessionRole::SubWorker
                && matches!(
                    s.status,
                    SessionStatus::Queued
                        | SessionStatus::Running
                        | SessionStatus::WaitingHuman
                        | SessionStatus::Paused
                )
        })
    }

    pub(super) fn max_concurrent_workers(&self) -> usize {
        match &self.mode {
            EngineMode::Live { config, .. } => config.max_concurrent_workers(),
            EngineMode::Demo => 3,
        }
    }

    pub(super) fn running_worker_count(&self) -> usize {
        self.state
            .sessions
            .iter()
            .filter(|s| s.role == SessionRole::SubWorker && s.status == SessionStatus::Running)
            .count()
    }

    pub(super) fn queued_worker_sessions(&self) -> impl Iterator<Item = &AgentSession> {
        self.state
            .sessions
            .iter()
            .filter(|s| s.role == SessionRole::SubWorker && s.status == SessionStatus::Queued)
    }

    /// 1-based position of the issue in the worker queue.
    pub(super) fn worker_queue_position(&self, issue_id: &IssueId) -> Option<usize> {
        self.queued_worker_sessions()
            .position(|s| &s.issue_id == issue_id)
            .map(|i| i + 1)
    }

    /// Reorders queued Sub Worker sessions according to `issue_ids`, preserving the relative order
    /// of any queued sessions not listed in `issue_ids`.
    pub(super) fn reorder_worker_queue(&mut self, issue_ids: &[IssueId]) {
        let queued_indices: Vec<usize> = self
            .state
            .sessions
            .iter()
            .enumerate()
            .filter_map(|(idx, s)| {
                (s.role == SessionRole::SubWorker && s.status == SessionStatus::Queued)
                    .then_some(idx)
            })
            .collect();
        if queued_indices.len() <= 1 || issue_ids.is_empty() {
            return;
        }

        let mut queued_sessions: Vec<AgentSession> = queued_indices
            .iter()
            .map(|&idx| self.state.sessions[idx].clone())
            .collect();
        let mut reordered = Vec::with_capacity(queued_sessions.len());

        for target_id in issue_ids {
            let mut i = 0;
            while i < queued_sessions.len() {
                if &queued_sessions[i].issue_id == target_id {
                    reordered.push(queued_sessions.remove(i));
                } else {
                    i += 1;
                }
            }
        }
        reordered.extend(queued_sessions);

        for (slot, session) in queued_indices.into_iter().zip(reordered) {
            self.state.sessions[slot] = session;
        }
        self.push_event(None, None, "Reordered queued worker sessions".into());
    }

    /// A new dispatch also waits while others are queued, so it cannot overtake them.
    pub(super) fn must_queue_worker(&self) -> bool {
        self.running_worker_count() >= self.max_concurrent_workers()
            || self.queued_worker_sessions().next().is_some()
    }

    /// Adds the issue to the worker queue and returns its 1-based position.
    /// An issue already in the queue keeps its place; new instructions are appended.
    pub(super) fn enqueue_worker(
        &mut self,
        issue_id: &IssueId,
        instructions: Option<String>,
    ) -> Result<usize> {
        let issue = self
            .state
            .issue_by_id(issue_id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Issue not found"))?;

        let existing = self
            .queued_worker_sessions()
            .find(|s| &s.issue_id == issue_id)
            .map(|s| s.id.clone());
        let session_id = match existing {
            Some(sid) => sid,
            None => {
                let now = Utc::now();
                let (backend, model, worker_effort) = match &self.mode {
                    EngineMode::Live { .. } => {
                        let (b, m, e, _, _) = self.effective_worker_settings(&issue.repo_id);
                        (b, m, e)
                    }
                    EngineMode::Demo => {
                        if let Some(ov) = &self.worker_override {
                            (ov.harness, ov.model.clone(), ov.effort.clone())
                        } else {
                            (AgentBackend::Simulated, "claude-opus-4-6".into(), None)
                        }
                    }
                };
                let max_workers = self.max_concurrent_workers();
                let sid = SessionId(self.next_id("worker"));
                self.state.sessions.push(AgentSession {
                    id: sid.clone(),
                    issue_id: issue_id.clone(),
                    repo_id: issue.repo_id.clone(),
                    role: SessionRole::SubWorker,
                    status: SessionStatus::Queued,
                    backend,
                    model,
                    effort: worker_effort,
                    external_session_id: None,
                    worktree_path: None,
                    progress_pct: 0,
                    tokens_used: 0,
                    token_usage: TokenUsage::default(),
                    started_at: now,
                    updated_at: now,
                    logs: vec![LogEntry {
                        timestamp: now,
                        level: LogLevel::Info,
                        message: format!(
                            "Queued: starts when one of the {max_workers} worker slots frees up"
                        ),
                    }],
                    final_report: None,
                    progress: SessionProgress::default(),
                });
                sid
            }
        };
        if let Some(note) = instructions {
            self.append_queued_worker_note(&session_id, note);
        }

        let position = self.worker_queue_position(issue_id).unwrap_or(1);
        self.push_event(
            Some(issue.repo_id),
            Some(issue.key.clone()),
            format!("Worker for {} queued (#{position})", issue.key),
        );
        Ok(position)
    }

    pub(super) fn append_queued_worker_note(&mut self, session_id: &SessionId, note: String) {
        self.queued_worker_notes
            .entry(session_id.clone())
            .and_modify(|existing| {
                existing.push_str("\n\n");
                existing.push_str(&note);
            })
            .or_insert(note);
    }

    /// Starts queued workers in FIFO order while worker slots are free.
    pub(super) fn start_queued_workers(&mut self) -> bool {
        let mut changed = false;
        while self.running_worker_count() < self.max_concurrent_workers() {
            let Some(queued) = self.queued_worker_sessions().next().cloned() else {
                break;
            };
            changed = true;
            let note = self.queued_worker_notes.remove(&queued.id);
            let issue = self.state.issue_by_id(&queued.issue_id).cloned();
            let startable = issue.as_ref().is_some_and(|i| {
                !self.state.is_issue_archived(i)
                    && !matches!(i.status, IssueStatus::Done | IssueStatus::InReview)
                    && !self.has_active_worker(&i.id)
            });
            let Some(issue) = issue.filter(|_| startable) else {
                self.state.sessions.retain(|s| s.id != queued.id);
                self.push_event(
                    Some(queued.repo_id.clone()),
                    None,
                    "Dropped a queued worker: its issue is done, archived, or already running"
                        .into(),
                );
                continue;
            };

            if self.is_demo() {
                let now = Utc::now();
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == queued.id) {
                    sess.status = SessionStatus::Running;
                    sess.progress_pct = 5;
                    sess.updated_at = now;
                }
                if let Some(i) = self.state.issues.iter_mut().find(|i| i.id == issue.id) {
                    i.status = IssueStatus::InProgress;
                }
            } else {
                self.state.sessions.retain(|s| s.id != queued.id);
                if let Err(e) = self.launch_live_worker_session_with_note(&issue.id, None, note) {
                    self.record_worker_launch_failure(
                        &issue.id,
                        &issue.repo_id,
                        &issue.key,
                        format!("{e:#}"),
                    );
                    continue;
                }
            }
            self.push_event(
                Some(issue.repo_id.clone()),
                Some(issue.key.clone()),
                format!("Started queued worker for {}", issue.key),
            );
        }
        changed
    }

    /// Records a failed worker launch as a Failed session and asks the operator how to proceed.
    pub(super) fn record_worker_launch_failure(
        &mut self,
        issue_id: &IssueId,
        repo_id: &RepoId,
        issue_key: &str,
        err_msg: String,
    ) {
        let now = Utc::now();
        let failed_sid = SessionId(self.next_id("worker"));
        let (backend, worker_model, worker_effort) = match &self.mode {
            EngineMode::Live { .. } => {
                let (b, m, e, _, _) = self.effective_worker_settings(repo_id);
                (b, m, e)
            }
            EngineMode::Demo => {
                let (b, m, e, _, _) = self.effective_worker_settings(repo_id);
                (b, m, e)
            }
        };
        self.state.sessions.push(AgentSession {
            id: failed_sid.clone(),
            issue_id: issue_id.clone(),
            repo_id: repo_id.clone(),
            role: SessionRole::SubWorker,
            status: SessionStatus::Failed,
            backend,
            model: worker_model,
            effort: worker_effort,
            external_session_id: None,
            worktree_path: None,
            progress_pct: 0,
            tokens_used: 0,
            token_usage: TokenUsage::default(),
            started_at: now,
            updated_at: now,
            logs: vec![LogEntry {
                timestamp: now,
                level: LogLevel::Warn,
                message: format!("Failed to launch worker: {err_msg}"),
            }],
            final_report: None,
            progress: SessionProgress::default(),
        });
        if let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == issue_id) {
            issue.status = IssueStatus::WaitingHuman;
        }
        self.push_event(
            Some(repo_id.clone()),
            Some(issue_key.to_string()),
            format!("Failed to launch worker: {err_msg}"),
        );
        self.raise_attention(
            issue_id,
            &failed_sid,
            repo_id,
            SessionRole::SubWorker,
            AttentionPayload {
                severity: "blocker".into(),
                title: format!("Failed to launch worker for {issue_key}"),
                question: "Launching the sub-issue worker failed. Resolve the underlying issue and choose how to proceed.".into(),
                context: err_msg,
                options: vec![
                    "Retry worker launch".into(),
                    "Wake parent orchestrator".into(),
                ],
            },
        );
    }

    pub(super) fn send_worker_message(
        &mut self,
        issue_id: &IssueId,
        message: String,
    ) -> Result<()> {
        let message = message.trim().to_string();
        if message.is_empty() {
            bail!("Worker message cannot be empty");
        }
        let Some(issue) = self.state.issue_by_id(issue_id).cloned() else {
            bail!("Issue not found");
        };
        if self.state.has_sub_issues(&issue.id) {
            bail!(
                "Issue {} has sub-issues; message a specific sub-issue worker instead",
                issue.key
            );
        }

        let now = Utc::now();

        // If this worker had a pending human attention request, resolve it as answered by Parent.
        self.stop_running_assessments(issue_id);
        self.reset_assessment_auto_handle_count(issue_id);
        self.resolve_pending_attentions_for_issue(
            issue_id,
            Some(SessionRole::SubWorker),
            &format!("[Parent] {message}"),
        );

        let queued_session = self
            .queued_worker_sessions()
            .find(|s| &s.issue_id == issue_id)
            .map(|s| s.id.clone());
        if let Some(sid) = queued_session {
            self.append_queued_worker_note(&sid, message.clone());
            self.push_event(
                Some(issue.repo_id),
                Some(issue.key.clone()),
                format!(
                    "Message for queued worker {} will be sent when it starts: {}",
                    issue.key,
                    truncate_preview(&message, 80)
                ),
            );
            return Ok(());
        }

        if self.is_demo() {
            if let Some(i) = self.state.issues.iter_mut().find(|i| &i.id == issue_id) {
                i.status = IssueStatus::InProgress;
            }
            if let Some(sess) = self
                .state
                .sessions
                .iter_mut()
                .rev()
                .find(|s| &s.issue_id == issue_id && s.role == SessionRole::SubWorker)
            {
                sess.status = SessionStatus::Running;
                sess.updated_at = now;
                sess.logs.push(LogEntry {
                    timestamp: now,
                    level: LogLevel::Decision,
                    message: format!("Parent message: {}", truncate_preview(&message, 120)),
                });
            } else {
                let sid = SessionId(self.next_id("worker"));
                self.state.sessions.push(AgentSession {
                    id: sid,
                    issue_id: issue_id.clone(),
                    repo_id: issue.repo_id.clone(),
                    role: SessionRole::SubWorker,
                    status: SessionStatus::Running,
                    backend: AgentBackend::Simulated,
                    model: "claude-opus-4-6".into(),
                    effort: Some("high".into()),
                    external_session_id: None,
                    worktree_path: None,
                    progress_pct: 10,
                    tokens_used: 0,
                    token_usage: TokenUsage::default(),
                    started_at: now,
                    updated_at: now,
                    logs: vec![LogEntry {
                        timestamp: now,
                        level: LogLevel::Decision,
                        message: format!("Parent message: {}", truncate_preview(&message, 120)),
                    }],
                    final_report: None,
                    progress: SessionProgress::default(),
                });
            }
            self.push_event(
                Some(issue.repo_id),
                Some(issue.key.clone()),
                format!(
                    "Parent messaged worker {}: {}",
                    issue.key,
                    truncate_preview(&message, 80)
                ),
            );
            return Ok(());
        }

        let latest_worker = self
            .state
            .sessions
            .iter()
            .rev()
            .find(|s| &s.issue_id == issue_id && s.role == SessionRole::SubWorker)
            .map(|s| (s.id.clone(), s.status, s.external_session_id.clone()));

        match latest_worker {
            Some((sid, status, ext_id)) => {
                if status == SessionStatus::Running
                    && let EngineMode::Live { runners, .. } = &self.mode
                {
                    runners.stop(&sid);
                }

                match ext_id {
                    Some(external_session_id) => {
                        self.launch_live_worker_session(
                            issue_id,
                            Some(WorkerResumePrompt::ParentMessage {
                                session_id: sid.clone(),
                                external_session_id,
                                message: message.clone(),
                            }),
                        )?;
                    }
                    None => {
                        self.launch_live_worker_session_with_note(
                            issue_id,
                            Some(WorkerResumePrompt::RestartInWorktree {
                                session_id: sid.clone(),
                            }),
                            Some(message.clone()),
                        )?;
                    }
                }

                if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == sid) {
                    sess.status = SessionStatus::Running;
                    sess.updated_at = now;
                    sess.progress.blocker_note = None;
                    sess.logs.push(LogEntry {
                        timestamp: now,
                        level: LogLevel::Decision,
                        message: format!("Parent message: {}", truncate_preview(&message, 120)),
                    });
                }
            }
            None => {
                self.launch_live_worker_session_with_note(issue_id, None, Some(message.clone()))?;
            }
        }

        self.push_event(
            Some(issue.repo_id),
            Some(issue.key.clone()),
            format!(
                "Parent messaged worker {}: {}",
                issue.key,
                truncate_preview(&message, 80)
            ),
        );
        Ok(())
    }

    pub(super) fn toggle_pause_session(&mut self, session_id: &SessionId) -> Result<()> {
        let now = Utc::now();
        let (issue_id, repo_id, role, old_status, ext_id, sess_backend) =
            match self.state.sessions.iter().find(|s| &s.id == session_id) {
                Some(s) => (
                    s.issue_id.clone(),
                    s.repo_id.clone(),
                    s.role,
                    s.status,
                    s.external_session_id.clone(),
                    s.backend,
                ),
                None => bail!("Session not found"),
            };

        let (new_status, log_msg) = match old_status {
            SessionStatus::Running => {
                if let EngineMode::Live { runners, .. } = &self.mode {
                    runners.stop(session_id);
                }
                (SessionStatus::Paused, "Session paused by operator")
            }
            SessionStatus::Paused => {
                if !self.is_demo() && role == SessionRole::SubWorker {
                    let resume = if let Some(conflict_ctx) =
                        self.active_conflict_resolutions.get(&issue_id).cloned()
                    {
                        let (base_ref, conflict_files) =
                            self.refresh_conflict_context(&issue_id, &conflict_ctx);
                        let (conflict_backend, _, _, _, _) =
                            self.effective_conflict_settings(&repo_id);
                        match ext_id {
                            Some(external_session_id) if sess_backend == conflict_backend => {
                                WorkerResumePrompt::ResolveConflicts {
                                    session_id: session_id.clone(),
                                    external_session_id,
                                    base_ref,
                                    conflict_files,
                                    has_pr: conflict_ctx.has_pr,
                                    operator_note: None,
                                }
                            }
                            _ => WorkerResumePrompt::ResolveConflictsFresh {
                                reuse_session_id: Some(session_id.clone()),
                                base_ref,
                                conflict_files,
                                has_pr: conflict_ctx.has_pr,
                                operator_note: None,
                            },
                        }
                    } else {
                        match ext_id {
                            Some(external_session_id) => WorkerResumePrompt::ContinueWork {
                                session_id: session_id.clone(),
                                external_session_id,
                                reason: "Session resumed after pause/restart.".into(),
                            },
                            None => WorkerResumePrompt::RestartInWorktree {
                                session_id: session_id.clone(),
                            },
                        }
                    };
                    self.launch_live_worker_session(&issue_id, Some(resume))?;
                }
                (SessionStatus::Running, "Session resumed")
            }
            _ => return Ok(()),
        };

        if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == session_id) {
            sess.status = new_status;
            sess.updated_at = now;
            sess.logs.push(LogEntry {
                timestamp: now,
                level: LogLevel::Info,
                message: log_msg.into(),
            });
        }

        let issue_key = self.state.issue_by_id(&issue_id).map(|i| i.key.clone());
        self.push_event(Some(repo_id), issue_key, log_msg.into());
        Ok(())
    }

    pub(super) fn resolve_attention(
        &mut self,
        attention_id: &AttentionId,
        answer: String,
    ) -> Result<()> {
        if self
            .state
            .pending_pr_feedback_attentions
            .iter()
            .any(|p| &p.attention_id == attention_id)
        {
            return self.resolve_pr_feedback_attention(attention_id, answer);
        }

        let now = Utc::now();
        let (issue_id, session_id, repo_id, role, title) = {
            let Some(att) = self
                .state
                .attentions
                .iter_mut()
                .find(|a| &a.id == attention_id)
            else {
                bail!("Attention request not found");
            };
            att.status = AttentionStatus::Resolved {
                answer: answer.clone(),
                resolved_at: now,
            };
            (
                att.issue_id.clone(),
                att.session_id.clone(),
                att.repo_id.clone(),
                att.role,
                att.title.clone(),
            )
        };

        let (issue_key, parent_id, prev_issue_status) = self
            .state
            .issue_by_id(&issue_id)
            .map(|i| (i.key.clone(), i.parent_id().cloned(), Some(i.status)))
            .unwrap_or_else(|| ("UNKNOWN".into(), None, None));

        if role == SessionRole::Supervisor {
            let note = format!("[Supervisor] {title} -> {answer}");
            if !self.state.heartbeat.decisions.contains(&note) {
                self.state.heartbeat.decisions.push(note);
            }
            self.push_event(
                None,
                None,
                format!("Resolved Supervisor attention \"{title}\""),
            );
            return Ok(());
        }

        let is_demo = self.is_demo();
        self.stop_running_assessments(&issue_id);
        self.reset_assessment_auto_handle_count(&issue_id);
        let (ext_session_id, prev_sess_status, prev_sess_backend) = self
            .state
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .map(|s| {
                (
                    s.external_session_id.clone(),
                    Some(s.status),
                    Some(s.backend),
                )
            })
            .unwrap_or((None, None, None));

        let target_parent = parent_id.clone().unwrap_or_else(|| issue_id.clone());
        let escalate_to_parent = role == SessionRole::SubWorker
            && (answer.eq_ignore_ascii_case("Wake parent orchestrator")
                || answer.eq_ignore_ascii_case("Escalate to Parent Orchestrator"));
        let mut reused_existing_session =
            role == SessionRole::SubWorker && ext_session_id.is_some() && !escalate_to_parent;

        if !is_demo {
            let launch_res = if role == SessionRole::SubWorker && !escalate_to_parent {
                if let Some(conflict_ctx) = self.active_conflict_resolutions.get(&issue_id).cloned()
                {
                    if conflict_ctx.is_retry_blocked() {
                        Err(anyhow::anyhow!(
                            "Conflict resolution retry blocked for {issue_key}: repeated failure with the same error ({})",
                            conflict_ctx
                                .last_failure_reason
                                .as_deref()
                                .unwrap_or("unknown error")
                        ))
                    } else {
                        let (base_ref, conflict_files) =
                            self.refresh_conflict_context(&issue_id, &conflict_ctx);
                        let (conflict_backend, _, _, _, _) =
                            self.effective_conflict_settings(&repo_id);
                        let operator_note =
                            (!is_standard_resume_answer(&answer)).then(|| answer.clone());
                        if let Some(ext_id) = ext_session_id.clone()
                            && prev_sess_backend == Some(conflict_backend)
                        {
                            reused_existing_session = true;
                            self.launch_live_worker_session(
                                &issue_id,
                                Some(WorkerResumePrompt::ResolveConflicts {
                                    session_id: session_id.clone(),
                                    external_session_id: ext_id,
                                    base_ref,
                                    conflict_files,
                                    has_pr: conflict_ctx.has_pr,
                                    operator_note,
                                }),
                            )
                        } else {
                            reused_existing_session = false;
                            self.launch_live_worker_session(
                                &issue_id,
                                Some(WorkerResumePrompt::ResolveConflictsFresh {
                                    reuse_session_id: None,
                                    base_ref,
                                    conflict_files,
                                    has_pr: conflict_ctx.has_pr,
                                    operator_note,
                                }),
                            )
                        }
                    }
                } else if let Some(ext_id) = ext_session_id.clone() {
                    self.launch_live_worker_session(
                        &issue_id,
                        Some(WorkerResumePrompt::AttentionAnswer {
                            session_id: session_id.clone(),
                            external_session_id: ext_id,
                            answer: answer.clone(),
                        }),
                    )
                } else {
                    self.launch_live_worker_session(&issue_id, None)
                }
            } else {
                if escalate_to_parent {
                    self.active_conflict_resolutions.remove(&issue_id);
                }
                let mode = self.followup_parent_wake_mode(&target_parent);
                self.wake_parent_with_mode(
                    &target_parent,
                    format!("Operator answered \"{title}\": {answer}"),
                    mode,
                )
            };

            if let Err(e) = launch_res {
                // Keep the attention request pending and preserve issue/session state on failure
                if let Some(att) = self
                    .state
                    .attentions
                    .iter_mut()
                    .find(|a| &a.id == attention_id)
                {
                    att.status = AttentionStatus::Pending;
                }
                if let Some(prev) = prev_issue_status
                    && let Some(issue) = self.state.issues.iter_mut().find(|i| i.id == issue_id)
                {
                    issue.status = prev;
                }
                if let Some(prev) = prev_sess_status
                    && let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id)
                {
                    sess.status = prev;
                    sess.updated_at = now;
                    sess.logs.push(LogEntry {
                        timestamp: now,
                        level: LogLevel::Warn,
                        message: format!("Retry failed: {e:#}"),
                    });
                }
                self.push_event(
                    Some(repo_id),
                    Some(issue_key),
                    format!("Failed to resume after decision: {e:#}"),
                );
                return Err(e);
            }
        }

        if is_demo || reused_existing_session {
            if let Some(issue) = self.state.issues.iter_mut().find(|i| i.id == issue_id)
                && (role == SessionRole::SubWorker
                    || !matches!(issue.status, IssueStatus::Backlog | IssueStatus::Ready))
            {
                issue.status = IssueStatus::InProgress;
            }
            if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id) {
                sess.status = SessionStatus::Running;
                sess.updated_at = now;
                sess.progress.blocker_note = None;
                sess.logs.push(LogEntry {
                    timestamp: now,
                    level: LogLevel::Decision,
                    message: format!("Operator answered: \"{answer}\" -> resuming"),
                });
            }
        } else if escalate_to_parent
            && let Some(issue) = self.state.issues.iter_mut().find(|i| i.id == issue_id)
        {
            issue.status = IssueStatus::Ready;
        }

        if let Some(ctx) = self
            .state
            .parent_contexts
            .iter_mut()
            .find(|c| c.issue_id == target_parent)
        {
            ctx.decisions
                .push(format!("[{issue_key}] {title} -> {answer}"));
        }

        self.push_event(
            Some(repo_id),
            Some(issue_key),
            format!("Resolved \"{title}\" -> agent resumed"),
        );
        Ok(())
    }

    fn resolve_pr_feedback_attention(
        &mut self,
        attention_id: &AttentionId,
        answer: String,
    ) -> Result<()> {
        let now = Utc::now();
        let Some(pending) = self
            .state
            .pending_pr_feedback_attentions
            .iter()
            .find(|p| &p.attention_id == attention_id)
            .cloned()
        else {
            bail!("PR feedback attention metadata not found");
        };
        let (repo_id, title) = {
            let Some(att) = self.state.attentions.iter().find(|a| &a.id == attention_id) else {
                bail!("Attention request not found");
            };
            (att.repo_id.clone(), att.title.clone())
        };
        let issue_key = self
            .state
            .issue_by_id(&pending.issue_id)
            .map(|i| i.key.clone())
            .unwrap_or_else(|| "UNKNOWN".into());

        if is_pr_feedback_ignore_answer(&answer) {
            if let Some(att) = self
                .state
                .attentions
                .iter_mut()
                .find(|a| &a.id == attention_id)
            {
                att.status = AttentionStatus::Resolved {
                    answer,
                    resolved_at: now,
                };
            }
            self.state
                .pending_pr_feedback_attentions
                .retain(|p| &p.attention_id != attention_id);
            self.record_pr_poll_processed_ids(&pending.issue_id, &pending.event_ids);
            self.push_event(
                Some(repo_id),
                Some(issue_key.clone()),
                format!(
                    "Ignored GitHub PR feedback for {issue_key} (marked {} item(s) as read)",
                    pending.event_ids.len()
                ),
            );
            return Ok(());
        }

        let trimmed_answer = answer.trim();
        let feedback = if trimmed_answer.is_empty() || trimmed_answer == PR_FEEDBACK_APPROVE_OPTION
        {
            pending.formatted_feedback.clone()
        } else {
            format!(
                "{}\n\nOperator note:\n{trimmed_answer}",
                pending.formatted_feedback
            )
        };

        self.request_changes(&pending.issue_id, feedback)?;

        if let Some(att) = self
            .state
            .attentions
            .iter_mut()
            .find(|a| &a.id == attention_id)
        {
            att.status = AttentionStatus::Resolved {
                answer,
                resolved_at: now,
            };
        }
        self.state
            .pending_pr_feedback_attentions
            .retain(|p| &p.attention_id != attention_id);
        self.record_pr_poll_processed_ids(&pending.issue_id, &pending.event_ids);
        self.push_event(
            Some(repo_id),
            Some(issue_key),
            format!("Approved \"{title}\" -> forwarded GitHub PR feedback to worker"),
        );
        Ok(())
    }

    pub(super) fn dismiss_attention(&mut self, attention_id: &AttentionId) -> Result<()> {
        let now = Utc::now();
        let (issue_id, session_id, repo_id, role, title) = {
            let Some(att) = self
                .state
                .attentions
                .iter_mut()
                .find(|a| &a.id == attention_id)
            else {
                bail!("Attention request not found");
            };
            if !att.is_pending() {
                bail!("Attention request is already resolved");
            }
            att.status = AttentionStatus::Resolved {
                answer: "Dismissed by operator".into(),
                resolved_at: now,
            };
            (
                att.issue_id.clone(),
                att.session_id.clone(),
                att.repo_id.clone(),
                att.role,
                att.title.clone(),
            )
        };

        let issue_key = self
            .state
            .issue_by_id(&issue_id)
            .map(|i| i.key.clone())
            .unwrap_or_else(|| "UNKNOWN".into());

        let has_other_pending = self
            .state
            .attentions
            .iter()
            .any(|a| a.is_pending() && a.issue_id == issue_id);

        if !has_other_pending {
            self.active_conflict_resolutions.remove(&issue_id);
            if let Some(issue) = self.state.issues.iter_mut().find(|i| i.id == issue_id)
                && issue.status == IssueStatus::WaitingHuman
            {
                issue.status = IssueStatus::Ready;
            }
            if role == SessionRole::ParentOrchestrator
                && let Some(ctx) = self
                    .state
                    .parent_contexts
                    .iter_mut()
                    .find(|c| c.issue_id == issue_id)
                && ctx.state == ParentState::WaitingHuman
            {
                ctx.state = ParentState::Sleeping;
            }
        }

        if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id) {
            if sess.status == SessionStatus::WaitingHuman {
                sess.status = SessionStatus::Completed;
            }
            sess.updated_at = now;
            sess.logs.push(LogEntry {
                timestamp: now,
                level: LogLevel::Decision,
                message: format!("Attention \"{title}\" dismissed by operator"),
            });
        }

        if let Some(pos) = self
            .state
            .pending_pr_feedback_attentions
            .iter()
            .position(|p| &p.attention_id == attention_id)
        {
            let removed = self.state.pending_pr_feedback_attentions.remove(pos);
            self.record_pr_poll_processed_ids(&removed.issue_id, &removed.event_ids);
        }

        self.push_event(
            Some(repo_id),
            Some(issue_key),
            format!("Dismissed \"{title}\""),
        );
        Ok(())
    }

    pub(super) fn resolve_pending_attentions_for_issue(
        &mut self,
        issue_id: &IssueId,
        role_filter: Option<SessionRole>,
        answer: &str,
    ) {
        let now = Utc::now();
        let mut resolved_ids = Vec::new();
        for att in &mut self.state.attentions {
            if att.is_pending()
                && &att.issue_id == issue_id
                && role_filter.is_none_or(|role| att.role == role)
            {
                att.status = AttentionStatus::Resolved {
                    answer: answer.to_string(),
                    resolved_at: now,
                };
                resolved_ids.push(att.id.clone());
            }
        }
        if !resolved_ids.is_empty() {
            self.state
                .pending_pr_feedback_attentions
                .retain(|p| !resolved_ids.contains(&p.attention_id));
        }
    }

    pub(super) fn move_issue_to_todo(&mut self, issue_id: &IssueId) -> Result<()> {
        let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == issue_id) else {
            bail!("Issue not found");
        };
        if issue.status != IssueStatus::Backlog {
            bail!("{} is not in Backlog", issue.key);
        }
        issue.status = IssueStatus::Ready;
        let (repo_id, key) = (issue.repo_id.clone(), issue.key.clone());
        self.push_event(
            Some(repo_id),
            Some(key.clone()),
            format!("Moved {key} to Todo"),
        );
        Ok(())
    }

    pub(super) fn discard_worktree(&mut self, issue_id: &IssueId) -> Result<()> {
        let Some(issue) = self.state.issue_by_id(issue_id).cloned() else {
            bail!("Issue not found");
        };
        if self.state.has_sub_issues(&issue.id) {
            bail!("Discard applies to Sub Issues");
        }
        if self.has_active_worker(issue_id) {
            bail!("Pause or stop the active worker for {} first", issue.key);
        }
        self.stop_running_reviews(issue_id);
        self.stop_running_assessments(issue_id);
        self.reset_assessment_auto_handle_count(issue_id);

        if !self.is_demo()
            && let Some(repo) = self.state.repo_by_id(&issue.repo_id).cloned()
        {
            let wt_path = self.resolve_issue_worktree_path(&issue);
            remove_worktree_and_branch(
                Path::new(&repo.local_path),
                wt_path.as_deref(),
                issue.branch_name.as_deref(),
            )?;
        }

        if let Some(i) = self.state.issues.iter_mut().find(|i| &i.id == issue_id) {
            i.status = IssueStatus::Ready;
            i.branch_name = None;
            i.pr_url = None;
            i.review_summary = None;
            i.agent_review = None;
        }
        self.active_conflict_resolutions.remove(issue_id);
        self.resolve_pending_attentions_for_issue(
            issue_id,
            Some(SessionRole::SubWorker),
            "Superseded by worktree discard",
        );
        self.push_event(
            Some(issue.repo_id),
            Some(issue.key.clone()),
            format!("Discarded worktree for {} -> reset to Ready", issue.key),
        );
        Ok(())
    }

    pub(super) fn handle_live_worker_finished(
        &mut self,
        session_id: &SessionId,
        issue_id: &IssueId,
        repo_id: &RepoId,
        success: bool,
        final_text: &str,
        error: Option<String>,
    ) {
        let now = Utc::now();
        let (issue_key, parent_id, initial_status) = self
            .state
            .issue_by_id(issue_id)
            .map(|i| (i.key.clone(), i.parent_id().cloned(), Some(i.status)))
            .unwrap_or_else(|| ("UNKNOWN".into(), None, None));
        let already_closed = matches!(
            initial_status,
            Some(IssueStatus::Done | IssueStatus::Archived)
        );

        if let Some(att_payload) = extract_attention_payload(final_text) {
            if already_closed {
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == session_id) {
                    sess.status = SessionStatus::Completed;
                    sess.updated_at = now;
                    sess.logs.push(LogEntry {
                        timestamp: now,
                        level: LogLevel::Info,
                        message: format!(
                            "Ignored attention request \"{}\" because {} is already {}",
                            att_payload.title,
                            issue_key,
                            initial_status
                                .map(|s| s.label())
                                .unwrap_or("closed")
                        ),
                    });
                }
                return;
            }
            if self.assess_before_human_enabled()
                && self.can_auto_handle_worker_assessment(issue_id)
            {
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == session_id) {
                    sess.status = SessionStatus::Paused;
                    sess.updated_at = now;
                    sess.logs.push(LogEntry {
                        timestamp: now,
                        level: LogLevel::Info,
                        message: format!(
                            "Worker requested attention (\"{}\") -> assessing before calling human...",
                            att_payload.title
                        ),
                    });
                }
                match self.launch_worker_attention_assessment(
                    issue_id,
                    session_id,
                    repo_id,
                    &issue_key,
                    att_payload.clone(),
                ) {
                    Ok(()) => return,
                    Err(e) => {
                        self.push_event(
                            Some(repo_id.clone()),
                            Some(issue_key.clone()),
                            format!(
                                "Failed to start worker attention assessment for {issue_key} ({e:#}) -> escalating to human"
                            ),
                        );
                    }
                }
            }
            self.emit_worker_attention_to_human(issue_id, session_id, repo_id, att_payload);
            return;
        }

        if success {
            self.active_conflict_resolutions.remove(issue_id);
            self.reset_assessment_auto_handle_count(issue_id);
            let worktree_path = self
                .state
                .sessions
                .iter()
                .find(|s| &s.id == session_id)
                .and_then(|s| s.worktree_path.clone());
            let issue_snapshot = self.state.issue_by_id(issue_id).cloned();
            let repo_snapshot = self.state.repo_by_id(repo_id).cloned();

            let mut auto_commit_note: Option<(LogLevel, String)> = None;
            let mut summary: Option<ReviewSummary> = None;

            if let (Some(wt_str), Some(issue), Some(repo)) =
                (&worktree_path, &issue_snapshot, &repo_snapshot)
            {
                let wt = Path::new(wt_str);
                if wt.exists() {
                    match ensure_worktree_committed(wt, &issue.key, &issue.title) {
                        Ok(true) => {
                            auto_commit_note = Some((
                                LogLevel::Info,
                                "Auto-committed uncommitted worktree changes for review".into(),
                            ));
                        }
                        Ok(false) => {}
                        Err(e) => {
                            auto_commit_note = Some((
                                LogLevel::Warn,
                                format!("Could not auto-commit worktree changes: {e:#}"),
                            ));
                        }
                    }
                    if let Ok(s) = collect_review_summary(wt, &repo.default_branch) {
                        summary = Some(s);
                    }
                }
            }

            let has_pr = issue_snapshot.as_ref().is_some_and(Issue::has_pr);
            let completed_without_changes = !already_closed
                && !has_pr
                && summary.as_ref().is_some_and(ReviewSummary::has_no_changes);
            let finishes_immediately = already_closed || completed_without_changes;

            if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == session_id) {
                sess.status = SessionStatus::Completed;
                sess.progress_pct = 100;
                sess.updated_at = now;
                sess.progress.blocker_note = None;
                let report = final_text.trim();
                sess.final_report = (!report.is_empty()).then(|| report.to_string());
                if let Some((lvl, msg)) = auto_commit_note {
                    if lvl == LogLevel::Warn {
                        sess.progress.blocker_note = Some(msg.clone());
                    }
                    sess.logs.push(LogEntry {
                        timestamp: now,
                        level: lvl,
                        message: msg,
                    });
                }
                let completion_msg = if already_closed {
                    format!(
                        "Worker session completed — issue is already {}",
                        initial_status
                            .map(|s| s.label())
                            .unwrap_or("closed")
                    )
                } else if completed_without_changes {
                    "Worker session completed with no code changes — marked Done".into()
                } else {
                    "Worker session completed cleanly — ready for review".into()
                };
                sess.logs.push(LogEntry {
                    timestamp: now,
                    level: LogLevel::Success,
                    message: completion_msg,
                });
            }
            if let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == issue_id) {
                if !already_closed {
                    issue.status = if completed_without_changes {
                        IssueStatus::Done
                    } else {
                        IssueStatus::InReview
                    };
                }
                if summary.is_some() {
                    issue.review_summary = summary.clone();
                }
            }
            self.resolve_pending_attentions_for_issue(
                issue_id,
                Some(SessionRole::SubWorker),
                "Resolved by worker completion",
            );
            self.extract_knowledge_from_worker_completion(
                session_id, issue_id, repo_id, &issue_key, final_text,
            );

            if !already_closed {
                let comment_body = format_worker_completed_comment(
                    issue_snapshot
                        .as_ref()
                        .and_then(|i| i.branch_name.as_deref()),
                    summary.as_ref(),
                    {
                        let r = final_text.trim();
                        (!r.is_empty()).then_some(r)
                    },
                    DEFAULT_MAX_FINAL_REPORT_CHARS,
                );
                self.post_linear_lifecycle_comment(
                    issue_id,
                    repo_id,
                    &issue_key,
                    LinearCommentEvent::WorkerCompleted,
                    comment_body,
                );
            }

            if finishes_immediately {
                let cleanup = match &self.mode {
                    EngineMode::Live { config, .. } => config.review.cleanup_worktree_on_approve,
                    EngineMode::Demo => false,
                };
                if cleanup
                    && summary.as_ref().is_some_and(ReviewSummary::has_no_changes)
                    && let (Some(issue), Some(repo)) = (&issue_snapshot, &repo_snapshot)
                {
                    let wt = worktree_path.as_deref().map(Path::new);
                    let _ = remove_worktree_and_branch(
                        Path::new(&repo.local_path),
                        wt,
                        issue.branch_name.as_deref(),
                    );
                }

                match parent_id {
                    Some(pid) => {
                        self.maybe_complete_parent(&pid);
                        let parent_finished = self.state.issue_by_id(&pid).is_some_and(|p| {
                            matches!(p.status, IssueStatus::Done | IssueStatus::Archived)
                        });
                        let event_msg = if already_closed {
                            format!(
                                "Worker completed {issue_key} (already {})",
                                initial_status.map(|s| s.label()).unwrap_or("closed")
                            )
                        } else if parent_finished {
                            format!("Worker completed {issue_key} with no code changes -> Done")
                        } else {
                            format!(
                                "Worker completed {issue_key} with no code changes (Done) -> waking Parent Orchestrator"
                            )
                        };
                        self.push_event(Some(repo_id.clone()), Some(issue_key.clone()), event_msg);
                        if !parent_finished {
                            let _ = self.wake_parent(
                                &pid,
                                format!(
                                    "Sub-issue {issue_key} completed without code changes -> evaluate next steps"
                                ),
                            );
                        }
                    }
                    None => {
                        let event_msg = if already_closed {
                            format!(
                                "Worker completed {issue_key} (already {})",
                                initial_status.map(|s| s.label()).unwrap_or("closed")
                            )
                        } else {
                            format!("Worker completed {issue_key} with no code changes -> Done")
                        };
                        self.push_event(Some(repo_id.clone()), Some(issue_key.clone()), event_msg);
                        if let Some(ctx) = self
                            .state
                            .parent_contexts
                            .iter_mut()
                            .find(|c| &c.issue_id == issue_id)
                        {
                            ctx.state = ParentState::Completed;
                        }
                    }
                }
                return;
            }

            // Handle automatic push (if PR already exists) or automatic PR creation (if configured)
            if let (Some(wt_str), Some(issue), Some(repo)) =
                (worktree_path, issue_snapshot, repo_snapshot)
            {
                let wt_path = PathBuf::from(&wt_str);
                let configured_mode = self.configured_review_mode(repo_id);
                let (pr_creation, review_tx) = match &self.mode {
                    EngineMode::Live {
                        config, review_tx, ..
                    } => (
                        config.effective_pr_creation(repo_id),
                        Some(review_tx.clone()),
                    ),
                    EngineMode::Demo => (PrCreationMode::Manual, None),
                };

                if let (Some(tx), Some(branch_name)) = (review_tx, issue.branch_name.clone()) {
                    if issue.pr_url.is_some() && wt_path.exists() {
                        let iid = issue.id.clone();
                        let rid = issue.repo_id.clone();
                        let key = issue.key.clone();
                        thread::spawn(move || {
                            let res =
                                push_branch(&wt_path, &branch_name).map_err(|e| format!("{e:#}"));
                            let _ = tx.send(ReviewJobResult::BranchPushed {
                                issue_id: iid,
                                repo_id: rid,
                                issue_key: key,
                                result: res,
                            });
                        });
                    } else if matches!(
                        pr_creation,
                        PrCreationMode::AutoDraft | PrCreationMode::Auto
                    ) && wt_path.exists()
                        && summary.as_ref().is_some_and(|s| s.commits_ahead > 0)
                        && resolve_effective_review_mode(
                            Path::new(&repo.local_path),
                            configured_mode,
                        ) == EffectiveReviewMode::GithubPr
                    {
                        let draft = pr_creation == PrCreationMode::AutoDraft;
                        if let Err(e) = self.launch_parent_pr_draft(
                            &issue,
                            &repo,
                            &wt_path,
                            &branch_name,
                            draft,
                        ) {
                            self.push_event(
                                Some(issue.repo_id.clone()),
                                Some(issue.key.clone()),
                                format!("Failed to start parent PR draft for {}: {e:#}", issue.key),
                            );
                        }
                    }
                }
            }

            // Automatically launch Review Agent when configured and there are changes to review.
            let auto_review = match &self.mode {
                EngineMode::Live { config, .. } => config.effective_auto_review(repo_id),
                EngineMode::Demo => false,
            };
            if auto_review
                && summary
                    .as_ref()
                    .is_some_and(|s| s.commits_ahead > 0 || s.has_uncommitted_changes)
                && let Err(e) = self.launch_live_review_session(issue_id)
            {
                self.push_event(
                    Some(repo_id.clone()),
                    Some(issue_key.clone()),
                    format!("Failed to start review agent for {issue_key}: {e:#}"),
                );
            }

            self.push_event(
                Some(repo_id.clone()),
                Some(issue_key.clone()),
                format!("Worker completed {issue_key} (In Review) -> waking Parent Orchestrator"),
            );
            match parent_id {
                Some(pid) => {
                    let _ = self.wake_parent(
                        &pid,
                        format!("Sub-issue {issue_key} completed -> evaluate next steps"),
                    );
                }
                // The worker implemented a parent without sub-issues: nothing left to schedule.
                None => {
                    if let Some(ctx) = self
                        .state
                        .parent_contexts
                        .iter_mut()
                        .find(|c| &c.issue_id == issue_id)
                    {
                        ctx.state = ParentState::Completed;
                    }
                }
            }
        } else {
            // Pausing kills the process; its failed exit is expected, not a worker failure.
            if self
                .state
                .sessions
                .iter()
                .any(|s| &s.id == session_id && s.status == SessionStatus::Paused)
            {
                return;
            }
            let err_msg = error.unwrap_or_else(|| "Worker process exited with error".into());
            let conflict_failure = self
                .active_conflict_resolutions
                .get_mut(issue_id)
                .map(|ctx| {
                    let repeat_count = ctx.record_failure(&err_msg);
                    (ctx.base_ref.clone(), repeat_count, ctx.is_retry_blocked())
                });

            if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == session_id) {
                sess.status = SessionStatus::Failed;
                sess.updated_at = now;
                let log_msg = match &conflict_failure {
                    Some((base_ref, _, _)) => {
                        format!("Conflict resolution against `{base_ref}` failed: {err_msg}")
                    }
                    None => err_msg.clone(),
                };
                sess.logs.push(LogEntry {
                    timestamp: now,
                    level: LogLevel::Warn,
                    message: log_msg,
                });
                if let Some((_, repeat_count, true)) = &conflict_failure {
                    sess.logs.push(LogEntry {
                        timestamp: now,
                        level: LogLevel::Warn,
                        message: format!(
                            "Stopped retrying conflict resolution after {repeat_count} consecutive failures with the same reason"
                        ),
                    });
                }
            }
            if already_closed {
                self.active_conflict_resolutions.remove(issue_id);
                self.push_event(
                    Some(repo_id.clone()),
                    Some(issue_key.clone()),
                    format!(
                        "Worker exited on {issue_key} (already {}): {err_msg}",
                        initial_status.map(|s| s.label()).unwrap_or("closed")
                    ),
                );
                return;
            }
            let conflict_retry_blocked = conflict_failure
                .as_ref()
                .is_some_and(|(_, _, blocked)| *blocked);
            let conflict_base_ref = conflict_failure.as_ref().map(|(b, _, _)| b.clone());
            let err_for_assessment = err_msg.clone();
            let attention_payload = match conflict_failure {
                Some((base_ref, repeat_count, true)) => {
                    self.push_event(
                        Some(repo_id.clone()),
                        Some(issue_key.clone()),
                        format!(
                            "Conflict resolution failed for {issue_key} (target `{base_ref}`): {err_msg}"
                        ),
                    );
                    self.push_event(
                        Some(repo_id.clone()),
                        Some(issue_key.clone()),
                        format!(
                            "Stopped retrying conflict resolution for {issue_key}: repeated failure with the same reason ({repeat_count}x)"
                        ),
                    );
                    AttentionPayload {
                        severity: "blocker".into(),
                        title: format!(
                            "Conflict resolution failed repeatedly on {issue_key} (`{base_ref}`)"
                        ),
                        question: "Conflict resolution failed repeatedly with the same error. Automatic retry has been stopped to prevent a loop; resolve the underlying cause or escalate.".into(),
                        context: format!(
                            "Target ref: {base_ref}\nRepeated error ({repeat_count}x): {err_msg}"
                        ),
                        options: vec!["Escalate to Parent Orchestrator".into()],
                    }
                }
                Some((base_ref, _, false)) => {
                    self.push_event(
                        Some(repo_id.clone()),
                        Some(issue_key.clone()),
                        format!(
                            "Conflict resolution failed for {issue_key} (target `{base_ref}`): {err_msg}"
                        ),
                    );
                    AttentionPayload {
                        severity: "blocker".into(),
                        title: format!("Conflict resolution failed on {issue_key} (`{base_ref}`)"),
                        question: "The conflict-resolution worker exited with an error. How should we proceed?".into(),
                        context: format!("Target ref: {base_ref}\nError: {err_msg}"),
                        options: vec![
                            "Retry conflict resolution".into(),
                            "Escalate to Parent Orchestrator".into(),
                        ],
                    }
                }
                None => AttentionPayload {
                    severity: "blocker".into(),
                    title: format!("Worker failed on {issue_key}"),
                    question: "The worker exited with an error. How should we proceed?".into(),
                    context: err_msg,
                    options: vec![
                        "Resume session and ask worker to diagnose & fix".into(),
                        "Escalate to Parent Orchestrator".into(),
                    ],
                },
            };

            if self.assess_before_human_enabled()
                && !conflict_retry_blocked
                && self.can_auto_handle_worker_assessment(issue_id)
            {
                match self.launch_worker_failure_assessment(
                    issue_id,
                    session_id,
                    repo_id,
                    &issue_key,
                    &err_for_assessment,
                    conflict_base_ref.as_deref(),
                    attention_payload.clone(),
                ) {
                    Ok(()) => return,
                    Err(e) => {
                        self.push_event(
                            Some(repo_id.clone()),
                            Some(issue_key.clone()),
                            format!(
                                "Failed to start worker failure assessment for {issue_key} ({e:#}) -> escalating to human"
                            ),
                        );
                    }
                }
            }

            self.emit_worker_failure_to_human(issue_id, session_id, repo_id, attention_payload);
        }
    }

    pub(super) fn raise_attention(
        &mut self,
        issue_id: &IssueId,
        session_id: &SessionId,
        repo_id: &RepoId,
        role: SessionRole,
        payload: AttentionPayload,
    ) {
        let severity = match payload.severity.to_lowercase().as_str() {
            "blocker" => AttentionSeverity::Blocker,
            "approval" => AttentionSeverity::Approval,
            _ => AttentionSeverity::Decision,
        };
        let id = AttentionId(self.next_id("att"));
        let issue_key = self.state.issue_by_id(issue_id).map(|i| i.key.clone());
        let issue_title = self.state.issue_by_id(issue_id).map(|i| i.title.clone());
        let title = payload.title.clone();

        self.state.attentions.push(AttentionRequest {
            id,
            issue_id: issue_id.clone(),
            session_id: session_id.clone(),
            repo_id: repo_id.clone(),
            role,
            severity,
            title: payload.title,
            question: payload.question,
            context: payload.context,
            options: if payload.options.is_empty() {
                vec!["Proceed".into(), "Abort".into()]
            } else {
                payload.options
            },
            created_at: Utc::now(),
            status: AttentionStatus::Pending,
        });

        self.push_event(
            Some(repo_id.clone()),
            issue_key.clone(),
            format!("[{}] {title}", severity.label()),
        );

        // Best-effort OS desktop notification in live mode so the user is notified even if TUI is closed
        if !self.is_demo() {
            let summary = crate::desktop_notification::format_issue_summary(
                severity.label(),
                issue_key.as_deref().unwrap_or("task"),
                issue_title.as_deref(),
            );
            crate::desktop_notification::notify(summary, title);
        }
    }

    pub(super) fn refresh_conflict_context(
        &self,
        issue_id: &IssueId,
        previous: &ConflictResolutionContext,
    ) -> (String, Vec<String>) {
        if let Some(issue) = self.state.issue_by_id(issue_id) {
            let repo = self.state.repo_by_id(&issue.repo_id);
            let (detected_ref, detected_files) = self.detect_conflicts_for_issue(issue, repo);
            let base_ref = if detected_ref.is_empty() {
                previous.base_ref.clone()
            } else {
                detected_ref
            };
            let conflict_files = if detected_files.is_empty() {
                previous.conflict_files.clone()
            } else {
                detected_files
            };
            (base_ref, conflict_files)
        } else {
            (previous.base_ref.clone(), previous.conflict_files.clone())
        }
    }

    // -------------------------------------------------------------------------
    // Demo Simulation Mode (used only with `kura --demo`)
    // -------------------------------------------------------------------------
}

fn is_standard_resume_answer(answer: &str) -> bool {
    let trimmed = answer.trim();
    trimmed.eq_ignore_ascii_case("Retry conflict resolution")
        || trimmed.eq_ignore_ascii_case("Resume session and ask worker to diagnose & fix")
        || trimmed.eq_ignore_ascii_case("Retry worker launch")
}
