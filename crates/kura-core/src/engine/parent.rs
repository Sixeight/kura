use super::*;

impl KuraEngine {
    pub(super) fn start_parent_issue(&mut self, issue_id: &IssueId) -> Result<()> {
        let (key, repo_id, is_parent, is_archived) = match self.state.issue_by_id(issue_id) {
            Some(i) => (
                i.key.clone(),
                i.repo_id.clone(),
                i.is_parent(),
                i.is_archived(),
            ),
            None => bail!("Issue not found"),
        };
        if !is_parent {
            bail!("Only Linear parent issues can start orchestration");
        }
        if is_archived {
            bail!("{key} is archived");
        }

        let mode = if !self.state.has_sub_issues(issue_id)
            && self
                .state
                .latest_worker_session_for_issue(issue_id)
                .is_none()
        {
            ParentWakeMode::AutoPlan
        } else {
            ParentWakeMode::Standard
        };

        if let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == issue_id) {
            issue.status = IssueStatus::InProgress;
        }

        self.wake_parent_with_mode(
            issue_id,
            format!("Started orchestration for Linear parent issue {key}"),
            mode,
        )?;
        self.push_event(
            Some(repo_id),
            Some(key.clone()),
            format!("Parent {key} started -> waking Parent Orchestrator (one-shot)"),
        );
        Ok(())
    }

    pub(super) fn decompose_parent_issue(&mut self, issue_id: &IssueId) -> Result<()> {
        let (key, title, repo_id, is_parent, is_archived, prev_status) =
            match self.state.issue_by_id(issue_id) {
                Some(i) => (
                    i.key.clone(),
                    i.title.clone(),
                    i.repo_id.clone(),
                    i.is_parent(),
                    i.is_archived(),
                    i.status,
                ),
                None => bail!("Issue not found"),
            };
        if !is_parent {
            bail!("Only Linear parent issues can be decomposed into sub-issues");
        }
        if is_archived {
            bail!("{key} is archived");
        }
        if self.has_active_worker(issue_id) {
            bail!("{key} already has an active direct worker; stop or finish it before splitting");
        }
        let parent_awake = self
            .state
            .parent_context(issue_id)
            .is_some_and(|c| c.state == ParentState::Awake);
        if parent_awake && !self.is_demo() {
            bail!("Parent {key} is already awake");
        }

        if matches!(prev_status, IssueStatus::Backlog | IssueStatus::Ready)
            && let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == issue_id)
        {
            issue.status = IssueStatus::InProgress;
        }

        if self.is_demo() {
            let now = Utc::now();
            let existing_subs = self.state.sub_issues(issue_id, None).len();
            let first_sub_id = IssueId(self.next_id("demo-sub"));
            let second_sub_id = IssueId(self.next_id("demo-sub"));
            let first_key = format!("{key}-S{}", existing_subs + 1);
            let second_key = format!("{key}-S{}", existing_subs + 2);
            self.state.issues.push(Issue {
                id: first_sub_id.clone(),
                key: first_key.clone(),
                title: format!("Implement core changes for {title}"),
                description: format!("Auto-decomposed subtask 1 for {key}."),
                repo_id: repo_id.clone(),
                kind: IssueKind::Sub {
                    parent_id: issue_id.clone(),
                },
                status: IssueStatus::InProgress,
                linear_url: format!("https://linear.app/demo/issue/{first_key}"),
                branch_name: Some(format!("kura/{}", first_key.to_lowercase())),
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            });
            self.state.issues.push(Issue {
                id: second_sub_id,
                key: second_key.clone(),
                title: format!("Add tests and verification for {title}"),
                description: format!("Auto-decomposed subtask 2 for {key} (after {first_key})."),
                repo_id: repo_id.clone(),
                kind: IssueKind::Sub {
                    parent_id: issue_id.clone(),
                },
                status: IssueStatus::Ready,
                linear_url: format!("https://linear.app/demo/issue/{second_key}"),
                branch_name: None,
                pr_url: None,
                review_summary: None,
                agent_review: None,
                linear_fields: None,
                review_muted: false,
            });
            let worker_sid = SessionId(self.next_id("worker"));
            self.state.sessions.push(AgentSession {
                id: worker_sid,
                issue_id: first_sub_id,
                repo_id: repo_id.clone(),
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
                    message: format!("Dispatched from decomposed parent {key}"),
                }],
                final_report: None,
                progress: SessionProgress::default(),
            });
            self.wake_parent_with_mode(
                issue_id,
                format!("Decompose parent issue {key} into sub-issues and execute"),
                ParentWakeMode::ForcePlan,
            )?;
            self.push_event(
                Some(repo_id),
                Some(key.clone()),
                format!(
                    "Demo: Parent {key} decomposed into {first_key} (Running) and {second_key} (Todo)"
                ),
            );
            return Ok(());
        }

        if let Err(e) = self.wake_parent_with_mode(
            issue_id,
            format!("Decompose parent issue {key} into sub-issues and execute"),
            ParentWakeMode::ForcePlan,
        ) {
            if matches!(prev_status, IssueStatus::Backlog | IssueStatus::Ready)
                && let Some(issue) = self.state.issues.iter_mut().find(|i| &i.id == issue_id)
            {
                issue.status = prev_status;
            }
            return Err(e);
        }

        self.push_event(
            Some(repo_id),
            Some(key.clone()),
            format!("Parent {key} decomposition requested -> waking planner (one-shot)"),
        );
        Ok(())
    }

    pub(super) fn refine_parent_issue(&mut self, issue_id: &IssueId) -> Result<()> {
        let (key, title, repo_id, is_parent, is_archived, status) =
            match self.state.issue_by_id(issue_id) {
                Some(i) => (
                    i.key.clone(),
                    i.title.clone(),
                    i.repo_id.clone(),
                    i.is_parent(),
                    i.is_archived(),
                    i.status,
                ),
                None => bail!("Issue not found"),
            };
        if !is_parent {
            bail!("Only Linear parent issues can start spec refinement");
        }
        if is_archived {
            bail!("{key} is archived");
        }
        if !matches!(status, IssueStatus::Backlog | IssueStatus::Ready) {
            bail!(
                "{key} must be in Backlog or Ready to start spec refinement (current status: {})",
                status.label()
            );
        }
        if self.has_active_worker(issue_id) {
            bail!("{key} already has an active worker");
        }
        let parent_awake = self
            .state
            .parent_context(issue_id)
            .is_some_and(|c| c.state == ParentState::Awake);
        if parent_awake && !self.is_demo() {
            bail!("Parent {key} is already awake");
        }

        if self.is_demo() {
            self.wake_parent_with_mode(
                issue_id,
                format!("Refine specification for parent issue {key}"),
                ParentWakeMode::RefineSpec,
            )?;
            if let Some(ctx) = self
                .state
                .parent_contexts
                .iter_mut()
                .find(|c| &c.issue_id == issue_id)
            {
                ctx.state = ParentState::WaitingHuman;
                ctx.awake_ticks_remaining = 0;
                ctx.summary = format!(
                    "Refining specification for {key} ({title}) — awaiting operator input before implementation."
                );
            }
            let session_id = SessionId(self.next_id("parent"));
            self.raise_attention(
                issue_id,
                &session_id,
                &repo_id,
                SessionRole::ParentOrchestrator,
                AttentionPayload {
                    severity: "decision".into(),
                    title: format!("{key}: 仕様・受け入れ条件の確認"),
                    question: format!(
                        "{key} ({title}) の仕様検討を開始しました。スコープや受け入れ条件の方針を選んでください。"
                    ),
                    context: "Backlog / Ready のまま仕様を詰めています（承認されるまで実装 Worker は起動しません）。".into(),
                    options: vec![
                        "最小スコープで仕様確定し Linear description を更新".into(),
                        "Sub Issue 分割案も含めて仕様を整理する".into(),
                    ],
                },
            );
            self.push_event(
                Some(repo_id),
                Some(key.clone()),
                format!("Demo: Parent {key} entered spec refinement (no worker started)"),
            );
            return Ok(());
        }

        self.wake_parent_with_mode(
            issue_id,
            format!("Refine specification for parent issue {key}"),
            ParentWakeMode::RefineSpec,
        )?;
        self.push_event(
            Some(repo_id),
            Some(key.clone()),
            format!("Parent {key} spec refinement requested -> waking planner (one-shot)"),
        );
        Ok(())
    }

    pub(super) fn send_parent_message(
        &mut self,
        parent_id: &IssueId,
        message: String,
    ) -> Result<()> {
        let trimmed = message.trim().to_string();
        if trimmed.is_empty() {
            bail!("Message cannot be empty");
        }
        let (key, repo_id, is_parent) = match self.state.issue_by_id(parent_id) {
            Some(i) => (i.key.clone(), i.repo_id.clone(), i.is_parent()),
            None => bail!("Parent issue not found"),
        };
        if !is_parent {
            bail!("Messages can only be sent to a parent issue");
        }

        let now = Utc::now();
        let is_demo = self.is_demo();
        let was_awake = self
            .state
            .parent_context(parent_id)
            .is_some_and(|c| c.state == ParentState::Awake);

        let created_ctx = if let Some(ctx) = self
            .state
            .parent_contexts
            .iter_mut()
            .find(|c| &c.issue_id == parent_id)
        {
            ctx.messages.push(ParentMessage {
                sender: ParentMessageSender::Operator,
                content: trimmed.clone(),
                timestamp: now,
                delivered: false,
            });
            trim_parent_messages(&mut ctx.messages);
            false
        } else {
            self.state.parent_contexts.push(ParentContext {
                issue_id: parent_id.clone(),
                state: ParentState::Idle,
                summary: "Parent orchestrator evaluating operator message...".into(),
                plan: vec![],
                decisions: vec![],
                messages: vec![ParentMessage {
                    sender: ParentMessageSender::Operator,
                    content: trimmed.clone(),
                    timestamp: now,
                    delivered: false,
                }],
                wake_count: 0,
                total_tokens: 0,
                last_woke_reason: None,
                last_woke_at: None,
                awake_ticks_remaining: 0,
            });
            true
        };

        let preview = truncate_preview(&trimmed, 80);
        if was_awake && !is_demo {
            self.push_event(
                Some(repo_id),
                Some(key.clone()),
                format!("Queued message for parent {key} (currently awake): {preview}"),
            );
            return Ok(());
        }

        let mode = self.followup_parent_wake_mode(parent_id);
        if let Err(e) =
            self.wake_parent_with_mode(parent_id, format!("Operator message: {preview}"), mode)
        {
            if created_ctx {
                self.state
                    .parent_contexts
                    .retain(|c| &c.issue_id != parent_id);
            } else if let Some(ctx) = self
                .state
                .parent_contexts
                .iter_mut()
                .find(|c| &c.issue_id == parent_id)
                && ctx.messages.last().is_some_and(|m| {
                    m.sender == ParentMessageSender::Operator
                        && !m.delivered
                        && m.content == trimmed
                })
            {
                ctx.messages.pop();
            }
            return Err(e);
        }

        Ok(())
    }

    pub(super) fn followup_parent_wake_mode(&self, parent_id: &IssueId) -> ParentWakeMode {
        let Some(parent) = self.state.issue_by_id(parent_id) else {
            return ParentWakeMode::Standard;
        };
        if matches!(parent.status, IssueStatus::Backlog | IssueStatus::Ready)
            && !self.has_active_worker(parent_id)
        {
            ParentWakeMode::RefineSpec
        } else if parent.status == IssueStatus::InProgress
            && !self.state.has_sub_issues(parent_id)
            && self
                .state
                .latest_worker_session_for_issue(parent_id)
                .is_none()
        {
            ParentWakeMode::AutoPlan
        } else {
            ParentWakeMode::Standard
        }
    }

    pub(super) fn wake_parent(&mut self, parent_id: &IssueId, reason: String) -> Result<()> {
        self.wake_parent_with_mode(parent_id, reason, ParentWakeMode::Standard)
    }

    pub(super) fn wake_parent_with_mode(
        &mut self,
        parent_id: &IssueId,
        reason: String,
        mode: ParentWakeMode,
    ) -> Result<()> {
        let now = Utc::now();
        let is_demo = self.is_demo();
        let (key, repo_id) = match self.state.issue_by_id(parent_id) {
            Some(i) => (i.key.clone(), i.repo_id.clone()),
            None => bail!("Parent issue not found"),
        };

        let prev_state = self.state.parent_context(parent_id).map(|c| c.state);

        if let Some(ctx) = self
            .state
            .parent_contexts
            .iter_mut()
            .find(|c| &c.issue_id == parent_id)
        {
            if ctx.state == ParentState::Awake && !is_demo {
                return Ok(());
            }
            ctx.state = ParentState::Awake;
            ctx.wake_count += 1;
            if is_demo {
                ctx.total_tokens += 2_850;
                ctx.awake_ticks_remaining = 5;
            }
            ctx.last_woke_reason = Some(reason.clone());
            ctx.last_woke_at = Some(now);
        } else {
            self.state.parent_contexts.push(ParentContext {
                issue_id: parent_id.clone(),
                state: ParentState::Awake,
                summary: "Parent orchestrator evaluating plan...".into(),
                plan: vec![],
                decisions: vec![],
                messages: vec![],
                wake_count: 1,
                total_tokens: if is_demo { 2_850 } else { 0 },
                last_woke_reason: Some(reason.clone()),
                last_woke_at: Some(now),
                awake_ticks_remaining: if is_demo { 5 } else { 0 },
            });
        }

        if !is_demo && let Err(e) = self.launch_live_parent_session(parent_id, &reason, mode) {
            if let Some(ctx) = self
                .state
                .parent_contexts
                .iter_mut()
                .find(|c| &c.issue_id == parent_id)
            {
                ctx.state = prev_state.unwrap_or(ParentState::Idle);
                ctx.wake_count = ctx.wake_count.saturating_sub(1);
            }
            return Err(e);
        }

        let event_msg = match mode {
            ParentWakeMode::RefineSpec => {
                format!("Parent woken for spec refinement (one-shot): {reason}")
            }
            ParentWakeMode::AutoPlan | ParentWakeMode::ForcePlan => {
                format!("Parent woken for planning (one-shot): {reason}")
            }
            ParentWakeMode::Standard => format!("Parent woken (one-shot): {reason}"),
        };
        self.push_event(Some(repo_id), Some(key), event_msg);
        Ok(())
    }

    pub(super) fn launch_live_parent_session(
        &mut self,
        parent_id: &IssueId,
        reason: &str,
        mode: ParentWakeMode,
    ) -> Result<()> {
        let prompt = self.build_parent_prompt(parent_id, reason, mode);
        let parent = self
            .state
            .issue_by_id(parent_id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Parent issue not found"))?;
        let repo_path = self
            .state
            .repo_by_id(&parent.repo_id)
            .map(|r| r.local_path.clone())
            .unwrap_or_else(|| ".".into());

        let working_dir = if Path::new(&repo_path).exists() {
            repo_path.clone()
        } else {
            ".".into()
        };

        let session_id = SessionId(self.next_id("parent"));
        let now = Utc::now();

        let (role, socket_path, agent_language) = match &self.mode {
            EngineMode::Live { config, .. } => (
                config.resolved_role_for_repo(&parent.repo_id, mode.harness_purpose()),
                config.socket_path(),
                config.effective_agent_language().to_string(),
            ),
            EngineMode::Demo => return Ok(()),
        };
        let backend = role.backend;
        let model = role.model;
        let parent_effort = role.effort;
        let permission_mode = role.permission_mode;

        let mut add_dirs: Vec<String> = Vec::new();
        for repo in &self.state.repos {
            if repo.local_path != working_dir
                && Path::new(&repo.local_path).exists()
                && !add_dirs.contains(&repo.local_path)
            {
                add_dirs.push(repo.local_path.clone());
            }
        }
        for issue in self
            .state
            .issues
            .iter()
            .filter(|i| &i.id == parent_id || i.parent_id() == Some(parent_id))
        {
            if let Some(wt) = self.resolve_issue_worktree_path(issue)
                && wt.exists()
            {
                let wt_str = wt.to_string_lossy().to_string();
                if wt_str != working_dir && !add_dirs.contains(&wt_str) {
                    add_dirs.push(wt_str);
                }
            }
        }

        let purpose = mode.harness_purpose();
        let skill = self.resolve_skill(&parent.repo_id, purpose);
        let custom_prompt = self.resolve_custom_prompt(&parent.repo_id, PromptRole::Parent)?;
        let parent_sys = append_custom_instructions(
            append_skill_instructions(
                parent_system_prompt(backend, &agent_language),
                skill.as_deref(),
                purpose,
                backend,
            ),
            custom_prompt.as_deref(),
        );

        let exe_path = resolve_current_exe_for_mcp();
        let mcp_config_json = build_parent_mcp_config_json(&exe_path, parent_id, &socket_path);

        let spec = AgentLaunchSpec {
            session_id: session_id.clone(),
            issue_id: parent_id.clone(),
            repo_id: parent.repo_id.clone(),
            role: SessionRole::ParentOrchestrator,
            repo_dir: working_dir.clone(),
            working_dir,
            prompt,
            append_system_prompt: Some(parent_sys),
            model: model.clone(),
            permission_mode,
            one_shot: true,
            json_schema: Some(PARENT_DECISION_SCHEMA.to_string()),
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
            effort: parent_effort.clone(),
            max_budget_usd: None,
            skill: skill.clone(),
        };

        if let EngineMode::Live {
            config, runners, ..
        } = &mut self.mode
        {
            runners.launch(backend, config, &spec)?;
        }

        if let Some(ctx) = self
            .state
            .parent_contexts
            .iter_mut()
            .find(|c| &c.issue_id == parent_id)
        {
            for msg in &mut ctx.messages {
                if msg.sender == ParentMessageSender::Operator {
                    msg.delivered = true;
                }
            }
        }

        let skill_suffix = skill
            .as_deref()
            .map(|s| format!(" [skill: {s}]"))
            .unwrap_or_default();
        let log_message = match mode {
            ParentWakeMode::Standard => format!("One-shot parent wake{skill_suffix}: {reason}"),
            ParentWakeMode::AutoPlan => {
                format!("One-shot parent planning wake{skill_suffix}: {reason}")
            }
            ParentWakeMode::ForcePlan => {
                format!("One-shot parent decompose wake{skill_suffix}: {reason}")
            }
            ParentWakeMode::RefineSpec => {
                format!("One-shot parent spec refinement wake{skill_suffix}: {reason}")
            }
        };

        self.state.sessions.push(AgentSession {
            id: session_id,
            issue_id: parent_id.clone(),
            repo_id: parent.repo_id,
            role: SessionRole::ParentOrchestrator,
            status: SessionStatus::Running,
            backend,
            model,
            effort: parent_effort,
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
                message: log_message,
            }],
            final_report: None,
            progress: SessionProgress::default(),
        });

        Ok(())
    }

    pub(super) fn build_parent_prompt(
        &self,
        parent_id: &IssueId,
        reason: &str,
        mode: ParentWakeMode,
    ) -> String {
        let parent = self.state.issue_by_id(parent_id);
        let ctx = self.state.parent_context(parent_id);
        let subs = self.state.sub_issues(parent_id, None);
        let has_mcp = match &self.mode {
            EngineMode::Live { config, .. } => {
                let harness = match parent {
                    Some(p) => config.harness_for_repo(&p.repo_id, mode.harness_purpose()),
                    None => config.harness_for(mode.harness_purpose()),
                };
                harness != AgentBackend::GrokBuild
            }
            EngineMode::Demo => true,
        };

        let mut out = String::new();
        if let Some(p) = parent {
            out.push_str(&format!(
                "Parent Issue: {} — {}\nDescription: {}\nWake Reason: {}\n\n",
                p.key, p.title, p.description, reason
            ));
        }
        if mode.uses_planner_model() && !self.state.repos.is_empty() {
            out.push_str("Configured Repositories:\n");
            for r in &self.state.repos {
                out.push_str(&format!(
                    "- repo_id={} name={} team={} path={}\n",
                    r.id.0, r.name, r.linear_team, r.local_path
                ));
            }
            out.push('\n');
        }
        if let Some(c) = ctx {
            out.push_str(&format!("Previous Summary: {}\n", c.summary));
            if !c.plan.is_empty() {
                out.push_str("Previous Plan:\n");
                for line in &c.plan {
                    out.push_str(&format!("  {line}\n"));
                }
            }
            let max_decisions = match &self.mode {
                EngineMode::Live { config, .. } => config.parent_max_decisions(),
                EngineMode::Demo => 20,
            };
            let recent_decisions = slice_recent_decisions(&c.decisions, max_decisions);
            if !recent_decisions.is_empty() {
                out.push_str("Recorded Decisions:\n");
                for d in recent_decisions {
                    out.push_str(&format!("  - {d}\n"));
                }
            }
            let delivered_history: Vec<&ParentMessage> =
                c.messages.iter().filter(|m| m.delivered).collect();
            if !delivered_history.is_empty() {
                out.push_str("Recent Conversation History:\n");
                let start = delivered_history.len().saturating_sub(10);
                for m in &delivered_history[start..] {
                    let who = match m.sender {
                        ParentMessageSender::Operator => "Operator",
                        ParentMessageSender::Parent => "Parent",
                    };
                    out.push_str(&format!("  - {who}: {}\n", m.content));
                }
            }
            let new_messages: Vec<&ParentMessage> = c
                .messages
                .iter()
                .filter(|m| m.sender == ParentMessageSender::Operator && !m.delivered)
                .collect();
            if !new_messages.is_empty() {
                out.push_str("New Operator Message(s) (respond directly in `reply`):\n");
                for m in new_messages {
                    out.push_str(&format!("  > {}\n", m.content));
                }
            }
            out.push('\n');
        }
        let repo_id = parent.map(|p| p.repo_id.0.as_str());
        if let Some(knowledge) = self.format_shared_knowledge_prompt_section(repo_id) {
            out.push_str(&knowledge);
            out.push_str("\n\n");
        }
        if let Some(p) = parent
            && let Some(skills_section) = self.format_repo_skills_prompt_section(&p.repo_id)
        {
            out.push_str(&skills_section);
            out.push_str("\n\n");
        }
        out.push_str("Sub-Issues:\n");
        if subs.is_empty()
            && let Some(p) = parent
        {
            match mode {
                ParentWakeMode::AutoPlan => {
                    out.push_str(&format!(
                        "(none) This parent has no sub-issues yet. Current status: {}.\n\
                         Spec Clarity Check & Planning Mode (Auto):\n\
                         1. First, evaluate whether the specification (title, description, recorded \
                            decisions, and conversation history) is clear and concrete enough to \
                            implement:\n\
                            - If the description is empty, extremely short, or key requirements, \
                              scope, preconditions, or acceptance criteria are ambiguous or missing, \
                              do NOT dispatch any worker yet (`dispatch_sub_keys: []`, do not call \
                              `kura_dispatch_worker`, and do not create `In Progress` sub-issues).\n\
                            - Inspect the codebase to gather concrete context, then enter Spec \
                              Refinement: raise an `attention_request` (`severity: \"decision\"`) \
                              with concise clarifying questions and concrete options (or reply in \
                              `reply` when answering an operator message).\n\
                            - Once requirements are settled, update the Linear issue description \
                              via `kura_linear_update_issue` (organizing overview, approach, \
                              acceptance criteria, and any planned sub-issue split).\n\
                            - After updating the description, before starting implementation, raise \
                              a final `attention_request` with `severity: \"approval\"` summarizing \
                              the finalized spec and asking the operator to approve starting \
                              implementation. Only dispatch workers after the operator approves.\n\
                         2. If the specification is already clear and actionable (or the operator \
                            has approved the finalized spec):\n\
                            - Inspect the codebase and this parent issue's scope.\n\
                            - If the task is small, cohesive, and fits cleanly in a single \
                              PR/worktree, implement it directly by dispatching the parent key {} \
                              in `dispatch_sub_keys`.\n\
                            - If the task is large, spans multiple repositories/components, or \
                              naturally breaks into independent or staged subtasks, decompose it \
                              into focused Linear Sub Issues and execute them right away.\n",
                        p.status.label(),
                        p.key,
                    ));
                }
                ParentWakeMode::ForcePlan => {
                    out.push_str(&format!(
                        "(none) Current status: {}.\n\
                         Planning Mode (Explicit Split Requested): The operator explicitly requested \
                         decomposing {} into Sub Issues and executing them. Inspect the codebase, \
                         break the work into focused, actionable Linear Sub Issues, and start the \
                         immediately runnable ones right away.\n",
                        p.status.label(),
                        p.key,
                    ));
                }
                ParentWakeMode::RefineSpec => {
                    out.push_str(&format!(
                        "(none) Current status: {}.\n\
                         Spec Refinement Mode (Explicit): The operator requested refining the \
                         specification for {} before starting implementation.\n\
                         - Do NOT launch or dispatch any implementation worker while refining \
                           (`dispatch_sub_keys: []`, do not call `kura_dispatch_worker`, and do not \
                           create `In Progress` or `dispatch_now: true` sub-issues until the \
                           operator explicitly approves starting implementation).\n\
                         - Inspect the codebase to understand existing architecture, constraints, \
                           and affected files.\n\
                         - Use `attention_request` (`severity: \"decision\"`) with concrete options \
                           (or `reply` when responding to an operator chat message) to clarify \
                           ambiguous requirements, scope, preconditions, and acceptance criteria.\n\
                         - Once the specification is agreed upon, update the Linear issue \
                           description using `kura_linear_update_issue` (including overview, \
                           approach, acceptance criteria, and any Sub Issue breakdown).\n\
                         - After updating the description, raise a final `attention_request` with \
                           `severity: \"approval\"` asking the operator to confirm the finalized \
                           spec. Provide options to both (1) approve and start implementation now, \
                           and (2) finalize the spec only without starting implementation yet.\n\
                         - If the operator approves starting implementation, start the worker via \
                           `kura_dispatch_worker` or `dispatch_sub_keys` (for direct implementation) \
                           or create and dispatch Sub Issues (`kura_linear_create_sub_issue` with \
                           `state_name: \"In Progress\"` + `kura_dispatch_worker`, or \
                           `sub_issues_to_create` with `dispatch_now: true`).\n\
                         - If the operator chooses to finalize the spec only without starting \
                           implementation, record the decision, leave `dispatch_sub_keys: []` and \
                           `attention_request: null`, and go to sleep without starting any worker.\n",
                        p.status.label(),
                        p.key,
                    ));
                }
                ParentWakeMode::Standard => {
                    out.push_str(&format!(
                        "(none) This parent has no sub-issues. Implement it directly: dispatch the parent \
                         key {} itself in `dispatch_sub_keys`. Set `all_done` only after its worker has \
                         finished (status In Review or Done). Current status: {}\n",
                        p.key,
                        p.status.label()
                    ));
                }
            }
        } else if mode == ParentWakeMode::ForcePlan
            && let Some(p) = parent
        {
            out.push_str(&format!(
                "Planning Mode (Explicit Split Requested): The operator requested decomposing {} \
                 into Sub Issues and executing them. Review the existing sub-issues below to avoid \
                 duplicates, create any needed additional Sub Issues, and start immediately runnable \
                 ones.\n",
                p.key,
            ));
        } else if mode == ParentWakeMode::RefineSpec
            && let Some(p) = parent
        {
            out.push_str(&format!(
                "Spec Refinement Mode (Explicit): The operator requested refining the \
                 specification for {} (current status: {}) before starting implementation. Do NOT \
                 dispatch workers until the operator approves starting implementation. Inspect the \
                 codebase and existing sub-issues, clarify requirements via `attention_request` or \
                 `reply`, update Linear descriptions via `kura_linear_update_issue`, and ask for \
                 final `severity: \"approval\"` (with options to either start implementation or \
                 finalize the spec only).\n",
                p.key,
                p.status.label(),
            ));
        }
        for s in subs {
            let repo = self
                .state
                .repo_by_id(&s.repo_id)
                .map(|r| r.name.as_str())
                .unwrap_or("?");
            let status_label =
                if s.status == IssueStatus::InProgress && !self.has_active_worker(&s.id) {
                    "InProgress (no worker)"
                } else {
                    s.status.label()
                };
            out.push_str(&format!(
                "- {} [{}] ({}) : {}\n",
                s.key, status_label, repo, s.title
            ));
        }
        if mode.uses_planner_model() {
            if has_mcp {
                out.push_str(
                    "\nHow to create & run Sub Issues:\n\
                     - Use `kura_linear_create_sub_issue` (with concrete title, markdown description \
                       covering target files/scope and acceptance criteria, and `repo_id` when \
                       routing across repos). For subtasks that can run immediately in parallel, pass \
                       `state_name: \"In Progress\"` and either call `kura_dispatch_worker` or list \
                       their keys in `dispatch_sub_keys`. For subtasks that depend on earlier ones, \
                       pass `state_name: \"Todo\"` and record the dependency order in `plan` and \
                       `decisions_to_record` so you can dispatch them with `kura_dispatch_worker` once \
                       their prerequisites finish.\n\
                     - Alternatively, you may return new subtasks in `sub_issues_to_create` \
                       (`dispatch_now: true` to create as In Progress and launch immediately; \
                       `dispatch_now: false` to create as Todo). Never duplicate sub-issues already \
                       created via MCP.\n",
                );
            } else {
                out.push_str(
                    "\nHow to create & run Sub Issues:\n\
                     - Return the subtasks in `sub_issues_to_create` (concrete `title`, detailed \
                       markdown `description` with target files/acceptance criteria, optional \
                       `repo_id`/`priority`/`labels`, and `dispatch_now: true` for subtasks ready to \
                       run immediately or `dispatch_now: false` for subtasks waiting on earlier ones). \
                       Record the dependency order in `plan` and `decisions_to_record`.\n",
                );
            }
        }
        out.push_str(
            "\nReturn JSON matching the schema: update summary/plan, record any durable \
             instructions in `decisions_to_record`, list any dispatchable (InProgress without an \
             active worker) sub-issue keys to dispatch now in `dispatch_sub_keys` (Backlog and \
             Todo sub-issues do not run via `dispatch_sub_keys` until moved to In Progress in \
             Linear; when a planned dependent sub-issue in Ready/Todo becomes unblocked, start it \
             with `kura_dispatch_worker`), set `all_done` if all sub-issues are completed, write a \
             direct concise response in `reply` whenever there is a New Operator Message (or null \
             otherwise), and set `attention_request` only if a human decision is needed.",
        );
        out
    }

    pub(super) fn maybe_complete_parent(&mut self, parent_id: &IssueId) {
        let subs: Vec<IssueStatus> = self
            .state
            .issues
            .iter()
            .filter(|i| i.parent_id() == Some(parent_id))
            .map(|i| i.status)
            .collect();
        if !subs.is_empty()
            && subs
                .iter()
                .all(|s| matches!(s, IssueStatus::Done | IssueStatus::Archived))
        {
            if let Some(parent) = self.state.issues.iter_mut().find(|i| &i.id == parent_id) {
                parent.status = IssueStatus::Done;
            }
            if let Some(ctx) = self
                .state
                .parent_contexts
                .iter_mut()
                .find(|c| &c.issue_id == parent_id)
            {
                ctx.state = ParentState::Completed;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_live_parent_finished(
        &mut self,
        session_id: &SessionId,
        parent_id: &IssueId,
        repo_id: &RepoId,
        success: bool,
        final_text: &str,
        structured_output: Option<serde_json::Value>,
        error: Option<String>,
    ) {
        let now = Utc::now();
        let parent_key = self
            .state
            .issue_by_id(parent_id)
            .map(|i| i.key.clone())
            .unwrap_or_default();

        if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == session_id) {
            sess.status = if success {
                SessionStatus::Completed
            } else {
                SessionStatus::Failed
            };
            sess.progress_pct = if success { 100 } else { sess.progress_pct };
            sess.updated_at = now;
        }

        let parent_already_closed = self
            .state
            .issue_by_id(parent_id)
            .is_some_and(|p| matches!(p.status, IssueStatus::Done | IssueStatus::Archived));

        if !success {
            if parent_already_closed {
                if let Some(ctx) = self
                    .state
                    .parent_contexts
                    .iter_mut()
                    .find(|c| &c.issue_id == parent_id)
                {
                    ctx.state = ParentState::Completed;
                }
                return;
            }
            if let Some(ctx) = self
                .state
                .parent_contexts
                .iter_mut()
                .find(|c| &c.issue_id == parent_id)
            {
                ctx.state = ParentState::WaitingHuman;
            }
            let msg = error.unwrap_or_else(|| "Parent orchestrator failed".into());
            self.raise_attention(
                parent_id,
                session_id,
                repo_id,
                SessionRole::ParentOrchestrator,
                AttentionPayload {
                    severity: "blocker".into(),
                    title: format!("Parent {parent_key} wake failed"),
                    question: "How should kura proceed after the parent orchestrator error?".into(),
                    context: msg,
                    options: vec!["Retry parent wake".into(), "Pause parent issue".into()],
                },
            );
            return;
        }

        let awaiting_reply = self
            .state
            .parent_context(parent_id)
            .and_then(|c| c.messages.iter().rev().find(|m| m.delivered))
            .is_some_and(|m| m.sender == ParentMessageSender::Operator);

        let decision: Option<ParentDecisionOutput> = structured_output
            .and_then(|v| serde_json::from_value(v).ok())
            .or_else(|| serde_json::from_str(final_text.trim()).ok());

        let Some(mut dec) = decision else {
            let trimmed_text = final_text.trim();
            if let Some(ctx) = self
                .state
                .parent_contexts
                .iter_mut()
                .find(|c| &c.issue_id == parent_id)
            {
                ctx.state = if parent_already_closed {
                    ParentState::Completed
                } else {
                    ParentState::Sleeping
                };
                if !trimmed_text.is_empty() {
                    ctx.summary = trimmed_text.to_string();
                    if awaiting_reply {
                        insert_parent_reply(&mut ctx.messages, trimmed_text.to_string(), now);
                    }
                }
            }
            if awaiting_reply && !trimmed_text.is_empty() {
                self.push_event(
                    Some(repo_id.clone()),
                    Some(parent_key.clone()),
                    format!(
                        "Parent {parent_key} replied: {}",
                        truncate_preview(trimmed_text, 80)
                    ),
                );
            } else {
                self.push_event(
                    Some(repo_id.clone()),
                    Some(parent_key.clone()),
                    "Parent finished wake and returned to sleep (0 tok/s)".into(),
                );
            }
            if !parent_already_closed {
                self.wake_if_queued_operator_messages(parent_id);
            }
            return;
        };

        // A parent without sub-issues is implemented by its own worker; "all sub-issues done"
        // is vacuously true for it, so require the worker to have finished first.
        if dec.all_done
            && !self.state.has_sub_issues(parent_id)
            && !self.state.issue_by_id(parent_id).is_some_and(|p| {
                matches!(
                    p.status,
                    IssueStatus::InReview | IssueStatus::Done | IssueStatus::Archived
                )
            })
        {
            dec.all_done = false;
        }

        let reply_text = dec
            .reply
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                if awaiting_reply && !dec.summary.trim().is_empty() {
                    Some(dec.summary.trim().to_string())
                } else {
                    None
                }
            });

        if let Some(ctx) = self
            .state
            .parent_contexts
            .iter_mut()
            .find(|c| &c.issue_id == parent_id)
        {
            ctx.summary = dec.summary;
            ctx.plan = dec.plan;
            for d in dec.decisions_to_record {
                if !ctx.decisions.contains(&d) {
                    ctx.decisions.push(d);
                }
            }
            if let Some(ref reply) = reply_text {
                insert_parent_reply(&mut ctx.messages, reply.clone(), now);
            }
            ctx.state = if dec.all_done || parent_already_closed {
                ParentState::Completed
            } else if dec.attention_request.is_some() {
                ParentState::WaitingHuman
            } else {
                ParentState::Sleeping
            };
        }

        if let Some(ref reply) = reply_text {
            if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == session_id) {
                sess.logs.push(LogEntry {
                    timestamp: now,
                    level: LogLevel::Decision,
                    message: format!("Reply: {}", truncate_preview(reply, 120)),
                });
            }
            self.push_event(
                Some(repo_id.clone()),
                Some(parent_key.clone()),
                format!(
                    "Parent {parent_key} replied: {}",
                    truncate_preview(reply, 80)
                ),
            );
        }

        if parent_already_closed {
            self.push_event(
                Some(repo_id.clone()),
                Some(parent_key),
                "Parent finished wake (issue already closed)".into(),
            );
            return;
        }

        if dec.all_done {
            if self.state.has_sub_issues(parent_id) {
                self.maybe_complete_parent(parent_id);
            }
            if let Some(parent) = self.state.issues.iter_mut().find(|i| &i.id == parent_id)
                && !matches!(parent.status, IssueStatus::Done | IssueStatus::Archived)
            {
                parent.status = IssueStatus::InReview;
            }
        }

        if let Some(att) = dec.attention_request {
            self.raise_attention(
                parent_id,
                session_id,
                repo_id,
                SessionRole::ParentOrchestrator,
                att,
            );
        }

        // Create any sub-issues requested in structured output (used by non-MCP harnesses like
        // Grok Build, or when a parent prefers returning sub_issues_to_create in JSON).
        let mut dispatched_any = false;
        if !dec.sub_issues_to_create.is_empty()
            && let Some(parent_snapshot) = self.state.issue_by_id(parent_id).cloned()
        {
            for draft in dec.sub_issues_to_create {
                if self.create_and_maybe_dispatch_sub_issue(&parent_snapshot, draft) {
                    dispatched_any = true;
                }
            }
        }

        // Dispatch requested sub-issues; over max_concurrent_workers they wait in the worker queue
        let has_sub_issues = self.state.has_sub_issues(parent_id);

        for raw_sub_key in dec.dispatch_sub_keys {
            let sub_key = raw_sub_key.trim().to_string();
            if sub_key.is_empty() {
                continue;
            }
            let matched = self
                .state
                .issues
                .iter()
                .find(|i| {
                    let in_scope =
                        i.parent_id() == Some(parent_id) || (!has_sub_issues && &i.id == parent_id);
                    in_scope && i.key.eq_ignore_ascii_case(&sub_key)
                })
                .map(|i| (i.id.clone(), i.repo_id.clone(), i.status));

            let Some((sid, sub_repo_id, sub_status)) = matched else {
                self.push_event(
                    Some(repo_id.clone()),
                    Some(sub_key),
                    format!("Parent requested unknown sub-issue key under {parent_key}"),
                );
                continue;
            };

            // Only issues moved to In Progress (in Linear or by kura) run; Backlog / Todo wait.
            // A childless parent itself may be dispatched directly once approved after spec
            // refinement (matching `kura_dispatch_worker`), which transitions it to InProgress.
            let is_direct_parent = !has_sub_issues && &sid == parent_id;
            if matches!(sub_status, IssueStatus::Backlog | IssueStatus::Ready) && !is_direct_parent
            {
                self.push_event(
                    Some(sub_repo_id),
                    Some(sub_key),
                    format!(
                        "Skipped dispatch: status is {} (move it to In Progress in Linear to run)",
                        sub_status.label()
                    ),
                );
                continue;
            }
            let dispatchable = (sub_status == IssueStatus::InProgress
                || (is_direct_parent
                    && matches!(sub_status, IssueStatus::Backlog | IssueStatus::Ready)))
                && !self.has_active_worker(&sid);

            if !dispatchable {
                self.push_event(
                    Some(sub_repo_id),
                    Some(sub_key),
                    format!(
                        "Skipped dispatch: status is {} (already active or completed)",
                        sub_status.label()
                    ),
                );
                continue;
            }

            if self.must_queue_worker() {
                if let Err(e) = self.enqueue_worker(&sid, None) {
                    self.push_event(
                        Some(sub_repo_id),
                        Some(sub_key),
                        format!("Failed to queue worker: {e:#}"),
                    );
                } else {
                    dispatched_any = true;
                }
                continue;
            }

            if let Err(e) = self.launch_live_worker_session(&sid, None) {
                self.record_worker_launch_failure(&sid, &sub_repo_id, &sub_key, format!("{e:#}"));
            } else {
                dispatched_any = true;
            }
        }

        if dispatched_any
            && !dec.all_done
            && let Some(parent) = self.state.issues.iter_mut().find(|i| &i.id == parent_id)
            && matches!(parent.status, IssueStatus::Ready | IssueStatus::Backlog)
        {
            parent.status = IssueStatus::InProgress;
        }

        self.push_event(
            Some(repo_id.clone()),
            Some(parent_key),
            "Parent finished decision & returned to sleep (0 tok/s)".into(),
        );

        self.wake_if_queued_operator_messages(parent_id);
    }

    pub(super) fn create_and_maybe_dispatch_sub_issue(
        &mut self,
        parent: &Issue,
        draft: SubIssueDraft,
    ) -> bool {
        let title = draft.title.trim().to_string();
        if title.is_empty() {
            return false;
        }
        let (client, repos) = match self.linear_client_and_workspace_repos(&parent.repo_id) {
            Ok(pair) => pair,
            Err(e) => {
                self.push_event(
                    Some(parent.repo_id.clone()),
                    Some(parent.key.clone()),
                    format!("Failed to create sub-issue \"{title}\": {e:#}"),
                );
                return false;
            }
        };

        let mut labels = draft.labels;
        if let Some(repo_id) = draft
            .repo_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && let Some(repo) = repos.iter().find(|r| r.id == repo_id)
            && let Some(label) = &repo.linear_label
            && !labels.iter().any(|l| l.eq_ignore_ascii_case(label))
        {
            labels.push(label.clone());
        }

        let input = CreateSubIssueInput {
            title: title.clone(),
            description: (!draft.description.trim().is_empty()).then_some(draft.description),
            priority: draft.priority,
            state_name: Some(if draft.dispatch_now {
                "In Progress".into()
            } else {
                "Todo".into()
            }),
            labels,
        };

        let created = match client.create_sub_issue(&parent.id.0, &parent.repo_id, &input, &repos) {
            Ok(issue) => issue,
            Err(e) => {
                self.push_event(
                    Some(parent.repo_id.clone()),
                    Some(parent.key.clone()),
                    format!("Failed to create Linear sub-issue \"{title}\": {e:#}"),
                );
                return false;
            }
        };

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

        if !draft.dispatch_now {
            return false;
        }

        if self.must_queue_worker() {
            if let Err(e) = self.enqueue_worker(&created.id, None) {
                self.push_event(
                    Some(created.repo_id.clone()),
                    Some(created.key.clone()),
                    format!("Failed to queue worker: {e:#}"),
                );
                return false;
            }
            if let Some(p) = self.state.issues.iter_mut().find(|i| i.id == parent.id)
                && matches!(p.status, IssueStatus::Ready | IssueStatus::Backlog)
            {
                p.status = IssueStatus::InProgress;
            }
            return true;
        }

        if let Err(e) = self.launch_live_worker_session(&created.id, None) {
            self.record_worker_launch_failure(
                &created.id,
                &created.repo_id,
                &created.key,
                format!("{e:#}"),
            );
            return false;
        }
        if let Some(p) = self.state.issues.iter_mut().find(|i| i.id == parent.id)
            && matches!(p.status, IssueStatus::Ready | IssueStatus::Backlog)
        {
            p.status = IssueStatus::InProgress;
        }
        true
    }

    pub(super) fn wake_if_queued_operator_messages(&mut self, parent_id: &IssueId) {
        let before = self.parents_to_rewake.len();
        self.parents_to_rewake.retain(|id| id != parent_id);
        if self.parents_to_rewake.len() != before {
            let _ = self.wake_parent(
                parent_id,
                "Sub-issue moved to In Progress while the parent was awake".into(),
            );
            return;
        }
        let queued_preview = self
            .state
            .parent_context(parent_id)
            .and_then(|c| {
                c.messages
                    .iter()
                    .find(|m| m.sender == ParentMessageSender::Operator && !m.delivered)
            })
            .map(|m| truncate_preview(&m.content, 80));

        if let Some(preview) = queued_preview {
            let mode = self.followup_parent_wake_mode(parent_id);
            let _ = self.wake_parent_with_mode(
                parent_id,
                format!("Queued operator message: {preview}"),
                mode,
            );
        }
    }
}
