use crate::app::TextInput;
use crate::model_picker::ModelPickerState;
use anyhow::Result;
use kura_core::{
    AgentBackend, HarnessPurpose, KuraConfig, LinearWorkspaceConfig, LocalMergeStrategy,
    ModelCatalog, PrCreationMode, RepoConfig, ReviewMode, ReviewOwner, SandboxBackendKind,
    normalize_skill_name,
};
use std::cell::Cell;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Agents,
    Harnesses,
    Review,
    Heartbeat,
    Knowledge,
    Linear,
    Repositories,
    Sandbox,
    Storage,
}

impl SettingsSection {
    pub const ALL: [Self; 10] = [
        Self::General,
        Self::Agents,
        Self::Harnesses,
        Self::Review,
        Self::Heartbeat,
        Self::Knowledge,
        Self::Linear,
        Self::Repositories,
        Self::Sandbox,
        Self::Storage,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Agents => "Agents",
            Self::Harnesses => "Harnesses",
            Self::Review => "Review",
            Self::Heartbeat => "Heartbeat",
            Self::Knowledge => "Knowledge",
            Self::Linear => "Linear",
            Self::Repositories => "Repositories",
            Self::Sandbox => "Sandbox",
            Self::Storage => "Storage",
        }
    }

    pub fn table_hint(self) -> &'static str {
        match self {
            Self::General => "top-level & [ui]",
            Self::Agents => "[agents.*]",
            Self::Harnesses => "[claude] / [antigravity] / [codex] / [grok]",
            Self::Review => "[review]",
            Self::Heartbeat => "[heartbeat]",
            Self::Knowledge => "[knowledge]",
            Self::Linear => "[linear]",
            Self::Repositories => "[[repos]]",
            Self::Sandbox => "[sandbox]",
            Self::Storage => "[storage]",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsPaneFocus {
    Sections,
    Fields,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFieldKind {
    Bool,
    Enum,
    Text,
    OptionalText,
    ModelPicker,
    Usize,
    OptionalUsize,
    U32,
    U64,
    OptionalF64,
    StringList,
    /// Optional list/override where empty inherits default and `none` disables.
    WorkspaceFilter,
}

impl SettingsFieldKind {
    pub fn hint(self) -> &'static str {
        match self {
            Self::Bool => "Enter / Space to toggle",
            Self::Enum => "Enter / Space to cycle options",
            Self::Text => "Enter to edit text",
            Self::OptionalText => "Enter to edit (empty = default)",
            Self::ModelPicker => "Enter to pick model or type custom (empty = default)",
            Self::Usize => "Enter to edit integer (>= 0)",
            Self::OptionalUsize => "Enter to edit integer (empty = default)",
            Self::U32 => "Enter to edit integer (>= 0)",
            Self::U64 => "Enter to edit seconds (0 = disabled)",
            Self::OptionalF64 => "Enter to edit USD amount (empty = unlimited)",
            Self::StringList => "Enter to edit comma-separated list (empty clears)",
            Self::WorkspaceFilter => "Enter to edit (empty = inherit, \"none\" = disable)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFieldId {
    // General (top-level & [ui])
    Harness,
    MaxConcurrentWorkers,
    ParentMaxDecisions,
    AssessBeforeHuman,
    UiLanguage,
    AgentLanguage,
    UiShowBacklog,

    // Agents (role-based: [agents.<role>] & [skills])
    AgentHarness(HarnessPurpose),
    AgentModel(HarnessPurpose),
    AgentEffort(HarnessPurpose),
    AgentSkill(HarnessPurpose),

    // Harnesses (CLI-level runtime settings)
    ClaudeBinary,
    ClaudePermissionMode,
    ClaudeWorkerMaxBudgetUsd,
    ClaudeSandboxProfile,

    AntigravityBinary,
    AntigravityMode,
    AntigravityDangerouslySkipPermissions,
    AntigravitySandboxProfile,

    CodexBinary,
    CodexSandbox,
    CodexSandboxProfile,

    GrokBinary,
    GrokPermissionMode,
    GrokSandboxProfile,

    // Review ([review])
    ReviewMode,
    ReviewOwner,
    ReviewPrCreation,
    ReviewLocalMergeStrategy,
    ReviewCleanupWorktree,
    ReviewAutoReview,
    ReviewMaxAutoFixRounds,
    ReviewPrPollIntervalSecs,
    ReviewViewerCommand,
    ReviewPrViewerCommand,
    ReviewRuiEnabled,
    ReviewRuiSocketPath,

    // Heartbeat ([heartbeat])
    HeartbeatEnabled,
    HeartbeatIntervalSecs,
    HeartbeatSkipWhenIdle,
    HeartbeatAutoStartTodo,
    HeartbeatMaxHistory,

    // Knowledge ([knowledge])
    KnowledgeEnabled,
    KnowledgeDir,
    KnowledgeInjectMaxChars,
    KnowledgeAutoExtract,
    KnowledgeConsolidateEnabled,
    KnowledgeConsolidateIntervalSecs,
    KnowledgeConsolidateMinEntries,
    KnowledgeModel,
    KnowledgeEffort,

    // Linear ([linear], [linear.comments], [linear.workspaces.<name>])
    LinearApiKeyEnv,
    LinearLabel,
    LinearAssignee,
    LinearSyncIntervalSecs,
    LinearAutoStartInProgress,
    LinearCommentsEnabled,
    LinearCommentsOnWorkerCompleted,
    LinearCommentsOnPrCreated,
    LinearCommentsOnReviewCompleted,
    LinearCommentsOnApproved,
    LinearWorkspaceName(usize),
    LinearWorkspaceApiKeyEnv(usize),
    LinearWorkspaceLabel(usize),
    LinearWorkspaceAssignee(usize),

    // Repositories ([[repos]])
    RepoId(usize),
    RepoName(usize),
    RepoPath(usize),
    RepoDefaultBranch(usize),
    RepoLinearWorkspace(usize),
    RepoLinearTeam(usize),
    RepoLinearLabel(usize),
    RepoReviewMode(usize),
    RepoReviewOwner(usize),
    RepoPrCreation(usize),
    RepoAutoReview(usize),
    RepoHarness(usize),
    RepoHarnessesParent(usize),
    RepoHarnessesPlanner(usize),
    RepoHarnessesWorker(usize),
    RepoHarnessesReview(usize),
    RepoHarnessesConflict(usize),
    RepoHarnessesPrDraft(usize),
    RepoSkill(usize, HarnessPurpose),

    // Sandbox ([sandbox] & [sandbox.hyperlight])
    SandboxBackend,
    SandboxBinary,
    SandboxProfile,
    SandboxAllowDirs,
    SandboxExtraArgs,
    SandboxHyperlightRuntime,
    SandboxHyperlightInitrd,
    SandboxHyperlightSnapshot,
    SandboxHyperlightNetwork,
    SandboxHyperlightNetAllow,
    SandboxHyperlightScratchMb,
    SandboxHyperlightGuestWorkdir,
    SandboxHyperlightEnvPassthrough,

    // Storage ([storage])
    StorageDbPath,
    StorageWorktreeRoot,
    StorageSocketPath,
    StorageDaemonLogPath,
}

impl SettingsFieldId {
    pub fn repo_index(self) -> Option<usize> {
        match self {
            Self::RepoId(i)
            | Self::RepoName(i)
            | Self::RepoPath(i)
            | Self::RepoDefaultBranch(i)
            | Self::RepoLinearWorkspace(i)
            | Self::RepoLinearTeam(i)
            | Self::RepoLinearLabel(i)
            | Self::RepoReviewMode(i)
            | Self::RepoReviewOwner(i)
            | Self::RepoPrCreation(i)
            | Self::RepoAutoReview(i)
            | Self::RepoHarness(i)
            | Self::RepoHarnessesParent(i)
            | Self::RepoHarnessesPlanner(i)
            | Self::RepoHarnessesWorker(i)
            | Self::RepoHarnessesReview(i)
            | Self::RepoHarnessesConflict(i)
            | Self::RepoHarnessesPrDraft(i)
            | Self::RepoSkill(i, _) => Some(i),
            _ => None,
        }
    }

    pub fn linear_workspace_index(self) -> Option<usize> {
        match self {
            Self::LinearWorkspaceName(i)
            | Self::LinearWorkspaceApiKeyEnv(i)
            | Self::LinearWorkspaceLabel(i)
            | Self::LinearWorkspaceAssignee(i) => Some(i),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SettingsField {
    pub id: SettingsFieldId,
    pub key: String,
    pub group: Option<String>,
    pub description: &'static str,
    pub kind: SettingsFieldKind,
    pub value_display: String,
    pub edit_seed: String,
    pub modified: bool,
    pub restart_required: bool,
}

#[derive(Debug, Clone)]
pub struct SettingsFieldEdit {
    pub field_id: SettingsFieldId,
    pub key: String,
    pub kind: SettingsFieldKind,
    pub input: TextInput,
    pub picker: Option<ModelPickerState>,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SaveOutcome {
    pub persisted_to_disk: bool,
    pub restart_notes: Vec<&'static str>,
}

pub struct SettingsState {
    pub config_path: Option<PathBuf>,
    pub saved: KuraConfig,
    pub draft: KuraConfig,
    pub section_idx: usize,
    pub field_idx: usize,
    pub focus: SettingsPaneFocus,
    pub editing: Option<SettingsFieldEdit>,
    pub field_scroll: Cell<usize>,
}

impl SettingsState {
    pub fn new(config_path: Option<PathBuf>, config: KuraConfig) -> Self {
        Self {
            config_path,
            saved: config.clone(),
            draft: config,
            section_idx: 0,
            field_idx: 0,
            focus: SettingsPaneFocus::Fields,
            editing: None,
            field_scroll: Cell::new(0),
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.draft != self.saved
    }

    pub fn is_editing(&self) -> bool {
        self.editing.is_some()
    }

    pub fn current_section(&self) -> SettingsSection {
        SettingsSection::ALL
            .get(self.section_idx)
            .copied()
            .unwrap_or(SettingsSection::General)
    }

    pub fn section_is_dirty(&self, section: SettingsSection) -> bool {
        let d = &self.draft;
        let s = &self.saved;
        match section {
            SettingsSection::General => {
                d.harness != s.harness
                    || d.max_concurrent_workers() != s.max_concurrent_workers()
                    || d.max_concurrent_workers != s.max_concurrent_workers
                    || d.parent_max_decisions() != s.parent_max_decisions()
                    || d.parent_max_decisions != s.parent_max_decisions
                    || d.assess_before_human != s.assess_before_human
                    || d.agent_language != s.agent_language
                    || d.ui != s.ui
            }
            SettingsSection::Agents => {
                d.agents != s.agents
                    || d.harnesses != s.harnesses
                    || HarnessPurpose::ALL.into_iter().any(|p| {
                        d.resolved_role(p) != s.resolved_role(p)
                            || d.explicit_role_model(p) != s.explicit_role_model(p)
                            || d.explicit_role_effort(p) != s.explicit_role_effort(p)
                    })
            }
            SettingsSection::Harnesses => {
                d.claude.binary != s.claude.binary
                    || d.claude.permission_mode != s.claude.permission_mode
                    || d.claude.worker_max_budget_usd != s.claude.worker_max_budget_usd
                    || d.claude.sandbox_profile != s.claude.sandbox_profile
                    || d.antigravity.binary != s.antigravity.binary
                    || d.antigravity.mode != s.antigravity.mode
                    || d.antigravity.dangerously_skip_permissions
                        != s.antigravity.dangerously_skip_permissions
                    || d.antigravity.sandbox_profile != s.antigravity.sandbox_profile
                    || d.codex.binary != s.codex.binary
                    || d.codex.sandbox != s.codex.sandbox
                    || d.codex.sandbox_profile != s.codex.sandbox_profile
                    || d.grok.binary != s.grok.binary
                    || d.grok.permission_mode != s.grok.permission_mode
                    || d.grok.sandbox_profile != s.grok.sandbox_profile
            }
            SettingsSection::Review => d.review != s.review,
            SettingsSection::Heartbeat => {
                d.heartbeat.enabled != s.heartbeat.enabled
                    || d.heartbeat.interval_secs != s.heartbeat.interval_secs
                    || d.heartbeat.skip_when_idle != s.heartbeat.skip_when_idle
                    || d.heartbeat.auto_start_todo != s.heartbeat.auto_start_todo
                    || d.heartbeat.max_history != s.heartbeat.max_history
            }
            SettingsSection::Knowledge => d.knowledge != s.knowledge,
            SettingsSection::Linear => d.linear != s.linear,
            SettingsSection::Repositories => d.repos != s.repos,
            SettingsSection::Sandbox => d.sandbox != s.sandbox,
            SettingsSection::Storage => d.storage != s.storage,
        }
    }

    pub fn restart_required_changes(&self) -> Vec<&'static str> {
        self.saved.restart_required_changes(&self.draft)
    }

    pub fn current_fields(&self) -> Vec<SettingsField> {
        self.fields_for_section(self.current_section())
    }

    pub fn selected_field(&self) -> Option<SettingsField> {
        let fields = self.current_fields();
        fields.get(self.field_idx).cloned()
    }

    pub fn selected_repo_index(&self) -> Option<usize> {
        if self.current_section() != SettingsSection::Repositories {
            return None;
        }
        self.selected_field().and_then(|f| f.id.repo_index())
    }

    pub fn selected_linear_workspace_index(&self) -> Option<usize> {
        if self.current_section() != SettingsSection::Linear {
            return None;
        }
        self.selected_field()
            .and_then(|f| f.id.linear_workspace_index())
    }

    pub fn clamp(&mut self) {
        self.section_idx = self.section_idx.min(SettingsSection::ALL.len() - 1);
        let len = self.current_fields().len();
        if len == 0 {
            self.field_idx = 0;
        } else {
            self.field_idx = self.field_idx.min(len - 1);
        }
    }

    pub fn select_section(&mut self, idx: usize) {
        let next = idx.min(SettingsSection::ALL.len() - 1);
        if self.section_idx != next {
            self.section_idx = next;
            self.field_idx = 0;
            self.field_scroll.set(0);
        }
        self.clamp();
    }

    pub fn move_down(&mut self) {
        match self.focus {
            SettingsPaneFocus::Sections => {
                if self.section_idx + 1 < SettingsSection::ALL.len() {
                    self.select_section(self.section_idx + 1);
                }
            }
            SettingsPaneFocus::Fields => {
                let len = self.current_fields().len();
                if len > 0 && self.field_idx + 1 < len {
                    self.field_idx += 1;
                }
            }
        }
    }

    pub fn move_up(&mut self) {
        match self.focus {
            SettingsPaneFocus::Sections => {
                if self.section_idx > 0 {
                    self.select_section(self.section_idx - 1);
                }
            }
            SettingsPaneFocus::Fields => {
                self.field_idx = self.field_idx.saturating_sub(1);
            }
        }
    }

    pub fn move_top(&mut self) {
        match self.focus {
            SettingsPaneFocus::Sections => self.select_section(0),
            SettingsPaneFocus::Fields => self.field_idx = 0,
        }
    }

    pub fn move_bottom(&mut self) {
        match self.focus {
            SettingsPaneFocus::Sections => self.select_section(SettingsSection::ALL.len() - 1),
            SettingsPaneFocus::Fields => {
                let len = self.current_fields().len();
                self.field_idx = len.saturating_sub(1);
            }
        }
    }

    pub fn focus_sections(&mut self) {
        self.focus = SettingsPaneFocus::Sections;
    }

    pub fn focus_fields(&mut self) {
        self.focus = SettingsPaneFocus::Fields;
        self.clamp();
    }

    pub fn model_field_backend(&self, id: SettingsFieldId) -> Option<AgentBackend> {
        match id {
            SettingsFieldId::AgentModel(purpose) => Some(self.draft.harness_for(purpose)),
            SettingsFieldId::KnowledgeModel => Some(self.draft.harness_for(HarnessPurpose::Parent)),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn activate_selected(&mut self) {
        self.activate_selected_with_catalog(|_| None);
    }

    pub fn activate_selected_with_catalog<'a, F>(
        &mut self,
        lookup_catalog: F,
    ) -> Option<AgentBackend>
    where
        F: FnOnce(AgentBackend) -> Option<&'a ModelCatalog>,
    {
        if self.focus == SettingsPaneFocus::Sections {
            self.focus_fields();
            return None;
        }
        let field = self.selected_field()?;
        match field.kind {
            SettingsFieldKind::Bool => {
                self.toggle_bool(field.id);
                self.clamp();
                None
            }
            SettingsFieldKind::Enum => {
                self.cycle_enum(field.id, true);
                self.clamp();
                None
            }
            SettingsFieldKind::ModelPicker => {
                let backend = self
                    .model_field_backend(field.id)
                    .unwrap_or(self.draft.harness);
                let catalog = lookup_catalog(backend);
                let mut input = TextInput::new();
                input.insert_str(&field.edit_seed);
                let picker = ModelPickerState::new(backend, &field.edit_seed, catalog);
                self.editing = Some(SettingsFieldEdit {
                    field_id: field.id,
                    key: field.key,
                    kind: field.kind,
                    input,
                    picker: Some(picker),
                    error: None,
                });
                Some(backend)
            }
            SettingsFieldKind::Text
            | SettingsFieldKind::OptionalText
            | SettingsFieldKind::Usize
            | SettingsFieldKind::OptionalUsize
            | SettingsFieldKind::U32
            | SettingsFieldKind::U64
            | SettingsFieldKind::OptionalF64
            | SettingsFieldKind::StringList
            | SettingsFieldKind::WorkspaceFilter => {
                let mut input = TextInput::new();
                input.insert_str(&field.edit_seed);
                self.editing = Some(SettingsFieldEdit {
                    field_id: field.id,
                    key: field.key,
                    kind: field.kind,
                    input,
                    picker: None,
                    error: None,
                });
                None
            }
        }
    }

    pub fn cancel_edit(&mut self) {
        self.editing = None;
    }

    #[cfg(test)]
    pub fn commit_edit(&mut self) -> bool {
        let Some(edit) = self.editing.as_mut() else {
            return false;
        };
        let field_id = edit.field_id;
        let raw = edit.input.value.clone();
        self.apply_edit_value(field_id, &raw)
    }

    pub fn commit_edit_with_catalog<'a, F>(&mut self, lookup_catalog: F) -> bool
    where
        F: FnOnce(AgentBackend) -> Option<&'a ModelCatalog>,
    {
        let Some(edit) = self.editing.as_mut() else {
            return false;
        };
        let field_id = edit.field_id;
        let raw = if let Some(picker) = &edit.picker {
            let catalog = lookup_catalog(picker.backend);
            picker
                .selected_item(&edit.input.value, catalog)
                .map(|item| item.value().to_string())
                .unwrap_or_else(|| edit.input.value.clone())
        } else {
            edit.input.value.clone()
        };
        self.apply_edit_value(field_id, &raw)
    }

    fn apply_edit_value(&mut self, field_id: SettingsFieldId, raw: &str) -> bool {
        match apply_text_value(&mut self.draft, field_id, raw) {
            Ok(renamed_ws) => {
                self.editing = None;
                if let Some(new_name) = renamed_ws
                    && let Some(new_idx) = self
                        .draft
                        .linear
                        .workspaces
                        .keys()
                        .position(|k| k == &new_name)
                    && let Some(pos) = self
                        .current_fields()
                        .iter()
                        .position(|f| f.id == SettingsFieldId::LinearWorkspaceName(new_idx))
                {
                    self.field_idx = pos;
                }
                self.clamp();
                true
            }
            Err(msg) => {
                if let Some(edit) = self.editing.as_mut() {
                    edit.error = Some(msg);
                }
                false
            }
        }
    }

    pub fn add_repo(&mut self) {
        let idx = self.draft.repos.len() + 1;
        let id = format!("repo-{idx}");
        self.draft.repos.push(RepoConfig {
            id: id.clone(),
            name: id,
            path: ".".into(),
            default_branch: "main".into(),
            linear_team: "ENG".into(),
            ..Default::default()
        });
        let repo_section_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Repositories)
            .unwrap_or(0);
        self.section_idx = repo_section_idx;
        self.focus = SettingsPaneFocus::Fields;
        let new_repo_idx = self.draft.repos.len() - 1;
        if let Some(pos) = self
            .current_fields()
            .iter()
            .position(|f| f.id == SettingsFieldId::RepoId(new_repo_idx))
        {
            self.field_idx = pos;
        }
        self.clamp();
    }

    pub fn delete_selected_repo(&mut self) -> Option<String> {
        let idx = self.selected_repo_index()?;
        if idx >= self.draft.repos.len() {
            return None;
        }
        let removed = self.draft.repos.remove(idx);
        self.clamp();
        Some(removed.name)
    }

    pub fn add_linear_workspace(&mut self) -> String {
        let mut n = self.draft.linear.workspaces.len() + 1;
        let name = loop {
            let candidate = format!("workspace-{n}");
            if !self.draft.linear.workspaces.contains_key(&candidate) {
                break candidate;
            }
            n += 1;
        };
        let env_var = format!(
            "LINEAR_{}_API_KEY",
            name.to_ascii_uppercase().replace('-', "_")
        );
        self.draft.linear.workspaces.insert(
            name.clone(),
            LinearWorkspaceConfig {
                api_key: None,
                api_key_env: Some(env_var),
                label: None,
                assignee: None,
            },
        );
        let linear_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Linear)
            .unwrap_or(0);
        self.section_idx = linear_idx;
        self.focus = SettingsPaneFocus::Fields;
        if let Some(ws_pos) = self.draft.linear.workspaces.keys().position(|k| k == &name)
            && let Some(pos) = self
                .current_fields()
                .iter()
                .position(|f| f.id == SettingsFieldId::LinearWorkspaceName(ws_pos))
        {
            self.field_idx = pos;
        }
        self.clamp();
        name
    }

    pub fn delete_selected_linear_workspace(&mut self) -> Option<String> {
        let idx = self.selected_linear_workspace_index()?;
        let key = self.draft.linear.workspaces.keys().nth(idx)?.clone();
        self.draft.linear.workspaces.remove(&key);
        self.clamp();
        Some(key)
    }

    pub fn discard_changes(&mut self) {
        self.draft = self.saved.clone();
        self.editing = None;
        self.clamp();
    }

    pub fn save_to_disk(&mut self) -> Result<SaveOutcome> {
        let restart_notes = self.saved.restart_required_changes(&self.draft);
        if let Some(path) = &self.config_path {
            self.draft.save_preserving_comments(path)?;
            self.saved = self.draft.clone();
            Ok(SaveOutcome {
                persisted_to_disk: true,
                restart_notes,
            })
        } else {
            self.saved = self.draft.clone();
            Ok(SaveOutcome {
                persisted_to_disk: false,
                restart_notes,
            })
        }
    }

    pub fn reload_from_disk(&mut self) -> Result<bool> {
        let Some(path) = &self.config_path else {
            return Ok(false);
        };
        let loaded = KuraConfig::load(path)?;
        let changed = loaded != self.saved || loaded != self.draft;
        self.saved = loaded.clone();
        self.draft = loaded;
        self.editing = None;
        self.clamp();
        Ok(changed)
    }

    fn toggle_bool(&mut self, id: SettingsFieldId) {
        match id {
            SettingsFieldId::AssessBeforeHuman => {
                self.draft.assess_before_human = !self.draft.assess_before_human;
            }
            SettingsFieldId::UiShowBacklog => {
                self.draft.ui.show_backlog = !self.draft.ui.show_backlog;
            }
            SettingsFieldId::AntigravityDangerouslySkipPermissions => {
                self.draft.antigravity.dangerously_skip_permissions =
                    !self.draft.antigravity.dangerously_skip_permissions;
            }
            SettingsFieldId::ReviewCleanupWorktree => {
                self.draft.review.cleanup_worktree_on_approve =
                    !self.draft.review.cleanup_worktree_on_approve;
            }
            SettingsFieldId::ReviewAutoReview => {
                self.draft.review.auto_review = !self.draft.review.auto_review;
            }
            SettingsFieldId::ReviewRuiEnabled => {
                self.draft.review.rui_enabled = !self.draft.review.rui_enabled;
            }
            SettingsFieldId::HeartbeatEnabled => {
                self.draft.heartbeat.enabled = !self.draft.heartbeat.enabled;
            }
            SettingsFieldId::HeartbeatSkipWhenIdle => {
                self.draft.heartbeat.skip_when_idle = !self.draft.heartbeat.skip_when_idle;
            }
            SettingsFieldId::HeartbeatAutoStartTodo => {
                self.draft.heartbeat.auto_start_todo = !self.draft.heartbeat.auto_start_todo;
            }
            SettingsFieldId::KnowledgeEnabled => {
                self.draft.knowledge.enabled = !self.draft.knowledge.enabled;
            }
            SettingsFieldId::KnowledgeAutoExtract => {
                self.draft.knowledge.auto_extract = !self.draft.knowledge.auto_extract;
            }
            SettingsFieldId::KnowledgeConsolidateEnabled => {
                self.draft.knowledge.consolidate_enabled =
                    !self.draft.knowledge.consolidate_enabled;
            }
            SettingsFieldId::LinearAutoStartInProgress => {
                self.draft.linear.auto_start_in_progress =
                    !self.draft.linear.auto_start_in_progress;
            }
            SettingsFieldId::LinearCommentsEnabled => {
                self.draft.linear.comments.enabled = !self.draft.linear.comments.enabled;
            }
            SettingsFieldId::LinearCommentsOnWorkerCompleted => {
                self.draft.linear.comments.on_worker_completed =
                    !self.draft.linear.comments.on_worker_completed;
            }
            SettingsFieldId::LinearCommentsOnPrCreated => {
                self.draft.linear.comments.on_pr_created =
                    !self.draft.linear.comments.on_pr_created;
            }
            SettingsFieldId::LinearCommentsOnReviewCompleted => {
                self.draft.linear.comments.on_review_completed =
                    !self.draft.linear.comments.on_review_completed;
            }
            SettingsFieldId::LinearCommentsOnApproved => {
                self.draft.linear.comments.on_approved = !self.draft.linear.comments.on_approved;
            }
            SettingsFieldId::SandboxHyperlightNetwork => {
                self.draft.sandbox.hyperlight.network = !self.draft.sandbox.hyperlight.network;
            }
            _ => {}
        }
    }

    fn cycle_enum(&mut self, id: SettingsFieldId, forward: bool) {
        match id {
            SettingsFieldId::Harness => {
                const OPTIONS: [AgentBackend; 4] = [
                    AgentBackend::ClaudeCode,
                    AgentBackend::Antigravity,
                    AgentBackend::Codex,
                    AgentBackend::GrokBuild,
                ];
                let idx = OPTIONS
                    .iter()
                    .position(|b| *b == self.draft.harness)
                    .unwrap_or(0);
                let next = if forward {
                    (idx + 1) % OPTIONS.len()
                } else {
                    (idx + OPTIONS.len() - 1) % OPTIONS.len()
                };
                self.draft.harness = OPTIONS[next];
            }
            SettingsFieldId::UiLanguage => {
                const OPTIONS: [&str; 2] = ["en", "ja"];
                let current = self.draft.ui.resolved_language().code();
                let idx = OPTIONS.iter().position(|c| *c == current).unwrap_or(0);
                let next = if forward {
                    (idx + 1) % OPTIONS.len()
                } else {
                    (idx + OPTIONS.len() - 1) % OPTIONS.len()
                };
                self.draft.ui.language = OPTIONS[next].to_string();
            }
            SettingsFieldId::AgentHarness(purpose) => {
                let current = self.draft.explicit_role_harness(purpose);
                let next = cycle_optional_harness(current, forward);
                self.draft.agents.get_mut(purpose).harness = next;
                // Clear legacy `[harnesses].<role>` so `[agents.<role>].harness` is authoritative.
                self.draft.harnesses.set(purpose, None);
            }
            SettingsFieldId::ReviewMode => {
                self.draft.review.mode = cycle_review_mode(self.draft.review.mode, forward);
            }
            SettingsFieldId::ReviewOwner => {
                self.draft.review.owner = cycle_review_owner(self.draft.review.owner, forward);
            }
            SettingsFieldId::ReviewPrCreation => {
                const OPTIONS: [PrCreationMode; 3] = [
                    PrCreationMode::Manual,
                    PrCreationMode::AutoDraft,
                    PrCreationMode::Auto,
                ];
                let idx = OPTIONS
                    .iter()
                    .position(|m| *m == self.draft.review.pr_creation)
                    .unwrap_or(0);
                let next = if forward {
                    (idx + 1) % OPTIONS.len()
                } else {
                    (idx + OPTIONS.len() - 1) % OPTIONS.len()
                };
                self.draft.review.pr_creation = OPTIONS[next];
            }
            SettingsFieldId::ReviewLocalMergeStrategy => {
                const OPTIONS: [LocalMergeStrategy; 3] = [
                    LocalMergeStrategy::Merge,
                    LocalMergeStrategy::Squash,
                    LocalMergeStrategy::FfOnly,
                ];
                let idx = OPTIONS
                    .iter()
                    .position(|m| *m == self.draft.review.local_merge_strategy)
                    .unwrap_or(0);
                let next = if forward {
                    (idx + 1) % OPTIONS.len()
                } else {
                    (idx + OPTIONS.len() - 1) % OPTIONS.len()
                };
                self.draft.review.local_merge_strategy = OPTIONS[next];
            }
            SettingsFieldId::SandboxBackend => {
                const OPTIONS: [SandboxBackendKind; 4] = [
                    SandboxBackendKind::None,
                    SandboxBackendKind::Nono,
                    SandboxBackendKind::Safehouse,
                    SandboxBackendKind::Hyperlight,
                ];
                let idx = OPTIONS
                    .iter()
                    .position(|m| *m == self.draft.sandbox.backend)
                    .unwrap_or(0);
                let next = if forward {
                    (idx + 1) % OPTIONS.len()
                } else {
                    (idx + OPTIONS.len() - 1) % OPTIONS.len()
                };
                self.draft.sandbox.backend = OPTIONS[next];
            }
            SettingsFieldId::RepoReviewMode(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    const OPTIONS: [Option<ReviewMode>; 4] = [
                        None,
                        Some(ReviewMode::Auto),
                        Some(ReviewMode::GithubPr),
                        Some(ReviewMode::Local),
                    ];
                    let idx = OPTIONS
                        .iter()
                        .position(|m| *m == repo.review_mode)
                        .unwrap_or(0);
                    let next = if forward {
                        (idx + 1) % OPTIONS.len()
                    } else {
                        (idx + OPTIONS.len() - 1) % OPTIONS.len()
                    };
                    repo.review_mode = OPTIONS[next];
                }
            }
            SettingsFieldId::RepoReviewOwner(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    const OPTIONS: [Option<ReviewOwner>; 3] =
                        [None, Some(ReviewOwner::SelfReview), Some(ReviewOwner::Team)];
                    let idx = OPTIONS
                        .iter()
                        .position(|o| *o == repo.review_owner)
                        .unwrap_or(0);
                    let next = if forward {
                        (idx + 1) % OPTIONS.len()
                    } else {
                        (idx + OPTIONS.len() - 1) % OPTIONS.len()
                    };
                    repo.review_owner = OPTIONS[next];
                }
            }
            SettingsFieldId::RepoPrCreation(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    const OPTIONS: [Option<PrCreationMode>; 4] = [
                        None,
                        Some(PrCreationMode::Manual),
                        Some(PrCreationMode::AutoDraft),
                        Some(PrCreationMode::Auto),
                    ];
                    let idx = OPTIONS
                        .iter()
                        .position(|m| *m == repo.pr_creation)
                        .unwrap_or(0);
                    let next = if forward {
                        (idx + 1) % OPTIONS.len()
                    } else {
                        (idx + OPTIONS.len() - 1) % OPTIONS.len()
                    };
                    repo.pr_creation = OPTIONS[next];
                }
            }
            SettingsFieldId::RepoAutoReview(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    const OPTIONS: [Option<bool>; 3] = [None, Some(true), Some(false)];
                    let idx = OPTIONS
                        .iter()
                        .position(|m| *m == repo.auto_review)
                        .unwrap_or(0);
                    let next = if forward {
                        (idx + 1) % OPTIONS.len()
                    } else {
                        (idx + OPTIONS.len() - 1) % OPTIONS.len()
                    };
                    repo.auto_review = OPTIONS[next];
                }
            }
            SettingsFieldId::RepoHarness(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    repo.harness = cycle_optional_harness(repo.harness, forward);
                }
            }
            SettingsFieldId::RepoHarnessesParent(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    repo.harnesses.parent = cycle_optional_harness(repo.harnesses.parent, forward);
                }
            }
            SettingsFieldId::RepoHarnessesPlanner(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    repo.harnesses.planner =
                        cycle_optional_harness(repo.harnesses.planner, forward);
                }
            }
            SettingsFieldId::RepoHarnessesWorker(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    repo.harnesses.worker = cycle_optional_harness(repo.harnesses.worker, forward);
                }
            }
            SettingsFieldId::RepoHarnessesReview(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    repo.harnesses.review = cycle_optional_harness(repo.harnesses.review, forward);
                }
            }
            SettingsFieldId::RepoHarnessesConflict(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    repo.harnesses.conflict =
                        cycle_optional_harness(repo.harnesses.conflict, forward);
                }
            }
            SettingsFieldId::RepoHarnessesPrDraft(repo_idx) => {
                if let Some(repo) = self.draft.repos.get_mut(repo_idx) {
                    repo.harnesses.pr_draft =
                        cycle_optional_harness(repo.harnesses.pr_draft, forward);
                }
            }
            _ => {}
        }
    }

    pub fn fields_for_section(&self, section: SettingsSection) -> Vec<SettingsField> {
        let d = &self.draft;
        let s = &self.saved;
        match section {
            SettingsSection::General => {
                let effective_decisions = d.parent_max_decisions();
                let decisions_display = match d.parent_max_decisions {
                    Some(0) => "0 (unlimited)".into(),
                    Some(n) => n.to_string(),
                    None if effective_decisions == 0 => "0 (unlimited, legacy [claude])".into(),
                    None if effective_decisions != 20 => {
                        format!("{effective_decisions} (legacy [claude])")
                    }
                    None => format!("default ({effective_decisions})"),
                };
                let decisions_seed = d
                    .parent_max_decisions
                    .map(|n| n.to_string())
                    .or_else(|| {
                        (effective_decisions != 20).then(|| effective_decisions.to_string())
                    })
                    .unwrap_or_default();

                vec![
                    SettingsField {
                        id: SettingsFieldId::Harness,
                        key: "harness".into(),
                        group: Some("Execution".into()),
                        description: "Default agent CLI for all roles (claude-code, antigravity, codex, grok-build).",
                        kind: SettingsFieldKind::Enum,
                        value_display: d.harness.label().into(),
                        edit_seed: d.harness.label().into(),
                        modified: d.harness != s.harness,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::MaxConcurrentWorkers,
                        key: "max_concurrent_workers".into(),
                        group: None,
                        description: "Maximum Sub Workers running concurrently across all repositories (empty = default 3).",
                        kind: SettingsFieldKind::OptionalUsize,
                        value_display: d
                            .max_concurrent_workers
                            .map(|n| n.to_string())
                            .unwrap_or_else(|| format!("default ({})", d.max_concurrent_workers())),
                        edit_seed: d
                            .max_concurrent_workers
                            .map(|n| n.to_string())
                            .unwrap_or_default(),
                        modified: d.max_concurrent_workers() != s.max_concurrent_workers()
                            || d.max_concurrent_workers != s.max_concurrent_workers,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ParentMaxDecisions,
                        key: "parent_max_decisions".into(),
                        group: None,
                        description: "Max recent Recorded Decisions injected into prompts (0 = unlimited, empty = default 20).",
                        kind: SettingsFieldKind::OptionalUsize,
                        value_display: decisions_display,
                        edit_seed: decisions_seed,
                        modified: d.parent_max_decisions() != s.parent_max_decisions()
                            || d.parent_max_decisions != s.parent_max_decisions,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AssessBeforeHuman,
                        key: "assess_before_human".into(),
                        group: None,
                        description: "Assess PR comments, worker questions, and worker failures before escalating to a human.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.assess_before_human),
                        edit_seed: String::new(),
                        modified: d.assess_before_human != s.assess_before_human,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::UiLanguage,
                        key: "ui.language".into(),
                        group: Some("Interface & Language".into()),
                        description: "Display language for the TUI (en, ja). Also used as the fallback for agent_language.",
                        kind: SettingsFieldKind::Enum,
                        value_display: format!(
                            "{} ({})",
                            d.ui.resolved_language().code(),
                            d.ui.resolved_language().display_name()
                        ),
                        edit_seed: d.ui.language.clone(),
                        modified: d.ui.language != s.ui.language,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AgentLanguage,
                        key: "agent_language".into(),
                        group: None,
                        description: "Language for agent messages & reports (e.g. \"ja\", \"en\"); empty inherits ui.language.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: d
                            .agent_language
                            .as_deref()
                            .filter(|v| !v.trim().is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("inherit ({})", d.ui.language)),
                        edit_seed: d.agent_language.clone().unwrap_or_default(),
                        modified: d.agent_language != s.agent_language,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::UiShowBacklog,
                        key: "ui.show_backlog".into(),
                        group: None,
                        description: "Show Backlog issues in Tree and Board on startup (toggle anytime with `b`).",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.ui.show_backlog),
                        edit_seed: String::new(),
                        modified: d.ui.show_backlog != s.ui.show_backlog,
                        restart_required: false,
                    },
                ]
            }

            SettingsSection::Agents => {
                let mut fields = Vec::with_capacity(HarnessPurpose::ALL.len() * 4);
                for purpose in HarnessPurpose::ALL {
                    let role_key = purpose.key();
                    let resolved_d = d.resolved_role(purpose);
                    let resolved_s = s.resolved_role(purpose);

                    let explicit_harness_d = d.explicit_role_harness(purpose);
                    let explicit_harness_s = s.explicit_role_harness(purpose);
                    let harness_display = match explicit_harness_d {
                        Some(b) => b.label().to_string(),
                        None => format!("default ({})", resolved_d.backend.label()),
                    };

                    let explicit_model_d = d.explicit_role_model(purpose);
                    let explicit_model_s = s.explicit_role_model(purpose);
                    let model_display = match &explicit_model_d {
                        Some(m) if !m.is_empty() => m.clone(),
                        _ if !resolved_d.model.trim().is_empty() => {
                            format!("default ({})", resolved_d.model)
                        }
                        _ => "(CLI default)".into(),
                    };

                    let explicit_effort_d = d.explicit_role_effort(purpose);
                    let explicit_effort_s = s.explicit_role_effort(purpose);
                    let effort_display = match &explicit_effort_d {
                        Some(e) => e.clone(),
                        None => match &resolved_d.effort {
                            Some(e) => format!("default ({e})"),
                            None => "(CLI default)".into(),
                        },
                    };

                    let (h_desc, m_desc, e_desc) = role_descriptions(purpose);

                    fields.push(SettingsField {
                        id: SettingsFieldId::AgentHarness(purpose),
                        key: format!("{role_key}.harness"),
                        group: Some(purpose.display_name().into()),
                        description: h_desc,
                        kind: SettingsFieldKind::Enum,
                        value_display: harness_display,
                        edit_seed: explicit_harness_d
                            .map(|b| b.label())
                            .unwrap_or("default")
                            .into(),
                        modified: explicit_harness_d != explicit_harness_s
                            || d.agents.get(purpose).harness != s.agents.get(purpose).harness,
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::AgentModel(purpose),
                        key: format!("{role_key}.model"),
                        group: None,
                        description: m_desc,
                        kind: SettingsFieldKind::ModelPicker,
                        value_display: model_display,
                        edit_seed: explicit_model_d.clone().unwrap_or_default(),
                        modified: explicit_model_d != explicit_model_s
                            || resolved_d.model != resolved_s.model,
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::AgentEffort(purpose),
                        key: format!("{role_key}.effort"),
                        group: None,
                        description: e_desc,
                        kind: SettingsFieldKind::OptionalText,
                        value_display: effort_display,
                        edit_seed: explicit_effort_d.clone().unwrap_or_default(),
                        modified: explicit_effort_d != explicit_effort_s
                            || resolved_d.effort != resolved_s.effort,
                        restart_required: false,
                    });
                    if purpose != HarnessPurpose::Heartbeat {
                        let raw_d = d.skills.get(purpose);
                        let raw_s = s.skills.get(purpose);
                        let (skill_display, skill_seed, skill_kind) =
                            if purpose == HarnessPurpose::Planner {
                                let parent_fallback =
                                    d.skills.parent.as_deref().and_then(normalize_skill_name);
                                let display = match raw_d {
                                    None => match parent_fallback {
                                        Some(p) => format!("inherit ({p})"),
                                        None => "(none)".into(),
                                    },
                                    Some(raw) => match normalize_skill_name(raw) {
                                        Some(name) => name,
                                        None => "(disabled)".into(),
                                    },
                                };
                                let seed = match raw_d {
                                    None => String::new(),
                                    Some(raw) => {
                                        normalize_skill_name(raw).unwrap_or_else(|| "none".into())
                                    }
                                };
                                (display, seed, SettingsFieldKind::WorkspaceFilter)
                            } else {
                                let norm = raw_d.and_then(normalize_skill_name);
                                let display = norm.clone().unwrap_or_else(|| "(none)".into());
                                let seed = norm.unwrap_or_default();
                                (display, seed, SettingsFieldKind::OptionalText)
                            };
                        fields.push(SettingsField {
                            id: SettingsFieldId::AgentSkill(purpose),
                            key: format!("{role_key}.skill"),
                            group: None,
                            description: role_skill_description(purpose, false),
                            kind: skill_kind,
                            value_display: skill_display,
                            edit_seed: skill_seed,
                            modified: raw_d != raw_s,
                            restart_required: false,
                        });
                    }
                }
                fields
            }

            SettingsSection::Harnesses => {
                let harness_group = |title: &str, backend: AgentBackend| {
                    if d.is_harness_in_use(backend) {
                        format!("{title}  ● active")
                    } else {
                        title.to_string()
                    }
                };
                vec![
                    // Claude Code
                    SettingsField {
                        id: SettingsFieldId::ClaudeBinary,
                        key: "claude.binary".into(),
                        group: Some(harness_group(
                            "Claude Code [claude]",
                            AgentBackend::ClaudeCode,
                        )),
                        description: "Path or binary name for Claude Code CLI.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.claude.binary),
                        edit_seed: d.claude.binary.clone(),
                        modified: d.claude.binary != s.claude.binary,
                        restart_required: true,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudePermissionMode,
                        key: "claude.permission_mode".into(),
                        group: None,
                        description: "Claude CLI --permission-mode for Sub Workers (e.g. acceptEdits, bypassPermissions).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.claude.permission_mode),
                        edit_seed: d.claude.permission_mode.clone(),
                        modified: d.claude.permission_mode != s.claude.permission_mode,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeWorkerMaxBudgetUsd,
                        key: "claude.worker_max_budget_usd".into(),
                        group: None,
                        description: "Optional per-run USD cap passed to --max-budget-usd for Claude Sub Workers.",
                        kind: SettingsFieldKind::OptionalF64,
                        value_display: d
                            .claude
                            .worker_max_budget_usd
                            .map(|v| format!("${v:.2}"))
                            .unwrap_or_else(|| "(unlimited)".into()),
                        edit_seed: d
                            .claude
                            .worker_max_budget_usd
                            .map(|v| format!("{v}"))
                            .unwrap_or_default(),
                        modified: d.claude.worker_max_budget_usd != s.claude.worker_max_budget_usd,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeSandboxProfile,
                        key: "claude.sandbox_profile".into(),
                        group: None,
                        description: "Optional nono sandbox profile override for Claude CLI.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.claude.sandbox_profile),
                        edit_seed: d.claude.sandbox_profile.clone().unwrap_or_default(),
                        modified: d.claude.sandbox_profile != s.claude.sandbox_profile,
                        restart_required: false,
                    },
                    // Antigravity
                    SettingsField {
                        id: SettingsFieldId::AntigravityBinary,
                        key: "antigravity.binary".into(),
                        group: Some(harness_group(
                            "Antigravity [antigravity]",
                            AgentBackend::Antigravity,
                        )),
                        description: "Path or binary name for Antigravity CLI.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.antigravity.binary),
                        edit_seed: d.antigravity.binary.clone(),
                        modified: d.antigravity.binary != s.antigravity.binary,
                        restart_required: true,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityMode,
                        key: "antigravity.mode".into(),
                        group: None,
                        description: "Passed to --mode for Sub Workers (accept-edits, auto, plan; empty = CLI default).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text_or_default(&d.antigravity.mode),
                        edit_seed: d.antigravity.mode.clone(),
                        modified: d.antigravity.mode != s.antigravity.mode,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityDangerouslySkipPermissions,
                        key: "antigravity.dangerously_skip_permissions".into(),
                        group: None,
                        description: "Pass --dangerously-skip-permissions to Sub Workers so headless runs can execute commands.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.antigravity.dangerously_skip_permissions),
                        edit_seed: String::new(),
                        modified: d.antigravity.dangerously_skip_permissions
                            != s.antigravity.dangerously_skip_permissions,
                        restart_required: true,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravitySandboxProfile,
                        key: "antigravity.sandbox_profile".into(),
                        group: None,
                        description: "Optional nono sandbox profile override for Antigravity CLI.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.antigravity.sandbox_profile),
                        edit_seed: d.antigravity.sandbox_profile.clone().unwrap_or_default(),
                        modified: d.antigravity.sandbox_profile != s.antigravity.sandbox_profile,
                        restart_required: false,
                    },
                    // Codex
                    SettingsField {
                        id: SettingsFieldId::CodexBinary,
                        key: "codex.binary".into(),
                        group: Some(harness_group("Codex [codex]", AgentBackend::Codex)),
                        description: "Path or binary name for Codex CLI.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.codex.binary),
                        edit_seed: d.codex.binary.clone(),
                        modified: d.codex.binary != s.codex.binary,
                        restart_required: true,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexSandbox,
                        key: "codex.sandbox".into(),
                        group: None,
                        description: "Codex sandbox_mode for Sub Workers (read-only, workspace-write, danger-full-access).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.codex.sandbox),
                        edit_seed: d.codex.sandbox.clone(),
                        modified: d.codex.sandbox != s.codex.sandbox,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexSandboxProfile,
                        key: "codex.sandbox_profile".into(),
                        group: None,
                        description: "Optional nono sandbox profile override for Codex CLI.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.codex.sandbox_profile),
                        edit_seed: d.codex.sandbox_profile.clone().unwrap_or_default(),
                        modified: d.codex.sandbox_profile != s.codex.sandbox_profile,
                        restart_required: false,
                    },
                    // Grok Build
                    SettingsField {
                        id: SettingsFieldId::GrokBinary,
                        key: "grok.binary".into(),
                        group: Some(harness_group("Grok Build [grok]", AgentBackend::GrokBuild)),
                        description: "Path or binary name for Grok Build CLI.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.grok.binary),
                        edit_seed: d.grok.binary.clone(),
                        modified: d.grok.binary != s.grok.binary,
                        restart_required: true,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokPermissionMode,
                        key: "grok.permission_mode".into(),
                        group: None,
                        description: "Permission mode for Grok Build Sub Workers (e.g. acceptEdits, bypassPermissions).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.grok.permission_mode),
                        edit_seed: d.grok.permission_mode.clone(),
                        modified: d.grok.permission_mode != s.grok.permission_mode,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokSandboxProfile,
                        key: "grok.sandbox_profile".into(),
                        group: None,
                        description: "Optional nono sandbox profile override for Grok CLI.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.grok.sandbox_profile),
                        edit_seed: d.grok.sandbox_profile.clone().unwrap_or_default(),
                        modified: d.grok.sandbox_profile != s.grok.sandbox_profile,
                        restart_required: false,
                    },
                ]
            }

            SettingsSection::Review => {
                let mut fields = vec![
                    SettingsField {
                        id: SettingsFieldId::ReviewMode,
                        key: "mode".into(),
                        group: Some("Workflow".into()),
                        description: "Default review mode across repos (auto, github_pr, local).",
                        kind: SettingsFieldKind::Enum,
                        value_display: d.review.mode.label().into(),
                        edit_seed: d.review.mode.label().into(),
                        modified: d.review.mode != s.review.mode,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewOwner,
                        key: "owner".into(),
                        group: None,
                        description: "Who reviews deliverables (self = you review, team = teammates review opened PR).",
                        kind: SettingsFieldKind::Enum,
                        value_display: d.review.owner.label().into(),
                        edit_seed: d.review.owner.label().into(),
                        modified: d.review.owner != s.review.owner,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewPrCreation,
                        key: "pr_creation".into(),
                        group: None,
                        description: "When to push & create GitHub PRs (manual, auto_draft, auto).",
                        kind: SettingsFieldKind::Enum,
                        value_display: d.review.pr_creation.label().into(),
                        edit_seed: d.review.pr_creation.label().into(),
                        modified: d.review.pr_creation != s.review.pr_creation,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewLocalMergeStrategy,
                        key: "local_merge_strategy".into(),
                        group: None,
                        description: "Git strategy for local review approval (merge, squash, ff_only).",
                        kind: SettingsFieldKind::Enum,
                        value_display: d.review.local_merge_strategy.label().into(),
                        edit_seed: d.review.local_merge_strategy.label().into(),
                        modified: d.review.local_merge_strategy != s.review.local_merge_strategy,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewCleanupWorktree,
                        key: "cleanup_worktree_on_approve".into(),
                        group: None,
                        description: "Automatically remove the git worktree after approving & merging.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.review.cleanup_worktree_on_approve),
                        edit_seed: String::new(),
                        modified: d.review.cleanup_worktree_on_approve
                            != s.review.cleanup_worktree_on_approve,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewAutoReview,
                        key: "auto_review".into(),
                        group: Some("Automated Review & PR Sync".into()),
                        description: "Automatically launch a Review Agent when a task moves to In Review.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.review.auto_review),
                        edit_seed: String::new(),
                        modified: d.review.auto_review != s.review.auto_review,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewMaxAutoFixRounds,
                        key: "max_auto_fix_rounds".into(),
                        group: None,
                        description: "Max automatic worker fix rounds on Review Agent feedback (0 = report only).",
                        kind: SettingsFieldKind::U32,
                        value_display: if d.review.max_auto_fix_rounds == 0 {
                            "0 (report only)".into()
                        } else {
                            d.review.max_auto_fix_rounds.to_string()
                        },
                        edit_seed: d.review.max_auto_fix_rounds.to_string(),
                        modified: d.review.max_auto_fix_rounds != s.review.max_auto_fix_rounds,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewPrPollIntervalSecs,
                        key: "pr_poll_interval_secs".into(),
                        group: None,
                        description: "Interval in seconds for polling GitHub PR status & review feedback (0 = disabled).",
                        kind: SettingsFieldKind::U64,
                        value_display: display_secs(d.review.pr_poll_interval_secs),
                        edit_seed: d.review.pr_poll_interval_secs.to_string(),
                        modified: d.review.pr_poll_interval_secs != s.review.pr_poll_interval_secs,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewViewerCommand,
                        key: "viewer_command".into(),
                        group: Some("External Viewers & rui".into()),
                        description: "External command for local diff review (e.g. `rui --local`, `lazygit`).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.review.viewer_command),
                        edit_seed: d.review.viewer_command.clone().unwrap_or_default(),
                        modified: d.review.viewer_command != s.review.viewer_command,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewPrViewerCommand,
                        key: "pr_viewer_command".into(),
                        group: None,
                        description: "External command for GitHub PR review (placeholders: {pr_url}, {worktree}, ...).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.review.pr_viewer_command),
                        edit_seed: d.review.pr_viewer_command.clone().unwrap_or_default(),
                        modified: d.review.pr_viewer_command != s.review.pr_viewer_command,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ReviewRuiEnabled,
                        key: "rui_enabled".into(),
                        group: None,
                        description: "Integrate with a running `rui` instance via its `control.sock`.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.review.rui_enabled),
                        edit_seed: String::new(),
                        modified: d.review.rui_enabled != s.review.rui_enabled,
                        restart_required: false,
                    },
                ];
                if d.review.rui_enabled {
                    fields.push(SettingsField {
                        id: SettingsFieldId::ReviewRuiSocketPath,
                        key: "rui_socket_path".into(),
                        group: None,
                        description: "Optional explicit path to `rui` `control.sock` (empty = auto-detected per repo).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: d
                            .review
                            .rui_socket_path
                            .as_deref()
                            .filter(|v| !v.trim().is_empty())
                            .map(str::to_string)
                            .unwrap_or_else(|| "(auto-detect)".into()),
                        edit_seed: d.review.rui_socket_path.clone().unwrap_or_default(),
                        modified: d.review.rui_socket_path != s.review.rui_socket_path,
                        restart_required: false,
                    });
                }
                fields
            }

            SettingsSection::Heartbeat => vec![
                SettingsField {
                    id: SettingsFieldId::HeartbeatEnabled,
                    key: "enabled".into(),
                    group: Some("Supervisor Heartbeat".into()),
                    description: "Enable periodic global Supervisor heartbeat runs (harness/model/effort under Agents -> Heartbeat).",
                    kind: SettingsFieldKind::Bool,
                    value_display: display_bool(d.heartbeat.enabled),
                    edit_seed: String::new(),
                    modified: d.heartbeat.enabled != s.heartbeat.enabled,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::HeartbeatIntervalSecs,
                    key: "interval_secs".into(),
                    group: None,
                    description: "Interval in seconds between automatic heartbeat runs (0 disables periodic runs).",
                    kind: SettingsFieldKind::U64,
                    value_display: display_secs(d.heartbeat.interval_secs),
                    edit_seed: d.heartbeat.interval_secs.to_string(),
                    modified: d.heartbeat.interval_secs != s.heartbeat.interval_secs,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::HeartbeatSkipWhenIdle,
                    key: "skip_when_idle".into(),
                    group: None,
                    description: "Skip automatic heartbeat when no parent, worker, or Inbox item is active.",
                    kind: SettingsFieldKind::Bool,
                    value_display: display_bool(d.heartbeat.skip_when_idle),
                    edit_seed: String::new(),
                    modified: d.heartbeat.skip_when_idle != s.heartbeat.skip_when_idle,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::HeartbeatAutoStartTodo,
                    key: "auto_start_todo".into(),
                    group: None,
                    description: "Allow Supervisor heartbeat to auto-start Ready (Todo) issues when worker slots are available.",
                    kind: SettingsFieldKind::Bool,
                    value_display: display_bool(d.heartbeat.auto_start_todo),
                    edit_seed: String::new(),
                    modified: d.heartbeat.auto_start_todo != s.heartbeat.auto_start_todo,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::HeartbeatMaxHistory,
                    key: "max_history".into(),
                    group: None,
                    description: "Maximum number of recent heartbeat reports retained in state.",
                    kind: SettingsFieldKind::Usize,
                    value_display: d.heartbeat.max_history.to_string(),
                    edit_seed: d.heartbeat.max_history.to_string(),
                    modified: d.heartbeat.max_history != s.heartbeat.max_history,
                    restart_required: false,
                },
            ],

            SettingsSection::Knowledge => {
                let parent_role = d.resolved_role(HarnessPurpose::Parent);
                let model_display = match d
                    .knowledge
                    .model
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                {
                    Some(m) => m.to_string(),
                    None if !parent_role.model.trim().is_empty() => {
                        format!("default ({})", parent_role.model)
                    }
                    None => "(CLI default)".into(),
                };
                let effort_display = match d
                    .knowledge
                    .effort
                    .as_deref()
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                {
                    Some(e) => e.to_string(),
                    None => match parent_role.effort.as_deref() {
                        Some(e) => format!("default ({e})"),
                        None => "(CLI default)".into(),
                    },
                };

                vec![
                    SettingsField {
                        id: SettingsFieldId::KnowledgeEnabled,
                        key: "enabled".into(),
                        group: Some("Shared Knowledge".into()),
                        description: "Enable cross-harness shared knowledge injection and automatic extraction.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.knowledge.enabled),
                        edit_seed: String::new(),
                        modified: d.knowledge.enabled != s.knowledge.enabled,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::KnowledgeDir,
                        key: "dir".into(),
                        group: None,
                        description: "Directory storing shared Markdown knowledge files (supports `~/`).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.knowledge.dir),
                        edit_seed: d.knowledge.dir.clone(),
                        modified: d.knowledge.dir != s.knowledge.dir,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::KnowledgeInjectMaxChars,
                        key: "inject_max_chars".into(),
                        group: None,
                        description: "Maximum characters injected into agent prompts from shared knowledge.",
                        kind: SettingsFieldKind::Usize,
                        value_display: d.knowledge.inject_max_chars.to_string(),
                        edit_seed: d.knowledge.inject_max_chars.to_string(),
                        modified: d.knowledge.inject_max_chars != s.knowledge.inject_max_chars,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::KnowledgeAutoExtract,
                        key: "auto_extract".into(),
                        group: None,
                        description: "Automatically extract knowledge entries from completed agent runs.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.knowledge.auto_extract),
                        edit_seed: String::new(),
                        modified: d.knowledge.auto_extract != s.knowledge.auto_extract,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::KnowledgeConsolidateEnabled,
                        key: "consolidate_enabled".into(),
                        group: Some("Consolidation".into()),
                        description: "Enable periodic background consolidation of inbox knowledge entries.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.knowledge.consolidate_enabled),
                        edit_seed: String::new(),
                        modified: d.knowledge.consolidate_enabled
                            != s.knowledge.consolidate_enabled,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::KnowledgeConsolidateIntervalSecs,
                        key: "consolidate_interval_secs".into(),
                        group: None,
                        description: "Interval in seconds between automatic consolidation runs (default: 86400).",
                        kind: SettingsFieldKind::U64,
                        value_display: display_secs(d.knowledge.consolidate_interval_secs),
                        edit_seed: d.knowledge.consolidate_interval_secs.to_string(),
                        modified: d.knowledge.consolidate_interval_secs
                            != s.knowledge.consolidate_interval_secs,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::KnowledgeConsolidateMinEntries,
                        key: "consolidate_min_entries".into(),
                        group: None,
                        description: "Minimum pending inbox entries required before automatic consolidation runs.",
                        kind: SettingsFieldKind::Usize,
                        value_display: d.knowledge.consolidate_min_entries.to_string(),
                        edit_seed: d.knowledge.consolidate_min_entries.to_string(),
                        modified: d.knowledge.consolidate_min_entries
                            != s.knowledge.consolidate_min_entries,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::KnowledgeModel,
                        key: "model".into(),
                        group: None,
                        description: "Optional model override for knowledge consolidation (defaults to Parent model).",
                        kind: SettingsFieldKind::ModelPicker,
                        value_display: model_display,
                        edit_seed: d.knowledge.model.clone().unwrap_or_default(),
                        modified: d.knowledge.model != s.knowledge.model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::KnowledgeEffort,
                        key: "effort".into(),
                        group: None,
                        description: "Optional effort override for knowledge consolidation (defaults to Parent effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: effort_display,
                        edit_seed: d.knowledge.effort.clone().unwrap_or_default(),
                        modified: d.knowledge.effort != s.knowledge.effort,
                        restart_required: false,
                    },
                ]
            }

            SettingsSection::Linear => {
                let mut fields = vec![
                    SettingsField {
                        id: SettingsFieldId::LinearApiKeyEnv,
                        key: "api_key_env".into(),
                        group: Some("Default Workspace [linear]".into()),
                        description: "Environment variable name holding the Linear API key (default: LINEAR_API_KEY).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.linear.api_key_env),
                        edit_seed: d.linear.api_key_env.clone(),
                        modified: d.linear.api_key_env != s.linear.api_key_env,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::LinearLabel,
                        key: "label".into(),
                        group: None,
                        description: "Optional Linear label filter to scope synced parent issues (e.g. \"kura\").",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.linear.label),
                        edit_seed: d.linear.label.clone().unwrap_or_default(),
                        modified: d.linear.label != s.linear.label,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::LinearAssignee,
                        key: "assignee".into(),
                        group: None,
                        description: "Comma-separated assignee filter (\"me\", email, display name, or full name).",
                        kind: SettingsFieldKind::StringList,
                        value_display: display_list(&d.linear.assignee),
                        edit_seed: d.linear.assignee.join(", "),
                        modified: d.linear.assignee != s.linear.assignee,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::LinearSyncIntervalSecs,
                        key: "sync_interval_secs".into(),
                        group: None,
                        description: "Auto-sync interval in seconds (0 disables periodic auto-sync).",
                        kind: SettingsFieldKind::U64,
                        value_display: display_secs(d.linear.sync_interval_secs),
                        edit_seed: d.linear.sync_interval_secs.to_string(),
                        modified: d.linear.sync_interval_secs != s.linear.sync_interval_secs,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::LinearAutoStartInProgress,
                        key: "auto_start_in_progress".into(),
                        group: None,
                        description: "Automatically start issues when moved to In Progress in Linear.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.linear.auto_start_in_progress),
                        edit_seed: String::new(),
                        modified: d.linear.auto_start_in_progress
                            != s.linear.auto_start_in_progress,
                        restart_required: false,
                    },
                    // Lifecycle Comments
                    SettingsField {
                        id: SettingsFieldId::LinearCommentsEnabled,
                        key: "comments.enabled".into(),
                        group: Some("Lifecycle Comments [linear.comments]".into()),
                        description: "Master switch for automatic lifecycle summary comments posted to Linear issues.",
                        kind: SettingsFieldKind::Bool,
                        value_display: display_bool(d.linear.comments.enabled),
                        edit_seed: String::new(),
                        modified: d.linear.comments.enabled != s.linear.comments.enabled,
                        restart_required: false,
                    },
                ];

                if d.linear.comments.enabled {
                    fields.extend([
                        SettingsField {
                            id: SettingsFieldId::LinearCommentsOnWorkerCompleted,
                            key: "comments.on_worker_completed".into(),
                            group: None,
                            description: "Post a summary comment when a Sub Worker finishes implementation.",
                            kind: SettingsFieldKind::Bool,
                            value_display: display_bool(d.linear.comments.on_worker_completed),
                            edit_seed: String::new(),
                            modified: d.linear.comments.on_worker_completed
                                != s.linear.comments.on_worker_completed,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::LinearCommentsOnPrCreated,
                            key: "comments.on_pr_created".into(),
                            group: None,
                            description: "Post a comment when a GitHub PR is created.",
                            kind: SettingsFieldKind::Bool,
                            value_display: display_bool(d.linear.comments.on_pr_created),
                            edit_seed: String::new(),
                            modified: d.linear.comments.on_pr_created
                                != s.linear.comments.on_pr_created,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::LinearCommentsOnReviewCompleted,
                            key: "comments.on_review_completed".into(),
                            group: None,
                            description: "Post a summary comment when automated AI review completes.",
                            kind: SettingsFieldKind::Bool,
                            value_display: display_bool(d.linear.comments.on_review_completed),
                            edit_seed: String::new(),
                            modified: d.linear.comments.on_review_completed
                                != s.linear.comments.on_review_completed,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::LinearCommentsOnApproved,
                            key: "comments.on_approved".into(),
                            group: None,
                            description: "Post a comment when an issue is approved / merged.",
                            kind: SettingsFieldKind::Bool,
                            value_display: display_bool(d.linear.comments.on_approved),
                            edit_seed: String::new(),
                            modified: d.linear.comments.on_approved
                                != s.linear.comments.on_approved,
                            restart_required: false,
                        },
                    ]);
                }

                let default_label_hint = d
                    .linear
                    .label
                    .as_deref()
                    .filter(|v| !v.trim().is_empty())
                    .unwrap_or("none");
                let default_assignee_hint = d
                    .linear
                    .assignee_filter_display()
                    .unwrap_or_else(|| "none".into());

                for (idx, (ws_name, ws)) in d.linear.workspaces.iter().enumerate() {
                    let saved_ws = s.linear.workspaces.get(ws_name);
                    let group_label = format!("Workspace: {ws_name} [linear.workspaces.{ws_name}]");

                    let label_display = match ws.label.as_deref() {
                        None => format!("inherit ({default_label_hint})"),
                        Some(l) if l.trim().is_empty() => "(disabled)".into(),
                        Some(l) => l.trim().to_string(),
                    };
                    let label_seed = match ws.label.as_deref() {
                        None => String::new(),
                        Some(l) if l.trim().is_empty() => "none".into(),
                        Some(l) => l.trim().to_string(),
                    };

                    let assignee_display = match &ws.assignee {
                        None => format!("inherit ({default_assignee_hint})"),
                        Some(vals) if vals.iter().all(|v| v.trim().is_empty()) => {
                            "(disabled)".into()
                        }
                        Some(vals) => display_list(vals),
                    };
                    let assignee_seed = match &ws.assignee {
                        None => String::new(),
                        Some(vals) if vals.iter().all(|v| v.trim().is_empty()) => "none".into(),
                        Some(vals) => vals.join(", "),
                    };

                    fields.push(SettingsField {
                        id: SettingsFieldId::LinearWorkspaceName(idx),
                        key: "name".into(),
                        group: Some(group_label),
                        description: "Workspace name referenced by [[repos]] linear_workspace.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(ws_name),
                        edit_seed: ws_name.clone(),
                        modified: saved_ws.is_none(),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::LinearWorkspaceApiKeyEnv(idx),
                        key: "api_key_env".into(),
                        group: None,
                        description: "Environment variable name holding this workspace's Linear API key.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&ws.api_key_env),
                        edit_seed: ws.api_key_env.clone().unwrap_or_default(),
                        modified: saved_ws.is_none_or(|sw| sw.api_key_env != ws.api_key_env),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::LinearWorkspaceLabel(idx),
                        key: "label".into(),
                        group: None,
                        description: "Label override for this workspace (empty = inherit [linear].label, \"none\" = disable filter).",
                        kind: SettingsFieldKind::WorkspaceFilter,
                        value_display: label_display,
                        edit_seed: label_seed,
                        modified: saved_ws.is_none_or(|sw| sw.label != ws.label),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::LinearWorkspaceAssignee(idx),
                        key: "assignee".into(),
                        group: None,
                        description: "Comma-separated assignee override (empty = inherit [linear].assignee, \"none\" = disable filter).",
                        kind: SettingsFieldKind::WorkspaceFilter,
                        value_display: assignee_display,
                        edit_seed: assignee_seed,
                        modified: saved_ws.is_none_or(|sw| sw.assignee != ws.assignee),
                        restart_required: false,
                    });
                }

                fields
            }

            SettingsSection::Repositories => {
                let mut fields = Vec::with_capacity(d.repos.len() * 15);
                let opt_harness_display = |opt: Option<AgentBackend>, fallback: &str| match opt {
                    Some(b) => b.label().to_string(),
                    None => format!("inherit ({fallback})"),
                };
                let opt_harness_seed = |opt: Option<AgentBackend>| {
                    opt.map(|b| b.label()).unwrap_or_default().to_string()
                };
                for (i, repo) in d.repos.iter().enumerate() {
                    let saved_repo = s.repos.get(i);
                    let group_label = format!("repo #{} — {}", i + 1, repo.name);
                    let purpose_fallback = |p: HarnessPurpose| -> &'static str {
                        match p {
                            HarnessPurpose::Conflict => repo
                                .harnesses
                                .worker
                                .or(repo.harness)
                                .unwrap_or_else(|| d.harness_for(HarnessPurpose::Conflict))
                                .label(),
                            _ => repo.harness.unwrap_or_else(|| d.harness_for(p)).label(),
                        }
                    };
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoId(i),
                        key: "id".into(),
                        group: Some(group_label),
                        description: "Unique repository identifier used internally by kura.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&repo.id),
                        edit_seed: repo.id.clone(),
                        modified: saved_repo.is_none_or(|sr| sr.id != repo.id),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoName(i),
                        key: "name".into(),
                        group: None,
                        description: "Display name for this repository in TUI views.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&repo.name),
                        edit_seed: repo.name.clone(),
                        modified: saved_repo.is_none_or(|sr| sr.name != repo.name),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoPath(i),
                        key: "path".into(),
                        group: None,
                        description: "Local filesystem path to the git repository (supports `~/`).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&repo.path),
                        edit_seed: repo.path.clone(),
                        modified: saved_repo.is_none_or(|sr| sr.path != repo.path),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoDefaultBranch(i),
                        key: "default_branch".into(),
                        group: None,
                        description: "Base branch for worktrees and merges (e.g. main).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&repo.default_branch),
                        edit_seed: repo.default_branch.clone(),
                        modified: saved_repo
                            .is_none_or(|sr| sr.default_branch != repo.default_branch),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoLinearWorkspace(i),
                        key: "linear_workspace".into(),
                        group: None,
                        description: "Optional Linear workspace name from [linear.workspaces.<name>] (empty = default [linear]).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&repo.linear_workspace),
                        edit_seed: repo.linear_workspace.clone().unwrap_or_default(),
                        modified: saved_repo
                            .is_none_or(|sr| sr.linear_workspace != repo.linear_workspace),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoLinearTeam(i),
                        key: "linear_team".into(),
                        group: None,
                        description: "Linear team key (e.g. ENG) routed to this repository.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&repo.linear_team),
                        edit_seed: repo.linear_team.clone(),
                        modified: saved_repo.is_none_or(|sr| sr.linear_team != repo.linear_team),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoLinearLabel(i),
                        key: "linear_label".into(),
                        group: None,
                        description: "Optional Linear label (e.g. repo:api) to route sub-issues here first.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&repo.linear_label),
                        edit_seed: repo.linear_label.clone().unwrap_or_default(),
                        modified: saved_repo.is_none_or(|sr| sr.linear_label != repo.linear_label),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoReviewMode(i),
                        key: "review_mode".into(),
                        group: None,
                        description: "Per-repository review mode override (inherit, auto, github_pr, local).",
                        kind: SettingsFieldKind::Enum,
                        value_display: repo
                            .review_mode
                            .map(|m| m.label().to_string())
                            .unwrap_or_else(|| format!("inherit ({})", d.review.mode.label())),
                        edit_seed: repo
                            .review_mode
                            .map(|m| m.label().to_string())
                            .unwrap_or_default(),
                        modified: saved_repo.is_none_or(|sr| sr.review_mode != repo.review_mode),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoReviewOwner(i),
                        key: "review_owner".into(),
                        group: None,
                        description: "Per-repository review owner override (inherit, self, team).",
                        kind: SettingsFieldKind::Enum,
                        value_display: repo
                            .review_owner
                            .map(|o| o.label().to_string())
                            .unwrap_or_else(|| format!("inherit ({})", d.review.owner.label())),
                        edit_seed: repo
                            .review_owner
                            .map(|o| o.label().to_string())
                            .unwrap_or_default(),
                        modified: saved_repo.is_none_or(|sr| sr.review_owner != repo.review_owner),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoPrCreation(i),
                        key: "pr_creation".into(),
                        group: None,
                        description: "Per-repository PR creation mode override (inherit, manual, auto_draft, auto).",
                        kind: SettingsFieldKind::Enum,
                        value_display: repo
                            .pr_creation
                            .map(|m| m.label().to_string())
                            .unwrap_or_else(|| {
                                format!("inherit ({})", d.review.pr_creation.label())
                            }),
                        edit_seed: repo
                            .pr_creation
                            .map(|m| m.label().to_string())
                            .unwrap_or_default(),
                        modified: saved_repo.is_none_or(|sr| sr.pr_creation != repo.pr_creation),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoAutoReview(i),
                        key: "auto_review".into(),
                        group: None,
                        description: "Per-repository automatic AI review override (inherit, true, false).",
                        kind: SettingsFieldKind::Enum,
                        value_display: repo
                            .auto_review
                            .map(display_bool)
                            .unwrap_or_else(|| {
                                format!("inherit ({})", display_bool(d.review.auto_review))
                            }),
                        edit_seed: repo.auto_review.map(display_bool).unwrap_or_default(),
                        modified: saved_repo.is_none_or(|sr| sr.auto_review != repo.auto_review),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoHarness(i),
                        key: "harness".into(),
                        group: None,
                        description: "Per-repository default harness override (inherit uses global harness / [agents.*]).",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(repo.harness, d.harness.label()),
                        edit_seed: opt_harness_seed(repo.harness),
                        modified: saved_repo.is_none_or(|sr| sr.harness != repo.harness),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoHarnessesParent(i),
                        key: "harnesses.parent".into(),
                        group: None,
                        description: "Per-repository harness override for Parent Orchestrator wakes.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.parent,
                            purpose_fallback(HarnessPurpose::Parent),
                        ),
                        edit_seed: opt_harness_seed(repo.harnesses.parent),
                        modified: saved_repo
                            .is_none_or(|sr| sr.harnesses.parent != repo.harnesses.parent),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoHarnessesPlanner(i),
                        key: "harnesses.planner".into(),
                        group: None,
                        description: "Per-repository harness override for Planner decomposition wakes.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.planner,
                            purpose_fallback(HarnessPurpose::Planner),
                        ),
                        edit_seed: opt_harness_seed(repo.harnesses.planner),
                        modified: saved_repo
                            .is_none_or(|sr| sr.harnesses.planner != repo.harnesses.planner),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoHarnessesWorker(i),
                        key: "harnesses.worker".into(),
                        group: None,
                        description: "Per-repository harness override for Sub Worker sessions.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.worker,
                            purpose_fallback(HarnessPurpose::Worker),
                        ),
                        edit_seed: opt_harness_seed(repo.harnesses.worker),
                        modified: saved_repo
                            .is_none_or(|sr| sr.harnesses.worker != repo.harnesses.worker),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoHarnessesReview(i),
                        key: "harnesses.review".into(),
                        group: None,
                        description: "Per-repository harness override for Review Agent runs.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.review,
                            purpose_fallback(HarnessPurpose::Review),
                        ),
                        edit_seed: opt_harness_seed(repo.harnesses.review),
                        modified: saved_repo
                            .is_none_or(|sr| sr.harnesses.review != repo.harnesses.review),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoHarnessesConflict(i),
                        key: "harnesses.conflict".into(),
                        group: None,
                        description: "Per-repository harness override for merge conflict resolution.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.conflict,
                            purpose_fallback(HarnessPurpose::Conflict),
                        ),
                        edit_seed: opt_harness_seed(repo.harnesses.conflict),
                        modified: saved_repo
                            .is_none_or(|sr| sr.harnesses.conflict != repo.harnesses.conflict),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoHarnessesPrDraft(i),
                        key: "harnesses.pr_draft".into(),
                        group: None,
                        description: "Per-repository harness override for GitHub PR drafting.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.pr_draft,
                            purpose_fallback(HarnessPurpose::PrDraft),
                        ),
                        edit_seed: opt_harness_seed(repo.harnesses.pr_draft),
                        modified: saved_repo
                            .is_none_or(|sr| sr.harnesses.pr_draft != repo.harnesses.pr_draft),
                        restart_required: false,
                    });
                    const REPO_SKILL_ROLES: [HarnessPurpose; 6] = [
                        HarnessPurpose::Parent,
                        HarnessPurpose::Planner,
                        HarnessPurpose::Worker,
                        HarnessPurpose::Review,
                        HarnessPurpose::Conflict,
                        HarnessPurpose::PrDraft,
                    ];
                    for purpose in REPO_SKILL_ROLES {
                        let raw = repo.skills.get(purpose);
                        let saved_raw = saved_repo.and_then(|sr| sr.skills.get(purpose));
                        let inherited = match purpose {
                            HarnessPurpose::Planner => {
                                if let Some(parent_raw) = repo.skills.parent.as_deref() {
                                    normalize_skill_name(parent_raw)
                                } else if let Some(gp) = d.skills.planner.as_deref() {
                                    normalize_skill_name(gp)
                                } else {
                                    d.skills.parent.as_deref().and_then(normalize_skill_name)
                                }
                            }
                            _ => d.skills.get(purpose).and_then(normalize_skill_name),
                        };
                        let value_display = match raw {
                            None => match inherited {
                                Some(s) => format!("inherit ({s})"),
                                None => "(none)".into(),
                            },
                            Some(v) => match normalize_skill_name(v) {
                                Some(name) => name,
                                None => "(disabled)".into(),
                            },
                        };
                        let edit_seed = match raw {
                            None => String::new(),
                            Some(v) => normalize_skill_name(v).unwrap_or_else(|| "none".into()),
                        };
                        fields.push(SettingsField {
                            id: SettingsFieldId::RepoSkill(i, purpose),
                            key: format!("skills.{}", purpose.key()),
                            group: None,
                            description: role_skill_description(purpose, true),
                            kind: SettingsFieldKind::WorkspaceFilter,
                            value_display,
                            edit_seed,
                            modified: saved_repo.is_none() || saved_raw != raw,
                            restart_required: false,
                        });
                    }
                }
                fields
            }

            SettingsSection::Sandbox => {
                let mut fields = vec![SettingsField {
                    id: SettingsFieldId::SandboxBackend,
                    key: "backend".into(),
                    group: Some("General".into()),
                    description: "Sandbox wrapper around launched agent processes (none, nono, safehouse, hyperlight).",
                    kind: SettingsFieldKind::Enum,
                    value_display: d.sandbox.backend.label().into(),
                    edit_seed: d.sandbox.backend.label().into(),
                    modified: d.sandbox.backend != s.sandbox.backend,
                    restart_required: false,
                }];

                if d.sandbox.backend != SandboxBackendKind::None {
                    fields.push(SettingsField {
                        id: SettingsFieldId::SandboxBinary,
                        key: "binary".into(),
                        group: None,
                        description: "Custom sandbox tool binary path (empty uses default `nono` / `safehouse` / `hluk`).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.sandbox.binary),
                        edit_seed: d.sandbox.binary.clone().unwrap_or_default(),
                        modified: d.sandbox.binary != s.sandbox.binary,
                        restart_required: false,
                    });
                    if d.sandbox.backend == SandboxBackendKind::Nono {
                        fields.push(SettingsField {
                            id: SettingsFieldId::SandboxProfile,
                            key: "profile".into(),
                            group: None,
                            description: "Default nono profile name or path passed to --profile (per-CLI sandbox_profile overrides it).",
                            kind: SettingsFieldKind::OptionalText,
                            value_display: display_opt(&d.sandbox.profile),
                            edit_seed: d.sandbox.profile.clone().unwrap_or_default(),
                            modified: d.sandbox.profile != s.sandbox.profile,
                            restart_required: false,
                        });
                    }
                    fields.push(SettingsField {
                        id: SettingsFieldId::SandboxAllowDirs,
                        key: "allow_dirs".into(),
                        group: None,
                        description: "Extra read-write directories allowed in sandbox (comma-separated).",
                        kind: SettingsFieldKind::StringList,
                        value_display: display_list(&d.sandbox.allow_dirs),
                        edit_seed: d.sandbox.allow_dirs.join(", "),
                        modified: d.sandbox.allow_dirs != s.sandbox.allow_dirs,
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::SandboxExtraArgs,
                        key: "extra_args".into(),
                        group: None,
                        description: "Extra arguments inserted before `--` in the sandbox command (comma-separated).",
                        kind: SettingsFieldKind::StringList,
                        value_display: display_list(&d.sandbox.extra_args),
                        edit_seed: d.sandbox.extra_args.join(", "),
                        modified: d.sandbox.extra_args != s.sandbox.extra_args,
                        restart_required: false,
                    });
                }

                if d.sandbox.backend == SandboxBackendKind::Hyperlight {
                    fields.extend([
                        SettingsField {
                            id: SettingsFieldId::SandboxHyperlightRuntime,
                            key: "hyperlight.runtime".into(),
                            group: Some("hyperlight-unikraft (hluk)".into()),
                            description: "Optional guest runtime passed to `hluk --runtime` (e.g. bash, node, python).",
                            kind: SettingsFieldKind::OptionalText,
                            value_display: display_opt(&d.sandbox.hyperlight.runtime),
                            edit_seed: d.sandbox.hyperlight.runtime.clone().unwrap_or_default(),
                            modified: d.sandbox.hyperlight.runtime != s.sandbox.hyperlight.runtime,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::SandboxHyperlightInitrd,
                            key: "hyperlight.initrd".into(),
                            group: None,
                            description: "Optional rootfs initrd CPIO path passed to `hluk --initrd` (supports `~/`).",
                            kind: SettingsFieldKind::OptionalText,
                            value_display: display_opt(&d.sandbox.hyperlight.initrd),
                            edit_seed: d.sandbox.hyperlight.initrd.clone().unwrap_or_default(),
                            modified: d.sandbox.hyperlight.initrd != s.sandbox.hyperlight.initrd,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::SandboxHyperlightSnapshot,
                            key: "hyperlight.snapshot".into(),
                            group: None,
                            description: "Optional pre-warmed snapshot path; runs `hluk snapshot run <snapshot>`.",
                            kind: SettingsFieldKind::OptionalText,
                            value_display: display_opt(&d.sandbox.hyperlight.snapshot),
                            edit_seed: d.sandbox.hyperlight.snapshot.clone().unwrap_or_default(),
                            modified: d.sandbox.hyperlight.snapshot != s.sandbox.hyperlight.snapshot,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::SandboxHyperlightNetwork,
                            key: "hyperlight.network".into(),
                            group: None,
                            description: "Enable outbound guest network via `hluk --net` (default-deny when false).",
                            kind: SettingsFieldKind::Bool,
                            value_display: display_bool(d.sandbox.hyperlight.network),
                            edit_seed: String::new(),
                            modified: d.sandbox.hyperlight.network != s.sandbox.hyperlight.network,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::SandboxHyperlightNetAllow,
                            key: "hyperlight.net_allow".into(),
                            group: None,
                            description: "Outbound host/IP allow-list passed to `hluk --net-allow` (comma-separated).",
                            kind: SettingsFieldKind::StringList,
                            value_display: display_list(&d.sandbox.hyperlight.net_allow),
                            edit_seed: d.sandbox.hyperlight.net_allow.join(", "),
                            modified: d.sandbox.hyperlight.net_allow != s.sandbox.hyperlight.net_allow,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::SandboxHyperlightScratchMb,
                            key: "hyperlight.scratch_mb".into(),
                            group: None,
                            description: "Optional guest scratch memory passed to `hluk --scratch-mb` (e.g. 512 or max).",
                            kind: SettingsFieldKind::OptionalText,
                            value_display: display_opt(&d.sandbox.hyperlight.scratch_mb),
                            edit_seed: d.sandbox.hyperlight.scratch_mb.clone().unwrap_or_default(),
                            modified: d.sandbox.hyperlight.scratch_mb != s.sandbox.hyperlight.scratch_mb,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::SandboxHyperlightGuestWorkdir,
                            key: "hyperlight.guest_workdir".into(),
                            group: None,
                            description: "Optional guest mount point for working_dir (empty mounts at same host path).",
                            kind: SettingsFieldKind::OptionalText,
                            value_display: display_opt(&d.sandbox.hyperlight.guest_workdir),
                            edit_seed: d
                                .sandbox
                                .hyperlight
                                .guest_workdir
                                .clone()
                                .unwrap_or_default(),
                            modified: d.sandbox.hyperlight.guest_workdir
                                != s.sandbox.hyperlight.guest_workdir,
                            restart_required: false,
                        },
                        SettingsField {
                            id: SettingsFieldId::SandboxHyperlightEnvPassthrough,
                            key: "hyperlight.env_passthrough".into(),
                            group: None,
                            description: "Host env var names (or KEY=VALUE) forwarded via `hluk --env` (comma-separated).",
                            kind: SettingsFieldKind::StringList,
                            value_display: display_list(&d.sandbox.hyperlight.env_passthrough),
                            edit_seed: d.sandbox.hyperlight.env_passthrough.join(", "),
                            modified: d.sandbox.hyperlight.env_passthrough
                                != s.sandbox.hyperlight.env_passthrough,
                            restart_required: false,
                        },
                    ]);
                }

                fields
            }

            SettingsSection::Storage => vec![
                SettingsField {
                    id: SettingsFieldId::StorageDbPath,
                    key: "db_path".into(),
                    group: None,
                    description: "SQLite database path for persisted state (supports `~/`).",
                    kind: SettingsFieldKind::Text,
                    value_display: display_text(&d.storage.db_path),
                    edit_seed: d.storage.db_path.clone(),
                    modified: d.storage.db_path != s.storage.db_path,
                    restart_required: true,
                },
                SettingsField {
                    id: SettingsFieldId::StorageWorktreeRoot,
                    key: "worktree_root".into(),
                    group: None,
                    description: "Root directory where kura creates per-issue git worktrees.",
                    kind: SettingsFieldKind::Text,
                    value_display: display_text(&d.storage.worktree_root),
                    edit_seed: d.storage.worktree_root.clone(),
                    modified: d.storage.worktree_root != s.storage.worktree_root,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::StorageSocketPath,
                    key: "socket_path".into(),
                    group: None,
                    description: "Unix domain socket path used between TUI/CLI and daemon.",
                    kind: SettingsFieldKind::Text,
                    value_display: display_text(&d.storage.socket_path),
                    edit_seed: d.storage.socket_path.clone(),
                    modified: d.storage.socket_path != s.storage.socket_path,
                    restart_required: true,
                },
                SettingsField {
                    id: SettingsFieldId::StorageDaemonLogPath,
                    key: "daemon_log_path".into(),
                    group: None,
                    description: "Log file path for detached background daemon stdout/stderr.",
                    kind: SettingsFieldKind::Text,
                    value_display: display_text(&d.storage.daemon_log_path),
                    edit_seed: d.storage.daemon_log_path.clone(),
                    modified: d.storage.daemon_log_path != s.storage.daemon_log_path,
                    restart_required: false,
                },
            ],
        }
    }
}

fn role_descriptions(purpose: HarnessPurpose) -> (&'static str, &'static str, &'static str) {
    match purpose {
        HarnessPurpose::Parent => (
            "Harness override for Parent Orchestrator standard wakes (default inherits top-level harness).",
            "Model override for Parent Orchestrator wakes (empty uses harness parent default).",
            "Effort override for Parent Orchestrator wakes (empty uses harness default).",
        ),
        HarnessPurpose::Planner => (
            "Harness override for planning & task decomposition wakes (default inherits top-level harness).",
            "Model override for planning wakes (empty inherits Worker model when same harness).",
            "Effort override for planning wakes (empty inherits Worker effort when same harness).",
        ),
        HarnessPurpose::Worker => (
            "Harness override for Sub Worker coding sessions (default inherits top-level harness).",
            "Model override for Sub Worker sessions (empty uses harness worker default).",
            "Effort override for Sub Worker sessions (empty uses CLI default).",
        ),
        HarnessPurpose::Review => (
            "Harness override for automated Review Agent runs (default inherits top-level harness).",
            "Model override for Review Agent runs (empty inherits Worker model when same harness).",
            "Effort override for Review Agent runs (empty inherits Worker effort when same harness).",
        ),
        HarnessPurpose::Conflict => (
            "Harness override for merge conflict resolution (default inherits Worker harness).",
            "Model override for merge conflict resolution (empty inherits Worker model when same harness).",
            "Effort override for merge conflict resolution (empty defaults to \"low\").",
        ),
        HarnessPurpose::PrDraft => (
            "Harness override for GitHub PR title & body drafting (default inherits top-level harness).",
            "Model override for PR drafting (empty inherits Parent model when same harness).",
            "Effort override for PR drafting (empty inherits Parent effort when same harness).",
        ),
        HarnessPurpose::Heartbeat => (
            "Harness override for global Supervisor heartbeat runs (default inherits top-level harness).",
            "Model override for Supervisor heartbeat (empty inherits Parent model when same harness).",
            "Effort override for Supervisor heartbeat (empty inherits Parent effort when same harness).",
        ),
    }
}

fn role_skill_description(purpose: HarnessPurpose, per_repo: bool) -> &'static str {
    match (purpose, per_repo) {
        (HarnessPurpose::Parent, false) => {
            "Optional default skill for Parent Orchestrator wakes (e.g. \"orchestrate\")."
        }
        (HarnessPurpose::Planner, false) => {
            "Optional default skill for Planner wakes (empty inherits parent skill; \"none\" disables)."
        }
        (HarnessPurpose::Worker, false) => {
            "Optional default skill for Sub Worker sessions (e.g. \"implement-issue\")."
        }
        (HarnessPurpose::Review, false) => {
            "Optional default skill for Review Agent runs (e.g. \"review-pr\")."
        }
        (HarnessPurpose::Conflict, false) => {
            "Optional default skill for merge conflict resolution runs."
        }
        (HarnessPurpose::PrDraft, false) => "Optional default skill for GitHub PR drafting runs.",
        (HarnessPurpose::Parent, true) => {
            "Per-repository skill for Parent Orchestrator wakes (empty = inherit global, \"none\" = disable)."
        }
        (HarnessPurpose::Planner, true) => {
            "Per-repository skill for Planner wakes (empty = inherit repo parent / global, \"none\" = disable)."
        }
        (HarnessPurpose::Worker, true) => {
            "Per-repository skill for Sub Worker sessions (empty = inherit global, \"none\" = disable)."
        }
        (HarnessPurpose::Review, true) => {
            "Per-repository skill for Review Agent runs (empty = inherit global, \"none\" = disable)."
        }
        (HarnessPurpose::Conflict, true) => {
            "Per-repository skill for merge conflict resolution (empty = inherit global, \"none\" = disable)."
        }
        (HarnessPurpose::PrDraft, true) => {
            "Per-repository skill for GitHub PR drafting (empty = inherit global, \"none\" = disable)."
        }
        (HarnessPurpose::Heartbeat, _) => "",
    }
}

fn cycle_optional_harness(current: Option<AgentBackend>, forward: bool) -> Option<AgentBackend> {
    const OPTIONS: [Option<AgentBackend>; 5] = [
        None,
        Some(AgentBackend::ClaudeCode),
        Some(AgentBackend::Antigravity),
        Some(AgentBackend::Codex),
        Some(AgentBackend::GrokBuild),
    ];
    let idx = OPTIONS.iter().position(|b| *b == current).unwrap_or(0);
    let next = if forward {
        (idx + 1) % OPTIONS.len()
    } else {
        (idx + OPTIONS.len() - 1) % OPTIONS.len()
    };
    OPTIONS[next]
}

fn cycle_review_mode(current: ReviewMode, forward: bool) -> ReviewMode {
    const OPTIONS: [ReviewMode; 3] = [ReviewMode::Auto, ReviewMode::GithubPr, ReviewMode::Local];
    let idx = OPTIONS.iter().position(|m| *m == current).unwrap_or(0);
    let next = if forward {
        (idx + 1) % OPTIONS.len()
    } else {
        (idx + OPTIONS.len() - 1) % OPTIONS.len()
    };
    OPTIONS[next]
}

fn cycle_review_owner(current: ReviewOwner, forward: bool) -> ReviewOwner {
    const OPTIONS: [ReviewOwner; 2] = [ReviewOwner::SelfReview, ReviewOwner::Team];
    let idx = OPTIONS.iter().position(|o| *o == current).unwrap_or(0);
    let next = if forward {
        (idx + 1) % OPTIONS.len()
    } else {
        (idx + OPTIONS.len() - 1) % OPTIONS.len()
    };
    OPTIONS[next]
}

fn display_bool(val: bool) -> String {
    if val { "true".into() } else { "false".into() }
}

fn display_secs(val: u64) -> String {
    if val == 0 {
        "0 (disabled)".into()
    } else {
        format!("{val}s")
    }
}

fn display_text(val: &str) -> String {
    if val.is_empty() {
        "(empty)".into()
    } else {
        val.to_string()
    }
}

fn display_text_or_default(val: &str) -> String {
    if val.is_empty() {
        "(CLI default)".into()
    } else {
        val.to_string()
    }
}

fn display_opt(val: &Option<String>) -> String {
    match val.as_deref() {
        Some(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => "(unset)".into(),
    }
}

fn display_list(vals: &[String]) -> String {
    let items: Vec<&str> = vals
        .iter()
        .map(String::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if items.is_empty() {
        "(none)".into()
    } else {
        items.join(", ")
    }
}

fn parse_optional_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn parse_string_list(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Applies a text edit to `cfg`. Returns `Ok(Some(new_ws_name))` when a Linear workspace was renamed.
fn apply_text_value(
    cfg: &mut KuraConfig,
    id: SettingsFieldId,
    raw: &str,
) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    match id {
        SettingsFieldId::MaxConcurrentWorkers => {
            if trimmed.is_empty() {
                cfg.max_concurrent_workers = None;
            } else {
                let n: usize = trimmed
                    .parse()
                    .map_err(|_| "Expected a positive integer (e.g. 3)".to_string())?;
                if n == 0 {
                    return Err("Must be at least 1 (or leave empty for default)".to_string());
                }
                cfg.max_concurrent_workers = Some(n);
            }
        }
        SettingsFieldId::ParentMaxDecisions => {
            if trimmed.is_empty() {
                cfg.parent_max_decisions = None;
                cfg.claude.parent_max_decisions = 20;
            } else {
                let n: usize = trimmed
                    .parse()
                    .map_err(|_| "Expected a non-negative integer (0 = unlimited)".to_string())?;
                cfg.parent_max_decisions = Some(n);
            }
        }
        SettingsFieldId::AgentLanguage => {
            cfg.agent_language = parse_optional_string(raw);
        }
        SettingsFieldId::AgentModel(purpose) => {
            let backend = cfg.harness_for(purpose);
            cfg.agents.get_mut(purpose).model = parse_optional_string(raw);
            cfg.clear_legacy_role_model(purpose, backend);
        }
        SettingsFieldId::AgentEffort(purpose) => {
            let backend = cfg.harness_for(purpose);
            cfg.agents.get_mut(purpose).effort = parse_optional_string(raw);
            cfg.clear_legacy_role_effort(purpose, backend);
        }
        SettingsFieldId::AgentSkill(purpose) => {
            if let Some(slot) = cfg.skills.get_mut(purpose) {
                *slot = if trimmed.is_empty() {
                    None
                } else if purpose == HarnessPurpose::Planner
                    && (trimmed.eq_ignore_ascii_case("none") || trimmed == "-")
                {
                    Some(String::new())
                } else {
                    normalize_skill_name(raw)
                };
            }
        }
        SettingsFieldId::ClaudeBinary => {
            if trimmed.is_empty() {
                return Err("Binary name cannot be empty".to_string());
            }
            cfg.claude.binary = trimmed.to_string();
        }
        SettingsFieldId::ClaudePermissionMode => {
            cfg.claude.permission_mode = trimmed.to_string();
        }
        SettingsFieldId::ClaudeWorkerMaxBudgetUsd => {
            if trimmed.is_empty() {
                cfg.claude.worker_max_budget_usd = None;
            } else {
                let v: f64 = trimmed
                    .parse()
                    .map_err(|_| "Expected a positive number in USD (e.g. 5.0)".to_string())?;
                if !v.is_finite() || v <= 0.0 {
                    return Err("Budget must be a positive number (or empty)".to_string());
                }
                cfg.claude.worker_max_budget_usd = Some(v);
            }
        }
        SettingsFieldId::ClaudeSandboxProfile => {
            cfg.claude.sandbox_profile = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityBinary => {
            if trimmed.is_empty() {
                return Err("Binary name cannot be empty".to_string());
            }
            cfg.antigravity.binary = trimmed.to_string();
        }
        SettingsFieldId::AntigravityMode => {
            cfg.antigravity.mode = trimmed.to_string();
        }
        SettingsFieldId::AntigravitySandboxProfile => {
            cfg.antigravity.sandbox_profile = parse_optional_string(raw);
        }
        SettingsFieldId::CodexBinary => {
            if trimmed.is_empty() {
                return Err("Binary name cannot be empty".to_string());
            }
            cfg.codex.binary = trimmed.to_string();
        }
        SettingsFieldId::CodexSandbox => {
            cfg.codex.sandbox = trimmed.to_string();
        }
        SettingsFieldId::CodexSandboxProfile => {
            cfg.codex.sandbox_profile = parse_optional_string(raw);
        }
        SettingsFieldId::GrokBinary => {
            if trimmed.is_empty() {
                return Err("Binary name cannot be empty".to_string());
            }
            cfg.grok.binary = trimmed.to_string();
        }
        SettingsFieldId::GrokPermissionMode => {
            cfg.grok.permission_mode = trimmed.to_string();
        }
        SettingsFieldId::GrokSandboxProfile => {
            cfg.grok.sandbox_profile = parse_optional_string(raw);
        }
        SettingsFieldId::ReviewMaxAutoFixRounds => {
            let n: u32 = trimmed
                .parse()
                .map_err(|_| "Expected a non-negative integer (0 = report only)".to_string())?;
            cfg.review.max_auto_fix_rounds = n;
        }
        SettingsFieldId::ReviewPrPollIntervalSecs => {
            let secs: u64 = trimmed
                .parse()
                .map_err(|_| "Expected a non-negative integer in seconds (e.g. 60)".to_string())?;
            cfg.review.pr_poll_interval_secs = secs;
        }
        SettingsFieldId::ReviewViewerCommand => {
            cfg.review.viewer_command = parse_optional_string(raw);
        }
        SettingsFieldId::ReviewPrViewerCommand => {
            cfg.review.pr_viewer_command = parse_optional_string(raw);
        }
        SettingsFieldId::ReviewRuiSocketPath => {
            cfg.review.rui_socket_path = parse_optional_string(raw);
        }
        SettingsFieldId::HeartbeatIntervalSecs => {
            let secs: u64 = trimmed
                .parse()
                .map_err(|_| "Expected a non-negative integer in seconds (e.g. 300)".to_string())?;
            cfg.heartbeat.interval_secs = secs;
        }
        SettingsFieldId::HeartbeatMaxHistory => {
            let n: usize = trimmed
                .parse()
                .map_err(|_| "Expected a positive integer (e.g. 20)".to_string())?;
            if n == 0 {
                return Err("max_history must be at least 1".to_string());
            }
            cfg.heartbeat.max_history = n;
        }
        SettingsFieldId::KnowledgeDir => {
            if trimmed.is_empty() {
                return Err("Knowledge dir cannot be empty".to_string());
            }
            cfg.knowledge.dir = trimmed.to_string();
        }
        SettingsFieldId::KnowledgeInjectMaxChars => {
            let n: usize = trimmed
                .parse()
                .map_err(|_| "Expected a non-negative integer (e.g. 8000)".to_string())?;
            cfg.knowledge.inject_max_chars = n;
        }
        SettingsFieldId::KnowledgeConsolidateIntervalSecs => {
            let secs: u64 = trimmed.parse().map_err(|_| {
                "Expected a non-negative integer in seconds (e.g. 86400)".to_string()
            })?;
            cfg.knowledge.consolidate_interval_secs = secs;
        }
        SettingsFieldId::KnowledgeConsolidateMinEntries => {
            let n: usize = trimmed
                .parse()
                .map_err(|_| "Expected a non-negative integer (e.g. 3)".to_string())?;
            cfg.knowledge.consolidate_min_entries = n;
        }
        SettingsFieldId::KnowledgeModel => {
            cfg.knowledge.model = parse_optional_string(raw);
        }
        SettingsFieldId::KnowledgeEffort => {
            cfg.knowledge.effort = parse_optional_string(raw);
        }
        SettingsFieldId::LinearApiKeyEnv => {
            if trimmed.is_empty() {
                return Err("Environment variable name cannot be empty".to_string());
            }
            cfg.linear.api_key_env = trimmed.to_string();
        }
        SettingsFieldId::LinearLabel => {
            cfg.linear.label = parse_optional_string(raw);
        }
        SettingsFieldId::LinearAssignee => {
            cfg.linear.assignee = parse_string_list(raw);
        }
        SettingsFieldId::LinearSyncIntervalSecs => {
            let secs: u64 = trimmed
                .parse()
                .map_err(|_| "Expected a non-negative integer in seconds (e.g. 60)".to_string())?;
            cfg.linear.sync_interval_secs = secs;
        }
        SettingsFieldId::LinearWorkspaceName(idx) => {
            if trimmed.is_empty() {
                return Err("Workspace name cannot be empty".to_string());
            }
            let Some(old_name) = cfg.linear.workspaces.keys().nth(idx).cloned() else {
                return Ok(None);
            };
            if trimmed != old_name {
                if cfg.linear.workspaces.contains_key(trimmed) {
                    return Err(format!("Workspace `{trimmed}` already exists"));
                }
                if let Some(ws) = cfg.linear.workspaces.remove(&old_name) {
                    cfg.linear.workspaces.insert(trimmed.to_string(), ws);
                }
                return Ok(Some(trimmed.to_string()));
            }
        }
        SettingsFieldId::LinearWorkspaceApiKeyEnv(idx) => {
            if let Some((_, ws)) = cfg.linear.workspaces.iter_mut().nth(idx) {
                ws.api_key_env = parse_optional_string(raw);
            }
        }
        SettingsFieldId::LinearWorkspaceLabel(idx) => {
            if let Some((_, ws)) = cfg.linear.workspaces.iter_mut().nth(idx) {
                ws.label = if trimmed.is_empty() {
                    None
                } else if trimmed.eq_ignore_ascii_case("none") || trimmed == "-" {
                    Some(String::new())
                } else {
                    Some(trimmed.to_string())
                };
            }
        }
        SettingsFieldId::LinearWorkspaceAssignee(idx) => {
            if let Some((_, ws)) = cfg.linear.workspaces.iter_mut().nth(idx) {
                ws.assignee = if trimmed.is_empty() {
                    None
                } else if trimmed.eq_ignore_ascii_case("none") || trimmed == "-" {
                    Some(Vec::new())
                } else {
                    Some(parse_string_list(raw))
                };
            }
        }
        SettingsFieldId::RepoId(idx) => {
            if trimmed.is_empty() {
                return Err("Repository id cannot be empty".to_string());
            }
            if let Some(repo) = cfg.repos.get_mut(idx) {
                repo.id = trimmed.to_string();
            }
        }
        SettingsFieldId::RepoName(idx) => {
            if trimmed.is_empty() {
                return Err("Repository name cannot be empty".to_string());
            }
            if let Some(repo) = cfg.repos.get_mut(idx) {
                repo.name = trimmed.to_string();
            }
        }
        SettingsFieldId::RepoPath(idx) => {
            if trimmed.is_empty() {
                return Err("Repository path cannot be empty".to_string());
            }
            if let Some(repo) = cfg.repos.get_mut(idx) {
                repo.path = trimmed.to_string();
            }
        }
        SettingsFieldId::RepoDefaultBranch(idx) => {
            if trimmed.is_empty() {
                return Err("Default branch cannot be empty".to_string());
            }
            if let Some(repo) = cfg.repos.get_mut(idx) {
                repo.default_branch = trimmed.to_string();
            }
        }
        SettingsFieldId::RepoLinearWorkspace(idx) => {
            if let Some(repo) = cfg.repos.get_mut(idx) {
                repo.linear_workspace = parse_optional_string(raw);
            }
        }
        SettingsFieldId::RepoLinearTeam(idx) => {
            // An empty team key syncs every team in the workspace.
            if let Some(repo) = cfg.repos.get_mut(idx) {
                repo.linear_team = trimmed.to_string();
            }
        }
        SettingsFieldId::RepoLinearLabel(idx) => {
            if let Some(repo) = cfg.repos.get_mut(idx) {
                repo.linear_label = parse_optional_string(raw);
            }
        }
        SettingsFieldId::RepoSkill(idx, purpose) => {
            if let Some(repo) = cfg.repos.get_mut(idx)
                && let Some(slot) = repo.skills.get_mut(purpose)
            {
                *slot = if trimmed.is_empty() {
                    None
                } else if trimmed.eq_ignore_ascii_case("none") || trimmed == "-" {
                    Some(String::new())
                } else {
                    Some(normalize_skill_name(raw).unwrap_or_default())
                };
            }
        }
        SettingsFieldId::SandboxBinary => {
            cfg.sandbox.binary = parse_optional_string(raw);
        }
        SettingsFieldId::SandboxProfile => {
            cfg.sandbox.profile = parse_optional_string(raw);
        }
        SettingsFieldId::SandboxAllowDirs => {
            cfg.sandbox.allow_dirs = parse_string_list(raw);
        }
        SettingsFieldId::SandboxExtraArgs => {
            cfg.sandbox.extra_args = parse_string_list(raw);
        }
        SettingsFieldId::SandboxHyperlightRuntime => {
            cfg.sandbox.hyperlight.runtime = parse_optional_string(raw);
        }
        SettingsFieldId::SandboxHyperlightInitrd => {
            cfg.sandbox.hyperlight.initrd = parse_optional_string(raw);
        }
        SettingsFieldId::SandboxHyperlightSnapshot => {
            cfg.sandbox.hyperlight.snapshot = parse_optional_string(raw);
        }
        SettingsFieldId::SandboxHyperlightNetAllow => {
            cfg.sandbox.hyperlight.net_allow = parse_string_list(raw);
        }
        SettingsFieldId::SandboxHyperlightScratchMb => {
            cfg.sandbox.hyperlight.scratch_mb = parse_optional_string(raw);
        }
        SettingsFieldId::SandboxHyperlightGuestWorkdir => {
            cfg.sandbox.hyperlight.guest_workdir = parse_optional_string(raw);
        }
        SettingsFieldId::SandboxHyperlightEnvPassthrough => {
            cfg.sandbox.hyperlight.env_passthrough = parse_string_list(raw);
        }
        SettingsFieldId::StorageDbPath => {
            if trimmed.is_empty() {
                return Err("db_path cannot be empty".to_string());
            }
            cfg.storage.db_path = trimmed.to_string();
        }
        SettingsFieldId::StorageWorktreeRoot => {
            if trimmed.is_empty() {
                return Err("worktree_root cannot be empty".to_string());
            }
            cfg.storage.worktree_root = trimmed.to_string();
        }
        SettingsFieldId::StorageSocketPath => {
            if trimmed.is_empty() {
                return Err("socket_path cannot be empty".to_string());
            }
            cfg.storage.socket_path = trimmed.to_string();
        }
        SettingsFieldId::StorageDaemonLogPath => {
            if trimmed.is_empty() {
                return Err("daemon_log_path cannot be empty".to_string());
            }
            cfg.storage.daemon_log_path = trimmed.to_string();
        }
        SettingsFieldId::Harness
        | SettingsFieldId::AssessBeforeHuman
        | SettingsFieldId::UiLanguage
        | SettingsFieldId::UiShowBacklog
        | SettingsFieldId::AgentHarness(_)
        | SettingsFieldId::AntigravityDangerouslySkipPermissions
        | SettingsFieldId::ReviewMode
        | SettingsFieldId::ReviewOwner
        | SettingsFieldId::ReviewPrCreation
        | SettingsFieldId::ReviewLocalMergeStrategy
        | SettingsFieldId::ReviewCleanupWorktree
        | SettingsFieldId::ReviewAutoReview
        | SettingsFieldId::ReviewRuiEnabled
        | SettingsFieldId::HeartbeatEnabled
        | SettingsFieldId::HeartbeatSkipWhenIdle
        | SettingsFieldId::HeartbeatAutoStartTodo
        | SettingsFieldId::KnowledgeEnabled
        | SettingsFieldId::KnowledgeAutoExtract
        | SettingsFieldId::KnowledgeConsolidateEnabled
        | SettingsFieldId::LinearAutoStartInProgress
        | SettingsFieldId::LinearCommentsEnabled
        | SettingsFieldId::LinearCommentsOnWorkerCompleted
        | SettingsFieldId::LinearCommentsOnPrCreated
        | SettingsFieldId::LinearCommentsOnReviewCompleted
        | SettingsFieldId::LinearCommentsOnApproved
        | SettingsFieldId::SandboxBackend
        | SettingsFieldId::SandboxHyperlightNetwork
        | SettingsFieldId::RepoReviewMode(_)
        | SettingsFieldId::RepoReviewOwner(_)
        | SettingsFieldId::RepoPrCreation(_)
        | SettingsFieldId::RepoAutoReview(_)
        | SettingsFieldId::RepoHarness(_)
        | SettingsFieldId::RepoHarnessesParent(_)
        | SettingsFieldId::RepoHarnessesPlanner(_)
        | SettingsFieldId::RepoHarnessesWorker(_)
        | SettingsFieldId::RepoHarnessesReview(_)
        | SettingsFieldId::RepoHarnessesConflict(_)
        | SettingsFieldId::RepoHarnessesPrDraft(_) => {}
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_config_path(prefix: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        KuraConfig::write_starter_config(&cfg_path, std::path::Path::new("/tmp/sample")).unwrap();
        (dir, cfg_path)
    }

    fn select_section(state: &mut SettingsState, section: SettingsSection) {
        let idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == section)
            .unwrap();
        state.select_section(idx);
        assert_eq!(state.current_section(), section);
    }

    fn edit_field_by_key(state: &mut SettingsState, key: &str, new_value: &str) {
        let fields = state.current_fields();
        let idx = fields
            .iter()
            .position(|f| f.key == key)
            .unwrap_or_else(|| panic!("missing field `{key}` in {:?}", state.current_section()));
        state.field_idx = idx;
        state.activate_selected();
        assert!(
            state.is_editing(),
            "field `{key}` should enter text edit mode"
        );
        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str(new_value);
        assert!(
            state.commit_edit(),
            "failed to commit `{key}` = `{new_value}`"
        );
    }

    #[test]
    fn toggle_cycle_edit_and_save_workflow() {
        let (dir, cfg_path) = temp_config_path("kura-settings-state");
        let initial = KuraConfig::load(&cfg_path).unwrap();

        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);
        assert!(!state.is_dirty());

        // Cycle harness from ClaudeCode -> Antigravity
        state.activate_selected();
        assert_eq!(state.draft.harness, AgentBackend::Antigravity);
        assert!(state.is_dirty());
        assert!(state.restart_required_changes().is_empty());

        // Edit max_concurrent_workers with invalid then valid value
        state.move_down();
        state.activate_selected();
        assert!(state.is_editing());
        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("0");
        assert!(!state.commit_edit());
        assert!(state.editing.as_ref().unwrap().error.is_some());

        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("6");
        assert!(state.commit_edit());
        assert!(!state.is_editing());
        assert_eq!(state.draft.max_concurrent_workers, Some(6));

        // Edit parent_max_decisions in General (moved out of [claude])
        edit_field_by_key(&mut state, "parent_max_decisions", "15");
        assert_eq!(state.draft.parent_max_decisions, Some(15));

        // Toggle assess_before_human in General (default true -> false)
        assert!(state.draft.assess_before_human);
        let assess_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "assess_before_human")
            .unwrap();
        state.field_idx = assess_idx;
        state.activate_selected();
        assert!(!state.draft.assess_before_human);

        // Save to disk & verify reload matches
        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);
        assert!(outcome.restart_notes.is_empty());
        assert!(!state.is_dirty());

        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded.harness, AgentBackend::Antigravity);
        assert_eq!(reloaded.max_concurrent_workers, Some(6));
        assert_eq!(reloaded.parent_max_decisions(), 15);
        assert!(!reloaded.assess_before_human);

        // Add & delete repo
        state.add_repo();
        assert_eq!(state.draft.repos.len(), 2);
        let removed = state.delete_selected_repo();
        assert_eq!(removed.as_deref(), Some("repo-2"));
        assert_eq!(state.draft.repos.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_section_edits_all_seven_roles_and_persists_cleanly() {
        let (dir, cfg_path) = temp_config_path("kura-settings-agents");
        let initial = KuraConfig::load(&cfg_path).unwrap();
        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);

        select_section(&mut state, SettingsSection::Agents);
        let fields = state.current_fields();
        assert_eq!(fields.len(), HarnessPurpose::ALL.len() * 3 + 6);

        // Check conflict effort default display
        let conflict_effort = fields
            .iter()
            .find(|f| f.key == "conflict.effort")
            .expect("conflict.effort field");
        assert_eq!(conflict_effort.value_display, "default (low)");

        // Cycle worker.harness: None -> ClaudeCode -> Antigravity -> Codex (3 presses)
        let worker_harness_idx = fields
            .iter()
            .position(|f| f.key == "worker.harness")
            .unwrap();
        state.field_idx = worker_harness_idx;
        for _ in 0..3 {
            state.activate_selected();
        }
        assert_eq!(state.draft.agents.worker.harness, Some(AgentBackend::Codex));

        // Edit worker.model and worker.effort
        edit_field_by_key(&mut state, "worker.model", "gpt-6.2-pro");
        edit_field_by_key(&mut state, "worker.effort", "high");

        // Edit heartbeat.model & heartbeat.effort (unified from [heartbeat])
        edit_field_by_key(&mut state, "heartbeat.model", "haiku");
        edit_field_by_key(&mut state, "heartbeat.effort", "low");

        assert!(state.section_is_dirty(SettingsSection::Agents));
        state.save_to_disk().unwrap();

        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        let worker = reloaded.resolved_role(HarnessPurpose::Worker);
        assert_eq!(worker.backend, AgentBackend::Codex);
        assert_eq!(worker.model, "gpt-6.2-pro");
        assert_eq!(worker.effort.as_deref(), Some("high"));

        let heartbeat = reloaded.resolved_role(HarnessPurpose::Heartbeat);
        assert_eq!(heartbeat.backend, AgentBackend::ClaudeCode);
        assert_eq!(heartbeat.model, "haiku");
        assert_eq!(heartbeat.effort.as_deref(), Some("low"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn harnesses_section_contains_only_cli_runtime_settings() {
        let (dir, cfg_path) = temp_config_path("kura-settings-harnesses-cli");
        let initial = KuraConfig::load(&cfg_path).unwrap();
        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);

        select_section(&mut state, SettingsSection::Harnesses);
        let keys: Vec<String> = state.current_fields().into_iter().map(|f| f.key).collect();
        assert_eq!(
            keys,
            vec![
                "claude.binary",
                "claude.permission_mode",
                "claude.worker_max_budget_usd",
                "claude.sandbox_profile",
                "antigravity.binary",
                "antigravity.mode",
                "antigravity.dangerously_skip_permissions",
                "antigravity.sandbox_profile",
                "codex.binary",
                "codex.sandbox",
                "codex.sandbox_profile",
                "grok.binary",
                "grok.permission_mode",
                "grok.sandbox_profile",
            ]
        );
        // Active badge is shown on Claude Code by default
        let fields = state.current_fields();
        assert!(fields[0].group.as_deref().unwrap().contains("● active"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn review_heartbeat_and_knowledge_sections_expose_and_persist_all_fields() {
        let (dir, cfg_path) = temp_config_path("kura-settings-review-hb-kn");
        let initial = KuraConfig::load(&cfg_path).unwrap();
        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);

        // Review section
        select_section(&mut state, SettingsSection::Review);
        let auto_review_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "auto_review")
            .unwrap();
        state.field_idx = auto_review_idx;
        state.activate_selected();
        assert!(!state.draft.review.auto_review);

        edit_field_by_key(&mut state, "max_auto_fix_rounds", "5");
        edit_field_by_key(&mut state, "pr_poll_interval_secs", "120");
        edit_field_by_key(&mut state, "rui_socket_path", "~/custom/rui.sock");

        let rui_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "rui_enabled")
            .unwrap();
        state.field_idx = rui_idx;
        state.activate_selected();
        assert!(!state.draft.review.rui_enabled);
        assert!(
            state
                .current_fields()
                .iter()
                .all(|f| f.key != "rui_socket_path")
        );

        // Heartbeat section (including auto_start_todo)
        select_section(&mut state, SettingsSection::Heartbeat);
        state.field_idx = 0; // enabled
        state.activate_selected();
        assert!(state.draft.heartbeat.enabled);
        edit_field_by_key(&mut state, "interval_secs", "180");
        let auto_start_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "auto_start_todo")
            .unwrap();
        state.field_idx = auto_start_idx;
        state.activate_selected();
        assert!(state.draft.heartbeat.auto_start_todo);
        edit_field_by_key(&mut state, "max_history", "35");

        // Knowledge section
        select_section(&mut state, SettingsSection::Knowledge);
        edit_field_by_key(&mut state, "inject_max_chars", "12000");
        edit_field_by_key(&mut state, "consolidate_min_entries", "5");
        edit_field_by_key(&mut state, "model", "opus");

        state.save_to_disk().unwrap();
        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert!(!reloaded.review.auto_review);
        assert_eq!(reloaded.review.max_auto_fix_rounds, 5);
        assert_eq!(reloaded.review.pr_poll_interval_secs, 120);
        assert!(!reloaded.review.rui_enabled);
        assert_eq!(
            reloaded.review.rui_socket_path.as_deref(),
            Some("~/custom/rui.sock")
        );
        assert!(reloaded.heartbeat.enabled);
        assert_eq!(reloaded.heartbeat.interval_secs, 180);
        assert!(reloaded.heartbeat.auto_start_todo);
        assert_eq!(reloaded.heartbeat.max_history, 35);
        assert_eq!(reloaded.knowledge.inject_max_chars, 12000);
        assert_eq!(reloaded.knowledge.consolidate_min_entries, 5);
        assert_eq!(reloaded.knowledge.model.as_deref(), Some("opus"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn linear_section_edits_comments_and_workspaces() {
        let (dir, cfg_path) = temp_config_path("kura-settings-linear-ws");
        let initial = KuraConfig::load(&cfg_path).unwrap();
        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);

        select_section(&mut state, SettingsSection::Linear);
        // Toggle auto_start_in_progress on (default is false)
        assert!(!state.draft.linear.auto_start_in_progress);
        let auto_start_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "auto_start_in_progress")
            .unwrap();
        state.field_idx = auto_start_idx;
        state.activate_selected();
        assert!(state.draft.linear.auto_start_in_progress);

        // Toggle comments.on_approved off
        let on_approved_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "comments.on_approved")
            .unwrap();
        state.field_idx = on_approved_idx;
        state.activate_selected();
        assert!(!state.draft.linear.comments.on_approved);

        let added = state.add_linear_workspace();
        assert_eq!(added, "workspace-1");
        assert_eq!(state.current_section(), SettingsSection::Linear);
        assert_eq!(state.draft.linear.workspaces.len(), 1);

        // Rename workspace-1 -> work
        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("work");
        assert!(state.commit_edit());
        assert!(state.draft.linear.workspaces.contains_key("work"));

        // Edit label to "none" and assignee to "me, alice"
        state.move_down(); // api_key_env
        state.move_down(); // label
        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("none");
        assert!(state.commit_edit());

        state.move_down(); // assignee
        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        state
            .editing
            .as_mut()
            .unwrap()
            .input
            .insert_str("me, alice");
        assert!(state.commit_edit());

        state.save_to_disk().unwrap();
        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert!(reloaded.linear.auto_start_in_progress);
        assert!(!reloaded.linear.comments.on_approved);
        let work = reloaded
            .linear
            .workspaces
            .get("work")
            .expect("work workspace");
        assert_eq!(work.label.as_deref(), Some(""));
        assert_eq!(
            work.assignee.as_deref(),
            Some(&["me".to_string(), "alice".to_string()][..])
        );

        let deleted = state.delete_selected_linear_workspace();
        assert_eq!(deleted.as_deref(), Some("work"));
        assert!(state.draft.linear.workspaces.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repositories_section_edits_per_repo_harnesses_and_persists() {
        let (dir, cfg_path) = temp_config_path("kura-settings-repo-harnesses");
        let initial = KuraConfig::load(&cfg_path).unwrap();
        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);

        select_section(&mut state, SettingsSection::Repositories);
        let harness_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "harness")
            .unwrap();
        state.field_idx = harness_idx;
        // None -> ClaudeCode -> Antigravity -> Codex
        for _ in 0..3 {
            state.activate_selected();
        }
        assert_eq!(state.draft.repos[0].harness, Some(AgentBackend::Codex));

        let review_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "harnesses.review")
            .unwrap();
        state.field_idx = review_idx;
        state.activate_selected(); // ClaudeCode
        assert_eq!(
            state.draft.repos[0].harnesses.review,
            Some(AgentBackend::ClaudeCode)
        );

        state.save_to_disk().unwrap();
        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded.repos[0].harness, Some(AgentBackend::Codex));
        assert_eq!(
            reloaded.repos[0].harnesses.review,
            Some(AgentBackend::ClaudeCode)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sandbox_section_shows_fields_contextually_by_backend() {
        let (dir, cfg_path) = temp_config_path("kura-settings-sandbox");
        let initial = KuraConfig::load(&cfg_path).unwrap();
        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);

        select_section(&mut state, SettingsSection::Sandbox);

        // Backend = None -> only `backend` field is shown
        assert_eq!(state.current_fields().len(), 1);

        // Cycle to Nono -> shows backend, binary, profile, allow_dirs, extra_args (5 fields)
        state.activate_selected();
        assert_eq!(state.draft.sandbox.backend, SandboxBackendKind::Nono);
        let nono_keys: Vec<String> = state.current_fields().into_iter().map(|f| f.key).collect();
        assert_eq!(
            nono_keys,
            vec!["backend", "binary", "profile", "allow_dirs", "extra_args"]
        );

        // Cycle to Safehouse -> hides nono-only `profile` (4 fields)
        state.activate_selected();
        assert_eq!(state.draft.sandbox.backend, SandboxBackendKind::Safehouse);
        assert!(state.current_fields().iter().all(|f| f.key != "profile"));

        // Cycle to Hyperlight -> reveals hyperlight.* fields
        state.activate_selected();
        assert_eq!(state.draft.sandbox.backend, SandboxBackendKind::Hyperlight);
        edit_field_by_key(&mut state, "hyperlight.initrd", "~/vm/rootfs.cpio");
        edit_field_by_key(
            &mut state,
            "hyperlight.net_allow",
            "api.anthropic.com, github.com",
        );

        let net_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "hyperlight.network")
            .unwrap();
        state.field_idx = net_idx;
        state.activate_selected();
        assert!(state.draft.sandbox.hyperlight.network);

        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);
        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded.sandbox.backend, SandboxBackendKind::Hyperlight);
        assert_eq!(
            reloaded.sandbox.hyperlight.initrd.as_deref(),
            Some("~/vm/rootfs.cpio")
        );
        assert!(reloaded.sandbox.hyperlight.network);
        assert_eq!(
            reloaded.sandbox.hyperlight.net_allow,
            ["api.anthropic.com", "github.com"]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn agents_and_repos_skill_and_review_override_settings_roundtrip() {
        let (dir, cfg_path) = temp_config_path("kura-settings-skills");
        let initial = KuraConfig::load(&cfg_path).unwrap();
        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);

        // Configure global worker skill in Agents section
        select_section(&mut state, SettingsSection::Agents);
        edit_field_by_key(&mut state, "worker.skill", "/global-dev");
        assert_eq!(state.draft.skills.worker.as_deref(), Some("global-dev"));

        // Configure per-repo skills and review overrides in Repositories section
        select_section(&mut state, SettingsSection::Repositories);
        edit_field_by_key(&mut state, "skills.worker", "repo-dev");
        edit_field_by_key(&mut state, "skills.planner", "none");
        assert_eq!(
            state.draft.repos[0].skills.worker.as_deref(),
            Some("repo-dev")
        );
        assert_eq!(state.draft.repos[0].skills.planner.as_deref(), Some(""));

        // Cycle pr_creation: inherit -> manual -> auto_draft
        let pr_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "pr_creation")
            .unwrap();
        state.field_idx = pr_idx;
        state.activate_selected();
        state.activate_selected();
        assert_eq!(
            state.draft.repos[0].pr_creation,
            Some(PrCreationMode::AutoDraft)
        );

        // Cycle auto_review: inherit -> true -> false
        let ar_idx = state
            .current_fields()
            .iter()
            .position(|f| f.key == "auto_review")
            .unwrap();
        state.field_idx = ar_idx;
        state.activate_selected();
        state.activate_selected();
        assert_eq!(state.draft.repos[0].auto_review, Some(false));

        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);

        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded.skills.worker.as_deref(), Some("global-dev"));
        assert_eq!(reloaded.repos[0].skills.worker.as_deref(), Some("repo-dev"));
        assert_eq!(reloaded.repos[0].skills.planner.as_deref(), Some(""));
        assert_eq!(
            reloaded.repos[0].pr_creation,
            Some(PrCreationMode::AutoDraft)
        );
        assert_eq!(reloaded.repos[0].auto_review, Some(false));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
