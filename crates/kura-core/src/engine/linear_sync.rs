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
                    if let Some(fields) = self
                        .state
                        .issues
                        .iter_mut()
                        .find(|i| {
                            (!r.issue_id.is_empty() && i.id.0 == r.issue_id)
                                || (r.issue_id.is_empty() && i.key == r.issue_key)
                        })
                        .and_then(|i| i.linear_fields.as_mut())
                    {
                        fields.state_name = state_name.clone();
                    }
                    format!("Linear status of {} -> {state_name}", r.issue_key)
                }
                Ok(StateChange::AlreadyInState) => continue,
                Ok(StateChange::NoMatchingState) => format!(
                    "Linear status of {} not updated: team has no state for {}",
                    r.issue_key,
                    r.desired.label()
                ),
                Err(err) => format!(
                    "Failed to update Linear status of {} to {}: {err}",
                    r.issue_key,
                    r.desired.label()
                ),
            };
            self.push_event(None, Some(r.issue_key), message);
            changed = true;
        }
        changed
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
                match client.fetch_issues_for_workspace(
                    &ws_repos,
                    ws.normalized_label(),
                    &assignees,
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
        let mut moved_to_in_progress = Vec::new();
        for mut incoming in fetched {
            let incoming_archived = incoming.is_archived();
            if let Some(existing) = self.state.issues.iter_mut().find(|i| i.id == incoming.id) {
                // Compare with the current value so the echo of kura's own InProgress push
                // (already InProgress locally) never re-triggers a start.
                if matches!(existing.status, IssueStatus::Backlog | IssueStatus::Ready)
                    && incoming.status == IssueStatus::InProgress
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
                // Linear "completed" maps to Archived and always takes precedence so tasks
                // completed in Linear are archived even if still active/in-review locally.
                // Otherwise preserve local agent runtime status when active or awaiting human input.
                if incoming_archived
                    || !matches!(
                        existing.status,
                        IssueStatus::WaitingHuman | IssueStatus::InProgress | IssueStatus::InReview
                    )
                {
                    existing.status = incoming.status;
                }
                if existing.branch_name.is_none() {
                    existing.branch_name = incoming.branch_name.take();
                }
                let is_parent = existing.is_parent();
                let issue_id = existing.id.clone();
                if incoming_archived {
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
                if incoming.status == IssueStatus::InProgress {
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

        // Completed/canceled parent issues are excluded from the Linear sync query so they are
        // not fetched endlessly. Any previously synced issue no longer returned by Linear is
        // transitioned to Archived so it drops out of active views.
        let mut archived_parent_ids = Vec::new();
        let mut archived_issue_ids = Vec::new();
        for existing in &mut self.state.issues {
            let repo_was_synced =
                synced_repo_ids.is_none_or(|synced| synced.contains(&existing.repo_id));
            if repo_was_synced && !fetched_ids.contains(&existing.id) && !existing.is_archived() {
                existing.status = IssueStatus::Archived;
                archived_issue_ids.push(existing.id.clone());
                if existing.is_parent() {
                    archived_parent_ids.push(existing.id.clone());
                }
            }
        }
        for issue_id in &archived_issue_ids {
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

    /// Linear で In Progress に移された、または新規同期時点で既に In Progress の issue の実装を始める。
    /// 親は未着手 (Idle) なら起動する。sub は親を起こして dispatch の判断を任せる。
    /// 親を先に処理し、同じ同期で起動した親の sub では起こし直さない（起動時のプロンプトに含まれるため）。
    pub(super) fn start_issues_moved_to_in_progress(
        &mut self,
        moved: Vec<(IssueId, Option<IssueStatus>)>,
    ) {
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
}
