pub mod antigravity_runner;
pub mod claude_runner;
pub mod codex_runner;
pub mod command;
pub mod config;
pub mod daemon;
pub mod desktop_notification;
pub mod engine;
pub mod external_hook;
pub mod grok_runner;
pub mod ipc;
pub mod knowledge;
pub mod linear;
pub mod linear_comment;
pub mod linear_status;
pub mod mcp;
pub mod model;
pub mod model_catalog;
pub mod pr_poll;
pub mod review;
pub mod rui;
pub mod runner;
pub mod sandbox;
pub mod seed;
pub mod sqlite_store;
pub mod store;
pub mod worktree;

pub use antigravity_runner::AntigravityRunner;
pub use claude_runner::ClaudeCodeRunner;
pub use codex_runner::CodexRunner;
pub use command::Command;
pub use config::{
    AgentRoleConfig, AgentsConfig, HarnessPurpose, HarnessesConfig, HeartbeatConfig,
    HyperlightConfig, KnowledgeConfig, KuraConfig, Language, LinearCommentsConfig,
    LinearWorkspaceConfig, LocalMergeStrategy, PrCreationMode, PromptRole, PromptsConfig,
    RepoConfig, RepoHarnessesConfig, ResolvedRoleSettings, ReviewConfig, ReviewMode, ReviewOwner,
    SandboxBackendKind, SandboxConfig, SkillsConfig, UiConfig, normalize_sandbox_profile,
    normalize_skill_name,
};
pub use daemon::{run_daemon, run_daemon_from_config_path, spawn_detached_daemon};
pub use engine::{
    HUMAN_ASSESSMENT_SCHEMA, HumanAssessmentOutput, KNOWLEDGE_CONSOLIDATION_SCHEMA,
    KnowledgeConsolidationOutput, KuraEngine, RepoKnowledgeOutput,
};
pub use external_hook::{
    CLAUDE_HOOK_EVENTS, ClaudeHookEnv, ClaudeHooksInstallResult, ClaudeHooksStatus,
    ClaudeTranscriptSummary, KURA_CLAUDE_HOOK_SUBCOMMAND, collect_hook_env,
    default_claude_settings_path, inspect_claude_hooks, install_claude_hooks,
    parse_claude_hook_json, read_claude_transcript_summary, resolve_claude_hook_command,
    summarize_claude_tool_call, uninstall_claude_hooks,
};
pub use ipc::{DaemonStatus, DaemonStatusPoll, IPC_PROTOCOL_VERSION, IpcClient};
pub use knowledge::{
    ConsolidationResult, ConsolidationUpdate, InboxEntry, KnowledgeScope, KnowledgeStore,
    validate_repo_id,
};
pub use linear::LinearClient;
pub use linear_status::{LinearIssueStates, WorkflowState};
pub use mcp::{
    build_parent_mcp_config_json, build_supervisor_mcp_config_json, mcp_tool_definitions,
    run_mcp_server, run_supervisor_mcp_server, supervisor_mcp_tool_definitions,
};
pub use model::*;
pub use model_catalog::{
    ModelCatalog, ModelCatalogSource, ModelOption, discover_models_for_backend,
    discover_models_for_config,
};
pub use pr_poll::{
    GhPrFeedbackItem, GhPrFeedbackKind, GhPrSnapshot, GhPrState, PR_FEEDBACK_APPROVE_OPTION,
    PR_FEEDBACK_IGNORE_OPTION, parse_gh_inline_comments_json, parse_gh_pr_view_json,
    poll_github_pr,
};
pub use review::{
    DEFAULT_MAX_DIFF_BYTES, EffectiveReviewMode, ReviewDiagnosis, binary_in_path,
    collect_issue_diff, detect_github_remote, detect_merge_conflicts,
    detect_merge_conflicts_against_base, diagnose_repo_review,
};
pub use rui::{
    RuiClient, default_rui_socket_path, parse_github_owner_repo, parse_pr_number,
    resolve_rui_socket_path,
};
pub use runner::{AgentLaunchSpec, AgentRunner, RunnerEvent, RunnerHandle};
pub use sandbox::{
    HarnessDiagnosis, KURA_MANAGED_ENV, SandboxBackend, SandboxDiagnosis, SandboxProfileSource,
    build_sandbox, diagnose_harnesses, diagnose_sandbox,
};
pub use sqlite_store::SqliteStore;
pub use store::{InMemoryStore, StateStore};
pub use worktree::{ensure_worktree, git_commit_exists};
