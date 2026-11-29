use super::*;

impl KuraEngine {
    /// 前回の判定以降に kura 側で変わった状態のうち、Linear に反映するものを返す。
    /// AI レビュー実行中の `InReview` はレビュー完了まで Linear への反映を保留する。
    pub(super) fn take_linear_status_changes(
        &mut self,
    ) -> Vec<(IssueId, RepoId, String, IssueStatus)> {
        let mut changes = Vec::new();
        let mut next_baseline = HashMap::with_capacity(self.state.issues.len());
        for i in &self.state.issues {
            let prev = self.linear_status.baseline.get(&i.id).copied();
            if i.status == IssueStatus::InReview && self.state.has_running_review(&i.id) {
                next_baseline.insert(i.id.clone(), prev.unwrap_or(IssueStatus::InProgress));
                continue;
            }
            if let Some(prev) = prev
                && prev != i.status
                && is_pushed_to_linear(prev, i.status)
            {
                changes.push((i.id.clone(), i.repo_id.clone(), i.key.clone(), i.status));
            }
            next_baseline.insert(i.id.clone(), i.status);
        }
        self.linear_status.baseline = next_baseline;
        changes
    }

    /// Linear 由来の状態を基準に取り込み、Linear へ書き戻さないようにする。
    /// 取り込み中に kura 側が変えた状態（同期値と異なるもの）は基準に入れず、反映の対象に残す。
    pub(super) fn absorb_linear_synced_statuses(&mut self, fetched: &[(IssueId, IssueStatus)]) {
        for (id, linear_status) in fetched {
            let current = self.state.issue_by_id(id).map(|i| i.status);
            let baseline = &mut self.linear_status.baseline;
            if !baseline.contains_key(id) || current == Some(*linear_status) {
                baseline.insert(id.clone(), *linear_status);
            }
        }
    }

    pub(super) fn push_status_changes_to_linear(&mut self) {
        let changes = self.take_linear_status_changes();
        let (EngineMode::Live { config, linear, .. }, Some(pusher)) =
            (&self.mode, &self.linear_status.pusher)
        else {
            return;
        };
        if linear.is_empty() {
            return;
        }
        for (issue_id, repo_id, issue_key, desired) in changes {
            let Some(client) = linear.for_repo(config, &repo_id) else {
                continue;
            };
            let _ = pusher.jobs.send(StatusPushJob {
                client: client.clone(),
                issue_id: issue_id.0,
                issue_key,
                desired,
                explicit: None,
                rollback: None,
            });
        }
    }

    pub(super) fn drain_linear_status_results(&mut self) -> bool {
        let results: Vec<StatusPushResult> = match &self.linear_status.pusher {
            Some(pusher) => pusher.results.try_iter().collect(),
            None => return false,
        };
        let mut changed = false;
        for r in results {
            let message = match r.outcome {
                Ok(StateChange::Update { state_name, .. }) => {
                    let matched_id = self
                        .state
                        .issues
                        .iter()
                        .find(|i| {
                            (!r.issue_id.is_empty() && i.id.0 == r.issue_id)
                                || (r.issue_id.is_empty() && i.key == r.issue_key)
                        })
                        .map(|i| i.id.clone());
                    if let Some(target_id) = matched_id {
                        if let Some(state_type) = r.resolved_state_type.as_deref() {
                            let next_status = classify_linear_state(state_type, &state_name);
                            self.apply_manual_linear_status_locally(
                                &target_id,
                                &state_name,
                                next_status,
                                "Issue archived via Linear status change",
                            );
                        } else if let Some(issue) =
                            self.state.issues.iter_mut().find(|i| i.id == target_id)
                        {
                            match issue.linear_fields.as_mut() {
                                Some(fields) => fields.state_name = state_name.clone(),
                                None => {
                                    issue.linear_fields = Some(LinearFields {
                                        state_name: state_name.clone(),
                                        ..Default::default()
                                    });
                                }
                            }
                        }
                    }
                    format!("Linear status of {} -> {state_name}", r.issue_key)
                }
                Ok(StateChange::AlreadyInState) => continue,
                Ok(StateChange::NoMatchingState) => format!(
                    "Linear status of {} not updated: team has no state for {}",
                    r.issue_key,
                    r.desired.label()
                ),
                Err(err) => {
                    if let Some(rb) = r.rollback {
                        self.rollback_manual_linear_status(&IssueId(r.issue_id.clone()), rb);
                    }
                    let target_label = r
                        .explicit_state_name
                        .as_deref()
                        .unwrap_or_else(|| r.desired.label());
                    format!(
                        "Failed to update Linear status of {} to {target_label}: {err}",
                        r.issue_key,
                    )
                }
            };
            self.push_event(None, Some(r.issue_key), message);
            changed = true;
        }
        changed
    }

    pub fn prepare_linear_states(&self, issue_id: &IssueId) -> Result<PreparedLinearStates> {
        let Some(issue) = self.state.issue_by_id(issue_id) else {
            bail!("Issue not found");
        };
        if self.is_demo() {
            let states = demo_workflow_states();
            let current_name = issue
                .linear_fields
                .as_ref()
                .map(|f| f.state_name.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| default_state_name_for_status(issue.status))
                .to_string();
            let current_id = states
                .iter()
                .find(|s| s.name.eq_ignore_ascii_case(&current_name))
                .map(|s| s.id.clone());
            return Ok(PreparedLinearStates::Ready(Box::new(LinearIssueStates {
                issue_id: issue.id.clone(),
                current_state_id: current_id,
                current_state_name: current_name,
                states,
            })));
        }
        let (client, _) = self.linear_client_and_workspace_repos(&issue.repo_id)?;
        Ok(PreparedLinearStates::Fetch(Box::new(LinearStatesJob {
            client,
            issue_id: issue.id.clone(),
        })))
    }

    pub fn get_linear_states(&self, issue_id: &IssueId) -> Result<LinearIssueStates> {
        match self.prepare_linear_states(issue_id)? {
            PreparedLinearStates::Ready(states) => Ok(*states),
            PreparedLinearStates::Fetch(job) => job.run(),
        }
    }

    pub(super) fn set_linear_status(
        &mut self,
        issue_id: &IssueId,
        state_name: String,
        state_id: Option<String>,
        state_type: Option<String>,
    ) -> Result<()> {
        let state_name = state_name.trim().to_string();
        if state_name.is_empty() {
            bail!("Linear status name cannot be empty");
        }
        let state_id = state_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let state_type = state_type
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let Some(target) = self.state.issue_by_id(issue_id).cloned() else {
            bail!("Issue not found");
        };

        let known_target_status = state_type
            .as_deref()
            .map(|ty| classify_linear_state(ty, &state_name));
        let archive_guard_error = if let Some(status) = known_target_status {
            if status.is_archived() {
                let blockers = self.active_workers_blocking_archive(&target);
                if !blockers.is_empty() {
                    let details = blockers
                        .iter()
                        .map(|(key, s)| format!("{key} ({})", s.label()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    bail!(
                        "Cannot move {} to a completed/canceled state while active worker(s) exist: {details}",
                        target.key
                    );
                }
            }
            None
        } else {
            self.check_archive_guard_for_state_name(&target, Some(&state_name))?
        };

        if self.is_demo() {
            let demo_states = demo_workflow_states();
            let (resolved_name, resolved_status) = match known_target_status {
                Some(status) => (state_name, status),
                None => {
                    let resolved = resolve_workflow_state_choice(
                        &demo_states,
                        state_id.as_deref(),
                        &state_name,
                    )?;
                    if resolved.classify().is_archived()
                        && let Some(err) = archive_guard_error
                    {
                        bail!("{err}");
                    }
                    (resolved.name.clone(), resolved.classify())
                }
            };
            self.apply_manual_linear_status_locally(
                issue_id,
                &resolved_name,
                resolved_status,
                "Issue archived via Linear status change",
            );
            self.push_event(
                Some(target.repo_id),
                Some(target.key.clone()),
                format!("Linear status of {} -> {resolved_name}", target.key),
            );
            return Ok(());
        }

        let (client, _) = self.linear_client_and_workspace_repos(&target.repo_id)?;
        if self.linear_status.pusher.is_none() {
            bail!("Linear status pusher is unavailable");
        }

        let previous_status = target.status;
        let previous_state_name = target.linear_fields.as_ref().map(|f| f.state_name.clone());
        let previous_parent_state = target
            .is_parent()
            .then(|| self.state.parent_context(issue_id).map(|c| c.state))
            .flatten();

        let (desired_status, rollback) = if let Some(next_status) = known_target_status {
            self.apply_manual_linear_status_locally(
                issue_id,
                &state_name,
                next_status,
                "Issue archived via Linear status change",
            );
            (
                next_status,
                Some(StatusPushRollback {
                    expected_status: next_status,
                    previous_status,
                    previous_state_name,
                    previous_parent_state,
                }),
            )
        } else {
            (previous_status, None)
        };

        if let Some(pusher) = &self.linear_status.pusher {
            let _ = pusher.jobs.send(StatusPushJob {
                client,
                issue_id: issue_id.0.clone(),
                issue_key: target.key.clone(),
                desired: desired_status,
                explicit: Some(ExplicitLinearState {
                    state_id,
                    state_name: state_name.clone(),
                    archive_guard_error,
                }),
                rollback,
            });
        }
        self.push_event(
            Some(target.repo_id),
            Some(target.key.clone()),
            format!(
                "Updating Linear status of {} -> {state_name}...",
                target.key
            ),
        );
        Ok(())
    }

    pub(super) fn apply_manual_linear_status_locally(
        &mut self,
        target_id: &IssueId,
        state_name: &str,
        next_status: IssueStatus,
        resolve_reason: &str,
    ) {
        let Some(is_parent) = self
            .state
            .issues
            .iter_mut()
            .find(|i| &i.id == target_id)
            .map(|existing| {
                existing.status = next_status;
                if existing.status != IssueStatus::InReview {
                    existing.review_muted = false;
                }
                match existing.linear_fields.as_mut() {
                    Some(fields) => fields.state_name = state_name.to_string(),
                    None => {
                        existing.linear_fields = Some(LinearFields {
                            state_name: state_name.to_string(),
                            ..Default::default()
                        });
                    }
                }
                existing.is_parent()
            })
        else {
            return;
        };

        self.linear_status
            .baseline
            .insert(target_id.clone(), next_status);

        if next_status.is_archived() {
            self.stop_running_reviews(target_id);
            self.resolve_pending_attentions_for_issue(target_id, None, resolve_reason);
            if is_parent
                && let Some(ctx) = self
                    .state
                    .parent_contexts
                    .iter_mut()
                    .find(|c| &c.issue_id == target_id)
            {
                ctx.state = ParentState::Completed;
            }
        } else if is_parent {
            match self
                .state
                .parent_contexts
                .iter_mut()
                .find(|c| &c.issue_id == target_id)
            {
                Some(ctx) => {
                    if ctx.state == ParentState::Completed {
                        ctx.state = ParentState::Idle;
                    }
                }
                None => {
                    self.state.parent_contexts.push(ParentContext {
                        issue_id: target_id.clone(),
                        state: ParentState::Idle,
                        summary: "Synced from Linear. Press [s] to wake Parent Orchestrator."
                            .into(),
                        plan: vec![],
                        decisions: vec![],
                        messages: vec![],
                        wake_count: 0,
                        total_tokens: 0,
                        last_woke_reason: None,
                        last_woke_at: None,
                        awake_ticks_remaining: 0,
                    });
                }
            }
        }
    }

    fn rollback_manual_linear_status(&mut self, target_id: &IssueId, rb: StatusPushRollback) {
        let mut rolled_back = false;
        if let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == target_id)
            && issue.status == rb.expected_status
        {
            issue.status = rb.previous_status;
            match (issue.linear_fields.as_mut(), rb.previous_state_name) {
                (Some(fields), Some(prev)) => fields.state_name = prev,
                (Some(fields), None) => fields.state_name.clear(),
                (None, Some(prev)) => {
                    issue.linear_fields = Some(LinearFields {
                        state_name: prev,
                        ..Default::default()
                    });
                }
                (None, None) => {}
            }
            rolled_back = true;
        }
        if rolled_back {
            self.linear_status
                .baseline
                .insert(target_id.clone(), rb.previous_status);
            if let Some(prev_parent_state) = rb.previous_parent_state
                && let Some(ctx) = self
                    .state
                    .parent_contexts
                    .iter_mut()
                    .find(|c| &c.issue_id == target_id)
            {
                ctx.state = prev_parent_state;
            }
        }
    }

    /// ライフサイクルイベント完了時のサマリコメントを非同期キューへ投入する。
    /// Demo モード、設定で無効、または対象リポジトリに Linear クライアントがない場合はスキップする。
    pub(super) fn post_linear_lifecycle_comment(
        &self,
        issue_id: &IssueId,
        repo_id: &RepoId,
        issue_key: &str,
        event: LinearCommentEvent,
        body: String,
    ) {
        let (EngineMode::Live { config, linear, .. }, Some(pusher)) =
            (&self.mode, &self.linear_comment_pusher)
        else {
            return;
        };
        if !event.is_enabled(&config.linear.comments) {
            return;
        }
        if body.trim().is_empty() {
            return;
        }
        let Some(client) = linear.for_repo(config, repo_id) else {
            return;
        };
        let _ = pusher.jobs.send(CommentPostJob {
            client: client.clone(),
            issue_id: issue_id.0.clone(),
            issue_key: issue_key.to_string(),
            event,
            body,
        });
    }

    pub(super) fn drain_linear_comment_results(&mut self) -> bool {
        let results: Vec<CommentPostResult> = match &self.linear_comment_pusher {
            Some(pusher) => pusher.results.try_iter().collect(),
            None => return false,
        };
        let mut changed = false;
        for r in results {
            if let Err(err) = r.outcome {
                let message = format!(
                    "Failed to post Linear {} comment for {}: {err}",
                    r.event.label(),
                    r.issue_key
                );
                self.push_event(None, Some(r.issue_key), message);
                changed = true;
            }
        }
        changed
    }

    pub(super) fn reload_config_if_changed(&mut self) -> bool {
        let (path, prev_raw, prev_err) = match &self.mode {
            EngineMode::Live {
                config_watcher: Some(w),
                ..
            } => (w.path.clone(), w.last_raw.clone(), w.last_error.clone()),
            _ => return false,
        };

        let raw = match fs::read_to_string(&path) {
            Ok(r) => r,
            Err(e) => {
                let msg = format!("Failed to read {}: {e}", path.display());
                if prev_err.as_deref() != Some(msg.as_str()) {
                    if let EngineMode::Live {
                        config_watcher: Some(w),
                        ..
                    } = &mut self.mode
                    {
                        w.last_error = Some(msg.clone());
                    }
                    self.push_event(None, None, msg);
                }
                return false;
            }
        };

        if prev_raw == raw {
            return false;
        }

        let new_config: KuraConfig = match toml::from_str(&raw) {
            Ok(cfg) => cfg,
            Err(e) => {
                let msg = format!("Failed to reload {}: {e}", path.display());
                if prev_err.as_deref() != Some(msg.as_str()) {
                    if let EngineMode::Live {
                        config_watcher: Some(w),
                        ..
                    } = &mut self.mode
                    {
                        w.last_error = Some(msg.clone());
                    }
                    self.push_event(None, None, msg);
                }
                return false;
            }
        };

        let (needs_sync, restart_notes, should_sync_now) = {
            let EngineMode::Live {
                config,
                config_watcher: Some(w),
                runners,
                linear,
                sync_in_flight,
                sync_pending_after_inflight,
                ..
            } = &mut self.mode
            else {
                return false;
            };

            w.last_raw = raw;
            w.last_error = None;

            if **config == new_config {
                return false;
            }

            let old_workspaces = config.resolve_linear_workspaces();
            let new_workspaces = new_config.resolve_linear_workspaces();
            let api_keys_changed = old_workspaces
                .iter()
                .map(|w| (&w.name, &w.api_key, w.undefined))
                .ne(new_workspaces
                    .iter()
                    .map(|w| (&w.name, &w.api_key, w.undefined)));
            let new_has_any_key = new_workspaces
                .iter()
                .any(|w| !w.undefined && w.api_key.is_some());
            if api_keys_changed || (linear.is_empty() && new_has_any_key) {
                *linear = LinearClients::from_config(&new_config);
            }

            let needs_sync = config.repos != new_config.repos
                || config.linear.label != new_config.linear.label
                || config.linear.assignee != new_config.linear.assignee
                || config.linear.workspaces != new_config.linear.workspaces
                || api_keys_changed;

            let restart_notes = config.restart_required_changes(&new_config);
            runners.reload_config(config, &new_config);

            **config = new_config.clone();

            let should_sync_now = if needs_sync && !linear.is_empty() {
                if *sync_in_flight {
                    *sync_pending_after_inflight = true;
                    false
                } else {
                    true
                }
            } else {
                false
            };

            (needs_sync, restart_notes, should_sync_now)
        };

        self.state.repos = new_config.repositories();
        self.sync_worker_settings_snapshot();
        self.sync_heartbeat_config();
        self.sync_knowledge_config();
        let note = if restart_notes.is_empty() {
            String::new()
        } else {
            format!(" (restart daemon to apply: {})", restart_notes.join(", "))
        };
        let sync_note = if needs_sync { " -> syncing Linear" } else { "" };
        self.push_event(
            None,
            None,
            format!("Reloaded {}{sync_note}{note}", path.display()),
        );

        if should_sync_now {
            let _ = self.trigger_linear_sync();
        }

        true
    }

    pub(super) fn trigger_linear_sync(&mut self) -> Result<()> {
        let mut tracked_by_repo: HashMap<RepoId, Vec<String>> = HashMap::new();
        for issue in &self.state.issues {
            if !self.state.is_issue_archived(issue) {
                tracked_by_repo
                    .entry(issue.repo_id.clone())
                    .or_default()
                    .push(issue.id.0.clone());
            }
        }

        let EngineMode::Live {
            config,
            linear,
            sync_tx,
            sync_in_flight,
            ..
        } = &mut self.mode
        else {
            self.push_event(None, None, "Demo mode: Linear sync skipped".into());
            return Ok(());
        };

        if *sync_in_flight {
            return Ok(());
        }
        if linear.is_empty() {
            let workspaces = config.resolve_linear_workspaces();
            if workspaces.len() == 1 && workspaces[0].name.is_none() {
                bail!(
                    "Linear API key not found. Export {} or set linear.api_key in config.toml",
                    config.linear.api_key_env
                );
            }
            let hints: Vec<String> = workspaces
                .iter()
                .map(|ws| {
                    if ws.undefined {
                        ws.api_key_hint()
                    } else {
                        format!("workspace '{}': {}", ws.display_name(), ws.api_key_hint())
                    }
                })
                .collect();
            bail!("Linear API key not found. {}", hints.join("; "));
        }

        *sync_in_flight = true;
        let cfg = (**config).clone();
        let clients = linear.clone();
        let tx = sync_tx.clone();
        thread::spawn(move || {
            let groups = cfg.linear_workspace_groups();
            let multi_workspace =
                groups.len() > 1 || groups.first().is_some_and(|(ws, _)| ws.name.is_some());
            let mut outcome = LinearSyncOutcome {
                issues: Vec::new(),
                synced_repo_ids: HashSet::new(),
                errors: Vec::new(),
            };
            if groups.is_empty() {
                outcome
                    .errors
                    .push("No repositories configured in config.toml".into());
            }
            for (ws, ws_repos) in groups {
                if ws.undefined {
                    outcome.errors.push(ws.api_key_hint());
                    continue;
                }
                let Some(client) = clients.get(ws.name.as_deref()) else {
                    let msg = if multi_workspace {
                        format!("workspace '{}': {}", ws.display_name(), ws.api_key_hint())
                    } else {
                        ws.api_key_hint()
                    };
                    outcome.errors.push(msg);
                    continue;
                };
                let assignees = ws.normalized_assignees();
                let mut tracked_ids: Vec<String> = ws_repos
                    .iter()
                    .filter_map(|repo| tracked_by_repo.get(&RepoId(repo.id.clone())))
                    .flat_map(|ids| ids.iter().cloned())
                    .collect();
                tracked_ids.sort();
                tracked_ids.dedup();
                match client.fetch_issues_for_workspace_with_tracked(
                    &ws_repos,
                    ws.normalized_label(),
                    &assignees,
                    &tracked_ids,
                ) {
                    Ok(ws_issues) => {
                        outcome.issues.extend(ws_issues);
                        for repo in &ws_repos {
                            outcome.synced_repo_ids.insert(RepoId(repo.id.clone()));
                        }
                    }
                    Err(err) => {
                        let msg = if multi_workspace {
                            format!("workspace '{}': {err:#}", ws.display_name())
                        } else {
                            format!("{err:#}")
                        };
                        outcome.errors.push(msg);
                    }
                }
            }
            let _ = tx.send(outcome);
        });
        self.push_event(None, None, "Syncing issues from Linear...".into());
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn merge_synced_issues(&mut self, fetched: Vec<Issue>) {
        self.merge_synced_issues_for_repos(fetched, None);
    }

    pub(super) fn merge_synced_issues_for_repos(
        &mut self,
        fetched: Vec<Issue>,
        synced_repo_ids: Option<&HashSet<RepoId>>,
    ) {
        let count = fetched.len();
        let fetched_ids: std::collections::HashSet<IssueId> =
            fetched.iter().map(|i| i.id.clone()).collect();
        let container_parent_ids: HashSet<IssueId> = self
            .state
            .issues
            .iter()
            .chain(fetched.iter())
            .filter_map(|i| i.parent_id().cloned())
            .collect();
        let mut moved_to_in_progress = Vec::new();
        for mut incoming in fetched {
            let incoming_archived = incoming.is_archived();
            let is_container_parent = container_parent_ids.contains(&incoming.id);
            let incoming_pr_url = incoming
                .pr_url
                .take()
                .map(|u| u.trim().to_string())
                .filter(|u| !u.is_empty());
            if let Some(existing_idx) = self.state.issues.iter().position(|i| i.id == incoming.id) {
                let existing_has_pr = self.state.issues[existing_idx]
                    .pr_url
                    .as_deref()
                    .is_some_and(|u| !u.trim().is_empty());
                let has_pr = existing_has_pr || incoming_pr_url.is_some();
                let promoted_by_pr =
                    incoming.status == IssueStatus::InProgress && has_pr && !is_container_parent;
                let effective_incoming_status = if promoted_by_pr {
                    IssueStatus::InReview
                } else {
                    incoming.status
                };
                let preserve_local_status = self.should_preserve_local_status_on_linear_sync(
                    &self.state.issues[existing_idx],
                    effective_incoming_status,
                );
                let existing = &mut self.state.issues[existing_idx];
                // Compare with the current value so the echo of kura's own InProgress push
                // (already InProgress locally) never re-triggers a start.
                if matches!(existing.status, IssueStatus::Backlog | IssueStatus::Ready)
                    && effective_incoming_status == IssueStatus::InProgress
                {
                    moved_to_in_progress.push((incoming.id.clone(), Some(existing.status)));
                }
                existing.key = incoming.key;
                existing.title = incoming.title;
                existing.description = incoming.description;
                existing.repo_id = incoming.repo_id;
                existing.kind = incoming.kind;
                existing.linear_url = incoming.linear_url;
                existing.linear_fields = incoming.linear_fields.take();
                // Linear "completed"/"canceled" maps to Archived and always takes precedence.
                // Otherwise preserve local agent runtime status only while the issue actually
                // has active local work (running/queued worker, awake parent, running review,
                // pending attention, or unreviewed local diff/PR); idle issues follow Linear
                // (with PR-backed InProgress issues promoted to InReview).
                if !preserve_local_status {
                    existing.status = effective_incoming_status;
                }
                if existing.status != IssueStatus::InReview {
                    existing.review_muted = false;
                }
                if existing.branch_name.is_none() {
                    existing.branch_name = incoming.branch_name.take();
                }
                if existing
                    .pr_url
                    .as_deref()
                    .is_none_or(|u| u.trim().is_empty())
                    && let Some(pr_url) = incoming_pr_url
                {
                    existing.pr_url = Some(pr_url);
                }
                let is_parent = existing.is_parent();
                let issue_id = existing.id.clone();
                let final_status = existing.status;
                if promoted_by_pr && final_status == IssueStatus::InReview {
                    self.linear_status
                        .baseline
                        .insert(issue_id.clone(), IssueStatus::InReview);
                }
                if incoming_archived {
                    self.stop_running_reviews(&issue_id);
                    self.resolve_pending_attentions_for_issue(
                        &issue_id,
                        None,
                        "Issue archived in Linear",
                    );
                }
                if is_parent {
                    if incoming_archived {
                        if let Some(ctx) = self
                            .state
                            .parent_contexts
                            .iter_mut()
                            .find(|c| c.issue_id == issue_id)
                        {
                            ctx.state = ParentState::Completed;
                        }
                    } else if self.state.parent_context(&issue_id).is_none() {
                        self.state.parent_contexts.push(ParentContext {
                            issue_id,
                            state: ParentState::Idle,
                            summary: "Synced from Linear. Press [s] to wake Parent Orchestrator."
                                .into(),
                            plan: vec![],
                            decisions: vec![],
                            messages: vec![],
                            wake_count: 0,
                            total_tokens: 0,
                            last_woke_reason: None,
                            last_woke_at: None,
                            awake_ticks_remaining: 0,
                        });
                    }
                }
            } else {
                let is_parent = incoming.is_parent();
                let issue_id = incoming.id.clone();
                let promoted_by_pr = incoming.status == IssueStatus::InProgress
                    && incoming_pr_url.is_some()
                    && !is_container_parent;
                incoming.pr_url = incoming_pr_url;
                if promoted_by_pr {
                    incoming.status = IssueStatus::InReview;
                    self.linear_status
                        .baseline
                        .insert(issue_id.clone(), IssueStatus::InReview);
                }
                // A parent first seen already In Progress is not started, so adding a workspace
                // does not launch every in-flight issue at once. A sub only wakes a parent
                // that is already orchestrated.
                if !is_parent && incoming.status == IssueStatus::InProgress {
                    moved_to_in_progress.push((issue_id.clone(), None));
                }
                self.state.issues.push(incoming);
                if is_parent && !incoming_archived && self.state.parent_context(&issue_id).is_none()
                {
                    self.state.parent_contexts.push(ParentContext {
                        issue_id,
                        state: ParentState::Idle,
                        summary: "Synced from Linear. Press [s] to wake Parent Orchestrator."
                            .into(),
                        plan: vec![],
                        decisions: vec![],
                        messages: vec![],
                        wake_count: 0,
                        total_tokens: 0,
                        last_woke_reason: None,
                        last_woke_at: None,
                        awake_ticks_remaining: 0,
                    });
                }
            }
        }

        // Tracked issues omitted from the open sync query are fetched individually by ID during
        // Linear sync so completed/canceled/updated fields are reflected. Any previously synced
        // issue still absent from `fetched` (e.g. permanently deleted in Linear) is transitioned
        // to Archived so it drops out of active views.
        let mut archived_parent_ids = Vec::new();
        let mut archived_issue_ids = Vec::new();
        for existing in &mut self.state.issues {
            let repo_was_synced =
                synced_repo_ids.is_none_or(|synced| synced.contains(&existing.repo_id));
            if repo_was_synced && !fetched_ids.contains(&existing.id) && !existing.is_archived() {
                existing.status = IssueStatus::Archived;
                existing.review_muted = false;
                archived_issue_ids.push(existing.id.clone());
                if existing.is_parent() {
                    archived_parent_ids.push(existing.id.clone());
                }
            }
        }
        for issue_id in &archived_issue_ids {
            self.stop_running_reviews(issue_id);
            self.resolve_pending_attentions_for_issue(issue_id, None, "Issue archived in Linear");
        }
        for parent_id in archived_parent_ids {
            if let Some(ctx) = self
                .state
                .parent_contexts
                .iter_mut()
                .find(|c| c.issue_id == parent_id)
            {
                ctx.state = ParentState::Completed;
            }
        }
        self.start_issues_moved_to_in_progress(moved_to_in_progress);
        let filter_hint = match &self.mode {
            EngineMode::Live { config, .. } if count == 0 => {
                let groups = config.linear_workspace_groups();
                if groups.len() <= 1 && groups.first().is_none_or(|(ws, _)| ws.name.is_none()) {
                    let teams: Vec<_> = config
                        .repos
                        .iter()
                        .map(|r| r.linear_team.as_str())
                        .collect();
                    let label = config.linear.label.as_deref().unwrap_or("(none)");
                    let assignee = config
                        .linear
                        .assignee_filter_display()
                        .unwrap_or_else(|| "(none)".into());
                    format!(" [filter: teams={teams:?}, label={label}, assignee={assignee}]")
                } else {
                    let parts: Vec<String> = groups
                        .iter()
                        .map(|(ws, repos)| {
                            let teams: Vec<_> =
                                repos.iter().map(|r| r.linear_team.as_str()).collect();
                            let label = ws.normalized_label().unwrap_or("(none)");
                            let assignee = ws
                                .assignee_filter_display()
                                .unwrap_or_else(|| "(none)".into());
                            format!(
                                "{}(teams={teams:?}, label={label}, assignee={assignee})",
                                ws.display_name()
                            )
                        })
                        .collect();
                    format!(" [filter: {}]", parts.join("; "))
                }
            }
            _ => String::new(),
        };
        self.push_event(
            None,
            None,
            format!("Linear sync complete ({count} issues){filter_hint}"),
        );
    }

    pub(super) fn linear_auto_start_in_progress_enabled(&self) -> bool {
        match &self.mode {
            EngineMode::Live { config, .. } => config.linear.auto_start_in_progress,
            EngineMode::Demo => false,
        }
    }

    /// Linear で In Progress に移された issue の実装を始める（`[linear].auto_start_in_progress = true` のときのみ）。
    /// 初めて同期した時点で既に In Progress の親は起動しない（workspace を足したときの一斉起動を防ぐ）。
    /// 親は未着手 (Idle) なら起動する。sub は親を起こして dispatch の判断を任せる。
    /// 親を先に処理し、同じ同期で起動した親の sub では起こし直さない（起動時のプロンプトに含まれるため）。
    pub(super) fn start_issues_moved_to_in_progress(
        &mut self,
        moved: Vec<(IssueId, Option<IssueStatus>)>,
    ) {
        if !self.linear_auto_start_in_progress_enabled() {
            return;
        }
        let (parents, subs): (Vec<_>, Vec<_>) = moved
            .into_iter()
            .partition(|(id, _)| self.state.issue_by_id(id).is_some_and(|i| i.is_parent()));
        let mut started = Vec::new();
        for (issue_id, previous) in parents {
            let idle = self
                .state
                .parent_context(&issue_id)
                .is_none_or(|c| c.state == ParentState::Idle);
            if !idle {
                continue;
            }
            match self.start_parent_issue(&issue_id) {
                Ok(()) => started.push(issue_id),
                Err(e) => self.record_auto_start_failure(&issue_id, previous, &e),
            }
        }
        for (issue_id, previous) in subs {
            let Some(parent_id) = self
                .state
                .issue_by_id(&issue_id)
                .and_then(|i| i.parent_id().cloned())
            else {
                continue;
            };
            if started.contains(&parent_id) {
                continue;
            }
            let key = self
                .state
                .issue_by_id(&issue_id)
                .map(|i| i.key.clone())
                .unwrap_or_default();
            match self.state.parent_context(&parent_id).map(|c| c.state) {
                Some(ParentState::Sleeping) => {
                    if let Err(e) = self.wake_parent(
                        &parent_id,
                        format!("Sub-issue {key} moved to In Progress in Linear"),
                    ) {
                        self.record_auto_start_failure(&issue_id, previous, &e);
                    }
                }
                Some(ParentState::Awake) if !self.parents_to_rewake.contains(&parent_id) => {
                    self.parents_to_rewake.push(parent_id);
                }
                _ => {}
            }
        }
    }

    pub(super) fn record_auto_start_failure(
        &mut self,
        issue_id: &IssueId,
        previous: Option<IssueStatus>,
        err: &anyhow::Error,
    ) {
        let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == issue_id) else {
            return;
        };
        if let Some(previous) = previous {
            issue.status = previous;
        }
        let (key, repo_id) = (issue.key.clone(), issue.repo_id.clone());
        self.push_event(
            Some(repo_id),
            Some(key),
            format!("Failed to auto-start after Linear moved it to In Progress: {err:#}"),
        );
    }

    /// 対象 Issue（親 Issue の場合は配下の Sub Issue も含む）にアクティブな Worker
    /// （`Queued` / `Running` / `Paused` / `WaitingHuman`）が存在すれば `(issue_key, status)` を返す。
    pub(super) fn active_workers_blocking_archive(
        &self,
        target: &Issue,
    ) -> Vec<(String, SessionStatus)> {
        let mut watched_ids = HashSet::new();
        watched_ids.insert(target.id.clone());
        if target.is_parent() {
            for sub in self
                .state
                .issues
                .iter()
                .filter(|i| i.parent_id() == Some(&target.id))
            {
                watched_ids.insert(sub.id.clone());
            }
        }
        self.state
            .sessions
            .iter()
            .filter(|s| {
                s.role == SessionRole::SubWorker
                    && watched_ids.contains(&s.issue_id)
                    && matches!(
                        s.status,
                        SessionStatus::Queued
                            | SessionStatus::Running
                            | SessionStatus::Paused
                            | SessionStatus::WaitingHuman
                    )
            })
            .map(|s| {
                let key = self
                    .state
                    .issue_by_id(&s.issue_id)
                    .map(|i| i.key.clone())
                    .unwrap_or_else(|| s.issue_id.0.clone());
                (key, s.status)
            })
            .collect()
    }

    /// ステータス変更前にアクティブ Worker ガードを検証する。
    /// 既知の終了状態名（`Done` / `Canceled` 等）なら Linear API 呼び出し前に即拒否し、
    /// カスタム状態名（`Released` 等）向けには `issueUpdate` 前の検証用エラーメッセージを返す。
    pub(super) fn check_archive_guard_for_state_name(
        &self,
        target: &Issue,
        state_name: Option<&str>,
    ) -> Result<Option<String>> {
        let Some(state_name) = state_name.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        let blockers = self.active_workers_blocking_archive(target);
        if blockers.is_empty() {
            return Ok(None);
        }
        let details = blockers
            .iter()
            .map(|(key, status)| format!("{key} ({})", status.label()))
            .collect::<Vec<_>>()
            .join(", ");
        let err_msg = format!(
            "Cannot move {} to a completed/canceled state while active worker(s) exist: {details}",
            target.key
        );
        if crate::linear::is_known_terminal_linear_state_name(state_name) {
            bail!("{err_msg}");
        }
        Ok(Some(err_msg))
    }

    /// Linear 同期時に kura 側のローカル状態（`InProgress` / `WaitingHuman` / `InReview`）を
    /// 維持すべきかを判定する。実際にアクティブな Worker / Review / 起動中 Parent / 未解決 Attention や
    /// ローカルレビュー成果物がある場合のみローカル状態を優先し、それ以外は Linear の状態へ追従する。
    pub(super) fn should_preserve_local_status_on_linear_sync(
        &self,
        existing: &Issue,
        incoming_status: IssueStatus,
    ) -> bool {
        if incoming_status.is_archived() {
            return false;
        }
        match existing.status {
            IssueStatus::WaitingHuman => {
                self.state
                    .pending_attention_for_issue(&existing.id)
                    .is_some()
                    || !self.active_workers_blocking_archive(existing).is_empty()
            }
            IssueStatus::InProgress => {
                !self.active_workers_blocking_archive(existing).is_empty()
                    || self.state.has_running_review(&existing.id)
                    || (existing.is_parent()
                        && self
                            .state
                            .parent_context(&existing.id)
                            .is_some_and(|c| c.state == ParentState::Awake))
            }
            IssueStatus::InReview => {
                self.state.has_running_review(&existing.id)
                    || (incoming_status == IssueStatus::InProgress
                        && (existing.review_summary.is_some() || existing.pr_url.is_some()))
            }
            _ => false,
        }
    }

    /// Linear の `issueUpdate` 結果を kura の内部状態へ整合的に反映する。
    /// `Issue.status`・`Issue.linear_fields`・`linear_status.baseline`・`ParentContext`・未解決 Attention を同期する。
    pub(super) fn apply_linear_issue_update(
        &mut self,
        target_id: &IssueId,
        updated: &LinearUpdatedIssue,
        state_updated: bool,
        resolve_reason: &str,
    ) {
        let Some(existing_idx) = self.state.issues.iter().position(|i| &i.id == target_id) else {
            return;
        };
        let existing_has_pr = self.state.issues[existing_idx]
            .pr_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty());
        let effective_updated_status = if !state_updated
            && updated.status == IssueStatus::InProgress
            && existing_has_pr
            && !self.state.has_sub_issues(target_id)
        {
            IssueStatus::InReview
        } else {
            updated.status
        };
        let preserve_local_status = !state_updated
            && self.should_preserve_local_status_on_linear_sync(
                &self.state.issues[existing_idx],
                effective_updated_status,
            );
        let existing = &mut self.state.issues[existing_idx];
        existing.title = updated.title.clone();
        existing.description = updated.description.clone();
        existing.repo_id = updated.repo_id.clone();
        match existing.linear_fields.as_mut() {
            Some(fields) => {
                fields.state_name = updated.state_name.clone();
                fields.priority = updated.priority;
                fields.labels = updated.labels.clone();
            }
            None => {
                existing.linear_fields = Some(LinearFields {
                    state_name: updated.state_name.clone(),
                    priority: updated.priority,
                    assignee: None,
                    labels: updated.labels.clone(),
                });
            }
        }
        let should_update_status = !preserve_local_status;
        if should_update_status {
            existing.status = effective_updated_status;
        }
        if existing.status != IssueStatus::InReview {
            existing.review_muted = false;
        }
        let (is_parent, effective_status, status_synced) =
            (existing.is_parent(), existing.status, should_update_status);

        if status_synced {
            self.linear_status
                .baseline
                .insert(target_id.clone(), effective_status);
        }

        if effective_status.is_archived() {
            self.stop_running_reviews(target_id);
            self.resolve_pending_attentions_for_issue(target_id, None, resolve_reason);
            if is_parent
                && let Some(ctx) = self
                    .state
                    .parent_contexts
                    .iter_mut()
                    .find(|c| &c.issue_id == target_id)
            {
                ctx.state = ParentState::Completed;
            }
        } else if is_parent {
            match self
                .state
                .parent_contexts
                .iter_mut()
                .find(|c| &c.issue_id == target_id)
            {
                Some(ctx) => {
                    if ctx.state == ParentState::Completed {
                        ctx.state = ParentState::Idle;
                    }
                }
                None => {
                    self.state.parent_contexts.push(ParentContext {
                        issue_id: target_id.clone(),
                        state: ParentState::Idle,
                        summary: "Synced from Linear. Press [s] to wake Parent Orchestrator."
                            .into(),
                        plan: vec![],
                        decisions: vec![],
                        messages: vec![],
                        wake_count: 0,
                        total_tokens: 0,
                        last_woke_reason: None,
                        last_woke_at: None,
                        awake_ticks_remaining: 0,
                    });
                }
            }
        }
    }
}
