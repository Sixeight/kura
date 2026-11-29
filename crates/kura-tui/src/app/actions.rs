use super::*;

impl App {
    pub(super) fn issue_label(issue: &kura_core::Issue) -> String {
        crate::ui::format_issue_with_title(&issue.key, Some(&issue.title), 28)
    }

    pub(super) fn issue_label_by_id(&self, id: &IssueId) -> String {
        self.state()
            .issue_by_id(id)
            .map(Self::issue_label)
            .unwrap_or_else(|| id.0.clone())
    }

    /// Compute the exact set of actions currently available for the active view & selection.
    pub fn available_actions(&self) -> AvailableActions {
        let state = self.state();
        let mut actions = AvailableActions::default();

        if self.view == ViewMode::Inbox {
            match self.selected_inbox_item() {
                Some(InboxItem::Attention(att_id)) => {
                    actions.resolve_attention = true;
                    actions.message_parent = self.selected_parent_id().is_some();
                    actions.decompose_parent = self.selected_parent_id().is_some();
                    let att_issue = state
                        .attentions
                        .iter()
                        .find(|a| a.id == att_id)
                        .and_then(|a| state.issue_by_id(&a.issue_id));
                    actions.change_linear_status = att_issue.is_some();
                    actions.has_linear_url =
                        att_issue.is_some_and(|i| !i.linear_url.trim().is_empty());
                }
                Some(InboxItem::Review(issue_id)) => {
                    if let Some(issue) = state.issue_by_id(&issue_id) {
                        let worker_sess = state.latest_worker_session_for_issue(&issue_id);
                        let has_worktree_or_branch = issue.branch_name.is_some()
                            || issue.pr_url.is_some()
                            || worker_sess.and_then(|s| s.worktree_path.as_ref()).is_some();
                        let has_conflicts = !self.conflicts_for_issue(&issue_id).is_empty();
                        let has_pending_attention =
                            state.pending_attention_for_issue(&issue_id).is_some();

                        actions.resolve_attention = has_pending_attention;
                        actions.open_review_menu = !has_pending_attention;
                        actions.has_pr = issue.pr_url.is_some();
                        actions.has_linear_url = !issue.linear_url.trim().is_empty();
                        actions.change_linear_status = true;
                        actions.message_parent = self.selected_parent_id().is_some();
                        actions.decompose_parent = self.selected_parent_id().is_some();
                        actions.attach_worker = worker_sess.is_some_and(|s| {
                            self.backend.is_demo()
                                || (s.external_session_id.is_some()
                                    && s.worktree_path
                                        .as_deref()
                                        .is_some_and(|p| Path::new(p).exists()))
                        });
                        actions.view_diff =
                            has_worktree_or_branch || issue.review_summary.is_some();
                        actions.open_viewer = issue.pr_url.is_some()
                            || if self.backend.is_demo() {
                                has_worktree_or_branch
                            } else {
                                worker_sess
                                    .and_then(|s| s.worktree_path.as_deref())
                                    .is_some_and(|p| Path::new(p).exists())
                            };
                        let has_no_changes = issue.has_no_changes_for_pr();
                        actions.create_pr = !has_conflicts
                            && !has_no_changes
                            && issue.pr_url.is_none()
                            && has_worktree_or_branch
                            && self.is_github_pr_available_for_issue(issue);
                        actions.run_review = !has_conflicts
                            && !has_no_changes
                            && issue.status == IssueStatus::InReview
                            && !state.has_running_review(&issue_id)
                            && (self.backend.is_demo() || has_worktree_or_branch);
                        actions.request_changes = true;
                        actions.resolve_conflicts = has_conflicts;
                        actions.approve = !has_conflicts;
                        actions.toggle_mute_review = true;
                        actions.review_muted = issue.review_muted;
                    }
                }
                None => {}
            }
            return actions;
        }

        if self.view == ViewMode::Timeline
            && let Some(sess) = self.selected_timeline_session()
            && sess.is_external()
        {
            let has_pane = self
                .state()
                .external_meta(&sess.id)
                .is_some_and(|m| m.rex_block_id.is_some() || m.tmux_pane.is_some());
            let can_resume = sess.external_session_id.is_some()
                && sess
                    .worktree_path
                    .as_deref()
                    .is_some_and(|p| Path::new(p).exists());
            actions.attach_worker = self.backend.is_demo() || has_pane || can_resume;
            if sess.issue_id.0.is_empty() || state.issue_by_id(&sess.issue_id).is_none() {
                return actions;
            }
        }

        let Some(issue_id) = self.selected_issue_id() else {
            return actions;
        };
        let Some(issue) = state.issue_by_id(&issue_id) else {
            return actions;
        };

        let is_container = state.has_sub_issues(&issue.id);
        let is_leaf = !is_container;
        let is_terminal = matches!(issue.status, IssueStatus::Done | IssueStatus::Archived);
        let is_running = issue.status == IssueStatus::InProgress;
        let worker_sess = state.latest_worker_session_for_issue(&issue_id);
        let has_worktree_or_branch = issue.branch_name.is_some()
            || issue.pr_url.is_some()
            || worker_sess.and_then(|s| s.worktree_path.as_ref()).is_some();
        let has_conflicts = !self.conflicts_for_issue(&issue_id).is_empty();

        actions.has_pr = issue.pr_url.is_some();
        actions.has_linear_url = !issue.linear_url.trim().is_empty();
        actions.move_to_todo = issue.status == IssueStatus::Backlog;
        actions.change_linear_status = true;
        actions.resolve_attention = state.pending_attention_for_issue(&issue_id).is_some();
        actions.open_review_menu = matches!(self.view, ViewMode::Tree | ViewMode::Board)
            && !actions.resolve_attention
            && is_leaf
            && issue.status == IssueStatus::InReview;
        actions.fold_parent = self.view == ViewMode::Tree && is_container && !self.is_searching();

        if let Some(parent_id) = self.selected_parent_id() {
            actions.message_parent = true;
            actions.decompose_parent = !matches!(self.view, ViewMode::Usage | ViewMode::Settings);
            let parent_status = state.issue_by_id(&parent_id).map(|i| i.status);
            let parent_state = state.parent_context(&parent_id).map(|c| c.state);
            let can_start_parent = matches!(
                parent_status,
                Some(IssueStatus::Ready | IssueStatus::Backlog)
            ) || matches!(parent_state, Some(ParentState::Idle) | None);
            let has_active_or_queued_worker = state.sessions.iter().any(|s| {
                s.issue_id == issue_id
                    && s.role == SessionRole::SubWorker
                    && matches!(
                        s.status,
                        SessionStatus::Queued
                            | SessionStatus::Running
                            | SessionStatus::WaitingHuman
                            | SessionStatus::Paused
                    )
            });
            let can_start_sub = !issue.is_parent()
                && !issue.is_archived()
                && !has_active_or_queued_worker
                && matches!(
                    issue.status,
                    IssueStatus::Ready | IssueStatus::Backlog | IssueStatus::InProgress
                );
            actions.start_parent = if issue.is_parent() {
                can_start_parent
            } else {
                can_start_sub
            };
            actions.refine_parent = issue.is_parent()
                && matches!(issue.status, IssueStatus::Backlog | IssueStatus::Ready)
                && !has_active_or_queued_worker
                && !matches!(parent_state, Some(ParentState::Awake));
            actions.wake_parent = !can_start_parent
                && matches!(
                    parent_state,
                    Some(ParentState::Sleeping | ParentState::WaitingHuman)
                );
        }

        let active_sess = worker_sess.or_else(|| state.latest_session_for_issue(&issue_id));
        let t = self.t();
        actions.toggle_pause_label = match active_sess.map(|s| s.status) {
            Some(SessionStatus::Running) => Some(t.action_pause()),
            Some(SessionStatus::Paused) => Some(t.action_resume()),
            _ => None,
        };

        actions.scroll_diff = self.view == ViewMode::Tree && self.detail_tab == DetailTab::Logs;

        if is_leaf {
            actions.attach_worker = worker_sess.is_some_and(|s| {
                self.backend.is_demo()
                    || (s.external_session_id.is_some()
                        && s.worktree_path
                            .as_deref()
                            .is_some_and(|p| Path::new(p).exists()))
            });

            actions.view_diff = self.view == ViewMode::Tree
                && self.detail_tab != DetailTab::Diff
                && (has_worktree_or_branch || issue.review_summary.is_some());

            if self.view == ViewMode::Tree
                && self.detail_tab == DetailTab::Diff
                && self.cached_diff.as_ref().is_some_and(|d| {
                    d.issue_id == issue_id
                        && (!d.unified_diff.is_empty()
                            || !d.files.is_empty()
                            || !d.commits.is_empty())
                })
            {
                actions.scroll_diff = true;
            }

            actions.open_viewer = issue.pr_url.is_some()
                || if self.backend.is_demo() {
                    has_worktree_or_branch
                } else {
                    worker_sess
                        .and_then(|s| s.worktree_path.as_deref())
                        .is_some_and(|p| Path::new(p).exists())
                };

            if !is_terminal && !is_running {
                let has_no_changes = issue.has_no_changes_for_pr();
                actions.create_pr = !has_conflicts
                    && !has_no_changes
                    && issue.pr_url.is_none()
                    && has_worktree_or_branch
                    && self.is_github_pr_available_for_issue(issue);

                actions.run_review = !has_conflicts
                    && !has_no_changes
                    && issue.status == IssueStatus::InReview
                    && !state.has_running_review(&issue_id)
                    && (self.backend.is_demo() || has_worktree_or_branch);

                actions.request_changes = issue.status == IssueStatus::InReview
                    || issue.status == IssueStatus::Failed
                    || has_worktree_or_branch
                    || worker_sess.is_some();

                actions.resolve_conflicts = has_conflicts;

                actions.approve = !has_conflicts
                    && (issue.status == IssueStatus::InReview || has_worktree_or_branch);
            }

            actions.toggle_mute_review = (issue.status == IssueStatus::InReview
                && !state.is_awaiting_team_review(issue))
                || issue.review_muted;
            actions.review_muted = issue.review_muted;
        }

        actions
    }

    pub fn move_selected_issue_to_todo(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id) else {
            return;
        };
        if issue.status != IssueStatus::Backlog {
            self.set_toast(t.toast_only_backlog_to_todo());
            return;
        }
        let label = Self::issue_label(issue);
        match self.dispatch_command(Command::MoveIssueToTodo { issue_id }) {
            Ok(()) => self.set_toast(t.toast_moved_to_todo(&label)),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn open_linear_status_modal(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            self.set_toast(t.toast_select_issue_for_linear_status());
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            self.set_toast(t.toast_select_issue_for_linear_status());
            return;
        };
        let current_state_name = issue
            .linear_fields
            .as_ref()
            .map(|f| f.state_name.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                kura_core::linear_status::default_state_name_for_status(issue.status)
            })
            .to_string();

        let modal = LinearStatusModal {
            issue_id: issue.id.clone(),
            issue_key: issue.key,
            issue_title: issue.title,
            current_state_id: None,
            current_state_name,
            states: Vec::new(),
            selected: 0,
            scroll: Cell::new(0),
            loading: true,
            error: None,
        };
        self.modal = Some(ActiveModal::LinearStatus(modal));
        self.request_linear_states_for_modal(issue.id);
    }

    pub fn reload_linear_status_modal(&mut self) {
        let issue_id = match self.modal.as_mut() {
            Some(ActiveModal::LinearStatus(modal)) => {
                modal.loading = true;
                modal.error = None;
                modal.issue_id.clone()
            }
            _ => return,
        };
        self.request_linear_states_for_modal(issue_id);
    }

    fn request_linear_states_for_modal(&mut self, issue_id: IssueId) {
        if let Some(worker) = self.linear_states_worker.as_mut() {
            worker.next_generation = worker.next_generation.wrapping_add(1);
            let generation = worker.next_generation;
            worker.in_flight = Some((issue_id.clone(), generation));
            if worker
                .req_tx
                .send(LinearStatesFetchJob {
                    issue_id,
                    generation,
                })
                .is_err()
            {
                worker.in_flight = None;
                if let Some(ActiveModal::LinearStatus(modal)) = self.modal.as_mut() {
                    modal.loading = false;
                    modal.error = Some("Linear states worker is unavailable".into());
                }
            }
            return;
        }

        let res = self.backend.fetch_linear_states(&issue_id);
        if let Some(ActiveModal::LinearStatus(modal)) = self.modal.as_mut() {
            modal.loading = false;
            match res {
                Ok(loaded) => {
                    modal.current_state_id = loaded.current_state_id;
                    modal.current_state_name = loaded.current_state_name;
                    modal.states = loaded.states;
                    modal.error = None;
                    modal.select_current();
                    modal.scroll.set(0);
                }
                Err(err) => {
                    modal.error = Some(format!("{err:#}"));
                }
            }
        }
    }

    pub(super) fn apply_linear_status_selection(&mut self, idx: usize) {
        let chosen = match &self.modal {
            Some(ActiveModal::LinearStatus(modal)) if !modal.loading => {
                modal.states.get(idx).cloned().map(|state| {
                    (
                        modal.issue_id.clone(),
                        crate::ui::format_issue_with_title(
                            &modal.issue_key,
                            Some(&modal.issue_title),
                            28,
                        ),
                        modal.is_current_state(&state),
                        state,
                    )
                })
            }
            _ => None,
        };
        let Some((issue_id, issue_label, is_current, state)) = chosen else {
            return;
        };
        self.modal = None;
        let t = self.t();
        if is_current {
            self.set_toast(t.toast_linear_status_unchanged(&issue_label, &state.name));
            return;
        }
        let state_name = state.name.clone();
        match self.dispatch_command(Command::SetLinearStatus {
            issue_id,
            state_name: state.name,
            state_id: Some(state.id),
            state_type: Some(state.state_type),
        }) {
            Ok(()) => self.set_toast(t.toast_linear_status_changed(&issue_label, &state_name)),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn sync_linear(&mut self) {
        let t = self.t();
        match self.backend.dispatch(Command::SyncLinear) {
            Ok(()) => {
                if self.backend.is_demo() {
                    self.set_toast(t.toast_demo_linear_sync_skipped());
                } else {
                    self.set_toast(t.toast_syncing_linear());
                }
            }
            Err(e) => self.set_toast(format!("{e}")),
        }
    }

    pub fn start_selected_parent(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            self.set_toast(t.toast_select_issue_to_start());
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            self.set_toast(t.toast_select_issue_to_start());
            return;
        };

        if !issue.is_parent() {
            let label = Self::issue_label(&issue);
            if issue.is_archived() {
                self.set_toast(format!("{label} is archived"));
                return;
            }
            let has_active_or_queued_worker = self.state().sessions.iter().any(|s| {
                s.issue_id == issue_id
                    && s.role == SessionRole::SubWorker
                    && matches!(
                        s.status,
                        SessionStatus::Queued
                            | SessionStatus::Running
                            | SessionStatus::WaitingHuman
                            | SessionStatus::Paused
                    )
            });
            if has_active_or_queued_worker {
                self.set_toast(format!("{label} already has an active or queued worker"));
                return;
            }
            if !matches!(
                issue.status,
                IssueStatus::Ready | IssueStatus::Backlog | IssueStatus::InProgress
            ) {
                self.set_toast(format!(
                    "{label} is {} and cannot be started",
                    issue.status.label()
                ));
                return;
            }
            let parent_awake = issue.parent_id().is_some_and(|pid| {
                self.state()
                    .parent_context(pid)
                    .is_some_and(|c| c.state == ParentState::Awake)
            });
            let is_demo = self.backend.is_demo();
            match self.dispatch_command(Command::StartSubIssue { issue_id }) {
                Ok(()) => {
                    if parent_awake && !is_demo {
                        self.set_toast(format!(
                            "Started {label} — queued parent wake (currently awake)"
                        ));
                    } else {
                        self.set_toast(format!(
                            "Started {label} — waking Parent Orchestrator (one-shot)"
                        ));
                    }
                }
                Err(e) => self.set_toast(format!("Error: {e}")),
            }
            return;
        }

        let parent_id = issue_id;
        let status = Some(issue.status);
        let parent_state = self.state().parent_context(&parent_id).map(|c| c.state);
        let can_start = matches!(status, Some(IssueStatus::Ready | IssueStatus::Backlog))
            || matches!(parent_state, Some(kura_core::ParentState::Idle) | None);
        if !can_start {
            self.set_toast(t.toast_parent_already_started());
            return;
        }
        match self.dispatch_command(Command::StartParentIssue {
            issue_id: parent_id,
        }) {
            Ok(()) => self.set_toast(t.toast_parent_started()),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn run_review_for_selection(&mut self) {
        let Some(issue_id) = self.selected_issue_id() else {
            self.set_toast("Select an In Review issue to run AI review");
            return;
        };
        self.run_review_for_issue(issue_id);
    }

    pub fn run_review_for_issue(&mut self, issue_id: IssueId) {
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            self.set_toast("Select an In Review issue to run AI review");
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast("AI review applies to individual Sub Issues");
            return;
        }
        let label = Self::issue_label(&issue);
        if issue.status != IssueStatus::InReview {
            self.set_toast(format!("{label} must be In Review to run AI review"));
            return;
        }
        if self.state().has_running_review(&issue.id) {
            self.set_toast(format!("Review agent is already running for {label}"));
            return;
        }
        let (_, conflict_files) = self.refresh_conflict_cache_for_issue(&issue_id);
        if !conflict_files.is_empty() {
            let preview = self.format_conflict_preview(&conflict_files);
            let msg = self.t().toast_cannot_run_review_conflict(&label, &preview);
            self.set_toast(msg);
            return;
        }
        match self.dispatch_command(Command::RunReview { issue_id }) {
            Ok(()) => self.set_toast(format!("Started AI review agent for {label}")),
            Err(e) => self.set_toast(format!("Review error: {e}")),
        }
    }

    pub fn wake_selected_parent(&mut self) {
        let t = self.t();
        let Some(parent_id) = self.selected_parent_id() else {
            return;
        };
        let res = self.dispatch_command(Command::WakeParent {
            issue_id: parent_id,
            reason: "Manual wake requested by operator".into(),
        });
        match res {
            Ok(()) => self.set_toast(t.toast_parent_woken()),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn decompose_selected_parent(&mut self) {
        let Some(parent_id) = self.selected_parent_id() else {
            return;
        };
        let label = self.issue_label_by_id(&parent_id);
        match self.dispatch_command(Command::DecomposeParentIssue {
            issue_id: parent_id,
        }) {
            Ok(()) => self.set_toast(format!(
                "Decomposing {label} into Sub Issues with planner model..."
            )),
            Err(e) => self.set_toast(format!("Error: {e}")),
        }
    }

    pub fn refine_selected_parent(&mut self) {
        let t = self.t();
        let Some(parent_id) = self.selected_parent_id() else {
            return;
        };
        let label = self.issue_label_by_id(&parent_id);
        match self.dispatch_command(Command::RefineParentIssue {
            issue_id: parent_id,
        }) {
            Ok(()) => self.set_toast(t.toast_refining_spec(&label)),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn toggle_pause_selected_session(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        // A parent without sub-issues has both an orchestrator and a worker; pause the worker.
        let sess_info = self
            .state()
            .latest_worker_session_for_issue(&issue_id)
            .or_else(|| self.state().latest_session_for_issue(&issue_id))
            .map(|s| (s.id.clone(), s.status));
        let Some((session_id, status)) = sess_info else {
            self.set_toast(t.toast_no_active_session());
            return;
        };
        if !matches!(status, SessionStatus::Running | SessionStatus::Paused) {
            self.set_toast(t.toast_only_running_or_paused());
            return;
        }
        if let Err(e) = self
            .backend
            .dispatch(Command::TogglePauseSession { session_id })
        {
            self.set_toast(t.toast_error(e));
        }
    }

    /// Focuses the live terminal pane (Rex block or tmux pane) running an external session,
    /// falling back to `claude --resume` if the session has ended or no pane can be focused.
    pub fn focus_or_attach_external_session(&mut self, session: &AgentSession) {
        let t = self.t();
        let label = self.state().session_display_key(session);
        if self.backend.is_demo() {
            let cmd = format!("{} --resume", self.agent_binaries.claude);
            self.set_toast(t.toast_demo_attach_cmd(&cmd));
            return;
        }

        let is_live = matches!(
            session.status,
            SessionStatus::Running | SessionStatus::WaitingHuman | SessionStatus::Paused
        );
        if is_live && let Some(meta) = self.state().external_meta(&session.id).cloned() {
            if let Some(block_id) = meta.rex_block_id.as_deref()
                && let Some(rex_sid) = meta
                    .rex_session_id
                    .clone()
                    .or_else(crate::rex_pane::current_session_id)
                && crate::rex_pane::focus_block(&rex_sid, block_id).is_ok()
            {
                self.set_toast(t.toast_focused_external_pane(&label));
                return;
            }
            if let Some(tmux_pane) = meta.tmux_pane.as_deref()
                && crate::rex_pane::focus_tmux_pane(tmux_pane).is_ok()
            {
                self.set_toast(t.toast_focused_external_pane(&label));
                return;
            }
        }

        match plan_attach_with_text(session, &label, &self.agent_binaries, t) {
            Ok(plan) => {
                self.pending_viewer = Some(plan.launch);
            }
            Err(msg) => {
                self.set_toast(msg);
            }
        }
    }

    /// Opens the selected worker's agent session interactively,
    /// pausing the headless worker first if it is running.
    pub fn attach_selected_worker(&mut self) {
        if self.view == ViewMode::Timeline
            && let Some(sess) = self.selected_timeline_session().cloned()
            && sess.is_external()
        {
            self.focus_or_attach_external_session(&sess);
            return;
        }
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue_label) = self.state().issue_by_id(&issue_id).map(Self::issue_label) else {
            return;
        };
        let Some(session) = self
            .state()
            .latest_worker_session_for_issue(&issue_id)
            .cloned()
        else {
            if let Some(ext) = self
                .state()
                .latest_external_session_for_issue(&issue_id)
                .cloned()
            {
                self.focus_or_attach_external_session(&ext);
                return;
            }
            self.set_toast(t.toast_no_worker_to_attach(&issue_label));
            return;
        };
        if self.backend.is_demo() {
            let cmd = match session.backend {
                AgentBackend::Antigravity => {
                    format!("{} --conversation", self.agent_binaries.antigravity)
                }
                AgentBackend::Codex => format!("{} resume", self.agent_binaries.codex),
                AgentBackend::GrokBuild => format!("{} --resume", self.agent_binaries.grok),
                AgentBackend::ClaudeCode | AgentBackend::Simulated => {
                    format!("{} --resume", self.agent_binaries.claude)
                }
            };
            self.set_toast(t.toast_demo_attach_cmd(&cmd));
            return;
        }
        let plan = match plan_attach_with_text(&session, &issue_label, &self.agent_binaries, t) {
            Ok(plan) => plan,
            Err(msg) => {
                self.set_toast(msg);
                return;
            }
        };
        if plan.pause_first
            && let Err(e) = self.backend.dispatch(Command::TogglePauseSession {
                session_id: session.id.clone(),
            })
        {
            self.set_toast(t.toast_error(e));
            return;
        }
        self.pending_viewer = Some(plan.launch);
    }

    pub fn open_diff_for_selection(&mut self) {
        if self.view == ViewMode::Inbox
            && let Some(InboxItem::Review(issue_id)) = self.selected_inbox_item()
        {
            self.jump_to_issue_diff(&issue_id);
            return;
        }
        self.reset_detail_scrolls();
        self.detail_tab = DetailTab::Diff;
        if self.is_compact() && self.view == ViewMode::Tree {
            self.compact_tree_detail = true;
        }
    }

    pub fn jump_to_issue_diff(&mut self, issue_id: &IssueId) {
        if let Some(parent_id) = self
            .state()
            .issue_by_id(issue_id)
            .and_then(|i| i.parent_id())
            .cloned()
        {
            self.collapsed_parents.remove(&parent_id);
        }
        let mut pos = self
            .tree_rows()
            .iter()
            .position(|r| r.issue_id() == issue_id);
        if pos.is_none() && self.is_searching() {
            self.search.clear();
            self.search_editing = false;
            pos = self
                .tree_rows()
                .iter()
                .position(|r| r.issue_id() == issue_id);
        }
        self.view = ViewMode::Tree;
        if let Some(idx) = pos {
            self.set_tree_idx(idx);
        }
        self.reset_detail_scrolls();
        self.detail_tab = DetailTab::Diff;
        if self.is_compact() {
            self.compact_tree_detail = true;
        }
        self.clamp_selections();
    }

    pub fn review_menu_actions_for_issue(&self, issue_id: &IssueId) -> Vec<ReviewMenuAction> {
        let state = self.state();
        let Some(issue) = state.issue_by_id(issue_id) else {
            return Vec::new();
        };
        if state.has_sub_issues(&issue.id) || issue.status != IssueStatus::InReview {
            return Vec::new();
        }
        let worker_sess = state.latest_worker_session_for_issue(issue_id);
        let has_worktree_or_branch = issue.branch_name.is_some()
            || issue.pr_url.is_some()
            || worker_sess.and_then(|s| s.worktree_path.as_ref()).is_some();
        let has_conflicts = !self.conflicts_for_issue(issue_id).is_empty();

        let has_no_changes = issue.has_no_changes_for_pr();

        let can_create_pr = !has_conflicts
            && !has_no_changes
            && issue.pr_url.is_none()
            && has_worktree_or_branch
            && self.is_github_pr_available_for_issue(issue);
        let prioritize_create_pr = can_create_pr && state.is_awaiting_pr_for_team_review(issue);

        let mut menu = Vec::new();
        if prioritize_create_pr {
            menu.push(ReviewMenuAction::CreatePr);
        }
        let can_view_diff = (self.view != ViewMode::Tree || self.detail_tab != DetailTab::Diff)
            && (has_worktree_or_branch || issue.review_summary.is_some());
        if can_view_diff {
            menu.push(ReviewMenuAction::ViewDiff);
        }
        let can_open_viewer = issue.pr_url.is_some()
            || if self.backend.is_demo() {
                has_worktree_or_branch
            } else {
                worker_sess
                    .and_then(|s| s.worktree_path.as_deref())
                    .is_some_and(|p| Path::new(p).exists())
            };
        if can_open_viewer {
            menu.push(ReviewMenuAction::OpenViewer);
        }
        if has_conflicts {
            menu.push(ReviewMenuAction::ResolveConflicts);
        }
        if can_create_pr && !prioritize_create_pr {
            menu.push(ReviewMenuAction::CreatePr);
        }
        if !has_conflicts
            && !has_no_changes
            && !state.has_running_review(issue_id)
            && (self.backend.is_demo() || has_worktree_or_branch)
        {
            menu.push(ReviewMenuAction::RunReview);
        }
        menu.push(ReviewMenuAction::RequestChanges);
        if !has_conflicts {
            menu.push(ReviewMenuAction::Approve);
        }
        menu
    }

    pub(super) fn execute_review_menu_action(
        &mut self,
        issue_id: IssueId,
        action: ReviewMenuAction,
    ) {
        match action {
            ReviewMenuAction::ViewDiff => self.jump_to_issue_diff(&issue_id),
            ReviewMenuAction::OpenViewer => self.open_external_viewer_for_issue(issue_id),
            ReviewMenuAction::ResolveConflicts => {
                self.open_resolve_conflicts_modal_for_issue(issue_id)
            }
            ReviewMenuAction::CreatePr => self.open_create_pr_modal_for_issue(issue_id),
            ReviewMenuAction::RunReview => self.run_review_for_issue(issue_id),
            ReviewMenuAction::RequestChanges => self.open_request_changes_modal_for_issue(issue_id),
            ReviewMenuAction::Approve => self.open_approve_modal_for_issue(issue_id),
        }
    }

    pub fn open_attention_for_selection(&mut self) {
        let pending_id = match self.view {
            ViewMode::Inbox => match self.selected_inbox_item() {
                Some(InboxItem::Attention(att_id)) => Some(att_id),
                Some(InboxItem::Review(issue_id)) => self
                    .state()
                    .pending_attention_for_issue(&issue_id)
                    .map(|a| a.id.clone()),
                None => None,
            },
            ViewMode::Tree
            | ViewMode::Board
            | ViewMode::Usage
            | ViewMode::Timeline
            | ViewMode::Settings => {
                if let Some(issue_id) = self.selected_issue_id() {
                    self.state()
                        .pending_attention_for_issue(&issue_id)
                        .map(|a| a.id.clone())
                } else {
                    None
                }
            }
        };

        if let Some(attention_id) = pending_id {
            self.modal_scroll.set(0);
            self.modal = Some(ActiveModal::Attention(AttentionModal {
                attention_id,
                selected_option: 0,
                custom_mode: false,
                custom_input: TextInput::new(),
            }));
            return;
        }

        let review_issue_id = match self.view {
            ViewMode::Inbox => match self.selected_inbox_item() {
                Some(InboxItem::Review(issue_id)) => Some(issue_id),
                _ => None,
            },
            ViewMode::Tree | ViewMode::Board => self.selected_issue_id().filter(|id| {
                let state = self.state();
                state.issue_by_id(id).is_some_and(|i| {
                    i.status == IssueStatus::InReview && !state.has_sub_issues(&i.id)
                })
            }),
            ViewMode::Usage | ViewMode::Timeline | ViewMode::Settings => None,
        };

        if let Some(issue_id) = review_issue_id {
            let _ = self.refresh_conflict_cache_for_issue(&issue_id);
            let actions = self.review_menu_actions_for_issue(&issue_id);
            if !actions.is_empty() {
                self.modal_scroll.set(0);
                self.review_modal = Some(ReviewModal::Menu {
                    issue_id,
                    actions,
                    selected_option: 0,
                });
                return;
            }
        }

        // In compact mode, pressing Enter on a Tree list row without an immediate decision/review
        // drills into the full-width Detail pane instead of showing an error toast.
        if self.is_compact()
            && self.view == ViewMode::Tree
            && !self.compact_tree_detail
            && self.selected_issue_id().is_some()
        {
            self.reset_detail_scrolls();
            self.compact_tree_detail = true;
            return;
        }

        // If on a Ready/Backlog/Idle parent and user pressed Enter, start it!
        if matches!(self.view, ViewMode::Tree | ViewMode::Board)
            && let Some(issue_id) = self.selected_issue_id()
            && let Some(issue) = self.state().issue_by_id(&issue_id)
            && issue.is_parent()
            && (matches!(issue.status, IssueStatus::Ready | IssueStatus::Backlog)
                || self
                    .state()
                    .parent_context(&issue_id)
                    .is_none_or(|c| c.state == ParentState::Idle))
        {
            self.start_selected_parent();
            return;
        }

        // Otherwise if there are any pending inbox items, prompt user to check Inbox
        let t = self.t();
        if !self.inbox_items().is_empty() {
            self.set_toast(t.toast_no_pending_decision_check_inbox());
        } else {
            self.set_toast(t.toast_no_pending_decisions_or_reviews());
        }
    }

    pub fn dismiss_attention_for_selection(&mut self) {
        let pending_id = match self.view {
            ViewMode::Inbox => match self.selected_inbox_item() {
                Some(InboxItem::Attention(att_id)) => Some(att_id),
                Some(InboxItem::Review(issue_id)) => self
                    .state()
                    .pending_attention_for_issue(&issue_id)
                    .map(|a| a.id.clone()),
                None => None,
            },
            ViewMode::Tree | ViewMode::Board | ViewMode::Usage | ViewMode::Timeline => {
                self.selected_issue_id().and_then(|issue_id| {
                    self.state()
                        .pending_attention_for_issue(&issue_id)
                        .map(|a| a.id.clone())
                })
            }
            ViewMode::Settings => None,
        };

        let Some(attention_id) = pending_id else {
            self.set_toast("No pending attention notification to dismiss");
            return;
        };

        match self.dispatch_command(Command::DismissAttention { attention_id }) {
            Ok(()) => {
                self.set_toast("Attention dismissed");
            }
            Err(e) => self.set_toast(format!("Error: {e}")),
        }
    }

    pub fn dismiss_or_toggle_mute_for_selection(&mut self) {
        if self.view == ViewMode::Timeline
            && let Some(sess) = self.selected_timeline_session().cloned()
            && sess.is_external()
        {
            let label = self.state().session_display_key(&sess);
            let t = self.t();
            match self.dispatch_command(Command::DismissExternalSession {
                session_id: sess.id,
            }) {
                Ok(()) => {
                    self.clamp_selections();
                    self.set_toast(t.toast_dismissed_external_session(&label));
                }
                Err(e) => self.set_toast(t.toast_error(e)),
            }
            return;
        }
        if self.view == ViewMode::Inbox {
            match self.selected_inbox_item() {
                Some(InboxItem::Attention(_)) => {
                    self.dismiss_attention_for_selection();
                    return;
                }
                Some(InboxItem::Review(issue_id)) => {
                    if self
                        .state()
                        .pending_attention_for_issue(&issue_id)
                        .is_some()
                    {
                        self.dismiss_attention_for_selection();
                    } else {
                        self.set_review_muted_for_issue(issue_id, true);
                    }
                    return;
                }
                None => {
                    self.dismiss_attention_for_selection();
                    return;
                }
            }
        }

        if let Some(issue_id) = self.selected_issue_id() {
            let state = self.state();
            if state.pending_attention_for_issue(&issue_id).is_some() {
                self.dismiss_attention_for_selection();
                return;
            }
            if let Some(issue) = state.issue_by_id(&issue_id)
                && !state.has_sub_issues(&issue.id)
                && ((issue.status == IssueStatus::InReview
                    && !state.is_awaiting_team_review(issue))
                    || issue.review_muted)
            {
                let next_muted = !issue.review_muted;
                self.set_review_muted_for_issue(issue_id, next_muted);
                return;
            }
        }

        self.dismiss_attention_for_selection();
    }

    pub fn toggle_mute_review_for_selection(&mut self) {
        let target = match self.view {
            ViewMode::Inbox => match self.selected_inbox_item() {
                Some(InboxItem::Review(issue_id)) => Some(issue_id),
                _ => None,
            },
            ViewMode::Tree | ViewMode::Board => self.selected_issue_id(),
            ViewMode::Usage | ViewMode::Timeline | ViewMode::Settings => None,
        };
        let Some(issue_id) = target else {
            let msg = self.t().toast_no_review_to_mute();
            self.set_toast(msg);
            return;
        };
        let state = self.state();
        let Some(issue) = state.issue_by_id(&issue_id) else {
            let msg = self.t().toast_no_review_to_mute();
            self.set_toast(msg);
            return;
        };
        if state.has_sub_issues(&issue.id)
            || ((issue.status != IssueStatus::InReview || state.is_awaiting_team_review(issue))
                && !issue.review_muted)
        {
            let msg = self.t().toast_no_review_to_mute();
            self.set_toast(msg);
            return;
        }
        let next_muted = !issue.review_muted;
        self.set_review_muted_for_issue(issue_id, next_muted);
    }

    fn set_review_muted_for_issue(&mut self, issue_id: IssueId, muted: bool) {
        let label = self.issue_label_by_id(&issue_id);
        let t = self.t();
        match self.dispatch_command(Command::SetReviewMuted { issue_id, muted }) {
            Ok(()) => {
                let msg = if muted {
                    t.toast_review_muted(&label)
                } else {
                    t.toast_review_unmuted(&label)
                };
                self.set_toast(msg);
            }
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn open_parent_message_modal(&mut self) {
        let Some(parent_id) = self.selected_parent_id() else {
            let msg = self.t().toast_select_issue_to_message_parent();
            self.set_toast(msg);
            return;
        };
        self.modal = Some(ActiveModal::ParentMessage(ParentMessageModal::new(
            parent_id,
        )));
    }

    pub fn open_worker_config_modal(&mut self) {
        let harness = self.backend.state().worker_settings.harness;
        self.ensure_models_loaded(harness);
        let catalog = self.model_catalogs.get(harness);
        let modal = WorkerConfigModal::from_state_with_catalog(
            &self.backend.state().worker_settings,
            catalog,
        );
        self.modal = Some(ActiveModal::WorkerConfig(modal));
    }

    pub fn open_notifications_modal(&mut self) {
        self.modal = Some(ActiveModal::Notifications(NotificationsModal::default()));
    }

    pub fn open_heartbeat_modal(&mut self) {
        self.modal = Some(ActiveModal::Heartbeat(HeartbeatModal::default()));
    }

    pub fn trigger_heartbeat(&mut self) {
        let t = self.t();
        match self.backend.dispatch(Command::TriggerHeartbeat) {
            Ok(()) => self.set_toast(t.toast_heartbeat_triggered()),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn toggle_heartbeat_enabled(&mut self) {
        let next_enabled = !self.backend.state().heartbeat.enabled;
        let t = self.t();
        match self.backend.dispatch(Command::SetHeartbeatEnabled {
            enabled: next_enabled,
        }) {
            Ok(()) => self.set_toast(if next_enabled {
                t.toast_heartbeat_enabled()
            } else {
                t.toast_heartbeat_disabled()
            }),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn trigger_knowledge_consolidation(&mut self) {
        let t = self.t();
        match self
            .backend
            .dispatch(Command::TriggerKnowledgeConsolidation)
        {
            Ok(()) => self.set_toast(t.toast_knowledge_consolidation_triggered()),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn toggle_knowledge_consolidation_enabled(&mut self) {
        let next_enabled = !self.backend.state().knowledge.enabled;
        let t = self.t();
        match self
            .backend
            .dispatch(Command::SetKnowledgeConsolidationEnabled {
                enabled: next_enabled,
            }) {
            Ok(()) => self.set_toast(if next_enabled {
                t.toast_knowledge_consolidation_enabled()
            } else {
                t.toast_knowledge_consolidation_disabled()
            }),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    #[cfg(test)]
    pub fn record_notification_history_for_test(&mut self, entries: &[(&str, &str)]) {
        let new: Vec<Notification> = entries
            .iter()
            .map(|(key, message)| Notification {
                level: crate::notification::NotificationLevel::Info,
                issue_key: (*key).into(),
                issue_title: None,
                message: (*message).into(),
                ttl: 0,
            })
            .collect();
        record_notifications(&mut self.notification_history, &new);
    }

    pub fn open_url_in_browser(&mut self, url: &str, label: impl Into<String>) {
        let t = self.t();
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.backend.is_demo() {
            self.set_toast(t.toast_demo_open_url(trimmed));
            return;
        }
        let Some((program, args)) = browser_open_command(trimmed) else {
            self.set_toast(t.toast_no_browser_opener(trimmed));
            return;
        };
        self.pending_viewer = Some(ExternalViewerLaunch {
            working_dir: ".".into(),
            program,
            args,
            label: label.into(),
            interactive: false,
            prefer_rex_floating_pane: false,
            exit_note: None,
            resume_session_on_exit: None,
        });
    }

    pub fn open_selected_in_linear(&mut self) {
        let t = self.t();
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        let label = Self::issue_label(&issue);
        if issue.linear_url.trim().is_empty() {
            self.set_toast(t.toast_no_linear_url(&label));
            return;
        }
        self.open_url_in_browser(&issue.linear_url, format!("{label} in Linear"));
    }

    pub fn open_external_viewer(&mut self) {
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        self.open_external_viewer_for_issue(issue_id);
    }

    pub fn open_external_viewer_for_issue(&mut self, issue_id: IssueId) {
        let t = self.t();
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_viewer());
            return;
        }

        let repo = self.state().repo_by_id(&issue.repo_id).cloned();
        let wt_path = self
            .state()
            .latest_worker_session_for_issue(&issue_id)
            .and_then(|s| s.worktree_path.clone());
        let base_branch = repo
            .as_ref()
            .map(|r| r.default_branch.clone())
            .unwrap_or_else(|| "main".into());
        let repo_path = repo
            .as_ref()
            .map(|r| r.local_path.clone())
            .unwrap_or_else(|| ".".into());
        let branch = issue.branch_name.clone().unwrap_or_default();

        if self.backend.is_demo() {
            if let Some(pr) = &issue.pr_url {
                let cmd = self.review_config.pr_viewer_command.as_deref().unwrap_or(
                    if self.review_config.rui_enabled {
                        "rui"
                    } else {
                        "gh pr view --web"
                    },
                );
                self.set_toast(t.toast_demo_open_pr_via(pr, cmd));
            } else {
                let cmd = self
                    .review_config
                    .viewer_command
                    .as_deref()
                    .unwrap_or("git diff | $PAGER");
                self.set_toast(t.toast_demo_open_worktree_via(cmd));
            }
            return;
        }

        // Case 1: PR exists -> pr_viewer_command -> running rui (control.sock) -> rui launch -> browser -> gh
        if let Some(pr_url) = &issue.pr_url {
            let working_dir = wt_path
                .clone()
                .filter(|p| Path::new(p).exists())
                .unwrap_or_else(|| repo_path.clone());

            match resolve_pr_viewer_in(
                &self.review_config,
                &working_dir,
                &repo_path,
                &base_branch,
                &branch,
                pr_url,
                &issue.key,
                std::env::var_os("PATH").as_deref(),
            ) {
                PrViewerResolution::OpenedInRunningRui(detail) => {
                    let label = Self::issue_label(&issue);
                    self.set_toast(t.toast_opened_pr_in_rui(&label, &detail));
                }
                PrViewerResolution::Launch(launch) => {
                    self.pending_viewer = Some(launch);
                }
                PrViewerResolution::Unavailable => {
                    self.set_toast(t.toast_no_browser_or_gh());
                }
            }
            return;
        }

        // Case 2: Local review (no PR yet) -> configured viewer_command -> fallback `git diff | $PAGER`
        let Some(working_dir) = wt_path.filter(|p| Path::new(p).exists()) else {
            let label = Self::issue_label(&issue);
            self.set_toast(t.toast_no_active_worktree_on_disk(&label));
            return;
        };

        if let Some(tpl) = &self.review_config.viewer_command {
            let cmd_str = expand_viewer_template(
                tpl,
                &working_dir,
                &repo_path,
                &base_branch,
                &branch,
                "",
                &issue.key,
            );
            self.pending_viewer = Some(ExternalViewerLaunch {
                working_dir,
                program: "sh".into(),
                args: vec!["-c".into(), cmd_str],
                label: format!("viewer ({})", issue.key),
                interactive: true,
                prefer_rex_floating_pane: false,
                exit_note: None,
                resume_session_on_exit: None,
            });
            return;
        }

        let quoted_base = shell_quote(&base_branch);
        let fallback_cmd =
            format!("git diff --color=always {quoted_base}...HEAD | ${{PAGER:-less -R}}");
        self.pending_viewer = Some(ExternalViewerLaunch {
            working_dir,
            program: "sh".into(),
            args: vec!["-c".into(), fallback_cmd],
            label: format!("git diff ({})", issue.key),
            interactive: true,
            prefer_rex_floating_pane: false,
            exit_note: None,
            resume_session_on_exit: None,
        });
    }
}

pub(super) fn expand_viewer_template(
    template: &str,
    worktree: &str,
    repo: &str,
    base: &str,
    branch: &str,
    pr_url: &str,
    issue_key: &str,
) -> String {
    template
        .replace("{worktree}", &shell_quote(worktree))
        .replace("{repo}", &shell_quote(repo))
        .replace("{base}", &shell_quote(base))
        .replace("{branch}", &shell_quote(branch))
        .replace("{pr_url}", &shell_quote(pr_url))
        .replace("{issue_key}", &shell_quote(issue_key))
}

pub(super) fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

#[cfg(not(target_os = "macos"))]
pub(super) fn is_linux_openvt(path: &Path) -> bool {
    std::fs::canonicalize(path)
        .ok()
        .and_then(|p| p.file_name().map(|n| n == "openvt"))
        .unwrap_or(false)
}

pub(super) fn browser_open_command(url: &str) -> Option<(String, Vec<String>)> {
    browser_open_command_in(url, std::env::var_os("PATH").as_deref())
}

pub(super) fn browser_open_command_in(
    url: &str,
    path_var: Option<&OsStr>,
) -> Option<(String, Vec<String>)> {
    let path_var = path_var?;
    #[cfg(target_os = "macos")]
    {
        if std::env::split_paths(path_var).any(|dir| is_executable_file(&dir.join("open"))) {
            return Some(("open".into(), vec![url.to_string()]));
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        // Prefer a macOS-compatible `open` wrapper (e.g. forwarding from Rex/SSH to macOS)
        // over `xdg-open`, skipping `kbd`'s `openvt` symlink.
        if let Some(open_path) = std::env::split_paths(path_var)
            .map(|dir| dir.join("open"))
            .find(|p| is_executable_file(p) && !is_linux_openvt(p))
        {
            return Some((
                open_path.to_string_lossy().into_owned(),
                vec![url.to_string()],
            ));
        }
        if std::env::split_paths(path_var).any(|dir| is_executable_file(&dir.join("xdg-open"))) {
            return Some(("xdg-open".into(), vec![url.to_string()]));
        }
    }
    None
}

pub(super) fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[derive(Debug, Clone)]
pub(super) enum PrViewerResolution {
    OpenedInRunningRui(String),
    Launch(ExternalViewerLaunch),
    Unavailable,
}

pub(super) fn binary_in_path_in(name: &str, path_var: Option<&OsStr>) -> bool {
    if name.contains('/') {
        return is_executable_file(Path::new(name));
    }
    let Some(path_var) = path_var else {
        return false;
    };
    std::env::split_paths(path_var).any(|dir| is_executable_file(&dir.join(name)))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_pr_viewer_in(
    review_config: &ReviewConfig,
    working_dir: &str,
    repo_path: &str,
    base_branch: &str,
    branch: &str,
    pr_url: &str,
    issue_key: &str,
    path_var: Option<&OsStr>,
) -> PrViewerResolution {
    if let Some(tpl) = &review_config.pr_viewer_command {
        let cmd_str = expand_viewer_template(
            tpl,
            working_dir,
            repo_path,
            base_branch,
            branch,
            pr_url,
            issue_key,
        );
        return PrViewerResolution::Launch(ExternalViewerLaunch {
            working_dir: working_dir.to_string(),
            program: "sh".into(),
            args: vec!["-c".into(), cmd_str],
            label: format!("PR viewer ({issue_key})"),
            interactive: true,
            prefer_rex_floating_pane: false,
            exit_note: None,
            resume_session_on_exit: None,
        });
    }

    if review_config.rui_enabled {
        let (owner, repo) = kura_core::parse_github_owner_repo(pr_url)
            .or_else(|| {
                detect_github_remote(Path::new(repo_path))
                    .and_then(|remote| kura_core::parse_github_owner_repo(&remote))
            })
            .unwrap_or_default();
        if let Some(client) = kura_core::RuiClient::from_config(review_config, &owner, &repo)
            && client.socket_path().exists()
            && let Ok(reply) = client.open_pr(pr_url)
        {
            return PrViewerResolution::OpenedInRunningRui(reply);
        }
        if binary_in_path_in("rui", path_var) {
            return PrViewerResolution::Launch(ExternalViewerLaunch {
                working_dir: working_dir.to_string(),
                program: "rui".into(),
                args: vec![pr_url.to_string()],
                label: format!("rui ({issue_key})"),
                interactive: true,
                prefer_rex_floating_pane: false,
                exit_note: None,
                resume_session_on_exit: None,
            });
        }
    }

    if let Some((prog, args)) = browser_open_command_in(pr_url, path_var) {
        return PrViewerResolution::Launch(ExternalViewerLaunch {
            working_dir: working_dir.to_string(),
            program: prog,
            args,
            label: format!("PR in browser ({issue_key})"),
            interactive: false,
            prefer_rex_floating_pane: false,
            exit_note: None,
            resume_session_on_exit: None,
        });
    }
    if binary_in_path_in("gh", path_var) {
        return PrViewerResolution::Launch(ExternalViewerLaunch {
            working_dir: working_dir.to_string(),
            program: "gh".into(),
            args: vec![
                "pr".into(),
                "view".into(),
                "--web".into(),
                pr_url.to_string(),
            ],
            label: format!("PR in browser ({issue_key})"),
            interactive: false,
            prefer_rex_floating_pane: false,
            exit_note: None,
            resume_session_on_exit: None,
        });
    }

    PrViewerResolution::Unavailable
}
