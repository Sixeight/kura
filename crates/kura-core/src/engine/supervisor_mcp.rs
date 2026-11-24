use super::*;

impl KuraEngine {
    /// Execute a global MCP tool call issued by the top-level Supervisor heartbeat agent.
    pub fn handle_supervisor_mcp_call(
        &mut self,
        tool: &str,
        arguments: serde_json::Value,
    ) -> Result<serde_json::Value> {
        let mut mutated = false;
        let result = match tool {
            "kura_supervisor_overview" => self.supervisor_mcp_overview(),
            "kura_supervisor_get_worker_logs" => self.supervisor_mcp_get_worker_logs(&arguments),
            "kura_supervisor_get_issue_diff" => self.supervisor_mcp_get_issue_diff(&arguments),
            "kura_supervisor_wake_parent" => {
                mutated = true;
                self.supervisor_mcp_wake_parent(&arguments)
            }
            "kura_supervisor_message_parent" => {
                mutated = true;
                self.supervisor_mcp_message_parent(&arguments)
            }
            "kura_supervisor_pause_worker" => {
                mutated = true;
                self.supervisor_mcp_pause_worker(&arguments)
            }
            "kura_supervisor_resume_worker" => {
                mutated = true;
                self.supervisor_mcp_resume_worker(&arguments)
            }
            "kura_supervisor_reorder_queue" => {
                mutated = true;
                self.supervisor_mcp_reorder_queue(&arguments)
            }
            "kura_supervisor_dismiss_attention" => {
                mutated = true;
                self.supervisor_mcp_dismiss_attention(&arguments)
            }
            "kura_supervisor_create_parent_issue" => {
                mutated = true;
                self.supervisor_mcp_create_parent_issue(&arguments)
            }
            "kura_supervisor_update_parent_status" => {
                mutated = true;
                self.supervisor_mcp_update_parent_status(&arguments)
            }
            "kura_supervisor_start_issue" => {
                mutated = true;
                self.supervisor_mcp_start_issue(&arguments)
            }
            other => bail!("Unknown supervisor MCP tool: {other}"),
        }?;

        if mutated {
            self.push_status_changes_to_linear();
            self.persist_state()?;
        }
        Ok(result)
    }

    pub(super) fn resolve_global_issue(&self, key_or_id: Option<&str>) -> Result<Issue> {
        let key = key_or_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `issue_key`"))?;

        self.state
            .issues
            .iter()
            .find(|i| i.key.eq_ignore_ascii_case(key) || i.id.0 == key)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Issue `{key}` not found"))
    }

    pub(super) fn resolve_global_parent(&self, key_or_id: Option<&str>) -> Result<Issue> {
        let issue = self.resolve_global_issue(key_or_id)?;
        if !issue.is_parent() {
            bail!("Issue `{}` is not a parent issue", issue.key);
        }
        Ok(issue)
    }

    fn supervisor_mcp_overview(&self) -> Result<serde_json::Value> {
        let now = Utc::now();

        let repos: Vec<serde_json::Value> = self
            .state
            .repos
            .iter()
            .map(|r| {
                serde_json::json!({
                    "id": r.id.0,
                    "name": r.name,
                    "default_branch": r.default_branch,
                    "linear_team": r.linear_team,
                })
            })
            .collect();

        let parents: Vec<serde_json::Value> = self
            .state
            .parent_issues(None)
            .into_iter()
            .filter(|p| !p.is_archived())
            .map(|p| {
                let ctx = self.state.parent_context(&p.id);
                let (done, total) = self.state.parent_progress(&p.id);
                let repo_name = self
                    .state
                    .repo_by_id(&p.repo_id)
                    .map(|r| r.name.as_str())
                    .unwrap_or("?");
                serde_json::json!({
                    "id": p.id.0,
                    "key": p.key,
                    "title": p.title,
                    "status": p.status.label(),
                    "repo_id": p.repo_id.0,
                    "repo_name": repo_name,
                    "progress": { "done": done, "total": total },
                    "parent_context": ctx.map(|c| serde_json::json!({
                        "state": c.state.label(),
                        "summary": c.summary,
                        "wake_count": c.wake_count,
                        "total_tokens": c.total_tokens,
                        "last_woke_at": c.last_woke_at,
                        "last_woke_reason": c.last_woke_reason,
                        "decisions_count": c.decisions.len(),
                    })),
                })
            })
            .collect();

        let mut seen_issues = HashSet::new();
        let mut workers: Vec<serde_json::Value> = Vec::new();
        for sess in self.state.sessions.iter().rev() {
            if sess.role != SessionRole::SubWorker {
                continue;
            }
            if !seen_issues.insert(sess.issue_id.clone()) {
                continue;
            }
            let issue = self.state.issue_by_id(&sess.issue_id);
            let repo_name = self
                .state
                .repo_by_id(&sess.repo_id)
                .map(|r| r.name.as_str())
                .unwrap_or("?");
            let elapsed_secs = (now - sess.started_at).num_seconds().max(0);
            let idle_secs = (now - sess.updated_at).num_seconds().max(0);
            let queue_position = (sess.status == SessionStatus::Queued)
                .then(|| self.worker_queue_position(&sess.issue_id))
                .flatten();
            workers.push(serde_json::json!({
                "session_id": sess.id.0,
                "issue_id": sess.issue_id.0,
                "issue_key": issue.map(|i| i.key.as_str()).unwrap_or(sess.issue_id.0.as_str()),
                "issue_status": issue.map(|i| i.status.label()),
                "repo_id": sess.repo_id.0,
                "repo_name": repo_name,
                "status": sess.status.label(),
                "model": sess.model,
                "elapsed_secs": elapsed_secs,
                "idle_secs": idle_secs,
                "tokens_used": sess.tokens_used,
                "progress_pct": sess.progress_pct,
                "queue_position": queue_position,
                "current_summary": sess.progress.current_summary,
                "blocker_note": sess.progress.blocker_note,
                "updated_at": sess.updated_at,
            }));
        }

        let queued_workers: Vec<serde_json::Value> = self
            .queued_worker_sessions()
            .enumerate()
            .map(|(idx, s)| {
                let issue_key = self
                    .state
                    .issue_by_id(&s.issue_id)
                    .map(|i| i.key.as_str())
                    .unwrap_or(s.issue_id.0.as_str());
                serde_json::json!({
                    "position": idx + 1,
                    "session_id": s.id.0,
                    "issue_id": s.issue_id.0,
                    "issue_key": issue_key,
                })
            })
            .collect();

        let pending_attentions: Vec<serde_json::Value> = self
            .state
            .pending_attentions(None)
            .into_iter()
            .map(|a| {
                let issue_key = self
                    .state
                    .issue_by_id(&a.issue_id)
                    .map(|i| i.key.as_str())
                    .unwrap_or(a.issue_id.0.as_str());
                let age_secs = (now - a.created_at).num_seconds().max(0);
                serde_json::json!({
                    "id": a.id.0,
                    "issue_id": a.issue_id.0,
                    "issue_key": issue_key,
                    "repo_id": a.repo_id.0,
                    "role": a.role.label(),
                    "severity": a.severity.label(),
                    "title": a.title,
                    "question": a.question,
                    "context": a.context,
                    "options": a.options,
                    "created_at": a.created_at,
                    "age_secs": age_secs,
                })
            })
            .collect();

        let pending_reviews: Vec<serde_json::Value> = self
            .state
            .pending_reviews(None)
            .into_iter()
            .map(|issue| {
                let repo_name = self
                    .state
                    .repo_by_id(&issue.repo_id)
                    .map(|r| r.name.as_str())
                    .unwrap_or("?");
                let conflict_files = issue
                    .review_summary
                    .as_ref()
                    .map(|r| r.conflict_files.clone())
                    .unwrap_or_default();
                serde_json::json!({
                    "issue_id": issue.id.0,
                    "issue_key": issue.key,
                    "title": issue.title,
                    "repo_id": issue.repo_id.0,
                    "repo_name": repo_name,
                    "branch_name": issue.branch_name,
                    "pr_url": issue.pr_url,
                    "has_conflicts": !conflict_files.is_empty(),
                    "conflict_files": conflict_files,
                    "commits_ahead": issue.review_summary.as_ref().map(|r| r.commits_ahead),
                    "files_changed": issue.review_summary.as_ref().map(|r| r.files_changed),
                    "agent_review_verdict": issue.agent_review.as_ref().map(|r| r.verdict.label()),
                })
            })
            .collect();

        let startable_ready_issues: Vec<serde_json::Value> = self
            .startable_ready_issues()
            .into_iter()
            .map(|issue| {
                let repo_name = self
                    .state
                    .repo_by_id(&issue.repo_id)
                    .map(|r| r.name.as_str())
                    .unwrap_or("?");
                let (kind, parent_id, parent_key) = match &issue.kind {
                    IssueKind::Parent => ("parent", None, None),
                    IssueKind::Sub { parent_id } => (
                        "sub",
                        Some(parent_id.0.as_str()),
                        self.state.issue_by_id(parent_id).map(|p| p.key.as_str()),
                    ),
                };
                let priority = issue.linear_fields.as_ref().map(|f| f.priority);
                let priority_label = issue
                    .linear_fields
                    .as_ref()
                    .and_then(LinearFields::priority_label);
                let labels: Vec<&str> = issue
                    .linear_fields
                    .as_ref()
                    .map(|f| f.labels.iter().map(String::as_str).collect())
                    .unwrap_or_default();
                serde_json::json!({
                    "id": issue.id.0,
                    "key": issue.key,
                    "kind": kind,
                    "parent_id": parent_id,
                    "parent_key": parent_key,
                    "repo_id": issue.repo_id.0,
                    "repo_name": repo_name,
                    "title": issue.title,
                    "priority": priority,
                    "priority_label": priority_label,
                    "labels": labels,
                    "has_description": !issue.description.trim().is_empty(),
                })
            })
            .collect();

        let event_start = self.state.events.len().saturating_sub(20);
        let recent_events: Vec<serde_json::Value> = self.state.events[event_start..]
            .iter()
            .map(|e| {
                serde_json::json!({
                    "timestamp": e.timestamp,
                    "repo_id": e.repo_id.as_ref().map(|r| r.0.as_str()),
                    "issue_key": e.issue_key,
                    "message": e.message,
                })
            })
            .collect();

        let hb = &self.state.heartbeat;
        Ok(serde_json::json!({
            "repos": repos,
            "parents": parents,
            "workers": workers,
            "capacity": {
                "running_workers": self.running_worker_count(),
                "max_concurrent_workers": self.max_concurrent_workers(),
                "available_worker_slots": self.available_worker_slots(),
                "queued_workers": queued_workers,
            },
            "startable_ready_issues": startable_ready_issues,
            "pending_attentions": pending_attentions,
            "pending_reviews": pending_reviews,
            "recent_events": recent_events,
            "heartbeat": {
                "auto_start_todo": self.heartbeat_auto_start_todo_enabled(),
                "beat_count": hb.beat_count,
                "total_tokens": hb.total_tokens,
                "last_beat_at": hb.last_beat_at,
                "last_summary": hb.last_summary,
                "decisions": hb.decisions,
                "recent_reports_count": hb.recent_reports.len(),
            },
        }))
    }

    fn supervisor_mcp_get_worker_logs(
        &self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_global_issue(key)?;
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

    fn supervisor_mcp_get_issue_diff(&self, args: &serde_json::Value) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_global_issue(key)?;
        let diff = self.get_issue_diff(&target.id)?;
        Ok(serde_json::to_value(diff)?)
    }

    fn supervisor_mcp_wake_parent(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let parent = self.resolve_global_parent(key)?;
        let reason = args
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `reason`"))?
            .to_string();

        self.wake_parent(&parent.id, format!("[Supervisor] {reason}"))?;
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": parent.key,
            "issue_id": parent.id.0,
        }))
    }

    fn supervisor_mcp_message_parent(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let parent = self.resolve_global_parent(key)?;
        let message = args
            .get("message")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `message`"))?
            .to_string();

        self.send_parent_message(&parent.id, format!("[Supervisor] {message}"))?;
        Ok(serde_json::json!({
            "ok": true,
            "issue_key": parent.key,
            "issue_id": parent.id.0,
        }))
    }

    fn supervisor_mcp_pause_worker(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_global_issue(key)?;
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

    fn supervisor_mcp_resume_worker(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let target = self.resolve_global_issue(key)?;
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
                    "Worker for {} is {} (not Paused)",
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

    fn supervisor_mcp_reorder_queue(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let raw_keys = args
            .get("issue_keys")
            .or_else(|| args.get("issue_ids"))
            .and_then(serde_json::Value::as_array)
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `issue_keys`"))?;

        let issue_ids: Vec<IssueId> = raw_keys
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|key_or_id| {
                self.resolve_global_issue(Some(key_or_id))
                    .map(|i| i.id)
                    .unwrap_or_else(|_| IssueId(key_or_id.to_string()))
            })
            .collect();

        self.reorder_worker_queue(&issue_ids);

        let queued_order: Vec<String> = self
            .queued_worker_sessions()
            .map(|s| {
                self.state
                    .issue_by_id(&s.issue_id)
                    .map(|i| i.key.clone())
                    .unwrap_or_else(|| s.issue_id.0.clone())
            })
            .collect();

        Ok(serde_json::json!({
            "ok": true,
            "queued_order": queued_order,
        }))
    }

    fn supervisor_mcp_dismiss_attention(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let attention_id = args
            .get("attention_id")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `attention_id`"))?
            .to_string();

        self.dismiss_attention(&AttentionId(attention_id.clone()))?;
        Ok(serde_json::json!({
            "ok": true,
            "attention_id": attention_id,
        }))
    }

    pub(super) fn resolve_supervisor_parent_creation_target(
        &self,
        args: &serde_json::Value,
    ) -> Result<(
        LinearClient,
        Option<RepoId>,
        Vec<RepoConfig>,
        CreateParentIssueInput,
    )> {
        let title = args
            .get("title")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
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
        if let Some(p) = priority
            && !(0..=4).contains(&p)
        {
            bail!("Linear priority must be between 0 (none) and 4 (low)");
        }
        let state_name = args
            .get("state_name")
            .or_else(|| args.get("state"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let team_id = args
            .get("team_id")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let explicit_team_key = args
            .get("team_key")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let repo_id_arg = args
            .get("repo_id")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut labels: Vec<String> = args
            .get("labels")
            .and_then(serde_json::Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.as_str().map(str::trim))
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let EngineMode::Live { config, linear, .. } = &self.mode else {
            bail!("Linear API calls are unavailable in demo mode");
        };

        let target_repo = if let Some(rid) = repo_id_arg {
            let repo = config
                .repos
                .iter()
                .find(|r| r.id == rid)
                .ok_or_else(|| anyhow::anyhow!("Unknown repository `{rid}`"))?;
            Some(repo.clone())
        } else if let Some(tkey) = explicit_team_key.as_deref() {
            config
                .repos
                .iter()
                .find(|r| r.linear_team.eq_ignore_ascii_case(tkey))
                .or_else(|| config.repos.first())
                .cloned()
        } else {
            config.repos.first().cloned()
        };

        let (client, repos, ws) = if let Some(repo) = &target_repo {
            let rid = RepoId(repo.id.clone());
            let (client, repos) = self.linear_client_and_workspace_repos(&rid)?;
            let ws = config.linear_workspace_for_repo(&rid);
            (client, repos, ws)
        } else {
            let ws = config.linear.resolve_workspace(None);
            let Some(client) = linear.get(None) else {
                bail!("Linear API key is not configured in kura");
            };
            (client.clone(), Vec::new(), ws)
        };

        if let Some(repo) = &target_repo
            && let Some(label) = repo
                .linear_label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            && !labels.iter().any(|l| l.eq_ignore_ascii_case(label))
        {
            labels.push(label.to_string());
        }
        if let Some(ws_label) = ws.normalized_label()
            && !labels.iter().any(|l| l.eq_ignore_ascii_case(ws_label))
        {
            labels.push(ws_label.to_string());
        }

        let team_key = explicit_team_key.or_else(|| {
            target_repo
                .as_ref()
                .map(|r| r.linear_team.trim().to_string())
                .filter(|s| !s.is_empty())
        });

        let input = CreateParentIssueInput {
            title,
            description,
            team_id,
            team_key,
            priority,
            state_name,
            labels,
        };
        let target_repo_id = target_repo.map(|r| RepoId(r.id));
        Ok((client, target_repo_id, repos, input))
    }

    pub(super) fn register_created_parent_issue(&mut self, created: Issue) -> serde_json::Value {
        if !self.state.issues.iter().any(|i| i.id == created.id) {
            self.state.issues.push(created.clone());
        }
        self.linear_status
            .baseline
            .insert(created.id.clone(), created.status);
        if !created.is_archived() && self.state.parent_context(&created.id).is_none() {
            self.state.parent_contexts.push(ParentContext {
                issue_id: created.id.clone(),
                state: ParentState::Idle,
                summary: "Created by Supervisor. Press [s] to wake Parent Orchestrator.".into(),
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
        self.push_event(
            Some(created.repo_id.clone()),
            Some(created.key.clone()),
            format!(
                "Supervisor created Linear parent issue {}: {}",
                created.key, created.title
            ),
        );

        serde_json::json!({
            "ok": true,
            "id": created.id.0,
            "key": created.key,
            "title": created.title,
            "repo_id": created.repo_id.0,
            "status": created.status.label(),
            "linear_url": created.linear_url,
        })
    }

    fn supervisor_mcp_create_parent_issue(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let (client, target_repo_id, repos, input) =
            self.resolve_supervisor_parent_creation_target(args)?;
        let created = client.create_parent_issue(&input, target_repo_id.as_ref(), &repos)?;
        Ok(self.register_created_parent_issue(created))
    }

    pub(super) fn apply_supervisor_parent_status_update(
        &mut self,
        parent_id: &IssueId,
        updated: &LinearUpdatedIssue,
    ) -> serde_json::Value {
        self.apply_linear_issue_update(
            parent_id,
            updated,
            true,
            "Parent issue archived by Supervisor",
        );
        self.push_event(
            Some(updated.repo_id.clone()),
            Some(updated.key.clone()),
            format!(
                "Supervisor updated parent {} status to {} ({})",
                updated.key,
                updated.state_name,
                updated.status.label()
            ),
        );
        serde_json::json!({
            "ok": true,
            "id": updated.id,
            "key": updated.key,
            "status": updated.status.label(),
            "state_name": updated.state_name,
            "linear_url": updated.url,
        })
    }

    fn supervisor_mcp_update_parent_status(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args.get("issue_key").and_then(serde_json::Value::as_str);
        let parent = self.resolve_global_parent(key)?;
        let state_name = args
            .get("state_name")
            .or_else(|| args.get("state"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `state_name`"))?
            .to_string();

        let archive_guard_error =
            self.check_archive_guard_for_state_name(&parent, Some(&state_name))?;
        let (client, repos) = self.linear_client_and_workspace_repos(&parent.repo_id)?;
        let input = UpdateIssueInput {
            state_name: Some(state_name),
            ..Default::default()
        };
        let updated = client.update_issue_with_archive_guard(
            &parent.id.0,
            &input,
            &repos,
            archive_guard_error.as_deref(),
        )?;
        Ok(self.apply_supervisor_parent_status_update(&parent.id, &updated))
    }

    fn supervisor_mcp_start_issue(
        &mut self,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let key = args
            .get("issue_key")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow::anyhow!("Missing required parameter `issue_key`"))?;
        let reason = args
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let started = self.supervisor_start_ready_issue(key, reason)?;
        Ok(serde_json::json!({
            "ok": true,
            "issue_id": started.id.0,
            "issue_key": started.key,
            "kind": if started.is_parent() { "parent" } else { "sub" },
            "reason": reason,
        }))
    }
}
