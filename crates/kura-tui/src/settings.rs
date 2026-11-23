use crate::app::TextInput;
use anyhow::Result;
use kura_core::{
    AgentBackend, KuraConfig, LocalMergeStrategy, PrCreationMode, RepoConfig, ReviewMode,
    SandboxBackendKind,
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
    Repositories,
    Storage,
}

impl SettingsSection {
    pub const ALL: [Self; 12] = [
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

    LinearApiKeyEnv,
    LinearLabel,
    LinearAssignee,
    LinearSyncIntervalSecs,

    ClaudeBinary,
    ClaudeParentModel,
    ClaudeWorkerModel,
    ClaudePermissionMode,
    ClaudeParentEffort,
    ClaudeWorkerEffort,
    ClaudeWorkerMaxBudgetUsd,
    ClaudeParentMaxDecisions,
    ClaudeSandboxProfile,

    AntigravityBinary,
    AntigravityParentModel,
    AntigravityWorkerModel,
    AntigravityMode,
    AntigravityDangerouslySkipPermissions,
    AntigravitySandboxProfile,

    CodexBinary,
    CodexParentModel,
    CodexWorkerModel,
    CodexSandbox,
    CodexSandboxProfile,

    GrokBinary,
    GrokParentModel,
    GrokWorkerModel,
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

    RepoId(usize),
    RepoName(usize),
    RepoPath(usize),
    RepoDefaultBranch(usize),
    RepoLinearWorkspace(usize),
    RepoLinearTeam(usize),
    RepoLinearLabel(usize),
    RepoReviewMode(usize),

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
            | Self::RepoReviewMode(i) => Some(i),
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
        });
        let repo_section_idx = SettingsSection::ALL
            .iter()
            .position(|s| *s == SettingsSection::Repositories)
            .unwrap_or(0);
        self.section_idx = repo_section_idx;
        self.focus = SettingsPaneFocus::Fields;
        // Jump to the first field of the newly added repository (8 fields per repo).
        self.field_idx = (self.draft.repos.len() - 1) * 8;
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
            SettingsSection::Claude => vec![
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
            ],
            SettingsSection::Antigravity => vec![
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
            ],
            SettingsSection::Codex => vec![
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
            ],
            SettingsSection::Grok => vec![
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
            ],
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
            SettingsSection::Repositories => {
                let mut fields = Vec::with_capacity(d.repos.len() * 7);
                for (i, repo) in d.repos.iter().enumerate() {
                    let saved_repo = s.repos.get(i);
                    let group_label = format!("repo #{} — {}", i + 1, repo.name);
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
        Some(s) if !s.is_empty() => s.to_string(),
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
        SettingsFieldId::ClaudeWorkerModel => {
            cfg.claude.worker_model = trimmed.to_string();
        }
        SettingsFieldId::ClaudePermissionMode => {
            cfg.claude.permission_mode = trimmed.to_string();
        }
        SettingsFieldId::ClaudeParentEffort => {
            cfg.claude.parent_effort = parse_optional_string(raw);
        }
        SettingsFieldId::ClaudeWorkerEffort => {
            cfg.claude.worker_effort = parse_optional_string(raw);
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
        SettingsFieldId::AntigravityWorkerModel => {
            cfg.antigravity.worker_model = trimmed.to_string();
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
        SettingsFieldId::CodexWorkerModel => {
            cfg.codex.worker_model = trimmed.to_string();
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
        SettingsFieldId::GrokWorkerModel => {
            cfg.grok.worker_model = trimmed.to_string();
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
        | SettingsFieldId::AntigravityDangerouslySkipPermissions
        | SettingsFieldId::ReviewMode
        | SettingsFieldId::ReviewPrCreation
        | SettingsFieldId::ReviewLocalMergeStrategy
        | SettingsFieldId::ReviewCleanupWorktree
        | SettingsFieldId::UiShowBacklog
        | SettingsFieldId::UiLanguage
        | SettingsFieldId::SandboxBackend
        | SettingsFieldId::SandboxHyperlightNetwork
        | SettingsFieldId::RepoReviewMode(_) => {}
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
        assert_eq!(fields.len(), 6);
        assert_eq!(fields[0].key, "parent");
        assert_eq!(fields[0].value_display, "default (claude-code)");
        assert_eq!(fields[3].key, "review");
        assert_eq!(fields[4].key, "conflict");
        assert_eq!(fields[5].key, "pr_draft");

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

        let outcome = state.save_to_disk().unwrap();
        assert!(outcome.persisted_to_disk);
        assert!(outcome.restart_notes.is_empty());
        assert!(!state.is_dirty());

        let reloaded = KuraConfig::load(&cfg_path).unwrap();
        assert_eq!(reloaded.harnesses.parent, Some(AgentBackend::Antigravity));
        assert_eq!(reloaded.harnesses.review, Some(AgentBackend::Codex));
        assert_eq!(reloaded.harnesses.conflict, Some(AgentBackend::GrokBuild));
        assert_eq!(reloaded.harnesses.worker, None);
        assert_eq!(reloaded.harnesses.planner, None);
        assert_eq!(reloaded.harnesses.pr_draft, None);

        // Cycle `conflict` once more wraps back to None (default)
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
}
