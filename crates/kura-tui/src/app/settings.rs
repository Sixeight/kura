use super::*;

impl App {
    pub fn set_config_context(&mut self, config_path: Option<PathBuf>, config: KuraConfig) {
        self.apply_config_to_tui(&config);
        self.settings = SettingsState::new(config_path, config);
    }

    pub fn apply_config_to_tui(&mut self, cfg: &KuraConfig) {
        self.review_config = cfg.review.clone();
        self.repo_review_modes = cfg
            .repos
            .iter()
            .filter_map(|r| r.review_mode.map(|m| (RepoId(r.id.clone()), m)))
            .collect();
        self.backlog_visible = cfg.ui.show_backlog;
        self.language = cfg.ui.resolved_language();
        self.agent_binaries = AgentBinaries::from_config(cfg);
        self.github_remote_cache.borrow_mut().clear();
    }

    pub fn activate_settings_selected(&mut self) {
        let catalog_ref = &self.model_catalogs;
        let requested_backend = self
            .settings
            .activate_selected_with_catalog(|b| catalog_ref.get(b));
        if let Some(backend) = requested_backend {
            self.ensure_models_loaded(backend);
        }
    }

    pub fn save_settings(&mut self) {
        if self.settings.is_editing() {
            let catalog_ref = &self.model_catalogs;
            if !self
                .settings
                .commit_edit_with_catalog(|b| catalog_ref.get(b))
            {
                return;
            }
        }
        match self.settings.save_to_disk() {
            Ok(outcome) => {
                let applied = self.settings.saved.clone();
                self.apply_config_to_tui(&applied);
                if outcome.persisted_to_disk {
                    if outcome.restart_notes.is_empty() {
                        self.set_toast("Saved config.toml — daemon hot-reloads automatically");
                    } else {
                        self.set_toast(format!(
                            "Saved config.toml — restart daemon to apply: {}",
                            outcome.restart_notes.join(", ")
                        ));
                    }
                } else {
                    self.set_toast("Applied settings in-memory (demo mode)");
                }
            }
            Err(e) => {
                self.set_toast(format!("Failed to save config: {e:#}"));
            }
        }
    }

    pub fn discard_settings(&mut self) {
        if self.settings.is_dirty() || self.settings.is_editing() {
            self.settings.discard_changes();
            self.set_toast("Discarded unsaved config changes");
        } else if self.settings.config_path.is_some() {
            self.reload_config_from_disk();
        }
    }

    pub fn reload_config_from_disk(&mut self) {
        match self.settings.reload_from_disk() {
            Ok(true) => {
                let applied = self.settings.saved.clone();
                self.apply_config_to_tui(&applied);
                self.set_toast("Reloaded config.toml");
            }
            Ok(false) => {}
            Err(e) => {
                self.set_toast(format!("Failed to reload config: {e:#}"));
            }
        }
    }

    pub fn open_config_in_editor(&mut self) {
        let Some(path) = self.settings.config_path.clone() else {
            self.set_toast("Demo mode has no config.toml on disk");
            return;
        };
        if self.settings.is_dirty() {
            self.set_toast("Save (S) or discard (u) pending changes before opening $EDITOR");
            return;
        }
        self.pending_config_editor = Some(path);
    }

    pub fn handle_settings_edit_key(&mut self, key: KeyEvent) {
        // Model picker shortcuts when editing a model field.
        let picker_backend = self
            .settings
            .editing
            .as_ref()
            .and_then(|e| e.picker.as_ref().map(|p| p.backend));

        if let Some(backend) = picker_backend {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('r') {
                self.refresh_models(backend);
                self.set_toast(format!("Refreshing {} models...", backend.label()));
                return;
            }
            match key.code {
                KeyCode::Down | KeyCode::Char('n')
                    if key.code == KeyCode::Down
                        || key.modifiers.contains(KeyModifiers::CONTROL) =>
                {
                    let catalog = self.model_catalogs.get(backend);
                    if let Some(edit) = self.settings.editing.as_mut()
                        && let Some(picker) = edit.picker.as_mut()
                    {
                        let len = picker.items(&edit.input.value, catalog).len();
                        picker.move_down(len);
                    }
                    return;
                }
                KeyCode::Up | KeyCode::Char('p')
                    if key.code == KeyCode::Up || key.modifiers.contains(KeyModifiers::CONTROL) =>
                {
                    if let Some(edit) = self.settings.editing.as_mut()
                        && let Some(picker) = edit.picker.as_mut()
                    {
                        picker.move_up();
                    }
                    return;
                }
                KeyCode::Tab => {
                    let catalog = self.model_catalogs.get(backend);
                    if let Some(edit) = self.settings.editing.as_mut()
                        && let Some(picker) = edit.picker.as_mut()
                        && let Some(item) = picker.selected_item(&edit.input.value, catalog)
                    {
                        let val = item.value().to_string();
                        edit.input.clear();
                        edit.input.insert_str(&val);
                        picker.filter_dirty = true;
                        let len = picker.items(&edit.input.value, catalog).len();
                        picker.clamp(len);
                    }
                    return;
                }
                _ => {}
            }
        }

        match key.code {
            KeyCode::Esc => {
                self.settings.cancel_edit();
            }
            KeyCode::Enter => {
                let catalog_ref = &self.model_catalogs;
                self.settings
                    .commit_edit_with_catalog(|b| catalog_ref.get(b));
            }
            _ => {
                if let Some(edit) = self.settings.editing.as_mut()
                    && edit.input.handle_edit_key(key)
                {
                    edit.error = None;
                    if let Some(picker) = edit.picker.as_mut() {
                        picker.filter_dirty = true;
                        picker.selected_idx = 0;
                    }
                }
            }
        }
    }

    pub fn add_settings_item(&mut self) {
        if self.view != ViewMode::Settings {
            return;
        }
        match self.settings.current_section() {
            SettingsSection::Linear => {
                let name = self.settings.add_linear_workspace();
                self.set_toast(format!(
                    "Added Linear workspace `{name}` draft — press S to save"
                ));
            }
            _ => {
                self.settings.add_repo();
                self.set_toast("Added new repository draft — press S to save");
            }
        }
    }

    pub fn delete_selected_settings_item(&mut self) {
        if self.view != ViewMode::Settings {
            return;
        }
        match self.settings.current_section() {
            SettingsSection::Repositories => {
                if let Some(name) = self.settings.delete_selected_repo() {
                    self.set_toast(format!(
                        "Removed repo `{name}` from draft — press S to save"
                    ));
                }
            }
            SettingsSection::Linear => {
                if let Some(name) = self.settings.delete_selected_linear_workspace() {
                    self.set_toast(format!(
                        "Removed Linear workspace `{name}` from draft — press S to save"
                    ));
                }
            }
            _ => {}
        }
    }

    pub fn cycle_usage_sort(&mut self) {
        self.usage_sort = match self.usage_sort {
            UsageSortMode::Tokens => UsageSortMode::Cost,
            UsageSortMode::Cost => UsageSortMode::Sessions,
            UsageSortMode::Sessions => UsageSortMode::Tokens,
        };
        let msg = self.t().toast_usage_sort(self.usage_sort);
        self.set_toast(msg);
        self.clamp_selections();
    }

    pub fn toggle_usage_archived(&mut self) {
        self.usage_include_archived = !self.usage_include_archived;
        let msg = self.t().toast_usage_scope(self.usage_include_archived);
        self.set_toast(msg);
        self.clamp_selections();
    }

    pub fn usage_rows(&self) -> Vec<IssueUsageRow> {
        let state = self.state();
        let rf = self.repo_filter.as_ref();
        let mut by_issue: HashMap<IssueId, IssueUsageRow> = HashMap::new();

        for sess in &state.sessions {
            if let Some(f) = rf
                && &sess.repo_id != f
            {
                continue;
            }
            if !self.usage_include_archived && state.is_issue_id_archived(&sess.issue_id) {
                continue;
            }
            let (row_issue_id, issue_key, title, status, repo_id) =
                match state.issue_by_id(&sess.issue_id) {
                    Some(i) => (
                        sess.issue_id.clone(),
                        i.key.clone(),
                        i.title.clone(),
                        i.status,
                        i.repo_id.clone(),
                    ),
                    None if sess.is_external() => {
                        let key = state.session_display_key(sess);
                        let meta = state.external_meta(&sess.id);
                        let title = meta
                            .and_then(|m| m.prompt_summary.clone())
                            .or_else(|| meta.and_then(|m| m.branch.clone()))
                            .unwrap_or_else(|| "External session".into());
                        let status = match sess.status {
                            SessionStatus::Running => IssueStatus::InProgress,
                            SessionStatus::WaitingHuman => IssueStatus::WaitingHuman,
                            SessionStatus::Failed => IssueStatus::Failed,
                            _ => IssueStatus::Done,
                        };
                        (
                            IssueId(format!("external:{}", sess.id.0)),
                            key,
                            title,
                            status,
                            sess.repo_id.clone(),
                        )
                    }
                    None => (
                        sess.issue_id.clone(),
                        sess.issue_id.0.clone(),
                        String::new(),
                        IssueStatus::Done,
                        sess.repo_id.clone(),
                    ),
                };
            let repo_name = state
                .repo_by_id(&repo_id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| state.session_display_repo(sess));

            let entry = by_issue
                .entry(row_issue_id.clone())
                .or_insert_with(|| IssueUsageRow {
                    issue_id: row_issue_id,
                    issue_key,
                    title,
                    repo_name,
                    status,
                    total_tokens: 0,
                    worker_tokens: 0,
                    parent_tokens: 0,
                    worker_sessions: 0,
                    parent_sessions: 0,
                    cost_usd: 0.0,
                    usage: TokenUsage::default(),
                });

            let tok = sess.effective_total_tokens();
            entry.total_tokens = entry.total_tokens.saturating_add(tok);
            entry.cost_usd += sess.effective_cost_usd();
            entry.usage.add_assign(&sess.token_usage);
            match sess.role {
                SessionRole::SubWorker | SessionRole::External => {
                    entry.worker_tokens = entry.worker_tokens.saturating_add(tok);
                    entry.worker_sessions += 1;
                }
                SessionRole::ParentOrchestrator
                | SessionRole::Reviewer
                | SessionRole::Supervisor
                | SessionRole::Knowledge => {
                    entry.parent_tokens = entry.parent_tokens.saturating_add(tok);
                    entry.parent_sessions += 1;
                }
            }
        }

        // Also include parent contexts with recorded tokens (e.g. demo data) that have no session rows
        for ctx in &state.parent_contexts {
            if ctx.total_tokens == 0 {
                continue;
            }
            if !self.usage_include_archived && state.is_issue_id_archived(&ctx.issue_id) {
                continue;
            }
            let Some(issue) = state.issue_by_id(&ctx.issue_id) else {
                continue;
            };
            if let Some(f) = rf
                && &issue.repo_id != f
            {
                continue;
            }
            let repo_name = state
                .repo_by_id(&issue.repo_id)
                .map(|r| r.name.clone())
                .unwrap_or_else(|| issue.repo_id.0.clone());

            let entry = by_issue
                .entry(ctx.issue_id.clone())
                .or_insert_with(|| IssueUsageRow {
                    issue_id: ctx.issue_id.clone(),
                    issue_key: issue.key.clone(),
                    title: issue.title.clone(),
                    repo_name,
                    status: issue.status,
                    total_tokens: 0,
                    worker_tokens: 0,
                    parent_tokens: 0,
                    worker_sessions: 0,
                    parent_sessions: 0,
                    cost_usd: 0.0,
                    usage: TokenUsage::default(),
                });
            if entry.parent_sessions == 0 && entry.parent_tokens == 0 {
                entry.parent_tokens = ctx.total_tokens;
                entry.parent_sessions = ctx.wake_count as usize;
                entry.total_tokens = entry.total_tokens.saturating_add(ctx.total_tokens);
            }
        }

        let mut rows: Vec<IssueUsageRow> = by_issue.into_values().collect();
        match self.usage_sort {
            UsageSortMode::Tokens => rows.sort_by(|a, b| {
                b.total_tokens
                    .cmp(&a.total_tokens)
                    .then_with(|| a.issue_key.cmp(&b.issue_key))
            }),
            UsageSortMode::Cost => rows.sort_by(|a, b| {
                b.cost_usd
                    .total_cmp(&a.cost_usd)
                    .then_with(|| b.total_tokens.cmp(&a.total_tokens))
                    .then_with(|| a.issue_key.cmp(&b.issue_key))
            }),
            UsageSortMode::Sessions => rows.sort_by(|a, b| {
                (b.worker_sessions + b.parent_sessions)
                    .cmp(&(a.worker_sessions + a.parent_sessions))
                    .then_with(|| b.total_tokens.cmp(&a.total_tokens))
                    .then_with(|| a.issue_key.cmp(&b.issue_key))
            }),
        }
        rows
    }
}
