use super::*;

impl App {
    pub(super) fn handle_notifications_modal_key(&mut self, key: KeyEvent) {
        let last = self.notification_history.len().saturating_sub(1);
        let Some(ActiveModal::Notifications(modal)) = &mut self.modal else {
            return;
        };
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('n') => self.modal = None,
            KeyCode::Char('j') | KeyCode::Down => modal.scroll = (modal.scroll + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up => modal.scroll = modal.scroll.saturating_sub(1),
            KeyCode::Char('g') | KeyCode::Home => modal.scroll = 0,
            KeyCode::Char('G') | KeyCode::End => modal.scroll = last,
            _ => {}
        }
    }

    /// True while a modal is capturing typed characters, so letter keys must not act as shortcuts.
    pub fn is_text_input_active(&self) -> bool {
        (self.show_help && self.help_search_editing)
            || self.search_editing
            || self.settings.is_editing()
            || matches!(self.modal, Some(ActiveModal::ParentMessage(_)))
            || matches!(&self.modal, Some(ActiveModal::Attention(m)) if m.custom_mode)
            || matches!(&self.modal, Some(ActiveModal::WorkerConfig(m)) if m.field == WorkerConfigField::Model)
            || matches!(self.review_modal, Some(ReviewModal::RequestChanges { .. }))
    }

    pub fn open_help(&mut self) {
        self.show_help = true;
        self.help_scroll = 0;
        self.help_search.clear();
        self.help_search_editing = false;
    }

    pub fn close_help(&mut self) {
        self.show_help = false;
        self.help_scroll = 0;
        self.help_search.clear();
        self.help_search_editing = false;
    }

    pub fn is_help_searching(&self) -> bool {
        !self.help_search.value.trim().is_empty()
    }

    pub fn start_help_search(&mut self) {
        self.help_search_editing = true;
        self.help_search.move_end();
    }

    pub fn clear_help_search(&mut self) {
        self.help_search.clear();
        self.help_search_editing = false;
        self.help_scroll = 0;
    }

    pub(super) fn handle_heartbeat_modal_key(&mut self, key: KeyEvent) {
        let last = self
            .backend
            .state()
            .heartbeat
            .recent_reports
            .len()
            .saturating_sub(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.modal = None,
            KeyCode::Char('r') | KeyCode::Enter => self.trigger_heartbeat(),
            KeyCode::Char('e') | KeyCode::Char(' ') => self.toggle_heartbeat_enabled(),
            KeyCode::Char('j') | KeyCode::Down => {
                if let Some(ActiveModal::Heartbeat(modal)) = &mut self.modal {
                    modal.scroll = (modal.scroll + 1).min(last);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if let Some(ActiveModal::Heartbeat(modal)) = &mut self.modal {
                    modal.scroll = modal.scroll.saturating_sub(1);
                }
            }
            KeyCode::Char('g') | KeyCode::Home => {
                if let Some(ActiveModal::Heartbeat(modal)) = &mut self.modal {
                    modal.scroll = 0;
                }
            }
            KeyCode::Char('G') | KeyCode::End => {
                if let Some(ActiveModal::Heartbeat(modal)) = &mut self.modal {
                    modal.scroll = last;
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_linear_status_modal_key(&mut self, key: KeyEvent) {
        let (len, loading) = match &self.modal {
            Some(ActiveModal::LinearStatus(modal)) => (modal.states.len(), modal.loading),
            _ => return,
        };

        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.modal = None;
            }
            KeyCode::Char('r') => {
                self.reload_linear_status_modal();
            }
            KeyCode::Char('j') | KeyCode::Down if !loading && len > 0 => {
                if let Some(ActiveModal::LinearStatus(modal)) = &mut self.modal {
                    modal.selected = (modal.selected + 1) % len;
                }
            }
            KeyCode::Char('k') | KeyCode::Up if !loading && len > 0 => {
                if let Some(ActiveModal::LinearStatus(modal)) = &mut self.modal {
                    modal.selected = (modal.selected + len - 1) % len;
                }
            }
            KeyCode::Char('g') | KeyCode::Home if !loading && len > 0 => {
                if let Some(ActiveModal::LinearStatus(modal)) = &mut self.modal {
                    modal.selected = 0;
                }
            }
            KeyCode::Char('G') | KeyCode::End if !loading && len > 0 => {
                if let Some(ActiveModal::LinearStatus(modal)) = &mut self.modal {
                    modal.selected = len - 1;
                }
            }
            KeyCode::Char(c) if !loading && c.is_ascii_digit() && c != '0' => {
                let idx = (c as usize) - ('1' as usize);
                if idx < len {
                    self.apply_linear_status_selection(idx);
                }
            }
            KeyCode::Enter if !loading && len > 0 => {
                let selected = match &self.modal {
                    Some(ActiveModal::LinearStatus(modal)) => modal.selected,
                    _ => return,
                };
                self.apply_linear_status_selection(selected);
            }
            _ => {}
        }
    }

    pub fn handle_modal_key(&mut self, key: KeyEvent) {
        match self.modal {
            Some(ActiveModal::Attention(_)) => self.handle_attention_modal_key(key),
            Some(ActiveModal::ParentMessage(_)) => self.handle_parent_message_modal_key(key),
            Some(ActiveModal::WorkerConfig(_)) => self.handle_worker_config_modal_key(key),
            Some(ActiveModal::Notifications(_)) => self.handle_notifications_modal_key(key),
            Some(ActiveModal::Heartbeat(_)) => self.handle_heartbeat_modal_key(key),
            Some(ActiveModal::ActionMenu(_)) => self.handle_action_menu_key(key),
            Some(ActiveModal::LinearStatus(_)) => self.handle_linear_status_modal_key(key),
            None => {}
        }
    }

    pub fn handle_paste(&mut self, text: &str) {
        if self.show_help {
            if self.help_search_editing {
                self.help_search.insert_str(text);
                self.help_scroll = 0;
            }
            return;
        }
        match &mut self.modal {
            Some(ActiveModal::ParentMessage(modal)) => {
                modal.input.insert_str(text);
            }
            Some(ActiveModal::Attention(modal)) if modal.custom_mode => {
                modal.custom_input.insert_str(text);
            }
            Some(ActiveModal::WorkerConfig(modal)) if modal.field == WorkerConfigField::Model => {
                modal.model_input.insert_str(text);
                modal.model_picker.filter_dirty = true;
                modal.model_picker.selected_idx = 0;
            }
            _ if self.settings.is_editing() => {
                if let Some(edit) = self.settings.editing.as_mut() {
                    edit.input.insert_str(text);
                    edit.error = None;
                    if let Some(picker) = edit.picker.as_mut() {
                        picker.filter_dirty = true;
                        picker.selected_idx = 0;
                    }
                }
            }
            _ if self.search_editing => {
                self.search.insert_str(text);
                self.on_search_changed();
            }
            _ => {
                if let Some(ReviewModal::RequestChanges { feedback, .. }) = &mut self.review_modal {
                    for c in text.chars() {
                        if c == '\r' || c == '\n' {
                            feedback.push(' ');
                        } else if !c.is_control() {
                            feedback.push(c);
                        }
                    }
                }
            }
        }
    }

    pub fn close_active_overlay(&mut self) {
        if self.show_help {
            self.close_help();
        } else if self.modal.is_some() {
            self.modal = None;
            self.modal_scroll.set(0);
        } else if self.review_modal.is_some() {
            self.review_modal = None;
            self.modal_scroll.set(0);
        } else if self.pending_prefix.is_some() {
            self.pending_prefix = None;
        }
    }

    pub fn select_attention_option(&mut self, idx: usize) {
        let Some(ActiveModal::Attention(modal)) = &self.modal else {
            return;
        };
        let attention_id = modal.attention_id.clone();
        let ans = self
            .backend
            .state()
            .attentions
            .iter()
            .find(|a| a.id == attention_id)
            .and_then(|a| a.options.get(idx))
            .cloned();
        let Some(answer) = ans else {
            return;
        };
        self.modal = None;
        self.modal_scroll.set(0);
        let t = self.t();
        match self.dispatch_command(Command::ResolveAttention {
            attention_id,
            answer,
        }) {
            Ok(()) => self.set_toast(t.toast_decision_sent()),
            Err(e) => self.set_toast(t.toast_error(e)),
        }
    }

    pub fn enter_attention_custom_reply(&mut self) {
        if let Some(ActiveModal::Attention(modal)) = &mut self.modal {
            modal.custom_mode = true;
        }
    }

    pub fn dismiss_active_attention(&mut self) {
        let Some(ActiveModal::Attention(modal)) = &self.modal else {
            return;
        };
        let attention_id = modal.attention_id.clone();
        self.modal = None;
        self.modal_scroll.set(0);
        match self.dispatch_command(Command::DismissAttention { attention_id }) {
            Ok(()) => self.set_toast("Attention dismissed"),
            Err(e) => self.set_toast(format!("Error: {e}")),
        }
    }

    pub fn select_review_modal_option(&mut self, idx: usize) {
        let Some(modal) = self.review_modal.clone() else {
            return;
        };
        match modal {
            ReviewModal::Menu {
                issue_id, actions, ..
            } => {
                if let Some(&action) = actions.get(idx) {
                    self.review_modal = None;
                    self.modal_scroll.set(0);
                    self.execute_review_menu_action(issue_id, action);
                }
            }
            ReviewModal::CreatePr { issue_id, .. } => {
                if idx <= 1 {
                    self.review_modal = None;
                    self.modal_scroll.set(0);
                    self.dispatch_create_pr(issue_id, idx == 0);
                }
            }
            ReviewModal::Approve {
                issue_id,
                warn_no_pr_on_github,
                ..
            } => {
                let max_idx = if warn_no_pr_on_github { 2 } else { 1 };
                if idx <= max_idx {
                    self.review_modal = None;
                    self.modal_scroll.set(0);
                    match (warn_no_pr_on_github, idx) {
                        (_, 0) => self.dispatch_approve(issue_id),
                        (true, 1) => self.dispatch_create_pr(issue_id, true),
                        _ => {}
                    }
                }
            }
            ReviewModal::ResolveConflicts { issue_id, .. } => {
                if idx <= 1 {
                    self.review_modal = None;
                    self.modal_scroll.set(0);
                    if idx == 0 {
                        self.dispatch_resolve_conflicts(issue_id);
                    }
                }
            }
            ReviewModal::RequestChanges { .. } => {}
        }
    }

    pub fn execute_action_menu_item(&mut self, idx: usize) {
        let items = self.action_menu_items();
        let Some(item) = items.get(idx) else {
            return;
        };
        let kind = item.kind;
        self.modal = None;
        self.execute_action(kind);
    }

    pub fn select_linear_status_option(&mut self, idx: usize) {
        self.apply_linear_status_selection(idx);
    }

    pub fn select_worker_config_harness(&mut self, idx: usize) {
        let len = AgentBackend::LIVE_HARNESSES.len();
        if idx >= len {
            return;
        }
        let harness = AgentBackend::LIVE_HARNESSES[idx];
        self.ensure_models_loaded(harness);
        let catalog = self.model_catalogs.get(harness);
        if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
            modal.field = WorkerConfigField::Harness;
            modal.select_harness_with_catalog(idx, catalog);
        }
    }

    pub fn select_worker_config_effort(&mut self, idx: usize) {
        if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal
            && idx < modal.effort_options.len()
        {
            modal.field = WorkerConfigField::Effort;
            modal.effort_idx = idx;
        }
    }

    pub fn apply_worker_config_modal(&mut self) {
        let Some(ActiveModal::WorkerConfig(modal)) = self.modal.take() else {
            return;
        };
        let harness = modal.selected_harness();
        let model = modal.model_input.value.trim().to_string();
        let effort = modal.selected_effort();
        match self.backend.dispatch(Command::SetWorkerConfig {
            harness,
            model,
            effort,
        }) {
            Ok(()) => {
                let settings = &self.backend.state().worker_settings;
                let label = settings.compact_label();
                if settings.overridden {
                    self.set_toast(format!("Worker override: {label}"));
                } else {
                    self.set_toast(format!("Worker matches config defaults ({label})"));
                }
            }
            Err(e) => self.set_toast(format!("Error: {e}")),
        }
    }

    pub fn reset_worker_config_modal(&mut self) {
        self.modal = None;
        match self.backend.dispatch(Command::ResetWorkerConfig) {
            Ok(()) => {
                let label = self.backend.state().worker_settings.compact_label();
                self.set_toast(format!("Worker reset to config defaults ({label})"));
            }
            Err(e) => self.set_toast(format!("Error: {e}")),
        }
    }

    pub(super) fn handle_attention_modal_key(&mut self, key: KeyEvent) {
        let Some(ActiveModal::Attention(modal)) = &mut self.modal else {
            return;
        };

        let options = self
            .backend
            .state()
            .attentions
            .iter()
            .find(|a| a.id == modal.attention_id)
            .map(|a| a.options.clone())
            .unwrap_or_default();

        if modal.custom_mode {
            match key.code {
                KeyCode::Esc => {
                    modal.custom_mode = false;
                }
                KeyCode::Enter => {
                    let answer = modal.custom_input.value.trim().to_string();
                    if !answer.is_empty() {
                        let attention_id = modal.attention_id.clone();
                        self.modal = None;
                        let t = self.t();
                        match self.dispatch_command(Command::ResolveAttention {
                            attention_id,
                            answer,
                        }) {
                            Ok(()) => self.set_toast(t.toast_decision_sent()),
                            Err(e) => self.set_toast(t.toast_error(e)),
                        }
                    }
                }
                _ => {
                    modal.custom_input.handle_edit_key(key);
                }
            }
            return;
        }

        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.modal = None;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if !options.is_empty() {
                    modal.selected_option = (modal.selected_option + 1).min(options.len() - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                modal.selected_option = modal.selected_option.saturating_sub(1);
            }
            KeyCode::Char('i') => {
                modal.custom_mode = true;
            }
            KeyCode::Char('x') => {
                let attention_id = modal.attention_id.clone();
                self.modal = None;
                match self.dispatch_command(Command::DismissAttention { attention_id }) {
                    Ok(()) => {
                        self.set_toast("Attention dismissed");
                    }
                    Err(e) => self.set_toast(format!("Error: {e}")),
                }
            }
            KeyCode::Char(c) if c.is_ascii_digit() && c != '0' => {
                let idx = (c as usize) - ('1' as usize);
                if let Some(ans) = options.get(idx).cloned() {
                    let attention_id = modal.attention_id.clone();
                    self.modal = None;
                    let t = self.t();
                    match self.dispatch_command(Command::ResolveAttention {
                        attention_id,
                        answer: ans,
                    }) {
                        Ok(()) => self.set_toast(t.toast_decision_sent()),
                        Err(e) => self.set_toast(t.toast_error(e)),
                    }
                }
            }
            KeyCode::Enter => {
                if let Some(ans) = options.get(modal.selected_option).cloned() {
                    let attention_id = modal.attention_id.clone();
                    self.modal = None;
                    let t = self.t();
                    match self.dispatch_command(Command::ResolveAttention {
                        attention_id,
                        answer: ans,
                    }) {
                        Ok(()) => self.set_toast(t.toast_decision_sent()),
                        Err(e) => self.set_toast(t.toast_error(e)),
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_parent_message_modal_key(&mut self, key: KeyEvent) {
        let Some(ActiveModal::ParentMessage(modal)) = &mut self.modal else {
            return;
        };

        if modal.input.handle_edit_key(key) {
            return;
        }

        match key.code {
            KeyCode::Esc => {
                self.modal = None;
            }
            KeyCode::Enter => {
                let message = modal.input.value.trim().to_string();
                if message.is_empty() {
                    return;
                }
                let parent_id = modal.parent_id.clone();
                let was_awake = self
                    .backend
                    .state()
                    .parent_context(&parent_id)
                    .is_some_and(|c| c.state == ParentState::Awake);
                let parent_label = self.issue_label_by_id(&parent_id);

                let t = self.t();
                match self.dispatch_command(Command::SendParentMessage {
                    issue_id: parent_id,
                    message,
                }) {
                    Ok(()) => {
                        if let Some(ActiveModal::ParentMessage(m)) = &mut self.modal {
                            m.input.clear();
                            m.reset_scroll();
                        }
                        if was_awake && !self.backend.is_demo() {
                            self.set_toast(t.toast_parent_message_queued(&parent_label));
                        } else {
                            self.set_toast(t.toast_parent_message_sent(&parent_label));
                        }
                    }
                    Err(e) => self.set_toast(t.toast_error(e)),
                }
            }
            KeyCode::Up => modal.scroll_up(1),
            KeyCode::Down => modal.scroll_down(1),
            KeyCode::PageUp => modal.scroll_up(modal.page_step()),
            KeyCode::PageDown => modal.scroll_down(modal.page_step()),
            _ => {}
        }
    }

    pub(super) fn handle_worker_config_modal_key(&mut self, key: KeyEvent) {
        let Some(ActiveModal::WorkerConfig(modal)) = &self.modal else {
            return;
        };
        let current_field = modal.field;
        let current_harness = modal.selected_harness();

        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('r') {
            self.modal = None;
            match self.backend.dispatch(Command::ResetWorkerConfig) {
                Ok(()) => {
                    let label = self.backend.state().worker_settings.compact_label();
                    self.set_toast(format!("Worker reset to config defaults ({label})"));
                }
                Err(e) => self.set_toast(format!("Error: {e}")),
            }
            return;
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('f') {
            self.refresh_models(current_harness);
            self.set_toast(format!("Refreshing {} models...", current_harness.label()));
            return;
        }

        match key.code {
            KeyCode::Esc => {
                self.modal = None;
                return;
            }
            KeyCode::Enter => {
                let Some(ActiveModal::WorkerConfig(modal)) = self.modal.take() else {
                    return;
                };
                let harness = modal.selected_harness();
                let model = modal.model_input.value.trim().to_string();
                let effort = modal.selected_effort();
                match self.backend.dispatch(Command::SetWorkerConfig {
                    harness,
                    model,
                    effort,
                }) {
                    Ok(()) => {
                        let settings = &self.backend.state().worker_settings;
                        let label = settings.compact_label();
                        if settings.overridden {
                            self.set_toast(format!("Worker override: {label}"));
                        } else {
                            self.set_toast(format!("Worker matches config defaults ({label})"));
                        }
                    }
                    Err(e) => self.set_toast(format!("Error: {e}")),
                }
                return;
            }
            KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => {
                if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
                    modal.field = modal.field.prev();
                }
                return;
            }
            KeyCode::BackTab => {
                if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
                    modal.field = modal.field.prev();
                }
                return;
            }
            KeyCode::Tab => {
                if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
                    modal.field = modal.field.next();
                }
                return;
            }
            KeyCode::Up if current_field != WorkerConfigField::Model => {
                if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
                    modal.field = modal.field.prev();
                }
                return;
            }
            KeyCode::Down if current_field != WorkerConfigField::Model => {
                if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
                    modal.field = modal.field.next();
                }
                return;
            }
            _ => {}
        }

        match current_field {
            WorkerConfigField::Harness => match key.code {
                KeyCode::Left | KeyCode::Char('h') => {
                    let len = AgentBackend::LIVE_HARNESSES.len();
                    let next_idx = match &self.modal {
                        Some(ActiveModal::WorkerConfig(m)) => (m.harness_idx + len - 1) % len,
                        _ => return,
                    };
                    let next_harness = AgentBackend::LIVE_HARNESSES[next_idx];
                    self.ensure_models_loaded(next_harness);
                    let catalog = self.model_catalogs.get(next_harness);
                    if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
                        modal.select_harness_with_catalog(next_idx, catalog);
                    }
                }
                KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                    let len = AgentBackend::LIVE_HARNESSES.len();
                    let next_idx = match &self.modal {
                        Some(ActiveModal::WorkerConfig(m)) => (m.harness_idx + 1) % len,
                        _ => return,
                    };
                    let next_harness = AgentBackend::LIVE_HARNESSES[next_idx];
                    self.ensure_models_loaded(next_harness);
                    let catalog = self.model_catalogs.get(next_harness);
                    if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
                        modal.select_harness_with_catalog(next_idx, catalog);
                    }
                }
                KeyCode::Char('j') => {
                    if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
                        modal.field = modal.field.next();
                    }
                }
                KeyCode::Char('k') => {
                    if let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal {
                        modal.field = modal.field.prev();
                    }
                }
                _ => {}
            },
            WorkerConfigField::Model => {
                let catalog = self.model_catalogs.get(current_harness);
                let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal else {
                    return;
                };
                match key.code {
                    KeyCode::Down | KeyCode::Char('n')
                        if key.code == KeyCode::Down
                            || key.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        let items = modal.model_picker.items(&modal.model_input.value, catalog);
                        if modal.model_picker.move_down(items.len()) {
                            if let Some(item) = items.get(modal.model_picker.selected_idx) {
                                modal.model_input.clear();
                                modal.model_input.insert_str(item.value());
                                modal.model_picker.filter_dirty = false;
                            }
                        } else if key.code == KeyCode::Down {
                            modal.field = modal.field.next();
                        }
                    }
                    KeyCode::Up | KeyCode::Char('p')
                        if key.code == KeyCode::Up
                            || key.modifiers.contains(KeyModifiers::CONTROL) =>
                    {
                        let items = modal.model_picker.items(&modal.model_input.value, catalog);
                        if modal.model_picker.move_up() {
                            if let Some(item) = items.get(modal.model_picker.selected_idx) {
                                modal.model_input.clear();
                                modal.model_input.insert_str(item.value());
                                modal.model_picker.filter_dirty = false;
                            }
                        } else if key.code == KeyCode::Up {
                            modal.field = modal.field.prev();
                        }
                    }
                    _ => {
                        if modal.model_input.handle_edit_key(key) {
                            modal.model_picker.filter_dirty = true;
                            modal.model_picker.selected_idx = 0;
                        }
                    }
                }
            }
            WorkerConfigField::Effort => {
                let Some(ActiveModal::WorkerConfig(modal)) = &mut self.modal else {
                    return;
                };
                match key.code {
                    KeyCode::Left | KeyCode::Char('h') => {
                        let len = modal.effort_options.len();
                        modal.effort_idx = (modal.effort_idx + len - 1) % len;
                    }
                    KeyCode::Right | KeyCode::Char('l') | KeyCode::Char(' ') => {
                        modal.effort_idx = (modal.effort_idx + 1) % modal.effort_options.len();
                    }
                    KeyCode::Char('j') => modal.field = modal.field.next(),
                    KeyCode::Char('k') => modal.field = modal.field.prev(),
                    _ => {}
                }
            }
        }
    }

    pub fn handle_review_modal_key(&mut self, key: KeyEvent) {
        let Some(modal) = self.review_modal.clone() else {
            return;
        };

        match modal {
            ReviewModal::Menu {
                issue_id,
                actions,
                selected_option,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.review_modal = None,
                KeyCode::Char('j') | KeyCode::Down => {
                    let max_idx = actions.len().saturating_sub(1);
                    self.review_modal = Some(ReviewModal::Menu {
                        issue_id,
                        actions,
                        selected_option: (selected_option + 1).min(max_idx),
                    });
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.review_modal = Some(ReviewModal::Menu {
                        issue_id,
                        actions,
                        selected_option: selected_option.saturating_sub(1),
                    });
                }
                KeyCode::Char(c) if c.is_ascii_digit() && c != '0' => {
                    let idx = (c as usize) - ('1' as usize);
                    if let Some(&action) = actions.get(idx) {
                        self.review_modal = None;
                        self.execute_review_menu_action(issue_id, action);
                    }
                }
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    if let Some(action) = actions.iter().copied().find(|a| a.shortcut_key() == c) {
                        self.review_modal = None;
                        self.execute_review_menu_action(issue_id, action);
                    }
                }
                KeyCode::Enter => {
                    if let Some(&action) = actions.get(selected_option) {
                        self.review_modal = None;
                        self.execute_review_menu_action(issue_id, action);
                    }
                }
                _ => {}
            },
            ReviewModal::CreatePr {
                issue_id,
                selected_option,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.review_modal = None,
                KeyCode::Char('j') | KeyCode::Down => {
                    self.review_modal = Some(ReviewModal::CreatePr {
                        issue_id,
                        selected_option: (selected_option + 1).min(1),
                    });
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.review_modal = Some(ReviewModal::CreatePr {
                        issue_id,
                        selected_option: selected_option.saturating_sub(1),
                    });
                }
                KeyCode::Char('1') => {
                    self.review_modal = None;
                    self.dispatch_create_pr(issue_id, true);
                }
                KeyCode::Char('2') => {
                    self.review_modal = None;
                    self.dispatch_create_pr(issue_id, false);
                }
                KeyCode::Enter => {
                    self.review_modal = None;
                    self.dispatch_create_pr(issue_id, selected_option == 0);
                }
                _ => {}
            },
            ReviewModal::Approve {
                issue_id,
                selected_option,
                warn_no_pr_on_github,
            } => {
                let max_idx = if warn_no_pr_on_github { 2 } else { 1 };
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => self.review_modal = None,
                    KeyCode::Char('j') | KeyCode::Down => {
                        self.review_modal = Some(ReviewModal::Approve {
                            issue_id,
                            selected_option: (selected_option + 1).min(max_idx),
                            warn_no_pr_on_github,
                        });
                    }
                    KeyCode::Char('k') | KeyCode::Up => {
                        self.review_modal = Some(ReviewModal::Approve {
                            issue_id,
                            selected_option: selected_option.saturating_sub(1),
                            warn_no_pr_on_github,
                        });
                    }
                    KeyCode::Char('1') => {
                        self.review_modal = None;
                        self.dispatch_approve(issue_id);
                    }
                    KeyCode::Char('2') => {
                        self.review_modal = None;
                        if warn_no_pr_on_github {
                            self.dispatch_create_pr(issue_id, true);
                        }
                    }
                    KeyCode::Char('3') if warn_no_pr_on_github => {
                        self.review_modal = None;
                    }
                    KeyCode::Enter => {
                        self.review_modal = None;
                        match (warn_no_pr_on_github, selected_option) {
                            (_, 0) => self.dispatch_approve(issue_id),
                            (true, 1) => self.dispatch_create_pr(issue_id, true),
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            ReviewModal::RequestChanges {
                issue_id,
                mut feedback,
            } => match key.code {
                KeyCode::Esc => self.review_modal = None,
                KeyCode::Backspace => {
                    feedback.pop();
                    self.review_modal = Some(ReviewModal::RequestChanges { issue_id, feedback });
                }
                KeyCode::Enter => {
                    let trimmed = feedback.trim().to_string();
                    if !trimmed.is_empty() {
                        self.review_modal = None;
                        let t = self.t();
                        match self.backend.dispatch(Command::RequestChanges {
                            issue_id,
                            feedback: trimmed,
                        }) {
                            Ok(()) => {
                                self.invalidate_diff_cache();
                                self.clamp_selections();
                                self.set_toast(t.toast_review_feedback_sent());
                            }
                            Err(e) => self.set_toast(t.toast_error(e)),
                        }
                    }
                }
                KeyCode::Char(c) => {
                    feedback.push(c);
                    self.review_modal = Some(ReviewModal::RequestChanges { issue_id, feedback });
                }
                _ => {}
            },
            ReviewModal::ResolveConflicts {
                issue_id,
                base_branch,
                conflict_files,
                trigger_error,
                selected_option,
            } => match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.review_modal = None,
                KeyCode::Char('j') | KeyCode::Down => {
                    self.review_modal = Some(ReviewModal::ResolveConflicts {
                        issue_id,
                        base_branch,
                        conflict_files,
                        trigger_error,
                        selected_option: (selected_option + 1).min(1),
                    });
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    self.review_modal = Some(ReviewModal::ResolveConflicts {
                        issue_id,
                        base_branch,
                        conflict_files,
                        trigger_error,
                        selected_option: selected_option.saturating_sub(1),
                    });
                }
                KeyCode::Char('1') => {
                    self.review_modal = None;
                    self.dispatch_resolve_conflicts(issue_id);
                }
                KeyCode::Char('2') => {
                    self.review_modal = None;
                }
                KeyCode::Enter => {
                    self.review_modal = None;
                    if selected_option == 0 {
                        self.dispatch_resolve_conflicts(issue_id);
                    }
                }
                _ => {}
            },
        }
    }
}
