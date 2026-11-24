use crate::app::TextInput;
use anyhow::Result;
use kura_core::{
    AgentBackend, HarnessPurpose, KuraConfig, LocalMergeStrategy, PrCreationMode, RepoConfig,
    RepoHarnessesConfig, ReviewMode, SandboxBackendKind,
};
use std::cell::Cell;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Harnesses,
    Linear,
    Claude,
    Antigravity,
    Codex,
    Grok,
    Review,
    Ui,
    Sandbox,
    Heartbeat,
    Repositories,
    Storage,
}

impl SettingsSection {
    pub const ALL: [Self; 13] = [
        Self::General,
        Self::Harnesses,
        Self::Linear,
        Self::Claude,
        Self::Antigravity,
        Self::Codex,
        Self::Grok,
        Self::Review,
        Self::Ui,
        Self::Sandbox,
        Self::Heartbeat,
        Self::Repositories,
        Self::Storage,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Harnesses => "Harnesses",
            Self::Linear => "Linear",
            Self::Claude => "Claude",
            Self::Antigravity => "Antigravity",
            Self::Codex => "Codex",
            Self::Grok => "Grok",
            Self::Review => "Review",
            Self::Ui => "UI",
            Self::Sandbox => "Sandbox",
            Self::Heartbeat => "Heartbeat",
            Self::Repositories => "Repositories",
            Self::Storage => "Storage",
        }
    }

    pub fn table_hint(self) -> &'static str {
        match self {
            Self::General => "top-level",
            Self::Harnesses => "[harnesses]",
            Self::Linear => "[linear]",
            Self::Claude => "[claude]",
            Self::Antigravity => "[antigravity]",
            Self::Codex => "[codex]",
            Self::Grok => "[grok]",
            Self::Review => "[review]",
            Self::Ui => "[ui]",
            Self::Sandbox => "[sandbox]",
            Self::Heartbeat => "[heartbeat]",
            Self::Repositories => "[[repos]]",
            Self::Storage => "[storage]",
        }
    }

    pub fn matches_harness(self, backend: AgentBackend) -> bool {
        matches!(
            (self, backend),
            (
                Self::Claude,
                AgentBackend::ClaudeCode | AgentBackend::Simulated
            ) | (Self::Antigravity, AgentBackend::Antigravity)
                | (Self::Codex, AgentBackend::Codex)
                | (Self::Grok, AgentBackend::GrokBuild)
        )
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
    Usize,
    OptionalUsize,
    U64,
    OptionalF64,
    StringList,
}

impl SettingsFieldKind {
    pub fn hint(self) -> &'static str {
        match self {
            Self::Bool => "Enter / Space to toggle",
            Self::Enum => "Enter / Space to cycle options",
            Self::Text => "Enter to edit text",
            Self::OptionalText => "Enter to edit (empty clears)",
            Self::Usize => "Enter to edit integer (>= 0)",
            Self::OptionalUsize => "Enter to edit positive integer (empty = default)",
            Self::U64 => "Enter to edit seconds (0 = disabled)",
            Self::OptionalF64 => "Enter to edit USD amount (empty = unlimited)",
            Self::StringList => "Enter to edit comma-separated list (empty clears)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFieldId {
    Harness,
    MaxConcurrentWorkers,
    AgentLanguage,

    HarnessesParent,
    HarnessesPlanner,
    HarnessesWorker,
    HarnessesReview,
    HarnessesConflict,
    HarnessesPrDraft,
    HarnessesHeartbeat,

    LinearApiKeyEnv,
    LinearLabel,
    LinearAssignee,
    LinearSyncIntervalSecs,

    ClaudeBinary,
    ClaudeParentModel,
    ClaudePlannerModel,
    ClaudeWorkerModel,
    ClaudeReviewModel,
    ClaudeConflictModel,
    ClaudePrDraftModel,
    ClaudePermissionMode,
    ClaudeParentEffort,
    ClaudePlannerEffort,
    ClaudeWorkerEffort,
    ClaudeReviewEffort,
    ClaudeConflictEffort,
    ClaudePrDraftEffort,
    ClaudeWorkerMaxBudgetUsd,
    ClaudeParentMaxDecisions,
    ClaudeSandboxProfile,

    AntigravityBinary,
    AntigravityParentModel,
    AntigravityPlannerModel,
    AntigravityWorkerModel,
    AntigravityReviewModel,
    AntigravityConflictModel,
    AntigravityPrDraftModel,
    AntigravityParentEffort,
    AntigravityPlannerEffort,
    AntigravityWorkerEffort,
    AntigravityReviewEffort,
    AntigravityConflictEffort,
    AntigravityPrDraftEffort,
    AntigravityMode,
    AntigravityDangerouslySkipPermissions,
    AntigravitySandboxProfile,

    CodexBinary,
    CodexParentModel,
    CodexPlannerModel,
    CodexWorkerModel,
    CodexReviewModel,
    CodexConflictModel,
    CodexPrDraftModel,
    CodexParentEffort,
    CodexPlannerEffort,
    CodexWorkerEffort,
    CodexReviewEffort,
    CodexConflictEffort,
    CodexPrDraftEffort,
    CodexSandbox,
    CodexSandboxProfile,

    GrokBinary,
    GrokParentModel,
    GrokPlannerModel,
    GrokWorkerModel,
    GrokReviewModel,
    GrokConflictModel,
    GrokPrDraftModel,
    GrokParentEffort,
    GrokPlannerEffort,
    GrokWorkerEffort,
    GrokReviewEffort,
    GrokConflictEffort,
    GrokPrDraftEffort,
    GrokPermissionMode,
    GrokSandboxProfile,

    ReviewMode,
    ReviewPrCreation,
    ReviewLocalMergeStrategy,
    ReviewCleanupWorktree,
    ReviewViewerCommand,
    ReviewPrViewerCommand,

    UiShowBacklog,
    UiLanguage,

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

    HeartbeatEnabled,
    HeartbeatIntervalSecs,
    HeartbeatModel,
    HeartbeatEffort,
    HeartbeatSkipWhenIdle,
    HeartbeatAutoStartTodo,
    HeartbeatMaxHistory,

    RepoId(usize),
    RepoName(usize),
    RepoPath(usize),
    RepoDefaultBranch(usize),
    RepoLinearWorkspace(usize),
    RepoLinearTeam(usize),
    RepoLinearLabel(usize),
    RepoReviewMode(usize),
    RepoHarness(usize),
    RepoHarnessesParent(usize),
    RepoHarnessesPlanner(usize),
    RepoHarnessesWorker(usize),
    RepoHarnessesReview(usize),
    RepoHarnessesConflict(usize),
    RepoHarnessesPrDraft(usize),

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
            | Self::RepoHarness(i)
            | Self::RepoHarnessesParent(i)
            | Self::RepoHarnessesPlanner(i)
            | Self::RepoHarnessesWorker(i)
            | Self::RepoHarnessesReview(i)
            | Self::RepoHarnessesConflict(i)
            | Self::RepoHarnessesPrDraft(i) => Some(i),
            _ => None,
        }
    }
}

const REPO_FIELDS_COUNT: usize = 15;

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
        match section {
            SettingsSection::General => {
                self.draft.harness != self.saved.harness
                    || self.draft.max_concurrent_workers != self.saved.max_concurrent_workers
                    || self.draft.agent_language != self.saved.agent_language
            }
            SettingsSection::Harnesses => self.draft.harnesses != self.saved.harnesses,
            SettingsSection::Linear => self.draft.linear != self.saved.linear,
            SettingsSection::Claude => self.draft.claude != self.saved.claude,
            SettingsSection::Antigravity => self.draft.antigravity != self.saved.antigravity,
            SettingsSection::Codex => self.draft.codex != self.saved.codex,
            SettingsSection::Grok => self.draft.grok != self.saved.grok,
            SettingsSection::Review => self.draft.review != self.saved.review,
            SettingsSection::Ui => self.draft.ui != self.saved.ui,
            SettingsSection::Sandbox => self.draft.sandbox != self.saved.sandbox,
            SettingsSection::Heartbeat => self.draft.heartbeat != self.saved.heartbeat,
            SettingsSection::Repositories => self.draft.repos != self.saved.repos,
            SettingsSection::Storage => self.draft.storage != self.saved.storage,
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

    pub fn activate_selected(&mut self) {
        if self.focus == SettingsPaneFocus::Sections {
            self.focus_fields();
            return;
        }
        let Some(field) = self.selected_field() else {
            return;
        };
        match field.kind {
            SettingsFieldKind::Bool => self.toggle_bool(field.id),
            SettingsFieldKind::Enum => {
                self.cycle_enum(field.id, true);
            }
            SettingsFieldKind::Text
            | SettingsFieldKind::OptionalText
            | SettingsFieldKind::Usize
            | SettingsFieldKind::OptionalUsize
            | SettingsFieldKind::U64
            | SettingsFieldKind::OptionalF64
            | SettingsFieldKind::StringList => {
                let mut input = TextInput::new();
                input.insert_str(&field.edit_seed);
                self.editing = Some(SettingsFieldEdit {
                    field_id: field.id,
                    key: field.key,
                    kind: field.kind,
                    input,
                    error: None,
                });
            }
        }
    }

    pub fn cancel_edit(&mut self) {
        self.editing = None;
    }

    pub fn commit_edit(&mut self) -> bool {
        let Some(edit) = self.editing.as_mut() else {
            return false;
        };
        let field_id = edit.field_id;
        let raw = edit.input.value.clone();
        match apply_text_value(&mut self.draft, field_id, &raw) {
            Ok(()) => {
                self.editing = None;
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
            linear_workspace: None,
            linear_team: "ENG".into(),
            linear_label: None,
            review_mode: None,
            harness: None,
            harnesses: RepoHarnessesConfig::default(),
        });
        let repo_section_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Repositories)
            .unwrap_or(0);
        self.section_idx = repo_section_idx;
        self.focus = SettingsPaneFocus::Fields;
        // Jump to the first field of the newly added repository.
        self.field_idx = (self.draft.repos.len() - 1) * REPO_FIELDS_COUNT;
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
            SettingsFieldId::AntigravityDangerouslySkipPermissions => {
                self.draft.antigravity.dangerously_skip_permissions =
                    !self.draft.antigravity.dangerously_skip_permissions;
            }
            SettingsFieldId::ReviewCleanupWorktree => {
                self.draft.review.cleanup_worktree_on_approve =
                    !self.draft.review.cleanup_worktree_on_approve;
            }
            SettingsFieldId::UiShowBacklog => {
                self.draft.ui.show_backlog = !self.draft.ui.show_backlog;
            }
            SettingsFieldId::SandboxHyperlightNetwork => {
                self.draft.sandbox.hyperlight.network = !self.draft.sandbox.hyperlight.network;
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
            SettingsFieldId::HarnessesParent => {
                self.draft.harnesses.parent =
                    cycle_optional_harness(self.draft.harnesses.parent, forward);
            }
            SettingsFieldId::HarnessesPlanner => {
                self.draft.harnesses.planner =
                    cycle_optional_harness(self.draft.harnesses.planner, forward);
            }
            SettingsFieldId::HarnessesWorker => {
                self.draft.harnesses.worker =
                    cycle_optional_harness(self.draft.harnesses.worker, forward);
            }
            SettingsFieldId::HarnessesReview => {
                self.draft.harnesses.review =
                    cycle_optional_harness(self.draft.harnesses.review, forward);
            }
            SettingsFieldId::HarnessesConflict => {
                self.draft.harnesses.conflict =
                    cycle_optional_harness(self.draft.harnesses.conflict, forward);
            }
            SettingsFieldId::HarnessesPrDraft => {
                self.draft.harnesses.pr_draft =
                    cycle_optional_harness(self.draft.harnesses.pr_draft, forward);
            }
            SettingsFieldId::HarnessesHeartbeat => {
                self.draft.harnesses.heartbeat =
                    cycle_optional_harness(self.draft.harnesses.heartbeat, forward);
            }
            SettingsFieldId::ReviewMode => {
                self.draft.review.mode = cycle_review_mode(self.draft.review.mode, forward);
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
            SettingsSection::General => vec![
                SettingsField {
                    id: SettingsFieldId::Harness,
                    key: "harness".into(),
                    group: None,
                    description: "Agent CLI for parent and worker sessions (claude-code, antigravity, codex, grok-build).",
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
                    modified: d.max_concurrent_workers != s.max_concurrent_workers,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::AgentLanguage,
                    key: "agent_language".into(),
                    group: None,
                    description: "Language for agent messages & reports (e.g. \"ja\", \"en\"); empty inherits [ui].language.",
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
            ],
            SettingsSection::Harnesses => {
                let default_label = d.harness.label();
                let worker_fallback = d.harnesses.worker.unwrap_or(d.harness).label();
                let opt_display = |opt: Option<AgentBackend>, fallback: &str| match opt {
                    Some(b) => b.label().to_string(),
                    None => format!("default ({fallback})"),
                };
                let opt_seed = |opt: Option<AgentBackend>| {
                    opt.map(|b| b.label()).unwrap_or("default").to_string()
                };
                vec![
                    SettingsField {
                        id: SettingsFieldId::HarnessesParent,
                        key: "parent".into(),
                        group: None,
                        description: "Harness override for Parent Orchestrator standard wakes (default inherits top-level harness).",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_display(d.harnesses.parent, default_label),
                        edit_seed: opt_seed(d.harnesses.parent),
                        modified: d.harnesses.parent != s.harnesses.parent,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::HarnessesPlanner,
                        key: "planner".into(),
                        group: None,
                        description: "Harness override for Parent planning & task decomposition wakes (default inherits top-level harness).",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_display(d.harnesses.planner, default_label),
                        edit_seed: opt_seed(d.harnesses.planner),
                        modified: d.harnesses.planner != s.harnesses.planner,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::HarnessesWorker,
                        key: "worker".into(),
                        group: None,
                        description: "Harness override for Sub Worker sessions (default inherits top-level harness).",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_display(d.harnesses.worker, default_label),
                        edit_seed: opt_seed(d.harnesses.worker),
                        modified: d.harnesses.worker != s.harnesses.worker,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::HarnessesReview,
                        key: "review".into(),
                        group: None,
                        description: "Harness override for Review Agent runs (default inherits top-level harness).",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_display(d.harnesses.review, default_label),
                        edit_seed: opt_seed(d.harnesses.review),
                        modified: d.harnesses.review != s.harnesses.review,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::HarnessesConflict,
                        key: "conflict".into(),
                        group: None,
                        description: "Harness override for merge conflict resolution runs (default inherits worker harness).",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_display(d.harnesses.conflict, worker_fallback),
                        edit_seed: opt_seed(d.harnesses.conflict),
                        modified: d.harnesses.conflict != s.harnesses.conflict,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::HarnessesPrDraft,
                        key: "pr_draft".into(),
                        group: None,
                        description: "Harness override for GitHub PR title & body drafting (default inherits top-level harness).",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_display(d.harnesses.pr_draft, default_label),
                        edit_seed: opt_seed(d.harnesses.pr_draft),
                        modified: d.harnesses.pr_draft != s.harnesses.pr_draft,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::HarnessesHeartbeat,
                        key: "heartbeat".into(),
                        group: None,
                        description: "Harness override for Supervisor heartbeat runs (default inherits top-level harness).",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_display(d.harnesses.heartbeat, default_label),
                        edit_seed: opt_seed(d.harnesses.heartbeat),
                        modified: d.harnesses.heartbeat != s.harnesses.heartbeat,
                        restart_required: false,
                    },
                ]
            }
            SettingsSection::Linear => vec![
                SettingsField {
                    id: SettingsFieldId::LinearApiKeyEnv,
                    key: "api_key_env".into(),
                    group: None,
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
                    value_display: if d.linear.sync_interval_secs == 0 {
                        "0 (disabled)".into()
                    } else {
                        format!("{}s", d.linear.sync_interval_secs)
                    },
                    edit_seed: d.linear.sync_interval_secs.to_string(),
                    modified: d.linear.sync_interval_secs != s.linear.sync_interval_secs,
                    restart_required: false,
                },
            ],
            SettingsSection::Claude => {
                let resolved = d.agent_settings_for(AgentBackend::ClaudeCode);
                vec![
                    SettingsField {
                        id: SettingsFieldId::ClaudeBinary,
                        key: "binary".into(),
                        group: None,
                        description: "Path or binary name for Claude Code CLI.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.claude.binary),
                        edit_seed: d.claude.binary.clone(),
                        modified: d.claude.binary != s.claude.binary,
                        restart_required: true,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeParentModel,
                        key: "parent_model".into(),
                        group: None,
                        description: "Model used for Parent Orchestrator one-shot wakes.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.claude.parent_model),
                        edit_seed: d.claude.parent_model.clone(),
                        modified: d.claude.parent_model != s.claude.parent_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudePlannerModel,
                        key: "planner_model".into(),
                        group: None,
                        description: "Optional model for planning & task decomposition wakes (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.claude.planner_model,
                            "worker_model",
                            &resolved.planner_model,
                        ),
                        edit_seed: d.claude.planner_model.clone().unwrap_or_default(),
                        modified: d.claude.planner_model != s.claude.planner_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeWorkerModel,
                        key: "worker_model".into(),
                        group: None,
                        description: "Model used for Sub Worker sessions.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.claude.worker_model),
                        edit_seed: d.claude.worker_model.clone(),
                        modified: d.claude.worker_model != s.claude.worker_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeReviewModel,
                        key: "review_model".into(),
                        group: None,
                        description: "Optional model for Review Agent runs (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.claude.review_model,
                            "worker_model",
                            &resolved.review_model,
                        ),
                        edit_seed: d.claude.review_model.clone().unwrap_or_default(),
                        modified: d.claude.review_model != s.claude.review_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeConflictModel,
                        key: "conflict_model".into(),
                        group: None,
                        description: "Optional model for merge conflict resolution runs (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.claude.conflict_model,
                            "worker_model",
                            &resolved.conflict_model,
                        ),
                        edit_seed: d.claude.conflict_model.clone().unwrap_or_default(),
                        modified: d.claude.conflict_model != s.claude.conflict_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudePrDraftModel,
                        key: "pr_draft_model".into(),
                        group: None,
                        description: "Optional model for PR title & body drafting (defaults to parent_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.claude.pr_draft_model,
                            "parent_model",
                            &resolved.pr_draft_model,
                        ),
                        edit_seed: d.claude.pr_draft_model.clone().unwrap_or_default(),
                        modified: d.claude.pr_draft_model != s.claude.pr_draft_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeParentEffort,
                        key: "parent_effort".into(),
                        group: None,
                        description: "Effort level passed to --effort for Parent Orchestrator (e.g. low, medium, high).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.claude.parent_effort),
                        edit_seed: d.claude.parent_effort.clone().unwrap_or_default(),
                        modified: d.claude.parent_effort != s.claude.parent_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudePlannerEffort,
                        key: "planner_effort".into(),
                        group: None,
                        description: "Optional effort level for planning wakes (defaults to worker_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.claude.planner_effort,
                            "worker_effort",
                            &resolved.planner_effort,
                        ),
                        edit_seed: d.claude.planner_effort.clone().unwrap_or_default(),
                        modified: d.claude.planner_effort != s.claude.planner_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeWorkerEffort,
                        key: "worker_effort".into(),
                        group: None,
                        description: "Optional effort level passed to --effort for Sub Workers.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.claude.worker_effort),
                        edit_seed: d.claude.worker_effort.clone().unwrap_or_default(),
                        modified: d.claude.worker_effort != s.claude.worker_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeReviewEffort,
                        key: "review_effort".into(),
                        group: None,
                        description: "Optional effort level for Review Agent runs (defaults to worker_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.claude.review_effort,
                            "worker_effort",
                            &resolved.review_effort,
                        ),
                        edit_seed: d.claude.review_effort.clone().unwrap_or_default(),
                        modified: d.claude.review_effort != s.claude.review_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeConflictEffort,
                        key: "conflict_effort".into(),
                        group: None,
                        description: "Optional effort level for merge conflict resolution runs (defaults to \"low\").",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.claude.conflict_effort,
                            "low",
                            &resolved.conflict_effort,
                        ),
                        edit_seed: d.claude.conflict_effort.clone().unwrap_or_default(),
                        modified: d.claude.conflict_effort != s.claude.conflict_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudePrDraftEffort,
                        key: "pr_draft_effort".into(),
                        group: None,
                        description: "Optional effort level for PR title & body drafting (defaults to parent_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.claude.pr_draft_effort,
                            "parent_effort",
                            &resolved.pr_draft_effort,
                        ),
                        edit_seed: d.claude.pr_draft_effort.clone().unwrap_or_default(),
                        modified: d.claude.pr_draft_effort != s.claude.pr_draft_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudePermissionMode,
                        key: "permission_mode".into(),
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
                        key: "worker_max_budget_usd".into(),
                        group: None,
                        description: "Optional per-run USD cap passed to --max-budget-usd for Sub Workers.",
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
                        id: SettingsFieldId::ClaudeParentMaxDecisions,
                        key: "parent_max_decisions".into(),
                        group: None,
                        description: "Max recent Recorded Decisions injected into prompts (0 = unlimited).",
                        kind: SettingsFieldKind::Usize,
                        value_display: if d.claude.parent_max_decisions == 0 {
                            "0 (unlimited)".into()
                        } else {
                            d.claude.parent_max_decisions.to_string()
                        },
                        edit_seed: d.claude.parent_max_decisions.to_string(),
                        modified: d.claude.parent_max_decisions != s.claude.parent_max_decisions,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::ClaudeSandboxProfile,
                        key: "sandbox_profile".into(),
                        group: None,
                        description: "Optional nono profile override for Claude harness.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.claude.sandbox_profile),
                        edit_seed: d.claude.sandbox_profile.clone().unwrap_or_default(),
                        modified: d.claude.sandbox_profile != s.claude.sandbox_profile,
                        restart_required: false,
                    },
                ]
            }
            SettingsSection::Antigravity => {
                let resolved = d.agent_settings_for(AgentBackend::Antigravity);
                vec![
                    SettingsField {
                        id: SettingsFieldId::AntigravityBinary,
                        key: "binary".into(),
                        group: None,
                        description: "Path or binary name for Antigravity CLI.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.antigravity.binary),
                        edit_seed: d.antigravity.binary.clone(),
                        modified: d.antigravity.binary != s.antigravity.binary,
                        restart_required: true,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityParentModel,
                        key: "parent_model".into(),
                        group: None,
                        description: "Parent model for Antigravity (empty uses CLI default).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text_or_default(&d.antigravity.parent_model),
                        edit_seed: d.antigravity.parent_model.clone(),
                        modified: d.antigravity.parent_model != s.antigravity.parent_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityPlannerModel,
                        key: "planner_model".into(),
                        group: None,
                        description: "Optional model for planning wakes (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.antigravity.planner_model,
                            "worker_model",
                            &resolved.planner_model,
                        ),
                        edit_seed: d.antigravity.planner_model.clone().unwrap_or_default(),
                        modified: d.antigravity.planner_model != s.antigravity.planner_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityWorkerModel,
                        key: "worker_model".into(),
                        group: None,
                        description: "Worker model for Antigravity (empty uses CLI default).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text_or_default(&d.antigravity.worker_model),
                        edit_seed: d.antigravity.worker_model.clone(),
                        modified: d.antigravity.worker_model != s.antigravity.worker_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityReviewModel,
                        key: "review_model".into(),
                        group: None,
                        description: "Optional model for Review Agent runs (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.antigravity.review_model,
                            "worker_model",
                            &resolved.review_model,
                        ),
                        edit_seed: d.antigravity.review_model.clone().unwrap_or_default(),
                        modified: d.antigravity.review_model != s.antigravity.review_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityConflictModel,
                        key: "conflict_model".into(),
                        group: None,
                        description: "Optional model for merge conflict resolution runs (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.antigravity.conflict_model,
                            "worker_model",
                            &resolved.conflict_model,
                        ),
                        edit_seed: d.antigravity.conflict_model.clone().unwrap_or_default(),
                        modified: d.antigravity.conflict_model != s.antigravity.conflict_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityPrDraftModel,
                        key: "pr_draft_model".into(),
                        group: None,
                        description: "Optional model for PR title & body drafting (defaults to parent_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.antigravity.pr_draft_model,
                            "parent_model",
                            &resolved.pr_draft_model,
                        ),
                        edit_seed: d.antigravity.pr_draft_model.clone().unwrap_or_default(),
                        modified: d.antigravity.pr_draft_model != s.antigravity.pr_draft_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityParentEffort,
                        key: "parent_effort".into(),
                        group: None,
                        description: "Optional effort level passed to --effort for Parent Orchestrator.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.antigravity.parent_effort),
                        edit_seed: d.antigravity.parent_effort.clone().unwrap_or_default(),
                        modified: d.antigravity.parent_effort != s.antigravity.parent_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityPlannerEffort,
                        key: "planner_effort".into(),
                        group: None,
                        description: "Optional effort level for planning wakes (defaults to worker_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.antigravity.planner_effort,
                            "worker_effort",
                            &resolved.planner_effort,
                        ),
                        edit_seed: d.antigravity.planner_effort.clone().unwrap_or_default(),
                        modified: d.antigravity.planner_effort != s.antigravity.planner_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityWorkerEffort,
                        key: "worker_effort".into(),
                        group: None,
                        description: "Optional effort level passed to --effort for Sub Workers.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.antigravity.worker_effort),
                        edit_seed: d.antigravity.worker_effort.clone().unwrap_or_default(),
                        modified: d.antigravity.worker_effort != s.antigravity.worker_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityReviewEffort,
                        key: "review_effort".into(),
                        group: None,
                        description: "Optional effort level for Review Agent runs (defaults to worker_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.antigravity.review_effort,
                            "worker_effort",
                            &resolved.review_effort,
                        ),
                        edit_seed: d.antigravity.review_effort.clone().unwrap_or_default(),
                        modified: d.antigravity.review_effort != s.antigravity.review_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityConflictEffort,
                        key: "conflict_effort".into(),
                        group: None,
                        description: "Optional effort level for merge conflict resolution runs (defaults to \"low\").",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.antigravity.conflict_effort,
                            "low",
                            &resolved.conflict_effort,
                        ),
                        edit_seed: d.antigravity.conflict_effort.clone().unwrap_or_default(),
                        modified: d.antigravity.conflict_effort != s.antigravity.conflict_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityPrDraftEffort,
                        key: "pr_draft_effort".into(),
                        group: None,
                        description: "Optional effort level for PR title & body drafting (defaults to parent_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.antigravity.pr_draft_effort,
                            "parent_effort",
                            &resolved.pr_draft_effort,
                        ),
                        edit_seed: d.antigravity.pr_draft_effort.clone().unwrap_or_default(),
                        modified: d.antigravity.pr_draft_effort != s.antigravity.pr_draft_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::AntigravityMode,
                        key: "mode".into(),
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
                        key: "dangerously_skip_permissions".into(),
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
                        key: "sandbox_profile".into(),
                        group: None,
                        description: "Optional nono profile override for Antigravity harness.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.antigravity.sandbox_profile),
                        edit_seed: d.antigravity.sandbox_profile.clone().unwrap_or_default(),
                        modified: d.antigravity.sandbox_profile != s.antigravity.sandbox_profile,
                        restart_required: false,
                    },
                ]
            }
            SettingsSection::Codex => {
                let resolved = d.agent_settings_for(AgentBackend::Codex);
                vec![
                    SettingsField {
                        id: SettingsFieldId::CodexBinary,
                        key: "binary".into(),
                        group: None,
                        description: "Path or binary name for Codex CLI.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.codex.binary),
                        edit_seed: d.codex.binary.clone(),
                        modified: d.codex.binary != s.codex.binary,
                        restart_required: true,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexParentModel,
                        key: "parent_model".into(),
                        group: None,
                        description: "Parent model for Codex (empty uses ~/.codex/config.toml).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text_or_default(&d.codex.parent_model),
                        edit_seed: d.codex.parent_model.clone(),
                        modified: d.codex.parent_model != s.codex.parent_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexPlannerModel,
                        key: "planner_model".into(),
                        group: None,
                        description: "Optional model for planning wakes (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.codex.planner_model,
                            "worker_model",
                            &resolved.planner_model,
                        ),
                        edit_seed: d.codex.planner_model.clone().unwrap_or_default(),
                        modified: d.codex.planner_model != s.codex.planner_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexWorkerModel,
                        key: "worker_model".into(),
                        group: None,
                        description: "Worker model for Codex (empty uses ~/.codex/config.toml).",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text_or_default(&d.codex.worker_model),
                        edit_seed: d.codex.worker_model.clone(),
                        modified: d.codex.worker_model != s.codex.worker_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexReviewModel,
                        key: "review_model".into(),
                        group: None,
                        description: "Optional model for Review Agent runs (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.codex.review_model,
                            "worker_model",
                            &resolved.review_model,
                        ),
                        edit_seed: d.codex.review_model.clone().unwrap_or_default(),
                        modified: d.codex.review_model != s.codex.review_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexConflictModel,
                        key: "conflict_model".into(),
                        group: None,
                        description: "Optional model for merge conflict resolution runs (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.codex.conflict_model,
                            "worker_model",
                            &resolved.conflict_model,
                        ),
                        edit_seed: d.codex.conflict_model.clone().unwrap_or_default(),
                        modified: d.codex.conflict_model != s.codex.conflict_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexPrDraftModel,
                        key: "pr_draft_model".into(),
                        group: None,
                        description: "Optional model for PR title & body drafting (defaults to parent_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.codex.pr_draft_model,
                            "parent_model",
                            &resolved.pr_draft_model,
                        ),
                        edit_seed: d.codex.pr_draft_model.clone().unwrap_or_default(),
                        modified: d.codex.pr_draft_model != s.codex.pr_draft_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexParentEffort,
                        key: "parent_effort".into(),
                        group: None,
                        description: "Optional reasoning effort for Parent Orchestrator.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.codex.parent_effort),
                        edit_seed: d.codex.parent_effort.clone().unwrap_or_default(),
                        modified: d.codex.parent_effort != s.codex.parent_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexPlannerEffort,
                        key: "planner_effort".into(),
                        group: None,
                        description: "Optional reasoning effort for planning wakes (defaults to worker_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.codex.planner_effort,
                            "worker_effort",
                            &resolved.planner_effort,
                        ),
                        edit_seed: d.codex.planner_effort.clone().unwrap_or_default(),
                        modified: d.codex.planner_effort != s.codex.planner_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexWorkerEffort,
                        key: "worker_effort".into(),
                        group: None,
                        description: "Optional reasoning effort for Sub Workers.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.codex.worker_effort),
                        edit_seed: d.codex.worker_effort.clone().unwrap_or_default(),
                        modified: d.codex.worker_effort != s.codex.worker_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexReviewEffort,
                        key: "review_effort".into(),
                        group: None,
                        description: "Optional reasoning effort for Review Agent runs (defaults to worker_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.codex.review_effort,
                            "worker_effort",
                            &resolved.review_effort,
                        ),
                        edit_seed: d.codex.review_effort.clone().unwrap_or_default(),
                        modified: d.codex.review_effort != s.codex.review_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexConflictEffort,
                        key: "conflict_effort".into(),
                        group: None,
                        description: "Optional reasoning effort for merge conflict resolution runs (defaults to \"low\").",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.codex.conflict_effort,
                            "low",
                            &resolved.conflict_effort,
                        ),
                        edit_seed: d.codex.conflict_effort.clone().unwrap_or_default(),
                        modified: d.codex.conflict_effort != s.codex.conflict_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexPrDraftEffort,
                        key: "pr_draft_effort".into(),
                        group: None,
                        description: "Optional reasoning effort for PR title & body drafting (defaults to parent_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.codex.pr_draft_effort,
                            "parent_effort",
                            &resolved.pr_draft_effort,
                        ),
                        edit_seed: d.codex.pr_draft_effort.clone().unwrap_or_default(),
                        modified: d.codex.pr_draft_effort != s.codex.pr_draft_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::CodexSandbox,
                        key: "sandbox".into(),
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
                        key: "sandbox_profile".into(),
                        group: None,
                        description: "Optional nono profile override for Codex harness.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.codex.sandbox_profile),
                        edit_seed: d.codex.sandbox_profile.clone().unwrap_or_default(),
                        modified: d.codex.sandbox_profile != s.codex.sandbox_profile,
                        restart_required: false,
                    },
                ]
            }
            SettingsSection::Grok => {
                let resolved = d.agent_settings_for(AgentBackend::GrokBuild);
                vec![
                    SettingsField {
                        id: SettingsFieldId::GrokBinary,
                        key: "binary".into(),
                        group: None,
                        description: "Path or binary name for Grok Build CLI.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.grok.binary),
                        edit_seed: d.grok.binary.clone(),
                        modified: d.grok.binary != s.grok.binary,
                        restart_required: true,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokParentModel,
                        key: "parent_model".into(),
                        group: None,
                        description: "Parent model for Grok Build.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.grok.parent_model),
                        edit_seed: d.grok.parent_model.clone(),
                        modified: d.grok.parent_model != s.grok.parent_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokPlannerModel,
                        key: "planner_model".into(),
                        group: None,
                        description: "Optional model for planning wakes (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.grok.planner_model,
                            "worker_model",
                            &resolved.planner_model,
                        ),
                        edit_seed: d.grok.planner_model.clone().unwrap_or_default(),
                        modified: d.grok.planner_model != s.grok.planner_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokWorkerModel,
                        key: "worker_model".into(),
                        group: None,
                        description: "Worker model for Grok Build.",
                        kind: SettingsFieldKind::Text,
                        value_display: display_text(&d.grok.worker_model),
                        edit_seed: d.grok.worker_model.clone(),
                        modified: d.grok.worker_model != s.grok.worker_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokReviewModel,
                        key: "review_model".into(),
                        group: None,
                        description: "Optional model for Review Agent runs (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.grok.review_model,
                            "worker_model",
                            &resolved.review_model,
                        ),
                        edit_seed: d.grok.review_model.clone().unwrap_or_default(),
                        modified: d.grok.review_model != s.grok.review_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokConflictModel,
                        key: "conflict_model".into(),
                        group: None,
                        description: "Optional model for merge conflict resolution runs (defaults to worker_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.grok.conflict_model,
                            "worker_model",
                            &resolved.conflict_model,
                        ),
                        edit_seed: d.grok.conflict_model.clone().unwrap_or_default(),
                        modified: d.grok.conflict_model != s.grok.conflict_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokPrDraftModel,
                        key: "pr_draft_model".into(),
                        group: None,
                        description: "Optional model for PR title & body drafting (defaults to parent_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.grok.pr_draft_model,
                            "parent_model",
                            &resolved.pr_draft_model,
                        ),
                        edit_seed: d.grok.pr_draft_model.clone().unwrap_or_default(),
                        modified: d.grok.pr_draft_model != s.grok.pr_draft_model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokParentEffort,
                        key: "parent_effort".into(),
                        group: None,
                        description: "Optional effort level passed to --effort for Parent Orchestrator.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.grok.parent_effort),
                        edit_seed: d.grok.parent_effort.clone().unwrap_or_default(),
                        modified: d.grok.parent_effort != s.grok.parent_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokPlannerEffort,
                        key: "planner_effort".into(),
                        group: None,
                        description: "Optional effort level for planning wakes (defaults to worker_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.grok.planner_effort,
                            "worker_effort",
                            &resolved.planner_effort,
                        ),
                        edit_seed: d.grok.planner_effort.clone().unwrap_or_default(),
                        modified: d.grok.planner_effort != s.grok.planner_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokWorkerEffort,
                        key: "worker_effort".into(),
                        group: None,
                        description: "Optional effort level passed to --effort for Sub Workers.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.grok.worker_effort),
                        edit_seed: d.grok.worker_effort.clone().unwrap_or_default(),
                        modified: d.grok.worker_effort != s.grok.worker_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokReviewEffort,
                        key: "review_effort".into(),
                        group: None,
                        description: "Optional effort level for Review Agent runs (defaults to worker_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.grok.review_effort,
                            "worker_effort",
                            &resolved.review_effort,
                        ),
                        edit_seed: d.grok.review_effort.clone().unwrap_or_default(),
                        modified: d.grok.review_effort != s.grok.review_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokConflictEffort,
                        key: "conflict_effort".into(),
                        group: None,
                        description: "Optional effort level for merge conflict resolution runs (defaults to \"low\").",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.grok.conflict_effort,
                            "low",
                            &resolved.conflict_effort,
                        ),
                        edit_seed: d.grok.conflict_effort.clone().unwrap_or_default(),
                        modified: d.grok.conflict_effort != s.grok.conflict_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokPrDraftEffort,
                        key: "pr_draft_effort".into(),
                        group: None,
                        description: "Optional effort level for PR title & body drafting (defaults to parent_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.grok.pr_draft_effort,
                            "parent_effort",
                            &resolved.pr_draft_effort,
                        ),
                        edit_seed: d.grok.pr_draft_effort.clone().unwrap_or_default(),
                        modified: d.grok.pr_draft_effort != s.grok.pr_draft_effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::GrokPermissionMode,
                        key: "permission_mode".into(),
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
                        key: "sandbox_profile".into(),
                        group: None,
                        description: "Optional nono profile override for Grok harness.",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt(&d.grok.sandbox_profile),
                        edit_seed: d.grok.sandbox_profile.clone().unwrap_or_default(),
                        modified: d.grok.sandbox_profile != s.grok.sandbox_profile,
                        restart_required: false,
                    },
                ]
            }
            SettingsSection::Review => vec![
                SettingsField {
                    id: SettingsFieldId::ReviewMode,
                    key: "mode".into(),
                    group: None,
                    description: "Default review mode across repos (auto, github_pr, local).",
                    kind: SettingsFieldKind::Enum,
                    value_display: d.review.mode.label().into(),
                    edit_seed: d.review.mode.label().into(),
                    modified: d.review.mode != s.review.mode,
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
                    id: SettingsFieldId::ReviewViewerCommand,
                    key: "viewer_command".into(),
                    group: None,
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
            ],
            SettingsSection::Ui => vec![
                SettingsField {
                    id: SettingsFieldId::UiShowBacklog,
                    key: "show_backlog".into(),
                    group: None,
                    description: "Show Backlog issues in Tree and Board on startup (toggle anytime with `b`).",
                    kind: SettingsFieldKind::Bool,
                    value_display: display_bool(d.ui.show_backlog),
                    edit_seed: String::new(),
                    modified: d.ui.show_backlog != s.ui.show_backlog,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::UiLanguage,
                    key: "language".into(),
                    group: None,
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
            ],
            SettingsSection::Sandbox => vec![
                SettingsField {
                    id: SettingsFieldId::SandboxBackend,
                    key: "backend".into(),
                    group: None,
                    description: "Sandbox wrapper around launched agent processes (none, nono, safehouse, hyperlight).",
                    kind: SettingsFieldKind::Enum,
                    value_display: d.sandbox.backend.label().into(),
                    edit_seed: d.sandbox.backend.label().into(),
                    modified: d.sandbox.backend != s.sandbox.backend,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::SandboxBinary,
                    key: "binary".into(),
                    group: None,
                    description: "Custom sandbox tool binary path (empty uses default `nono` / `safehouse` / `hluk`).",
                    kind: SettingsFieldKind::OptionalText,
                    value_display: display_opt(&d.sandbox.binary),
                    edit_seed: d.sandbox.binary.clone().unwrap_or_default(),
                    modified: d.sandbox.binary != s.sandbox.binary,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::SandboxProfile,
                    key: "profile".into(),
                    group: None,
                    description: "Default nono profile name or path passed to --profile.",
                    kind: SettingsFieldKind::OptionalText,
                    value_display: display_opt(&d.sandbox.profile),
                    edit_seed: d.sandbox.profile.clone().unwrap_or_default(),
                    modified: d.sandbox.profile != s.sandbox.profile,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::SandboxAllowDirs,
                    key: "allow_dirs".into(),
                    group: None,
                    description: "Extra read-write directories allowed in sandbox (comma-separated).",
                    kind: SettingsFieldKind::StringList,
                    value_display: display_list(&d.sandbox.allow_dirs),
                    edit_seed: d.sandbox.allow_dirs.join(", "),
                    modified: d.sandbox.allow_dirs != s.sandbox.allow_dirs,
                    restart_required: false,
                },
                SettingsField {
                    id: SettingsFieldId::SandboxExtraArgs,
                    key: "extra_args".into(),
                    group: None,
                    description: "Extra arguments inserted before `--` in the sandbox command (comma-separated).",
                    kind: SettingsFieldKind::StringList,
                    value_display: display_list(&d.sandbox.extra_args),
                    edit_seed: d.sandbox.extra_args.join(", "),
                    modified: d.sandbox.extra_args != s.sandbox.extra_args,
                    restart_required: false,
                },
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
            ],
            SettingsSection::Heartbeat => {
                let resolved = d.agent_settings_for_purpose(HarnessPurpose::Heartbeat);
                vec![
                    SettingsField {
                        id: SettingsFieldId::HeartbeatEnabled,
                        key: "enabled".into(),
                        group: None,
                        description: "Enable periodic automatic Supervisor heartbeat runs across all repositories.",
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
                        description: "Interval in seconds between automatic heartbeat runs (0 = periodic runs disabled).",
                        kind: SettingsFieldKind::U64,
                        value_display: if d.heartbeat.interval_secs == 0 {
                            "0 (disabled)".into()
                        } else {
                            format!("{}s", d.heartbeat.interval_secs)
                        },
                        edit_seed: d.heartbeat.interval_secs.to_string(),
                        modified: d.heartbeat.interval_secs != s.heartbeat.interval_secs,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::HeartbeatModel,
                        key: "model".into(),
                        group: None,
                        description: "Optional model override for Supervisor heartbeat (defaults to active heartbeat harness's parent_model).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_model_fallback(
                            &d.heartbeat.model,
                            "parent_model",
                            &resolved.parent_model,
                        ),
                        edit_seed: d.heartbeat.model.clone().unwrap_or_default(),
                        modified: d.heartbeat.model != s.heartbeat.model,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::HeartbeatEffort,
                        key: "effort".into(),
                        group: None,
                        description: "Optional effort override for Supervisor heartbeat (defaults to active heartbeat harness's parent_effort).",
                        kind: SettingsFieldKind::OptionalText,
                        value_display: display_opt_effort_fallback(
                            &d.heartbeat.effort,
                            "parent_effort",
                            &resolved.parent_effort,
                        ),
                        edit_seed: d.heartbeat.effort.clone().unwrap_or_default(),
                        modified: d.heartbeat.effort != s.heartbeat.effort,
                        restart_required: false,
                    },
                    SettingsField {
                        id: SettingsFieldId::HeartbeatSkipWhenIdle,
                        key: "skip_when_idle".into(),
                        group: None,
                        description: "Skip automatic heartbeat runs when no parent, worker, or inbox item is active.",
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
                ]
            }
            SettingsSection::Repositories => {
                let mut fields = Vec::with_capacity(d.repos.len() * REPO_FIELDS_COUNT);
                for (i, repo) in d.repos.iter().enumerate() {
                    let saved_repo = s.repos.get(i);
                    let group_label = format!("repo #{} — {}", i + 1, repo.name);
                    let opt_harness_display =
                        |opt: Option<AgentBackend>, purpose: HarnessPurpose| match opt {
                            Some(b) => b.label().to_string(),
                            None => format!("inherit ({})", repo.harness_for(purpose, d).label()),
                        };
                    let opt_harness_seed = |opt: Option<AgentBackend>| {
                        opt.map(|b| b.label().to_string()).unwrap_or_default()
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
                        id: SettingsFieldId::RepoHarness(i),
                        key: "harness".into(),
                        group: None,
                        description: "Per-repository default harness override (inherit uses global harness).",
                        kind: SettingsFieldKind::Enum,
                        value_display: repo
                            .harness
                            .map(|b| b.label().to_string())
                            .unwrap_or_else(|| format!("inherit ({})", d.harness.label())),
                        edit_seed: opt_harness_seed(repo.harness),
                        modified: saved_repo.is_none_or(|sr| sr.harness != repo.harness),
                        restart_required: false,
                    });
                    fields.push(SettingsField {
                        id: SettingsFieldId::RepoHarnessesParent(i),
                        key: "harnesses.parent".into(),
                        group: None,
                        description: "Per-repository harness override for Parent Orchestrator standard wakes.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.parent,
                            HarnessPurpose::Parent,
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
                        description: "Per-repository harness override for task decomposition / planning wakes.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.planner,
                            HarnessPurpose::Planner,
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
                        description: "Per-repository harness override for Sub Workers.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.worker,
                            HarnessPurpose::Worker,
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
                        description: "Per-repository harness override for automated Review Agent runs.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.review,
                            HarnessPurpose::Review,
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
                        description: "Per-repository harness override for merge conflict resolution (inherits repo worker/default then global).",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.conflict,
                            HarnessPurpose::Conflict,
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
                        description: "Per-repository harness override for PR title/description drafting.",
                        kind: SettingsFieldKind::Enum,
                        value_display: opt_harness_display(
                            repo.harnesses.pr_draft,
                            HarnessPurpose::PrDraft,
                        ),
                        edit_seed: opt_harness_seed(repo.harnesses.pr_draft),
                        modified: saved_repo
                            .is_none_or(|sr| sr.harnesses.pr_draft != repo.harnesses.pr_draft),
                        restart_required: false,
                    });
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

fn display_bool(val: bool) -> String {
    if val { "true".into() } else { "false".into() }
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

fn display_opt_model_fallback(val: &Option<String>, fallback_key: &str, resolved: &str) -> String {
    match val.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None if !resolved.trim().is_empty() => format!("default ({resolved})"),
        None => format!("inherit ({fallback_key})"),
    }
}

fn display_opt_effort_fallback(
    val: &Option<String>,
    fallback_key: &str,
    resolved: &Option<String>,
) -> String {
    match val.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => match resolved.as_deref() {
            Some(r) => format!("default ({r})"),
            None => format!("inherit ({fallback_key})"),
        },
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

fn apply_text_value(cfg: &mut KuraConfig, id: SettingsFieldId, raw: &str) -> Result<(), String> {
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
        SettingsFieldId::AgentLanguage => {
            cfg.agent_language = parse_optional_string(raw);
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
        SettingsFieldId::ClaudeBinary => {
            if trimmed.is_empty() {
                return Err("Binary name cannot be empty".to_string());
            }
            cfg.claude.binary = trimmed.to_string();
        }
        SettingsFieldId::ClaudeParentModel => {
            cfg.claude.parent_model = trimmed.to_string();
        }
        SettingsFieldId::ClaudePlannerModel => {
            cfg.claude.planner_model = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudeWorkerModel => {
            cfg.claude.worker_model = trimmed.to_string();
        }
        SettingsFieldId::ClaudeReviewModel => {
            cfg.claude.review_model = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudeConflictModel => {
            cfg.claude.conflict_model = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudePrDraftModel => {
            cfg.claude.pr_draft_model = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudePermissionMode => {
            cfg.claude.permission_mode = trimmed.to_string();
        }
        SettingsFieldId::ClaudeParentEffort => {
            cfg.claude.parent_effort = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudePlannerEffort => {
            cfg.claude.planner_effort = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudeWorkerEffort => {
            cfg.claude.worker_effort = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudeReviewEffort => {
            cfg.claude.review_effort = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudeConflictEffort => {
            cfg.claude.conflict_effort = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudePrDraftEffort => {
            cfg.claude.pr_draft_effort = parse_optional_string(raw);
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
        SettingsFieldId::ClaudeParentMaxDecisions => {
            let n: usize = trimmed
                .parse()
                .map_err(|_| "Expected a non-negative integer (0 = unlimited)".to_string())?;
            cfg.claude.parent_max_decisions = n;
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
        SettingsFieldId::AntigravityParentModel => {
            cfg.antigravity.parent_model = trimmed.to_string();
        }
        SettingsFieldId::AntigravityPlannerModel => {
            cfg.antigravity.planner_model = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityWorkerModel => {
            cfg.antigravity.worker_model = trimmed.to_string();
        }
        SettingsFieldId::AntigravityReviewModel => {
            cfg.antigravity.review_model = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityConflictModel => {
            cfg.antigravity.conflict_model = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityPrDraftModel => {
            cfg.antigravity.pr_draft_model = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityParentEffort => {
            cfg.antigravity.parent_effort = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityPlannerEffort => {
            cfg.antigravity.planner_effort = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityWorkerEffort => {
            cfg.antigravity.worker_effort = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityReviewEffort => {
            cfg.antigravity.review_effort = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityConflictEffort => {
            cfg.antigravity.conflict_effort = parse_optional_string(raw);
        }
        SettingsFieldId::AntigravityPrDraftEffort => {
            cfg.antigravity.pr_draft_effort = parse_optional_string(raw);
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
        SettingsFieldId::CodexParentModel => {
            cfg.codex.parent_model = trimmed.to_string();
        }
        SettingsFieldId::CodexPlannerModel => {
            cfg.codex.planner_model = parse_optional_string(raw);
        }
        SettingsFieldId::CodexWorkerModel => {
            cfg.codex.worker_model = trimmed.to_string();
        }
        SettingsFieldId::CodexReviewModel => {
            cfg.codex.review_model = parse_optional_string(raw);
        }
        SettingsFieldId::CodexConflictModel => {
            cfg.codex.conflict_model = parse_optional_string(raw);
        }
        SettingsFieldId::CodexPrDraftModel => {
            cfg.codex.pr_draft_model = parse_optional_string(raw);
        }
        SettingsFieldId::CodexParentEffort => {
            cfg.codex.parent_effort = parse_optional_string(raw);
        }
        SettingsFieldId::CodexPlannerEffort => {
            cfg.codex.planner_effort = parse_optional_string(raw);
        }
        SettingsFieldId::CodexWorkerEffort => {
            cfg.codex.worker_effort = parse_optional_string(raw);
        }
        SettingsFieldId::CodexReviewEffort => {
            cfg.codex.review_effort = parse_optional_string(raw);
        }
        SettingsFieldId::CodexConflictEffort => {
            cfg.codex.conflict_effort = parse_optional_string(raw);
        }
        SettingsFieldId::CodexPrDraftEffort => {
            cfg.codex.pr_draft_effort = parse_optional_string(raw);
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
        SettingsFieldId::GrokParentModel => {
            cfg.grok.parent_model = trimmed.to_string();
        }
        SettingsFieldId::GrokPlannerModel => {
            cfg.grok.planner_model = parse_optional_string(raw);
        }
        SettingsFieldId::GrokWorkerModel => {
            cfg.grok.worker_model = trimmed.to_string();
        }
        SettingsFieldId::GrokReviewModel => {
            cfg.grok.review_model = parse_optional_string(raw);
        }
        SettingsFieldId::GrokConflictModel => {
            cfg.grok.conflict_model = parse_optional_string(raw);
        }
        SettingsFieldId::GrokPrDraftModel => {
            cfg.grok.pr_draft_model = parse_optional_string(raw);
        }
        SettingsFieldId::GrokParentEffort => {
            cfg.grok.parent_effort = parse_optional_string(raw);
        }
        SettingsFieldId::GrokPlannerEffort => {
            cfg.grok.planner_effort = parse_optional_string(raw);
        }
        SettingsFieldId::GrokWorkerEffort => {
            cfg.grok.worker_effort = parse_optional_string(raw);
        }
        SettingsFieldId::GrokReviewEffort => {
            cfg.grok.review_effort = parse_optional_string(raw);
        }
        SettingsFieldId::GrokConflictEffort => {
            cfg.grok.conflict_effort = parse_optional_string(raw);
        }
        SettingsFieldId::GrokPrDraftEffort => {
            cfg.grok.pr_draft_effort = parse_optional_string(raw);
        }
        SettingsFieldId::GrokPermissionMode => {
            cfg.grok.permission_mode = trimmed.to_string();
        }
        SettingsFieldId::GrokSandboxProfile => {
            cfg.grok.sandbox_profile = parse_optional_string(raw);
        }
        SettingsFieldId::ReviewViewerCommand => {
            cfg.review.viewer_command = parse_optional_string(raw);
        }
        SettingsFieldId::ReviewPrViewerCommand => {
            cfg.review.pr_viewer_command = parse_optional_string(raw);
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
        SettingsFieldId::HeartbeatIntervalSecs => {
            let secs: u64 = trimmed
                .parse()
                .map_err(|_| "Expected a non-negative integer in seconds (e.g. 300)".to_string())?;
            cfg.heartbeat.interval_secs = secs;
        }
        SettingsFieldId::HeartbeatModel => {
            cfg.heartbeat.model = parse_optional_string(raw);
        }
        SettingsFieldId::HeartbeatEffort => {
            cfg.heartbeat.effort = parse_optional_string(raw);
        }
        SettingsFieldId::HeartbeatMaxHistory => {
            let n: usize = trimmed
                .parse()
                .map_err(|_| "Expected a non-negative integer (e.g. 20)".to_string())?;
            cfg.heartbeat.max_history = n;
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
            if trimmed.is_empty() {
                return Err("Linear team key cannot be empty".to_string());
            }
            if let Some(repo) = cfg.repos.get_mut(idx) {
                repo.linear_team = trimmed.to_string();
            }
        }
        SettingsFieldId::RepoLinearLabel(idx) => {
            if let Some(repo) = cfg.repos.get_mut(idx) {
                repo.linear_label = parse_optional_string(raw);
            }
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
        | SettingsFieldId::HarnessesParent
        | SettingsFieldId::HarnessesPlanner
        | SettingsFieldId::HarnessesWorker
        | SettingsFieldId::HarnessesReview
        | SettingsFieldId::HarnessesConflict
        | SettingsFieldId::HarnessesPrDraft
        | SettingsFieldId::HarnessesHeartbeat
        | SettingsFieldId::AntigravityDangerouslySkipPermissions
        | SettingsFieldId::ReviewMode
        | SettingsFieldId::ReviewPrCreation
        | SettingsFieldId::ReviewLocalMergeStrategy
        | SettingsFieldId::ReviewCleanupWorktree
        | SettingsFieldId::UiShowBacklog
        | SettingsFieldId::UiLanguage
        | SettingsFieldId::SandboxBackend
        | SettingsFieldId::SandboxHyperlightNetwork
        | SettingsFieldId::HeartbeatEnabled
        | SettingsFieldId::HeartbeatSkipWhenIdle
        | SettingsFieldId::HeartbeatAutoStartTodo
        | SettingsFieldId::RepoReviewMode(_)
        | SettingsFieldId::RepoHarness(_)
        | SettingsFieldId::RepoHarnessesParent(_)
        | SettingsFieldId::RepoHarnessesPlanner(_)
        | SettingsFieldId::RepoHarnessesWorker(_)
        | SettingsFieldId::RepoHarnessesReview(_)
        | SettingsFieldId::RepoHarnessesConflict(_)
        | SettingsFieldId::RepoHarnessesPrDraft(_) => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_cycle_edit_and_save_workflow() {
        let dir = std::env::temp_dir().join(format!(
            "kura-settings-state-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        KuraConfig::write_starter_config(&cfg_path, std::path::Path::new("/tmp/sample")).unwrap();
        let initial = KuraConfig::load(&cfg_path).unwrap();

        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);
        assert!(!state.is_dirty());

        // Cycle harness from ClaudeCode -> Antigravity (hot-reloaded without daemon restart)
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

        // Save to disk & verify reload matches
        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);
        assert!(outcome.restart_notes.is_empty());
        assert!(!state.is_dirty());

        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded.harness, AgentBackend::Antigravity);
        assert_eq!(reloaded.max_concurrent_workers, Some(6));

        // Add & delete repo
        state.add_repo();
        assert_eq!(state.draft.repos.len(), 2);
        let removed = state.delete_selected_repo();
        assert_eq!(removed.as_deref(), Some("repo-2"));
        assert_eq!(state.draft.repos.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn harnesses_section_cycles_saves_and_hot_reloads() {
        let dir = std::env::temp_dir().join(format!(
            "kura-settings-harnesses-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        KuraConfig::write_starter_config(&cfg_path, std::path::Path::new("/tmp/sample")).unwrap();
        let initial = KuraConfig::load(&cfg_path).unwrap();

        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);
        let harnesses_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Harnesses)
            .unwrap();
        state.select_section(harnesses_idx);
        assert_eq!(state.current_section(), SettingsSection::Harnesses);
        assert_eq!(state.current_section().table_hint(), "[harnesses]");

        let fields = state.current_fields();
        assert_eq!(fields.len(), 7);
        assert_eq!(fields[0].key, "parent");
        assert_eq!(fields[0].value_display, "default (claude-code)");
        assert_eq!(fields[3].key, "review");
        assert_eq!(fields[4].key, "conflict");
        assert_eq!(fields[5].key, "pr_draft");
        assert_eq!(fields[6].key, "heartbeat");
        assert_eq!(fields[6].value_display, "default (claude-code)");
        assert!(!fields[6].restart_required);

        // Cycle `parent`: None -> ClaudeCode -> Antigravity
        state.activate_selected();
        assert_eq!(state.draft.harnesses.parent, Some(AgentBackend::ClaudeCode));
        state.activate_selected();
        assert_eq!(
            state.draft.harnesses.parent,
            Some(AgentBackend::Antigravity)
        );
        assert!(state.section_is_dirty(SettingsSection::Harnesses));
        assert!(state.restart_required_changes().is_empty());

        // Move to `review` (idx 3) and cycle to Codex (None -> ClaudeCode -> Antigravity -> Codex)
        state.field_idx = 3;
        state.activate_selected();
        state.activate_selected();
        state.activate_selected();
        assert_eq!(state.draft.harnesses.review, Some(AgentBackend::Codex));

        // Move to `conflict` (idx 4) and cycle to GrokBuild (4 steps)
        state.field_idx = 4;
        for _ in 0..4 {
            state.activate_selected();
        }
        assert_eq!(
            state.draft.harnesses.conflict,
            Some(AgentBackend::GrokBuild)
        );

        // Move to `heartbeat` (idx 6) and cycle to Codex (3 steps)
        state.field_idx = 6;
        for _ in 0..3 {
            state.activate_selected();
        }
        assert_eq!(state.draft.harnesses.heartbeat, Some(AgentBackend::Codex));
        assert_eq!(state.current_fields()[6].value_display, "codex");
        assert!(state.current_fields()[6].modified);

        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);
        assert!(outcome.restart_notes.is_empty());
        assert!(!state.is_dirty());

        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded.harnesses.parent, Some(AgentBackend::Antigravity));
        assert_eq!(reloaded.harnesses.review, Some(AgentBackend::Codex));
        assert_eq!(reloaded.harnesses.conflict, Some(AgentBackend::GrokBuild));
        assert_eq!(reloaded.harnesses.heartbeat, Some(AgentBackend::Codex));
        assert_eq!(reloaded.harnesses.worker, None);
        assert_eq!(reloaded.harnesses.planner, None);
        assert_eq!(reloaded.harnesses.pr_draft, None);

        // Cycle `heartbeat` through GrokBuild back to None (default) and verify save clears it
        state.activate_selected();
        assert_eq!(
            state.draft.harnesses.heartbeat,
            Some(AgentBackend::GrokBuild)
        );
        state.activate_selected();
        assert_eq!(state.draft.harnesses.heartbeat, None);
        assert_eq!(
            state.current_fields()[6].value_display,
            "default (claude-code)"
        );
        state.save_to_disk().unwrap();
        let reloaded_hb = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded_hb.harnesses.heartbeat, None);

        // Cycle `conflict` once more wraps back to None (default)
        state.field_idx = 4;
        state.activate_selected();
        assert_eq!(state.draft.harnesses.conflict, None);
        state.save_to_disk().unwrap();
        let reloaded2 = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded2.harnesses.conflict, None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sandbox_section_cycles_to_hyperlight_and_persists_options() {
        let dir = std::env::temp_dir().join(format!(
            "kura-settings-hyperlight-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        KuraConfig::write_starter_config(&cfg_path, std::path::Path::new("/tmp/sample")).unwrap();
        let initial = KuraConfig::load(&cfg_path).unwrap();

        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);
        let sandbox_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Sandbox)
            .unwrap();
        state.select_section(sandbox_idx);
        assert_eq!(state.current_section(), SettingsSection::Sandbox);

        // Cycle backend: None -> Nono -> Safehouse -> Hyperlight
        for _ in 0..3 {
            state.activate_selected();
        }
        assert_eq!(state.draft.sandbox.backend, SandboxBackendKind::Hyperlight);

        // Edit hyperlight.initrd (field idx 6)
        state.field_idx = 6;
        state.activate_selected();
        state
            .editing
            .as_mut()
            .unwrap()
            .input
            .insert_str("~/vm/rootfs.cpio");
        assert!(state.commit_edit());

        // Toggle hyperlight.network (field idx 8)
        state.field_idx = 8;
        state.activate_selected();
        assert!(state.draft.sandbox.hyperlight.network);

        // Edit hyperlight.net_allow (field idx 9)
        state.field_idx = 9;
        state.activate_selected();
        state
            .editing
            .as_mut()
            .unwrap()
            .input
            .insert_str("api.anthropic.com, github.com");
        assert!(state.commit_edit());

        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);
        assert!(outcome.restart_notes.is_empty());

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
    fn all_four_harness_sections_expose_edit_and_save_all_six_models_and_efforts() {
        let dir = std::env::temp_dir().join(format!(
            "kura-settings-harness-models-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        KuraConfig::write_starter_config(&cfg_path, std::path::Path::new("/tmp/sample")).unwrap();
        let initial = KuraConfig::load(&cfg_path).unwrap();

        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);

        let expected_keys = [
            "parent_model",
            "planner_model",
            "worker_model",
            "review_model",
            "conflict_model",
            "pr_draft_model",
            "parent_effort",
            "planner_effort",
            "worker_effort",
            "review_effort",
            "conflict_effort",
            "pr_draft_effort",
        ];

        for (section, prefix) in [
            (SettingsSection::Claude, "c"),
            (SettingsSection::Antigravity, "a"),
            (SettingsSection::Codex, "x"),
            (SettingsSection::Grok, "g"),
        ] {
            let section_idx = SettingsSection::ALL
                .iter()
                .position(|s| *s == section)
                .unwrap();
            state.select_section(section_idx);
            let fields = state.current_fields();

            // Verify unset fallback hints are displayed for optional fields.
            let conflict_effort_field = fields
                .iter()
                .find(|f| f.key == "conflict_effort")
                .expect("conflict_effort field");
            assert_eq!(conflict_effort_field.value_display, "default (low)");

            for key in expected_keys {
                let idx = fields
                    .iter()
                    .position(|f| f.key == key)
                    .unwrap_or_else(|| panic!("{section:?} missing field {key}"));
                state.field_idx = idx;
                state.activate_selected();
                assert!(state.is_editing(), "{section:?}.{key} should be editable");
                let val = format!("{prefix}-{key}");
                state.editing.as_mut().unwrap().input.clear();
                state.editing.as_mut().unwrap().input.insert_str(&val);
                assert!(state.commit_edit(), "{section:?}.{key} commit failed");
            }
            assert!(state.section_is_dirty(section));
        }

        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);
        assert!(outcome.restart_notes.is_empty());
        assert!(!state.is_dirty());

        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        for (backend, prefix) in [
            (AgentBackend::ClaudeCode, "c"),
            (AgentBackend::Antigravity, "a"),
            (AgentBackend::Codex, "x"),
            (AgentBackend::GrokBuild, "g"),
        ] {
            let s = reloaded.agent_settings_for(backend);
            assert_eq!(s.parent_model, format!("{prefix}-parent_model"));
            assert_eq!(s.planner_model, format!("{prefix}-planner_model"));
            assert_eq!(s.worker_model, format!("{prefix}-worker_model"));
            assert_eq!(s.review_model, format!("{prefix}-review_model"));
            assert_eq!(s.conflict_model, format!("{prefix}-conflict_model"));
            assert_eq!(s.pr_draft_model, format!("{prefix}-pr_draft_model"));
            assert_eq!(
                s.parent_effort.as_deref(),
                Some(format!("{prefix}-parent_effort").as_str())
            );
            assert_eq!(
                s.planner_effort.as_deref(),
                Some(format!("{prefix}-planner_effort").as_str())
            );
            assert_eq!(
                s.worker_effort.as_deref(),
                Some(format!("{prefix}-worker_effort").as_str())
            );
            assert_eq!(
                s.review_effort.as_deref(),
                Some(format!("{prefix}-review_effort").as_str())
            );
            assert_eq!(
                s.conflict_effort.as_deref(),
                Some(format!("{prefix}-conflict_effort").as_str())
            );
            assert_eq!(
                s.pr_draft_effort.as_deref(),
                Some(format!("{prefix}-pr_draft_effort").as_str())
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repositories_section_edits_displays_inheritance_and_saves_repo_harnesses() {
        let dir = std::env::temp_dir().join(format!(
            "kura-settings-repo-harnesses-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        KuraConfig::write_starter_config(&cfg_path, std::path::Path::new("/tmp/sample")).unwrap();
        let mut initial = KuraConfig::load(&cfg_path).unwrap();
        initial.harness = AgentBackend::ClaudeCode;
        initial.harnesses.review = Some(AgentBackend::GrokBuild);
        initial.save_preserving_comments(&cfg_path).unwrap();

        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);
        let repo_section_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Repositories)
            .unwrap();
        state.select_section(repo_section_idx);

        let fields = state.current_fields();
        assert_eq!(fields.len(), REPO_FIELDS_COUNT);
        let find_display = |fs: &[SettingsField], key: &str| -> String {
            fs.iter()
                .find(|f| f.key == key)
                .unwrap_or_else(|| panic!("missing field {key}"))
                .value_display
                .clone()
        };

        // Initial inherited display reflects global harness and [harnesses].review.
        assert_eq!(find_display(&fields, "harness"), "inherit (claude-code)");
        assert_eq!(
            find_display(&fields, "harnesses.parent"),
            "inherit (claude-code)"
        );
        assert_eq!(
            find_display(&fields, "harnesses.review"),
            "inherit (grok-build)"
        );
        assert_eq!(
            find_display(&fields, "harnesses.conflict"),
            "inherit (claude-code)"
        );

        // Cycle repo.harness: None -> ClaudeCode -> Antigravity -> Codex
        let harness_idx = fields.iter().position(|f| f.key == "harness").unwrap();
        state.field_idx = harness_idx;
        for _ in 0..3 {
            state.activate_selected();
        }
        assert_eq!(state.draft.repos[0].harness, Some(AgentBackend::Codex));

        // Unset repo.harnesses.* now inherit from repo.harness (codex), overriding global [harnesses].review.
        let fields_after = state.current_fields();
        assert_eq!(find_display(&fields_after, "harness"), "codex");
        assert_eq!(
            find_display(&fields_after, "harnesses.review"),
            "inherit (codex)"
        );
        assert_eq!(
            find_display(&fields_after, "harnesses.conflict"),
            "inherit (codex)"
        );

        // Cycle repo.harnesses.worker: None -> ClaudeCode -> Antigravity
        let worker_idx = fields_after
            .iter()
            .position(|f| f.key == "harnesses.worker")
            .unwrap();
        state.field_idx = worker_idx;
        state.activate_selected();
        state.activate_selected();
        assert_eq!(
            state.draft.repos[0].harnesses.worker,
            Some(AgentBackend::Antigravity)
        );
        // Unset harnesses.conflict inherits from repo.harnesses.worker.
        let fields_worker = state.current_fields();
        assert_eq!(
            find_display(&fields_worker, "harnesses.conflict"),
            "inherit (antigravity)"
        );

        // Cycle repo.harnesses.pr_draft: None -> ClaudeCode
        let pr_draft_idx = fields_worker
            .iter()
            .position(|f| f.key == "harnesses.pr_draft")
            .unwrap();
        state.field_idx = pr_draft_idx;
        state.activate_selected();
        assert_eq!(
            state.draft.repos[0].harnesses.pr_draft,
            Some(AgentBackend::ClaudeCode)
        );

        // Save to disk (no daemon restart required) and verify roundtrip.
        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);
        assert!(outcome.restart_notes.is_empty());
        assert!(!state.is_dirty());

        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded.repos[0].harness, Some(AgentBackend::Codex));
        assert_eq!(
            reloaded.repos[0].harnesses.worker,
            Some(AgentBackend::Antigravity)
        );
        assert_eq!(
            reloaded.repos[0].harnesses.pr_draft,
            Some(AgentBackend::ClaudeCode)
        );

        // add_repo jumps to the first field (RepoId(1)) of the newly added repository.
        state.add_repo();
        assert_eq!(state.draft.repos.len(), 2);
        assert_eq!(
            state.selected_field().unwrap().id,
            SettingsFieldId::RepoId(1)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn heartbeat_section_displays_fallbacks_validates_edits_and_persists_preserving_comments() {
        let dir = std::env::temp_dir().join(format!(
            "kura-settings-heartbeat-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        KuraConfig::write_starter_config(&cfg_path, std::path::Path::new("/tmp/sample")).unwrap();
        let starter = std::fs::read_to_string(&cfg_path).unwrap();
        let with_comment = starter.replacen(
            "[heartbeat]\n",
            "[heartbeat]\n# Keep custom heartbeat comment\n",
            1,
        );
        std::fs::write(&cfg_path, &with_comment).unwrap();
        let initial = KuraConfig::load(&cfg_path).unwrap();

        let mut state = SettingsState::new(Some(cfg_path.clone()), initial);

        // Verify section placement (after Sandbox, before Repositories) and metadata.
        let sandbox_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Sandbox)
            .unwrap();
        let heartbeat_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Heartbeat)
            .unwrap();
        let repos_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Repositories)
            .unwrap();
        assert_eq!(heartbeat_idx, sandbox_idx + 1);
        assert_eq!(repos_idx, heartbeat_idx + 1);

        state.select_section(heartbeat_idx);
        assert_eq!(state.current_section(), SettingsSection::Heartbeat);
        assert_eq!(state.current_section().title(), "Heartbeat");
        assert_eq!(state.current_section().table_hint(), "[heartbeat]");

        let fields = state.current_fields();
        let keys: Vec<&str> = fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "enabled",
                "interval_secs",
                "model",
                "effort",
                "skip_when_idle",
                "auto_start_todo",
                "max_history",
            ]
        );
        assert!(fields.iter().all(|f| !f.restart_required));

        // Verify default values and fallback display for model / effort.
        let default_settings = state
            .draft
            .agent_settings_for_purpose(HarnessPurpose::Heartbeat);
        assert_eq!(fields[0].value_display, "false");
        assert_eq!(fields[1].value_display, "300s");
        assert_eq!(
            fields[2].value_display,
            format!("default ({})", default_settings.parent_model)
        );
        assert_eq!(
            fields[3].value_display,
            match default_settings.parent_effort.as_deref() {
                Some(effort) => format!("default ({effort})"),
                None => "inherit (parent_effort)".to_string(),
            }
        );
        assert_eq!(fields[4].value_display, "true");
        assert_eq!(fields[5].value_display, "false");
        assert_eq!(fields[6].value_display, "20");

        // When active heartbeat harness has no parent_effort, effort displays inherit hint.
        state.draft.claude.parent_effort = None;
        assert_eq!(
            state.current_fields()[3].value_display,
            "inherit (parent_effort)"
        );

        // Fallback follows active heartbeat harness's parent_model / parent_effort.
        state.draft.harnesses.heartbeat = Some(AgentBackend::Codex);
        state.draft.codex.parent_model = "gpt-5.4".into();
        state.draft.codex.parent_effort = Some("high".into());
        let fields_codex = state.current_fields();
        assert_eq!(fields_codex[2].value_display, "default (gpt-5.4)");
        assert_eq!(fields_codex[3].value_display, "default (high)");

        // Toggle bool fields: enabled (0), skip_when_idle (4), auto_start_todo (5).
        state.field_idx = 0;
        state.activate_selected();
        assert!(state.draft.heartbeat.enabled);

        state.field_idx = 4;
        state.activate_selected();
        assert!(!state.draft.heartbeat.skip_when_idle);

        state.field_idx = 5;
        state.activate_selected();
        assert!(state.draft.heartbeat.auto_start_todo);

        // Edit interval_secs (1): reject invalid, accept 0 ("0 (disabled)"), then set 600 ("600s").
        state.field_idx = 1;
        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("-10");
        assert!(!state.commit_edit());
        assert!(state.editing.as_ref().unwrap().error.is_some());

        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("0");
        assert!(state.commit_edit());
        assert_eq!(state.draft.heartbeat.interval_secs, 0);
        assert_eq!(state.current_fields()[1].value_display, "0 (disabled)");

        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("600");
        assert!(state.commit_edit());
        assert_eq!(state.draft.heartbeat.interval_secs, 600);
        assert_eq!(state.current_fields()[1].value_display, "600s");

        // Edit model (2) and effort (3).
        state.field_idx = 2;
        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("o3-mini");
        assert!(state.commit_edit());
        assert_eq!(state.draft.heartbeat.model.as_deref(), Some("o3-mini"));
        assert_eq!(state.current_fields()[2].value_display, "o3-mini");

        state.field_idx = 3;
        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("low");
        assert!(state.commit_edit());
        assert_eq!(state.draft.heartbeat.effort.as_deref(), Some("low"));
        assert_eq!(state.current_fields()[3].value_display, "low");

        // Edit max_history (6): reject invalid, accept 50.
        state.field_idx = 6;
        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("abc");
        assert!(!state.commit_edit());
        assert!(state.editing.as_ref().unwrap().error.is_some());

        state.editing.as_mut().unwrap().input.clear();
        state.editing.as_mut().unwrap().input.insert_str("50");
        assert!(state.commit_edit());
        assert_eq!(state.draft.heartbeat.max_history, 50);
        assert_eq!(state.current_fields()[6].value_display, "50");

        assert!(state.section_is_dirty(SettingsSection::Heartbeat));
        assert!(state.restart_required_changes().is_empty());

        // Save to disk preserving comments and verify reload matches.
        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);
        assert!(outcome.restart_notes.is_empty());
        assert!(!state.is_dirty());

        let written = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(written.contains("# Keep custom heartbeat comment"));

        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert!(reloaded.heartbeat.enabled);
        assert_eq!(reloaded.heartbeat.interval_secs, 600);
        assert_eq!(reloaded.heartbeat.model.as_deref(), Some("o3-mini"));
        assert_eq!(reloaded.heartbeat.effort.as_deref(), Some("low"));
        assert!(!reloaded.heartbeat.skip_when_idle);
        assert!(reloaded.heartbeat.auto_start_todo);
        assert_eq!(reloaded.heartbeat.max_history, 50);

        // Clearing model and effort with empty string removes overrides and restores fallbacks.
        state.field_idx = 2;
        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        assert!(state.commit_edit());
        assert_eq!(state.draft.heartbeat.model, None);
        assert_eq!(state.current_fields()[2].value_display, "default (gpt-5.4)");

        state.field_idx = 3;
        state.activate_selected();
        state.editing.as_mut().unwrap().input.clear();
        assert!(state.commit_edit());
        assert_eq!(state.draft.heartbeat.effort, None);
        assert_eq!(state.current_fields()[3].value_display, "default (high)");

        let outcome2 = state.save_to_disk().unwrap();
        assert!(outcome2.persisted_to_disk);
        assert!(outcome2.restart_notes.is_empty());

        let reloaded2 = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded2.heartbeat.model, None);
        assert_eq!(reloaded2.heartbeat.effort, None);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
