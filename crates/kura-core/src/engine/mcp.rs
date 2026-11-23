use super::*;

impl KuraEngine {
    /// Execute a scoped MCP tool call issued by a Parent Orchestrator via `kura mcp`.
    /// All reads and mutations are strictly scoped to `parent_issue_id` and its direct sub-issues.
    pub fn handle_mcp_call(
        &mut self,
        parent_issue_id: &IssueId,
        tool: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value> {
        let parent = self
            .state
            .issue_by_id(parent_issue_id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Parent issue `{}` not found", parent_issue_id.0))?;
        if !parent.is_parent() {
            bail!("Issue `{}` is not a parent issue", parent.key);
        }

        let mut mutated = false;
        let result = match tool {
            "kura_get_context" => self.mcp_get_context(&parent),
            "kura_get_worker_logs" => self.mcp_get_worker_logs(&parent, &arguments),
            "kura_get_issue_diff" => self.mcp_get_issue_diff(&parent, &arguments),
            "kura_dispatch_worker" => {
                mutated = true;
                self.mcp_dispatch_worker(&parent, &arguments)
            }
            "kura_message_worker" => {
                mutated = true;
                self.mcp_message_worker(&parent, &arguments)
            }
            "kura_pause_worker" => {
                mutated = true;
                self.mcp_pause_worker(&parent, &arguments)
            }
            "kura_resume_worker" => {
                mutated = true;
                self.mcp_resume_worker(&parent, &arguments)
            }
            "kura_request_changes" => {
                mutated = true;
                self.mcp_request_changes(&parent, &arguments)
            }
            "kura_discard_worktree" => {
                mutated = true;
                self.mcp_discard_worktree(&parent, &arguments)
            }
            "kura_create_pr" => {
                mutated = true;
                self.mcp_create_pr(&parent, &arguments)
            }
            "kura_approve_issue" => {
                mutated = true;
                self.mcp_approve_issue(&parent, &arguments)
            }
            "kura_linear_get_issue" => self.mcp_linear_get_issue(&parent, &arguments),
            "kura_linear_create_sub_issue" => {
                mutated = true;
                self.mcp_linear_create_sub_issue(&parent, &arguments)
            }
            "kura_linear_update_issue" => {
                mutated = true;
                self.mcp_linear_update_issue(&parent, &arguments)
            }
            "kura_linear_add_comment" => {
                mutated = true;
                self.mcp_linear_add_comment(&parent, &arguments)
            }
            other => bail!("Unknown MCP tool: {other}"),
        }?;

        if mutated {
            self.push_status_changes_to_linear();
            self.store.save(&self.state)?;
        }
        Ok(result)
    }

    /// Execute a global MCP tool call issued by the top-level Supervisor heartbeat agent.
    pub fn handle_supervisor_mcp_call(
        &mut self,
        tool: &str,
        _arguments: serde_json::Value,
    ) -> Result<serde_json::Value> {
        bail!("Unknown supervisor MCP tool: {tool}")
    }

    pub(super) fn resolve_scoped_issue(
        &self,
        parent: &Issue,
        issue_key: Option<&str>,
        allow_parent: bool,
    ) -> Result<Issue> {
        let key_opt = issue_key.map(str::trim).filter(|s| !s.is_empty());
        let Some(key) = key_opt else {
            if allow_parent {
                return Ok(parent.clone());
            }
            bail!("Missing required parameter `issue_key`");
        };

        if parent.key.eq_ignore_ascii_case(key) || parent.id.0 == key {
            if allow_parent {
                return Ok(parent.clone());
            }
            bail!(
                "Operation applies to a sub-issue, not parent `{}` (parent has sub-issues)",
                parent.key
            );
        }

        if let Some(sub) = self.state.issues.iter().find(|i| {
            i.parent_id() == Some(&parent.id) && (i.key.eq_ignore_ascii_case(key) || i.id.0 == key)
        }) {
            return Ok(sub.clone());
        }

        bail!(
            "Issue `{key}` is not within parent `{}`'s scope (only `{}` and its sub-issues are accessible)",
            parent.key,
            parent.key
        );
    }

    pub(super) fn mcp_get_context(&self, parent: &Issue) -> Result<serde_json::Value> {
        let ctx = self.state.parent_context(&parent.id);
        let subs: Vec<serde_json::Value> = self
            .state
            .sub_issues(&parent.id, None)
            .into_iter()
            .map(|sub| {
                let worker = self.state.latest_worker_session_for_issue(&sub.id);
                let repo_name = self
                    .state
                    .repo_by_id(&sub.repo_id)
                    .map(|r| r.name.as_str())
                    .unwrap_or("?");
                serde_json::json!({
                    "id": sub.id.0,
                    "key": sub.key,
                    "title": sub.title,
                    "description": sub.description,
                    "status": sub.status.label(),
                    "repo_id": sub.repo_id.0,
                    "repo_name": repo_name,
                    "linear_url": sub.linear_url,
                    "branch_name": sub.branch_name,
                    "pr_url": sub.pr_url,
                    "review_summary": sub.review_summary,
                    "worker": worker.map(|w| serde_json::json!({
                        "session_id": w.id.0,
                        "status": w.status.label(),
                        "model": w.model,
                        "worktree_path": w.worktree_path,
                        "tokens_used": w.tokens_used,
                        "has_external_session": w.external_session_id.is_some(),
                        "updated_at": w.updated_at,
                    })),
                })
            })
            .collect();

        let parent_worker = if subs.is_empty() {
            self.state
                .latest_worker_session_for_issue(&parent.id)
                .map(|w| {
                    serde_json::json!({
                        "session_id": w.id.0,
                        "status": w.status.label(),
                        "model": w.model,
                        "worktree_path": w.worktree_path,
                        "tokens_used": w.tokens_used,
                        "has_external_session": w.external_session_id.is_some(),
                        "updated_at": w.updated_at,
                    })
                })
        } else {
            None
        };

        let pending_attentions: Vec<serde_json::Value> = self
            .state
            .attentions
            .iter()
            .filter(|a| {
                a.is_pending()
                    && (a.issue_id == parent.id
                        || self
                            .state
                            .issue_by_id(&a.issue_id)
                            .is_some_and(|i| i.parent_id() == Some(&parent.id)))
            })
            .map(|a| {
                serde_json::json!({
                    "id": a.id.0,
                    "issue_key": self.state.issue_by_id(&a.issue_id).map(|i| i.key.as_str()).unwrap_or("?"),
                    "role": a.role.label(),
                    "severity": a.severity.label(),
                    "title": a.title,
                    "question": a.question,
                    "context": a.context,
                    "options": a.options,
                })
            })
            .collect();

        let repos: Vec<serde_json::Value> = match &self.mode {
            EngineMode::Live { config, .. } => config
                .repos
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "id": r.id,
                        "name": r.name,
                        "local_path": r.to_repository().local_path,
                        "default_branch": r.default_branch,
                        "linear_workspace": r.linear_workspace,
                        "linear_team": r.linear_team,
                        "linear_label": r.linear_label,
                    })
                })
                .collect(),
            EngineMode::Demo => self
                .state
                .repos
                .iter()
                .map(|r| {
                    serde_json::json!({
                        "id": r.id.0,
                        "name": r.name,
                        "local_path": r.local_path,
                        "default_branch": r.default_branch,
                        "linear_team": r.linear_team,
                    })
                })
                .collect(),
        };

        let max_concurrent_workers = self.max_concurrent_workers();
        let running_workers = self.running_worker_count();
        let queued_workers: Vec<&str> = self
            .queued_worker_sessions()
            .filter_map(|s| self.state.issue_by_id(&s.issue_id))
            .map(|i| i.key.as_str())
            .collect();

        Ok(serde_json::json!({
            "parent": {
                "id": parent.id.0,
                "key": parent.key,
                "title": parent.title,
                "description": parent.description,
                "status": parent.status.label(),
                "repo_id": parent.repo_id.0,
                "linear_url": parent.linear_url,
                "branch_name": parent.branch_name,
                "pr_url": parent.pr_url,
                "worker": parent_worker,
            },
            "parent_context": ctx.map(|c| serde_json::json!({
                "state": c.state.label(),
                "summary": c.summary,
                "plan": c.plan,
                "decisions": c.decisions,
                "wake_count": c.wake_count,
                "total_tokens": c.total_tokens,
            })),
            "sub_issues": subs,
            "pending_attentions": pending_attentions,
            "repos": repos,
            "capacity": {
                "running_workers": running_workers,
                "max_concurrent_workers": max_concurrent_workers,
                "queued_workers": queued_workers,
            }
        }))
    }

    pub(super) fn mcp_get_worker_logs(
        &self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        let limit = args
            .get("limit")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 200) as usize;

        let Some(worker) = self.state.latest_worker_session_for_issue(&target.id) else {
            return Ok(serde_json::json!({
                "issue_key": target.key,
                "has_worker": false,
                "logs": [],
            }));
        };

        let start = worker.logs.len().saturating_sub(limit);
        let logs: Vec<serde_json::Value> = worker.logs[start..]
            .iter()
            .map(|l| {
                serde_json::json!({
                    "timestamp": l.timestamp,
                    "level": format!("{:?}", l.level),
                    "message": l.message,
                })
            })
            .collect();

        Ok(serde_json::json!({
            "issue_key": target.key,
            "has_worker": true,
            "session_id": worker.id.0,
            "status": worker.status.label(),
            "model": worker.model,
            "branch_name": target.branch_name,
            "worktree_path": worker.worktree_path,
            "tokens_used": worker.tokens_used,
            "total_log_count": worker.logs.len(),
            "logs": logs,
        }))
    }

    pub(super) fn mcp_get_issue_diff(
        &self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        let diff = self.get_issue_diff(&target.id)?;
        Ok(serde_json::to_value(diff)?)
    }

    pub(super) fn mcp_dispatch_worker(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        let instructions = args
            .get("instructions")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        if self.has_active_worker(&target.id) {
            bail!(
                "Worker for {} is already active; use `kura_message_worker` or `kura_resume_worker` instead",
                target.key
            );
        }

        if self.must_queue_worker() {
            let position = self.enqueue_worker(&target.id, instructions)?;
            if let Some(p) = self.state.issues.iter_mut().find(|i| i.id == parent.id)
                && matches!(p.status, IssueStatus::Ready | IssueStatus::Backlog)
            {
                p.status = IssueStatus::InProgress;
            }
            let worker = self.state.latest_worker_session_for_issue(&target.id);
            return Ok(serde_json::json!({
                "ok": true,
                "issue_key": target.key,
                "queued": true,
                "queue_position": position,
                "session_id": worker.map(|w| w.id.0.as_str()),
                "note": "All worker slots are busy; kura starts this worker automatically when a slot frees up.",
            }));
        }

        if self.is_demo() {
            let now = Utc::now();
            if let Some(i) = self.state.issues.iter_mut().find(|i| i.id == target.id) {
                i.status = IssueStatus::InProgress;
            }
            let sid = SessionId(self.next_id("worker"));
            self.state.sessions.push(AgentSession {
                id: sid,
                issue_id: target.id.clone(),
                repo_id: target.repo_id.clone(),
                role: SessionRole::SubWorker,
                status: SessionStatus::Running,
                backend: AgentBackend::Simulated,
                model: "claude-opus-4-6".into(),
                effort: Some("high".into()),
                external_session_id: None,
                worktree_path: None,
                progress_pct: 5,
                tokens_used: 0,
                token_usage: TokenUsage::default(),
                started_at: now,
                updated_at: now,
                logs: vec![LogEntry {
                    timestamp: now,
                    level: LogLevel::Info,
                    message: format!("Dispatched by Parent Orchestrator for {}", target.key),
                }],
                final_report: None,
                progress: SessionProgress::default(),
            });
        } else {
            self.launch_live_worker_session_with_note(&target.id, None, instructions)?;
        }

        if let Some(p) = self.state.issues.iter_mut().find(|i| i.id == parent.id)
            && matches!(p.status, IssueStatus::Ready | IssueStatus::Backlog)
        {
            p.status = IssueStatus::InProgress;
        }

        let worker = self.state.latest_worker_session_for_issue(&target.id);
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": target.key,
            "queued": false,
            "session_id": worker.map(|w| w.id.0.as_str()),
            "worktree_path": worker.and_then(|w| w.worktree_path.as_deref()),
        }))
    }

    pub(super) fn mcp_message_worker(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        let message = args
            .get("message")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `message`"))?;

        self.send_worker_message(&target.id, message.to_string())?;
        let worker = self.state.latest_worker_session_for_issue(&target.id);
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": target.key,
            "session_id": worker.map(|w| w.id.0.as_str()),
            "status": worker.map(|w| w.status.label()),
        }))
    }

    pub(super) fn mcp_pause_worker(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        let Some(worker) = self
            .state
            .latest_worker_session_for_issue(&target.id)
            .cloned()
        else {
            bail!("No worker session exists for {}", target.key);
        };
        if worker.status != SessionStatus::Running {
            bail!(
                "Worker for {} is {} (not Running)",
                target.key,
                worker.status.label()
            );
        }
        self.toggle_pause_session(&worker.id)?;
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": target.key,
            "session_id": worker.id.0,
            "status": "Paused",
        }))
    }

    pub(super) fn mcp_resume_worker(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        let message = args
            .get("message")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        if let Some(msg) = message {
            self.send_worker_message(&target.id, msg.to_string())?;
        } else {
            let Some(worker) = self
                .state
                .latest_worker_session_for_issue(&target.id)
                .cloned()
            else {
                bail!("No worker session exists for {}", target.key);
            };
            if worker.status != SessionStatus::Paused {
                bail!(
                    "Worker for {} is {} (not Paused; use `kura_message_worker` to wake completed/failed/waiting workers)",
                    target.key,
                    worker.status.label()
                );
            }
            self.toggle_pause_session(&worker.id)?;
        }

        let worker = self.state.latest_worker_session_for_issue(&target.id);
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": target.key,
            "session_id": worker.map(|w| w.id.0.as_str()),
            "status": worker.map(|w| w.status.label()),
        }))
    }

    pub(super) fn mcp_request_changes(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        let feedback = args
            .get("feedback")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `feedback`"))?;
        self.request_changes(&target.id, feedback.to_string())?;
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": target.key,
            "status": "Running",
        }))
    }

    pub(super) fn mcp_discard_worktree(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        let force_stop = args
            .get("force_stop")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);

        if force_stop {
            let active_ids: Vec<SessionId> = self
                .state
                .sessions
                .iter()
                .filter(|s| {
                    s.issue_id == target.id
                        && s.role == SessionRole::SubWorker
                        && matches!(
                            s.status,
                            SessionStatus::Running
                                | SessionStatus::WaitingHuman
                                | SessionStatus::Paused
                        )
                })
                .map(|s| s.id.clone())
                .collect();
            for sid in active_ids {
                if let EngineMode::Live { runners, .. } = &self.mode {
                    runners.stop(&sid);
                }
                if let Some(sess) = self.state.sessions.iter_mut().find(|s| s.id == sid) {
                    sess.status = SessionStatus::Failed;
                    sess.updated_at = Utc::now();
                }
            }
        }

        self.discard_worktree(&target.id)?;
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": target.key,
            "status": "Ready",
        }))
    }

    pub(super) fn mcp_create_pr(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        let draft = args
            .get("draft")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(true);
        self.create_pull_request(&target.id, draft)?;
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": target.key,
            "draft": draft,
            "message": "Pull request creation/push initiated",
        }))
    }

    pub(super) fn mcp_approve_issue(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let allow_parent = !self.state.has_sub_issues(&parent.id);
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, allow_parent)?;
        self.approve_issue(&target.id)?;
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": target.key,
            "message": "Issue approval/merge initiated",
        }))
    }

    pub(super) fn linear_client_and_workspace_repos(
        &self,
        repo_id: &RepoId,
    ) -> Result<(LinearClient, Vec<crate::config::RepoConfig>)> {
        match &self.mode {
            EngineMode::Live { config, linear, .. } => {
                let ws = config.linear_workspace_for_repo(repo_id);
                if ws.undefined {
                    bail!("{}", ws.api_key_hint());
                }
                let Some(client) = linear.get(ws.name.as_deref()) else {
                    if ws.name.is_none() {
                        bail!("Linear API key is not configured in kura");
                    }
                    bail!(
                        "Linear API key is not configured for workspace '{}' ({})",
                        ws.display_name(),
                        ws.api_key_hint()
                    );
                };
                let repos = config.repos_in_linear_workspace(ws.name.as_deref());
                Ok((client.clone(), repos))
            }
            EngineMode::Demo => bail!("Linear API calls are unavailable in demo mode"),
        }
    }

    pub(super) fn mcp_linear_get_issue(
        &self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, true)?;
        let (client, _) = self.linear_client_and_workspace_repos(&target.repo_id)?;
        let detail = client.fetch_issue_detail(&target.id.0)?;
        Ok(serde_json::to_value(detail)?)
    }

    pub(super) fn mcp_linear_create_sub_issue(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let title = args
            .get("title")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `title`"))?
            .to_string();
        let description = args
            .get("description")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        let priority = args
            .get("priority")
            .and_then(serde_json::Value::as_i64)
            .map(|p| p as i32);
        let state_name = args
            .get("state_name")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        let mut labels: Vec<String> = args
            .get("labels")
            .and_then(serde_json::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();

        let (client, repos) = self.linear_client_and_workspace_repos(&parent.repo_id)?;
        if let Some(repo_id) = args
            .get("repo_id")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && let Some(repo) = repos.iter().find(|r| r.id == repo_id)
            && let Some(label) = &repo.linear_label
            && !labels.iter().any(|l| l.eq_ignore_ascii_case(label))
        {
            labels.push(label.clone());
        }

        let input = CreateSubIssueInput {
            title,
            description,
            priority,
            state_name,
            labels,
        };
        let created = client.create_sub_issue(&parent.id.0, &parent.repo_id, &input, &repos)?;

        if !self.state.issues.iter().any(|i| i.id == created.id) {
            self.state.issues.push(created.clone());
        }
        self.linear_status
            .baseline
            .insert(created.id.clone(), created.status);
        self.push_event(
            Some(created.repo_id.clone()),
            Some(created.key.clone()),
            format!(
                "Parent {} created Linear sub-issue {}: {}",
                parent.key, created.key, created.title
            ),
        );

        Ok(serde_json::json!({
            "ok": true,
            "id": created.id.0,
            "key": created.key,
            "title": created.title,
            "repo_id": created.repo_id.0,
            "status": created.status.label(),
            "linear_url": created.linear_url,
        }))
    }

    pub(super) fn mcp_linear_update_issue(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, true)?;

        let input = UpdateIssueInput {
            title: args
                .get("title")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            description: args
                .get("description")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            priority: args
                .get("priority")
                .and_then(serde_json::Value::as_i64)
                .map(|p| p as i32),
            state_name: args
                .get("state_name")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string),
            labels: args
                .get("labels")
                .and_then(serde_json::Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                }),
            add_labels: args
                .get("add_labels")
                .and_then(serde_json::Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
        };

        let (client, repos) = self.linear_client_and_workspace_repos(&target.repo_id)?;
        let updated = client.update_issue(&target.id.0, &input, &repos)?;

        if let Some(existing) = self.state.issues.iter_mut().find(|i| i.id == target.id) {
            existing.title = updated.title.clone();
            existing.description = updated.description.clone();
            existing.repo_id = updated.repo_id.clone();
            if !matches!(
                existing.status,
                IssueStatus::WaitingHuman | IssueStatus::InProgress | IssueStatus::InReview
            ) || input.state_name.is_some()
            {
                existing.status = updated.status;
            }
        }

        self.push_event(
            Some(updated.repo_id.clone()),
            Some(updated.key.clone()),
            format!("Parent {} updated Linear issue {}", parent.key, updated.key),
        );

        Ok(serde_json::to_value(updated)?)
    }

    pub(super) fn mcp_linear_add_comment(
        &mut self,
        parent: &Issue,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_scoped_issue(parent, key, true)?;
        let body = args
            .get("body")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Comment `body` cannot be empty"))?;

        let (client, _) = self.linear_client_and_workspace_repos(&target.repo_id)?;
        client.post_comment(&target.id.0, body)?;
        self.push_event(
            Some(target.repo_id.clone()),
            Some(target.key.clone()),
            format!(
                "Parent {} commented on Linear {}: {}",
                parent.key,
                target.key,
                truncate_preview(body, 60)
            ),
        );
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": target.key,
        }))
    }
}
