use super::*;

impl KuraEngine {
    pub(super) fn tick(&mut self) -> bool {
        self.state.tick_count += 1;
        let mut changed = if self.is_demo() {
            self.tick_demo()
        } else {
            self.tick_live()
        };
        if self.start_queued_workers() {
            changed = true;
        }
        changed
    }

    pub(super) fn tick_live(&mut self) -> bool {
        let mut changed = false;
        // 1) Drain Linear sync results
        let sync_result = if let EngineMode::Live {
            sync_rx,
            sync_in_flight,
            ..
        } = &mut self.mode
        {
            match sync_rx.try_recv() {
                Ok(res) => {
                    *sync_in_flight = false;
                    Some(res)
                }
                Err(_) => None,
            }
        } else {
            None
        };

        if let Some(outcome) = sync_result {
            changed = true;
            if !outcome.synced_repo_ids.is_empty() {
                let fetched: Vec<(IssueId, IssueStatus)> = outcome
                    .issues
                    .iter()
                    .map(|i| (i.id.clone(), i.status))
                    .collect();
                self.merge_synced_issues_for_repos(outcome.issues, Some(&outcome.synced_repo_ids));
                self.absorb_linear_synced_statuses(&fetched);
            }
            for err in outcome.errors {
                self.push_event(None, None, format!("Linear sync failed: {err}"));
            }
        }
        if self.drain_linear_status_results() {
            changed = true;
        }
        if self.drain_linear_comment_results() {
            changed = true;
        }

        // If config changed while a sync was in flight, kick off a fresh sync immediately
        let run_pending_sync = match &mut self.mode {
            EngineMode::Live {
                sync_in_flight: false,
                sync_pending_after_inflight,
                linear,
                ..
            } if *sync_pending_after_inflight && !linear.is_empty() => {
                *sync_pending_after_inflight = false;
                true
            }
            _ => false,
        };
        if run_pending_sync {
            let _ = self.trigger_linear_sync();
            changed = true;
        }

        // 2) Hot-reload config.toml on changes (~1s interval) so updated repos/labels take effect immediately
        if self.state.tick_count.is_multiple_of(4) && self.reload_config_if_changed() {
            changed = true;
        }

        // 3) Periodic auto-sync based on config.linear.sync_interval_secs (4 ticks ≈ 1s)
        let should_auto_sync = match &self.mode {
            EngineMode::Live {
                config,
                linear,
                sync_in_flight: false,
                ..
            } if !linear.is_empty() => {
                let secs = config.linear.sync_interval_secs;
                secs > 0 && self.state.tick_count.is_multiple_of(secs * 4)
            }
            _ => false,
        };
        if should_auto_sync {
            let _ = self.trigger_linear_sync();
        }

        // 3) Drain real RunnerEvents
        let events = match &mut self.mode {
            EngineMode::Live { runners, .. } => runners.drain_events(),
            EngineMode::Demo => Vec::new(),
        };

        if !events.is_empty() {
            changed = true;
            for ev in events {
                self.apply_runner_event(ev);
            }
        }

        // 4) Drain background review/PR jobs
        let review_jobs = match &self.mode {
            EngineMode::Live { review_rx, .. } => {
                let mut jobs = Vec::new();
                while let Ok(job) = review_rx.try_recv() {
                    jobs.push(job);
                }
                jobs
            }
            EngineMode::Demo => Vec::new(),
        };
        for job in review_jobs {
            if self.apply_review_job_result(job) {
                changed = true;
            }
        }

        // 4b) Periodic GitHub PR status & review polling based on config.review.pr_poll_interval_secs (4 ticks ≈ 1s)
        let should_poll_prs = match &self.mode {
            EngineMode::Live {
                config,
                pr_poll_in_flight: false,
                ..
            } => {
                let secs = config.review.pr_poll_interval_secs;
                secs > 0 && self.state.tick_count.is_multiple_of(secs * 4)
            }
            _ => false,
        };
        if should_poll_prs {
            self.spawn_pr_poll();
        }
        // 5) Sample activity sparkline buckets (~2s) and probe live worktree diff stats (~5s)
        if self.state.tick_count.is_multiple_of(8) {
            for sess in &mut self.state.sessions {
                if sess.status == SessionStatus::Running {
                    sess.progress.push_activity_sample();
                    changed = true;
                }
            }
        }
        if self.state.tick_count.is_multiple_of(20) {
            self.spawn_live_worktree_summary_probes();
            if self.reap_dead_external_sessions() {
                changed = true;
            }
        }
        // 6) Periodic Supervisor heartbeat check
        if self.maybe_tick_live_heartbeat() {
            changed = true;
        }
        // 7) Periodic knowledge consolidation check
        if self.maybe_tick_live_knowledge() {
            changed = true;
        }
        changed
    }

    fn spawn_live_worktree_summary_probes(&self) {
        let EngineMode::Live { review_tx, .. } = &self.mode else {
            return;
        };
        let targets: Vec<(IssueId, PathBuf, String)> = self
            .state
            .sessions
            .iter()
            .filter(|s| s.role == SessionRole::SubWorker && s.status == SessionStatus::Running)
            .filter_map(|s| {
                let wt = s.worktree_path.as_deref()?;
                let wt_path = PathBuf::from(wt);
                if !wt_path.exists() {
                    return None;
                }
                let default_branch = self
                    .state
                    .repo_by_id(&s.repo_id)
                    .map(|r| r.default_branch.clone())
                    .unwrap_or_else(|| "main".into());
                Some((s.issue_id.clone(), wt_path, default_branch))
            })
            .collect();
        if targets.is_empty() {
            return;
        }
        let tx = review_tx.clone();
        std::thread::spawn(move || {
            for (issue_id, wt_path, default_branch) in targets {
                if let Ok(summary) = collect_review_summary(&wt_path, &default_branch) {
                    let _ = tx.send(ReviewJobResult::LiveWorktreeSummary { issue_id, summary });
                }
            }
        });
    }

    pub(super) fn spawn_pr_poll(&mut self) {
        let targets: Vec<(IssueId, RepoId, String, String, PathBuf)> = self
            .state
            .issues
            .iter()
            .filter(|issue| {
                issue.status == IssueStatus::InReview
                    && !self.state.is_issue_archived(issue)
                    && !self.state.has_sub_issues(&issue.id)
            })
            .filter_map(|issue| {
                let pr_url = issue.pr_url.as_deref()?.trim();
                if pr_url.is_empty() {
                    return None;
                }
                let work_dir = self
                    .resolve_issue_worktree_path(issue)
                    .filter(|p| p.exists())
                    .or_else(|| {
                        self.state
                            .repo_by_id(&issue.repo_id)
                            .map(|r| PathBuf::from(&r.local_path))
                            .filter(|p| p.exists())
                    })
                    .unwrap_or_else(|| PathBuf::from("."));
                Some((
                    issue.id.clone(),
                    issue.repo_id.clone(),
                    issue.key.clone(),
                    pr_url.to_string(),
                    work_dir,
                ))
            })
            .collect();

        struct DiscoverPrCandidate {
            issue_id: IssueId,
            issue_key: String,
            branch_name: Option<String>,
        }
        struct RepoDiscoverGroup {
            repo_dir: PathBuf,
            candidates: Vec<DiscoverPrCandidate>,
        }

        let mut discover_by_repo: HashMap<RepoId, RepoDiscoverGroup> = HashMap::new();
        for issue in &self.state.issues {
            if issue.status != IssueStatus::InProgress
                || self.state.is_issue_archived(issue)
                || self.state.has_sub_issues(&issue.id)
                || issue
                    .pr_url
                    .as_deref()
                    .is_some_and(|u| !u.trim().is_empty())
                || self.has_active_or_queued_worker(&issue.id)
                || self.state.has_running_review(&issue.id)
                || self.has_pending_human_assessment(&issue.id)
                || self.state.pending_attention_for_issue(&issue.id).is_some()
                || (issue.is_parent()
                    && self
                        .state
                        .parent_context(&issue.id)
                        .is_some_and(|c| c.state == ParentState::Awake))
            {
                continue;
            }
            if !self.repo_github_available(&issue.repo_id) {
                continue;
            }
            let Some(repo_dir) = self
                .state
                .repo_by_id(&issue.repo_id)
                .map(|r| PathBuf::from(&r.local_path))
                .filter(|p| p.exists())
            else {
                continue;
            };
            discover_by_repo
                .entry(issue.repo_id.clone())
                .or_insert_with(|| RepoDiscoverGroup {
                    repo_dir,
                    candidates: Vec::new(),
                })
                .candidates
                .push(DiscoverPrCandidate {
                    issue_id: issue.id.clone(),
                    issue_key: issue.key.clone(),
                    branch_name: issue.branch_name.clone(),
                });
        }

        if targets.is_empty() && discover_by_repo.is_empty() {
            return;
        }

        let tx = match &mut self.mode {
            EngineMode::Live {
                review_tx,
                pr_poll_in_flight,
                ..
            } => {
                if *pr_poll_in_flight {
                    return;
                }
                *pr_poll_in_flight = true;
                review_tx.clone()
            }
            EngineMode::Demo => return,
        };

        std::thread::spawn(move || {
            let mut results = Vec::with_capacity(targets.len());
            for (issue_id, repo_id, issue_key, pr_url, work_dir) in targets {
                let result = poll_github_pr(&work_dir, &pr_url).map_err(|e| format!("{e:#}"));
                results.push(PrPollIssueResult {
                    issue_id,
                    repo_id,
                    issue_key,
                    pr_url,
                    result,
                });
            }
            let mut discovered = Vec::new();
            for (repo_id, group) in discover_by_repo {
                if let Ok(open_prs) = list_open_github_prs(&group.repo_dir) {
                    for cand in group.candidates {
                        if let Some(matched) = find_matching_open_pr(
                            &open_prs,
                            cand.branch_name.as_deref(),
                            &cand.issue_key,
                        ) {
                            discovered.push(DiscoveredPr {
                                issue_id: cand.issue_id,
                                repo_id: repo_id.clone(),
                                issue_key: cand.issue_key,
                                pr_url: matched.url.clone(),
                            });
                        }
                    }
                }
            }
            let _ = tx.send(ReviewJobResult::PrPollCompleted {
                results,
                discovered,
            });
        });
    }

    pub(super) fn apply_runner_event(&mut self, ev: RunnerEvent) {
        let now = Utc::now();
        match ev {
            RunnerEvent::SessionBound {
                session_id,
                external_session_id,
            } => {
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id) {
                    sess.external_session_id = Some(external_session_id);
                    sess.updated_at = now;
                }
            }
            RunnerEvent::Log {
                session_id,
                level,
                message,
            } => {
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id) {
                    sess.updated_at = now;
                    let next_pct = if sess.progress_pct < 40 {
                        (sess.progress_pct + 4).min(40)
                    } else if sess.progress_pct < 65 {
                        (sess.progress_pct + 2).min(65)
                    } else if sess.progress_pct < 85
                        || (sess.progress_pct < 95 && sess.logs.len().is_multiple_of(2))
                    {
                        sess.progress_pct + 1
                    } else {
                        sess.progress_pct
                    };
                    sess.progress_pct = next_pct;
                    sess.progress.window_events = sess.progress.window_events.saturating_add(1);
                    if sess.role == SessionRole::Reviewer {
                        sess.progress
                            .record_phase(SessionPhase::Reviewing, now, "Code review");
                    } else if let Some(inferred) =
                        SessionProgress::infer_phase_from_log(level, &message)
                    {
                        let label = match inferred {
                            SessionPhase::Starting => "Started",
                            SessionPhase::Exploring => "Exploring codebase",
                            SessionPhase::Implementing => "Implementing changes",
                            SessionPhase::Testing => "Running tests & checks",
                            SessionPhase::Reviewing => "Reviewing changes",
                            SessionPhase::WrappingUp => "Wrapping up",
                        };
                        sess.progress.record_phase(inferred, now, label);
                    }
                    if level == LogLevel::Warn {
                        sess.progress.blocker_note = Some(message.clone());
                    } else if level == LogLevel::Success {
                        sess.progress.blocker_note = None;
                    }
                    sess.logs.push(LogEntry {
                        timestamp: now,
                        level,
                        message,
                    });
                    if sess.logs.len() > 200 {
                        let drop_n = sess.logs.len() - 200;
                        sess.logs.drain(0..drop_n);
                    }
                }
            }
            RunnerEvent::Progress {
                session_id,
                progress_pct,
            } => {
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id) {
                    sess.updated_at = now;
                    sess.progress_pct = progress_pct.min(95);
                }
            }
            RunnerEvent::TodoUpdated { session_id, todos } => {
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id) {
                    sess.updated_at = now;
                    sess.progress.todos = todos;
                    if let Some(active) = sess.progress.active_todo_label() {
                        sess.progress.current_summary = Some(active.to_string());
                    }
                }
            }
            RunnerEvent::Summary { session_id, text } => {
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id) {
                    sess.updated_at = now;
                    sess.progress.current_summary = Some(text);
                }
            }
            RunnerEvent::Tokens {
                session_id,
                tokens_used,
                usage,
            } => {
                let mut parent_update: Option<(IssueId, u64)> = None;
                let mut supervisor_tokens: u64 = 0;
                let mut knowledge_tokens: u64 = 0;
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == session_id) {
                    sess.tokens_used += tokens_used;
                    sess.token_usage.add_assign(&usage);
                    sess.updated_at = now;
                    if sess.role == SessionRole::ParentOrchestrator {
                        parent_update = Some((sess.issue_id.clone(), tokens_used));
                    } else if sess.role == SessionRole::Supervisor {
                        supervisor_tokens = tokens_used;
                    } else if sess.role == SessionRole::Knowledge {
                        knowledge_tokens = tokens_used;
                    }
                }
                if let Some((pid, tok)) = parent_update
                    && let Some(ctx) = self
                        .state
                        .parent_contexts
                        .iter_mut()
                        .find(|c| c.issue_id == pid)
                {
                    ctx.total_tokens += tok;
                }
                if supervisor_tokens > 0 {
                    self.state.heartbeat.total_tokens += supervisor_tokens;
                }
                if knowledge_tokens > 0 {
                    self.state.knowledge.total_tokens += knowledge_tokens;
                }
            }
            RunnerEvent::Finished {
                session_id,
                success,
                final_text,
                structured_output,
                error,
            } => {
                let meta = self
                    .state
                    .sessions
                    .iter()
                    .find(|s| s.id == session_id)
                    .map(|s| (s.issue_id.clone(), s.repo_id.clone(), s.role));

                let Some((issue_id, repo_id, role)) = meta else {
                    return;
                };

                if let EngineMode::Live {
                    pending_pr_drafts, ..
                } = &mut self.mode
                    && let Some(pending) = pending_pr_drafts.remove(&session_id)
                {
                    self.handle_live_pr_draft_finished(
                        &session_id,
                        pending,
                        success,
                        &final_text,
                        structured_output,
                        error,
                    );
                    return;
                }

                if let Some(pending) = self.pending_human_assessments.remove(&session_id) {
                    self.handle_live_human_assessment_finished(
                        &session_id,
                        pending,
                        success,
                        &final_text,
                        structured_output,
                        error,
                    );
                    return;
                }

                match role {
                    SessionRole::ParentOrchestrator => {
                        self.handle_live_parent_finished(
                            &session_id,
                            &issue_id,
                            &repo_id,
                            success,
                            &final_text,
                            structured_output,
                            error,
                        );
                    }
                    SessionRole::SubWorker => {
                        self.handle_live_worker_finished(
                            &session_id,
                            &issue_id,
                            &repo_id,
                            success,
                            &final_text,
                            error,
                        );
                    }
                    SessionRole::Reviewer => {
                        self.handle_live_review_finished(
                            &session_id,
                            &issue_id,
                            &repo_id,
                            success,
                            &final_text,
                            structured_output,
                            error,
                        );
                    }
                    SessionRole::Supervisor => {
                        self.handle_live_heartbeat_finished(
                            &session_id,
                            &issue_id,
                            &repo_id,
                            success,
                            &final_text,
                            structured_output,
                            error,
                        );
                    }
                    SessionRole::Knowledge => {
                        self.handle_live_knowledge_finished(
                            &session_id,
                            success,
                            &final_text,
                            structured_output,
                            error,
                        );
                    }
                    SessionRole::External => {}
                }
            }
        }
    }

    pub(super) fn tick_demo(&mut self) -> bool {
        let now = Utc::now();
        let tick = self.state.tick_count;
        let mut changed = false;

        let mut parent_sleep_actions: Vec<IssueId> = Vec::new();
        for ctx in &mut self.state.parent_contexts {
            if ctx.state == ParentState::Awake {
                changed = true;
                if ctx.awake_ticks_remaining > 1 {
                    ctx.awake_ticks_remaining -= 1;
                    ctx.total_tokens += 420;
                } else {
                    ctx.awake_ticks_remaining = 0;
                    parent_sleep_actions.push(ctx.issue_id.clone());
                }
            }
        }

        for parent_id in parent_sleep_actions {
            self.finish_demo_parent_wakeup(&parent_id);
        }

        if self.maybe_tick_demo_heartbeat() {
            changed = true;
        }

        if !tick.is_multiple_of(8) {
            return changed;
        }

        let worker_log_samples = [
            (LogLevel::Tool, "Read related modules and existing tests"),
            (LogLevel::Tool, "Edit implementation files..."),
            (LogLevel::Info, "Checking edge cases and error handling"),
            (LogLevel::Tool, "Run unit test suite..."),
            (LogLevel::Info, "Self-reviewing and formatting diff"),
        ];

        let mut completed_subs: Vec<(IssueId, RepoId, String, Option<IssueId>)> = Vec::new();

        for (idx, sess) in self.state.sessions.iter_mut().enumerate() {
            if sess.role != SessionRole::SubWorker || sess.status != SessionStatus::Running {
                continue;
            }
            changed = true;
            let step = if (tick as usize + idx).is_multiple_of(2) {
                7
            } else {
                5
            };
            sess.progress_pct = (sess.progress_pct + step).min(100);
            let added = 1_150 + (idx as u64 * 180);
            sess.tokens_used += added;
            sess.token_usage.add_assign(&TokenUsage {
                input_tokens: 20,
                output_tokens: 180,
                cache_creation_input_tokens: 150,
                cache_read_input_tokens: added.saturating_sub(350),
                cost_usd: 0.0,
            });
            sess.updated_at = now;

            if sess.progress_pct >= 100 {
                sess.status = SessionStatus::Completed;
                sess.logs.push(LogEntry {
                    timestamp: now,
                    level: LogLevel::Success,
                    message: "All tests passed; created PR and completed session".into(),
                });
                let info = self
                    .state
                    .issues
                    .iter()
                    .find(|i| i.id == sess.issue_id)
                    .map(|i| {
                        (
                            i.id.clone(),
                            i.repo_id.clone(),
                            i.key.clone(),
                            i.parent_id().cloned(),
                        )
                    });
                if let Some(item) = info {
                    completed_subs.push(item);
                }
            } else {
                let (lvl, msg) =
                    worker_log_samples[(tick as usize / 8 + idx) % worker_log_samples.len()];
                sess.progress.window_events = sess.progress.window_events.saturating_add(2);
                sess.progress.push_activity_sample();
                let next_phase = if sess.progress_pct < 30 {
                    SessionPhase::Exploring
                } else if sess.progress_pct < 70 {
                    SessionPhase::Implementing
                } else if sess.progress_pct < 92 {
                    SessionPhase::Testing
                } else {
                    SessionPhase::WrappingUp
                };
                let phase_label = match next_phase {
                    SessionPhase::Starting => "Started",
                    SessionPhase::Exploring => "Exploring codebase",
                    SessionPhase::Implementing => "Implementing changes",
                    SessionPhase::Testing => "Running tests & checks",
                    SessionPhase::Reviewing => "Reviewing changes",
                    SessionPhase::WrappingUp => "Wrapping up",
                };
                sess.progress.record_phase(next_phase, now, phase_label);
                sess.progress.current_summary = Some(msg.to_string());
                sess.logs.push(LogEntry {
                    timestamp: now,
                    level: lvl,
                    message: format!("{msg} ({}%)", sess.progress_pct),
                });
                if sess.logs.len() > 40 {
                    let drop_n = sess.logs.len() - 40;
                    sess.logs.drain(0..drop_n);
                }
            }
        }

        for (sub_id, repo_id, key, parent_id) in completed_subs {
            if let Some(issue) = self.state.issues.iter_mut().find(|i| i.id == sub_id) {
                issue.status = IssueStatus::InReview;
                issue.review_summary = Some(ReviewSummary {
                    base_branch: "main".into(),
                    commits_ahead: 1,
                    files_changed: 2,
                    insertions: 84,
                    deletions: 12,
                    has_uncommitted_changes: false,
                    commit_subjects: vec![format!("f1c0a21 {}: {}", issue.key, issue.title)],
                    conflict_files: vec![],
                });
            }
            self.push_event(
                Some(repo_id),
                Some(key.clone()),
                format!("Worker completed {key} -> ready for review"),
            );

            if let Some(pid) = parent_id {
                let _ = self.wake_parent(
                    &pid,
                    format!("{key} completed -> evaluate next sub-issue dispatch"),
                );
            }
        }

        // Advance simulated Review Agent sessions in demo mode.
        let mut completed_reviews: Vec<(IssueId, RepoId, String)> = Vec::new();
        for sess in &mut self.state.sessions {
            if sess.role != SessionRole::Reviewer || sess.status != SessionStatus::Running {
                continue;
            }
            changed = true;
            sess.progress_pct = (sess.progress_pct + 25).min(100);
            sess.tokens_used += 900;
            sess.token_usage.add_assign(&TokenUsage {
                input_tokens: 100,
                output_tokens: 200,
                cache_creation_input_tokens: 0,
                cache_read_input_tokens: 600,
                cost_usd: 0.0,
            });
            sess.updated_at = now;
            if sess.progress_pct >= 100 {
                sess.status = SessionStatus::Completed;
                sess.final_report = Some(
                    "### AI Review (Round 1) — Approved\n\nImplementation matches issue requirements and tests look clean."
                        .into(),
                );
                sess.logs.push(LogEntry {
                    timestamp: now,
                    level: LogLevel::Success,
                    message: "Review round 1 finished: Approved (0 finding(s))".into(),
                });
                if let Some(issue) = self.state.issues.iter().find(|i| i.id == sess.issue_id) {
                    completed_reviews.push((
                        issue.id.clone(),
                        issue.repo_id.clone(),
                        issue.key.clone(),
                    ));
                }
            }
        }
        for (issue_id, repo_id, key) in completed_reviews {
            if let Some(issue) = self.state.issues.iter_mut().find(|i| i.id == issue_id) {
                let round = issue.agent_review.as_ref().map_or(1, |r| r.round + 1);
                issue.agent_review = Some(AgentReview {
                    verdict: ReviewVerdict::Approved,
                    summary: "Implementation matches issue requirements and tests look clean."
                        .into(),
                    findings: vec![],
                    round,
                    reviewed_at: now,
                    auto_fix_dispatched: false,
                    auto_fix_limit_reached: false,
                });
            }
            self.push_event(
                Some(repo_id),
                Some(key.clone()),
                format!("Review agent approved {key} (round 1) — ready for human approval"),
            );
        }
        changed
    }

    pub(super) fn finish_demo_parent_wakeup(&mut self, parent_id: &IssueId) {
        let now = Utc::now();
        let parent_key = self
            .state
            .issue_by_id(parent_id)
            .map(|i| i.key.clone())
            .unwrap_or_default();
        let parent_repo = self.state.issue_by_id(parent_id).map(|i| i.repo_id.clone());

        let running_subs = self
            .state
            .issues
            .iter()
            .filter(|i| {
                i.parent_id() == Some(parent_id)
                    && matches!(
                        i.status,
                        IssueStatus::InProgress | IssueStatus::WaitingHuman
                    )
            })
            .count();

        let has_sub_issues = self.state.has_sub_issues(parent_id);
        let next_ready_sub: Option<(IssueId, String, RepoId)> = if !has_sub_issues {
            // A parent without sub-issues is implemented by its own worker.
            self.state
                .issue_by_id(parent_id)
                .filter(|p| p.status == IssueStatus::InProgress)
                .filter(|_| {
                    self.state
                        .latest_worker_session_for_issue(parent_id)
                        .is_none()
                })
                .map(|i| (i.id.clone(), i.key.clone(), i.repo_id.clone()))
        } else if let Some(in_prog) = self.state.issues.iter().find(|i| {
            i.parent_id() == Some(parent_id)
                && i.status == IssueStatus::InProgress
                && !self.has_active_worker(&i.id)
        }) {
            Some((
                in_prog.id.clone(),
                in_prog.key.clone(),
                in_prog.repo_id.clone(),
            ))
        } else if running_subs < 2 {
            self.state
                .issues
                .iter()
                .find(|i| i.parent_id() == Some(parent_id) && i.status == IssueStatus::Ready)
                .map(|i| (i.id.clone(), i.key.clone(), i.repo_id.clone()))
        } else {
            None
        };

        let mut dispatched_key: Option<String> = None;
        if let Some((sub_id, sub_key, sub_repo_id)) = next_ready_sub {
            let repo_name = self
                .state
                .repo_by_id(&sub_repo_id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "repo".into());
            let slug = sub_key.to_lowercase();
            let branch = format!("feat/{slug}");
            let worktree = format!("~/.kura/worktrees/{repo_name}/{slug}");

            if let Some(sub) = self.state.issues.iter_mut().find(|i| i.id == sub_id) {
                sub.status = IssueStatus::InProgress;
                sub.branch_name = Some(branch);
            }

            let sid = SessionId(self.next_id("sess"));
            self.state.sessions.push(AgentSession {
                id: sid,
                issue_id: sub_id,
                repo_id: sub_repo_id.clone(),
                role: SessionRole::SubWorker,
                status: SessionStatus::Running,
                backend: AgentBackend::Simulated,
                model: "claude-opus-4-6".into(),
                effort: Some("high".into()),
                external_session_id: None,
                worktree_path: Some(worktree.clone()),
                progress_pct: 8,
                tokens_used: 3_200,
                token_usage: TokenUsage {
                    input_tokens: 80,
                    output_tokens: 320,
                    cache_creation_input_tokens: 800,
                    cache_read_input_tokens: 2_000,
                    cost_usd: 0.0,
                },
                started_at: now,
                updated_at: now,
                logs: vec![
                    LogEntry {
                        timestamp: now,
                        level: LogLevel::Info,
                        message: format!(
                            "親エージェント ({parent_key}) からディスパッチされました"
                        ),
                    },
                    LogEntry {
                        timestamp: now,
                        level: LogLevel::Tool,
                        message: format!("git worktree add {worktree}"),
                    },
                    LogEntry {
                        timestamp: now,
                        level: LogLevel::Info,
                        message: "Claude Code セッションを開始してリポジトリ構造を解析中...".into(),
                    },
                ],
                final_report: None,
                progress: SessionProgress::default(),
            });
            dispatched_key = Some(sub_key.clone());
            self.push_event(
                Some(sub_repo_id),
                Some(sub_key.clone()),
                format!("Parent {parent_key} dispatched {sub_key} ({repo_name})"),
            );
        }

        let (done, total) = self.state.parent_progress(parent_id);
        let all_done = total > 0 && done == total;

        let updated_plan: Vec<String> = self
            .state
            .issues
            .iter()
            .filter(|i| i.parent_id() == Some(parent_id))
            .enumerate()
            .map(|(idx, sub)| {
                let mark = match sub.status {
                    IssueStatus::Done | IssueStatus::InReview | IssueStatus::Archived => "[x]",
                    IssueStatus::InProgress => "[~]",
                    IssueStatus::WaitingHuman => "[!]",
                    _ => "[ ]",
                };
                format!("{mark} {}. {}: {}", idx + 1, sub.key, sub.title)
            })
            .collect();

        let mut replied_to_operator = false;
        if let Some(ctx) = self
            .state
            .parent_contexts
            .iter_mut()
            .find(|c| &c.issue_id == parent_id)
        {
            let undelivered: Vec<String> = ctx
                .messages
                .iter_mut()
                .filter(|m| m.sender == ParentMessageSender::Operator && !m.delivered)
                .map(|m| {
                    m.delivered = true;
                    m.content.clone()
                })
                .collect();

            ctx.plan = updated_plan;
            if !undelivered.is_empty() {
                replied_to_operator = true;
                let joined = undelivered.join(" / ");
                let decision_note = format!("[Operator] {}", truncate_preview(&joined, 100));
                if !ctx.decisions.contains(&decision_note) {
                    ctx.decisions.push(decision_note);
                }
                let reply = if let Some(ref dk) = dispatched_key {
                    format!(
                        "メッセージ「{}」を了解しました。引き継ぎメモへ反映し、{dk} を新規ディスパッチしてスリープします ({done}/{total} 完了)。",
                        truncate_preview(&joined, 60)
                    )
                } else if all_done {
                    format!(
                        "メッセージ「{}」を確認しました。全 {total} 件の Sub Issue が完了済みです。",
                        truncate_preview(&joined, 60)
                    )
                } else {
                    format!(
                        "メッセージ「{}」を了解しました。方針を引き継ぎメモに反映し、稼働中 Sub Issue の進捗 ({done}/{total} 完了) を監視します。",
                        truncate_preview(&joined, 60)
                    )
                };
                insert_parent_reply(&mut ctx.messages, reply, now);
            }

            if all_done {
                ctx.state = ParentState::Completed;
                ctx.summary = format!(
                    "全 {total} 件の Sub Issue が完了しました。Linear の親 Issue を In Review に更新済み。"
                );
            } else {
                ctx.state = ParentState::Sleeping;
                ctx.summary = if let Some(ref dk) = dispatched_key {
                    format!(
                        "{dk} を新規ディスパッチし、引き継ぎメモを保存してスリープしました ({done}/{total} 完了)。"
                    )
                } else {
                    format!(
                        "稼働中 Sub Issue の進捗を確認し、引き継ぎメモを保存してスリープしました ({done}/{total} 完了)。"
                    )
                };
            }
        }

        if replied_to_operator {
            self.push_event(
                parent_repo.clone(),
                Some(parent_key.clone()),
                format!("Parent {parent_key} replied to operator message"),
            );
        }

        if all_done {
            if let Some(parent) = self.state.issues.iter_mut().find(|i| &i.id == parent_id) {
                parent.status = IssueStatus::InReview;
            }
            self.push_event(
                parent_repo,
                Some(parent_key.clone()),
                format!("All sub-issues completed for {parent_key}"),
            );
        } else {
            self.push_event(
                parent_repo,
                Some(parent_key.clone()),
                format!("Parent {parent_key} returned to sleep (0 tok/s)"),
            );
        }
    }
}
