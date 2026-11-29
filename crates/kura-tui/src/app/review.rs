use super::*;

impl App {
    pub fn invalidate_diff_cache(&mut self) {
        self.cached_diff = None;
        self.diff_error = None;
        self.diff_daemon_fallback = false;
        self.conflict_cache = None;
        self.github_remote_cache.borrow_mut().clear();
        if let Some(worker) = self.conflict_worker.as_mut() {
            worker.invalidate();
        }
        if let Some(worker) = self.diff_worker.as_mut() {
            worker.invalidate();
        }
    }

    /// Refresh live merge-conflict detection for the currently selected reviewable issue
    /// at most once every ~3 seconds (12 ticks) or whenever selection changes, running
    /// git on a background thread so rendering and keypresses never stall.
    pub fn ensure_selected_conflicts_checked(&mut self) {
        if self.backend.is_demo() {
            return;
        }
        let Some(issue_id) = self.selected_issue_id() else {
            self.conflict_cache = None;
            return;
        };
        let state = self.state();
        let Some(issue) = state.issue_by_id(&issue_id) else {
            self.conflict_cache = None;
            return;
        };
        let is_checkable = !state.has_sub_issues(&issue.id)
            && !matches!(
                issue.status,
                IssueStatus::Done | IssueStatus::Archived | IssueStatus::InProgress
            )
            && (issue.status == IssueStatus::InReview
                || issue.branch_name.is_some()
                || issue.pr_url.is_some());
        if !is_checkable {
            if self
                .conflict_cache
                .as_ref()
                .is_some_and(|(id, _, _)| id == &issue_id)
            {
                self.conflict_cache = None;
            }
            return;
        }
        let current_tick = state.tick_count;
        let cache_fresh = self.conflict_cache.as_ref().is_some_and(|(id, _, tick)| {
            id == &issue_id && current_tick.saturating_sub(*tick) < 12
        });
        if cache_fresh {
            return;
        }
        if self
            .conflict_worker
            .as_ref()
            .is_some_and(|w| w.in_flight.as_ref().is_some_and(|(id, _)| id == &issue_id))
        {
            return;
        }

        let repo = state.repo_by_id(&issue.repo_id);
        let base_branch = repo
            .map(|r| r.default_branch.clone())
            .unwrap_or_else(|| "main".into());
        let worktree_path = state
            .latest_worker_session_for_issue(&issue_id)
            .and_then(|s| s.worktree_path.as_deref())
            .map(PathBuf::from);
        let repo_path = repo.map(|r| PathBuf::from(&r.local_path));
        let branch_name = issue.branch_name.clone();
        let fallback_conflicts = self
            .cached_diff
            .as_ref()
            .filter(|d| d.issue_id == issue_id && !d.conflict_files.is_empty())
            .map(|d| d.conflict_files.clone())
            .or_else(|| {
                issue
                    .review_summary
                    .as_ref()
                    .filter(|s| !s.conflict_files.is_empty())
                    .map(|s| s.conflict_files.clone())
            })
            .unwrap_or_default();

        if let Some(worker) = self.conflict_worker.as_mut() {
            worker.next_generation = worker.next_generation.wrapping_add(1);
            let generation = worker.next_generation;
            let job = ConflictCheckJob {
                issue_id: issue_id.clone(),
                worktree_path,
                repo_path,
                branch_name,
                base_branch,
                fallback_conflicts,
                tick: current_tick,
                generation,
            };
            if worker.req_tx.send(job).is_ok() {
                worker.in_flight = Some((issue_id, generation));
            }
        }
    }

    /// Return currently known merge-conflict files for `issue_id` without spawning git.
    pub fn conflicts_for_issue(&self, issue_id: &IssueId) -> Vec<String> {
        if let Some((id, files, _)) = &self.conflict_cache
            && id == issue_id
        {
            return files.clone();
        }
        if let Some(diff) = self
            .cached_diff
            .as_ref()
            .filter(|d| &d.issue_id == issue_id)
        {
            return diff.conflict_files.clone();
        }
        self.state()
            .issue_by_id(issue_id)
            .and_then(|i| i.review_summary.as_ref())
            .map(|s| s.conflict_files.clone())
            .unwrap_or_default()
    }

    pub(super) fn is_github_pr_available_for_issue(&self, issue: &kura_core::Issue) -> bool {
        let mode = self
            .repo_review_modes
            .get(&issue.repo_id)
            .copied()
            .unwrap_or(self.review_config.mode);
        match mode {
            ReviewMode::Local => false,
            ReviewMode::GithubPr => true,
            ReviewMode::Auto => {
                if self.backend.is_demo() {
                    true
                } else {
                    let Some(repo) = self.state().repo_by_id(&issue.repo_id) else {
                        return false;
                    };
                    if let Some(&cached) = self.github_remote_cache.borrow().get(&repo.local_path) {
                        return cached;
                    }
                    let available = detect_github_remote(Path::new(&repo.local_path)).is_some();
                    self.github_remote_cache
                        .borrow_mut()
                        .insert(repo.local_path.clone(), available);
                    available
                }
            }
        }
    }

    pub fn ensure_diff_loaded(&mut self) {
        if self.view != ViewMode::Tree || self.detail_tab != DetailTab::Diff {
            return;
        }
        let Some(issue_id) = self.selected_issue_id() else {
            self.cached_diff = None;
            self.diff_error = None;
            return;
        };
        let current_tick = self.state().tick_count;
        let cache_fresh = (self
            .cached_diff
            .as_ref()
            .is_some_and(|d| d.issue_id == issue_id)
            || self
                .diff_error
                .as_ref()
                .is_some_and(|(id, _)| id == &issue_id))
            && current_tick.saturating_sub(self.diff_cache_tick) < 8;
        if cache_fresh {
            return;
        }
        if let Some(worker) = self.diff_worker.as_mut() {
            if worker
                .in_flight
                .as_ref()
                .is_some_and(|(id, _)| id == &issue_id)
            {
                return;
            }
            worker.next_generation = worker.next_generation.wrapping_add(1);
            let generation = worker.next_generation;
            if worker
                .req_tx
                .send(DiffFetchJob {
                    issue_id: issue_id.clone(),
                    tick: current_tick,
                    generation,
                })
                .is_ok()
            {
                worker.in_flight = Some((issue_id, generation));
            }
            return;
        }
        match self.backend.fetch_issue_diff(&issue_id) {
            Ok(diff) => {
                self.cached_diff = Some(diff);
                self.diff_error = None;
                self.diff_daemon_fallback = false;
                self.diff_cache_tick = current_tick;
            }
            Err(err) => {
                let err_str = format!("{err:#}");
                // If connected to an older daemon that predates `GetIssueDiff`, compute locally
                // from the worktree path in StateSnapshot so the Diff tab still works immediately.
                if err_str.contains("Malformed IPC request")
                    && let Some(fallback) = self.compute_local_diff_fallback(&issue_id)
                {
                    self.cached_diff = Some(fallback);
                    self.diff_error = None;
                    self.diff_daemon_fallback = true;
                    self.diff_cache_tick = current_tick;
                    return;
                }
                self.cached_diff = None;
                self.diff_error = Some((issue_id, err_str));
                self.diff_daemon_fallback = false;
                self.diff_cache_tick = current_tick;
            }
        }
    }

    pub(super) fn compute_local_diff_fallback(&self, issue_id: &IssueId) -> Option<IssueDiff> {
        let state = self.state();
        let issue = state.issue_by_id(issue_id)?;
        let repo = state.repo_by_id(&issue.repo_id);
        let default_branch = repo.map(|r| r.default_branch.as_str()).unwrap_or("main");
        let repo_path = repo
            .map(|r| Path::new(r.local_path.as_str()))
            .unwrap_or_else(|| Path::new("."));
        let mode = self
            .repo_review_modes
            .get(&issue.repo_id)
            .copied()
            .unwrap_or(self.review_config.mode);

        let wt_path = state.sessions.iter().rev().find_map(|s| {
            if &s.issue_id == issue_id {
                s.worktree_path.as_deref().map(Path::new)
            } else {
                None
            }
        });

        if let Some(wt) = wt_path.filter(|p| p.exists())
            && let Ok(diff) = collect_issue_diff(
                issue,
                wt,
                repo_path,
                default_branch,
                mode,
                DEFAULT_MAX_DIFF_BYTES,
            )
        {
            return Some(diff);
        }

        Some(IssueDiff {
            issue_id: issue.id.clone(),
            base_branch: default_branch.to_string(),
            branch_name: issue.branch_name.clone(),
            worktree_path: None,
            pr_url: issue.pr_url.clone(),
            github_pr_available: mode != ReviewMode::Local
                && detect_github_remote(repo_path).is_some(),
            ..Default::default()
        })
    }

    pub fn scroll_diff_down(&mut self) {
        match self.view {
            ViewMode::Tree => match self.detail_tab {
                DetailTab::Overview => {
                    let max = self.overview_max_scroll.get();
                    let next = self.overview_scroll.get().saturating_add(4);
                    self.overview_scroll
                        .set(if max > 0 { next.min(max) } else { next });
                }
                DetailTab::ParentMemo => {
                    let max = self.memo_max_scroll.get();
                    let next = self.memo_scroll.get().saturating_add(4);
                    self.memo_scroll
                        .set(if max > 0 { next.min(max) } else { next });
                }
                DetailTab::Diff => {
                    let max = self.diff_max_scroll.get();
                    let next = self.diff_scroll.saturating_add(4);
                    self.diff_scroll = if max > 0 { next.min(max) } else { next };
                }
                DetailTab::Logs => {
                    let next = self.logs_scroll_from_bottom.get().saturating_sub(4);
                    self.logs_scroll_from_bottom.set(next);
                }
            },
            ViewMode::Inbox => {
                let max = self.inbox_detail_max_scroll.get();
                let next = self.inbox_detail_scroll.get().saturating_add(4);
                self.inbox_detail_scroll
                    .set(if max > 0 { next.min(max) } else { next });
            }
            _ => {}
        }
    }

    pub fn scroll_diff_up(&mut self) {
        match self.view {
            ViewMode::Tree => match self.detail_tab {
                DetailTab::Overview => {
                    self.overview_scroll
                        .set(self.overview_scroll.get().saturating_sub(4));
                }
                DetailTab::ParentMemo => {
                    self.memo_scroll
                        .set(self.memo_scroll.get().saturating_sub(4));
                }
                DetailTab::Diff => {
                    self.diff_scroll = self.diff_scroll.saturating_sub(4);
                }
                DetailTab::Logs => {
                    let max = self.logs_max_scroll.get();
                    let next = self
                        .logs_scroll_from_bottom
                        .get()
                        .saturating_add(4)
                        .min(max);
                    self.logs_scroll_from_bottom.set(next);
                }
            },
            ViewMode::Inbox => {
                self.inbox_detail_scroll
                    .set(self.inbox_detail_scroll.get().saturating_sub(4));
            }
            _ => {}
        }
    }

    pub fn open_create_pr_modal(&mut self) {
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        self.open_create_pr_modal_for_issue(issue_id);
    }

    pub fn open_create_pr_modal_for_issue(&mut self, issue_id: IssueId) {
        let t = self.t();
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_pr());
            return;
        }
        let label = Self::issue_label(&issue);
        if matches!(issue.status, IssueStatus::Done | IssueStatus::Archived) {
            self.set_toast(t.toast_issue_already_status(&label, issue.status));
            return;
        }
        if issue.status == IssueStatus::InProgress {
            self.set_toast(t.toast_wait_worker_before_pr());
            return;
        }
        if issue.pr_url.is_some() {
            self.set_toast(t.toast_pr_already_exists(&label));
            return;
        }
        if issue.has_no_changes_for_pr() {
            self.set_toast(t.toast_no_changes_for_pr(&label));
            return;
        }
        let has_branch = issue.branch_name.is_some()
            || self
                .state()
                .latest_worker_session_for_issue(&issue_id)
                .and_then(|s| s.worktree_path.as_ref())
                .is_some();
        if !has_branch {
            self.set_toast(t.toast_no_worktree_branch_yet(&label));
            return;
        }
        if !self.is_github_pr_available_for_issue(&issue) {
            self.set_toast(t.toast_github_pr_not_configured(&label));
            return;
        }
        let (_, conflict_files) = self.refresh_conflict_cache_for_issue(&issue_id);
        if !conflict_files.is_empty() {
            let preview = self.format_conflict_preview(&conflict_files);
            self.set_toast(t.toast_cannot_create_pr_conflict(&label, &preview));
            return;
        }
        self.review_modal = Some(ReviewModal::CreatePr {
            issue_id,
            selected_option: 0,
        });
    }

    pub fn open_approve_modal(&mut self) {
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        self.open_approve_modal_for_issue(issue_id);
    }

    pub fn open_approve_modal_for_issue(&mut self, issue_id: IssueId) {
        let t = self.t();
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_approve());
            return;
        }
        let label = Self::issue_label(&issue);
        if matches!(issue.status, IssueStatus::Done | IssueStatus::Archived) {
            self.set_toast(t.toast_issue_already_status(&label, issue.status));
            return;
        }
        if issue.status == IssueStatus::InProgress {
            self.set_toast(t.toast_wait_worker_before_approve());
            return;
        }
        let has_work = issue.status == IssueStatus::InReview
            || issue.branch_name.is_some()
            || issue.pr_url.is_some()
            || self
                .state()
                .latest_worker_session_for_issue(&issue_id)
                .and_then(|s| s.worktree_path.as_ref())
                .is_some();
        if !has_work {
            self.set_toast(t.toast_no_changes_to_approve(&label));
            return;
        }

        let (_, conflict_files) = self.refresh_conflict_cache_for_issue(&issue_id);
        if !conflict_files.is_empty() {
            let preview = self.format_conflict_preview(&conflict_files);
            self.set_toast(t.toast_cannot_approve_conflict(&label, &preview));
            return;
        }

        let warn_no_pr_on_github = if issue.pr_url.is_some() || issue.has_no_changes_for_pr() {
            false
        } else {
            self.is_github_pr_available_for_issue(&issue)
        };

        // Default to Cancel (index 2) when warning is shown so pressing Enter hastily never bypasses PR/CI
        let selected_option = if warn_no_pr_on_github { 2 } else { 0 };
        self.review_modal = Some(ReviewModal::Approve {
            issue_id,
            selected_option,
            warn_no_pr_on_github,
        });
    }

    pub fn open_request_changes_modal(&mut self) {
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        self.open_request_changes_modal_for_issue(issue_id);
    }

    pub fn open_request_changes_modal_for_issue(&mut self, issue_id: IssueId) {
        let t = self.t();
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_changes());
            return;
        }
        let label = Self::issue_label(&issue);
        if matches!(issue.status, IssueStatus::Done | IssueStatus::Archived) {
            self.set_toast(t.toast_issue_already_status(&label, issue.status));
            return;
        }
        if issue.status == IssueStatus::InProgress {
            self.set_toast(t.toast_worker_already_running());
            return;
        }
        let has_work = issue.status == IssueStatus::InReview
            || issue.status == IssueStatus::Failed
            || issue.branch_name.is_some()
            || issue.pr_url.is_some()
            || self
                .state()
                .latest_worker_session_for_issue(&issue_id)
                .is_some();
        if !has_work {
            self.set_toast(t.toast_no_worker_or_changes(&label));
            return;
        }
        self.review_modal = Some(ReviewModal::RequestChanges {
            issue_id,
            feedback: String::new(),
        });
    }

    pub fn open_resolve_conflicts_modal(&mut self) {
        let Some(issue_id) = self.selected_issue_id() else {
            return;
        };
        self.open_resolve_conflicts_modal_for_issue(issue_id);
    }

    pub fn open_resolve_conflicts_modal_for_issue(&mut self, issue_id: IssueId) {
        let t = self.t();
        let Some(issue) = self.state().issue_by_id(&issue_id).cloned() else {
            return;
        };
        if self.state().has_sub_issues(&issue.id) {
            self.set_toast(t.toast_select_sub_for_conflicts());
            return;
        }
        let label = Self::issue_label(&issue);
        if matches!(issue.status, IssueStatus::Done | IssueStatus::Archived) {
            self.set_toast(t.toast_issue_already_status(&label, issue.status));
            return;
        }
        if issue.status == IssueStatus::InProgress {
            self.set_toast(t.toast_worker_already_running());
            return;
        }
        let has_work = issue.branch_name.is_some()
            || issue.pr_url.is_some()
            || self
                .state()
                .latest_worker_session_for_issue(&issue_id)
                .and_then(|s| s.worktree_path.as_ref())
                .is_some();
        if !has_work {
            self.set_toast(t.toast_no_branch_or_worktree(&label));
            return;
        }
        let (base_branch, conflict_files) = self.detect_issue_conflicts(&issue_id);
        self.review_modal = Some(ReviewModal::ResolveConflicts {
            issue_id,
            base_branch,
            conflict_files,
            trigger_error: None,
            selected_option: 0,
        });
    }

    pub(super) fn refresh_conflict_cache_for_issue(
        &mut self,
        issue_id: &IssueId,
    ) -> (String, Vec<String>) {
        let (base_branch, conflict_files) = self.detect_issue_conflicts(issue_id);
        let tick = self.state().tick_count;
        if !self.backend.is_demo() {
            self.conflict_cache = Some((issue_id.clone(), conflict_files.clone(), tick));
        }
        (base_branch, conflict_files)
    }

    pub(super) fn format_conflict_preview(&self, conflict_files: &[String]) -> String {
        let t = self.t();
        if conflict_files.len() <= 2 {
            conflict_files.join(", ")
        } else {
            format!(
                "{} {}",
                conflict_files[..2].join(", "),
                t.more_items(conflict_files.len() - 2)
            )
        }
    }

    pub(super) fn detect_issue_conflicts(&self, issue_id: &IssueId) -> (String, Vec<String>) {
        let state = self.state();
        let Some(issue) = state.issue_by_id(issue_id) else {
            return ("main".into(), Vec::new());
        };
        let repo = state.repo_by_id(&issue.repo_id);
        let base_branch = repo
            .map(|r| r.default_branch.clone())
            .unwrap_or_else(|| "main".into());

        if !self.backend.is_demo() {
            let wt_path = state
                .latest_worker_session_for_issue(issue_id)
                .and_then(|s| s.worktree_path.as_deref())
                .map(Path::new);
            if let Some(wt) = wt_path.filter(|p| p.exists()) {
                let detected = detect_merge_conflicts_against_base(wt, &base_branch, "HEAD");
                if !detected.is_empty() {
                    return (base_branch, detected);
                }
            }
            if let (Some(r), Some(branch)) = (repo, issue.branch_name.as_deref()) {
                let detected = detect_merge_conflicts_against_base(
                    Path::new(&r.local_path),
                    &base_branch,
                    branch,
                );
                if !detected.is_empty() {
                    return (base_branch, detected);
                }
            }
        }

        if let Some(diff) = self
            .cached_diff
            .as_ref()
            .filter(|d| &d.issue_id == issue_id)
            && !diff.conflict_files.is_empty()
        {
            return (base_branch, diff.conflict_files.clone());
        }
        if let Some(summary) = &issue.review_summary
            && !summary.conflict_files.is_empty()
        {
            return (base_branch, summary.conflict_files.clone());
        }

        (base_branch, Vec::new())
    }

    pub(super) fn dispatch_create_pr(&mut self, issue_id: IssueId, draft: bool) {
        let t = self.t();
        match self
            .backend
            .dispatch(Command::CreatePullRequest { issue_id, draft })
        {
            Ok(()) => {
                self.invalidate_diff_cache();
                self.set_toast(t.toast_drafting_pr(draft));
            }
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub(super) fn dispatch_approve(&mut self, issue_id: IssueId) {
        let t = self.t();
        match self.backend.dispatch(Command::ApproveIssue {
            issue_id: issue_id.clone(),
        }) {
            Ok(()) => {
                self.invalidate_diff_cache();
                self.clamp_selections();
                self.set_toast(t.toast_approved_merged());
            }
            Err(e) => {
                let err_str = format!("{e:#}");
                if err_str.contains("Merge conflict") {
                    self.invalidate_diff_cache();
                    let (base_branch, conflict_files) = self.detect_issue_conflicts(&issue_id);
                    self.review_modal = Some(ReviewModal::ResolveConflicts {
                        issue_id,
                        base_branch,
                        conflict_files,
                        trigger_error: Some(err_str),
                        selected_option: 0,
                    });
                } else {
                    self.set_toast(t.toast_error(e));
                }
            }
        }
    }

    pub(super) fn dispatch_resolve_conflicts(&mut self, issue_id: IssueId) {
        let t = self.t();
        match self
            .backend
            .dispatch(Command::ResolveConflicts { issue_id })
        {
            Ok(()) => {
                self.invalidate_diff_cache();
                self.clamp_selections();
                self.set_toast(t.toast_conflict_resolution_requested());
            }
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }
}
