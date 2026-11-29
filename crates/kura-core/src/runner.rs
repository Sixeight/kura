use crate::model::{IssueId, LogLevel, RepoId, SessionId, SessionRole, TodoItem, TokenUsage};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// 実際に Claude Code 等のエージェントプロセスを起動する際の仕様。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentLaunchSpec {
    pub session_id: SessionId,
    pub issue_id: IssueId,
    pub repo_id: RepoId,
    pub role: SessionRole,
    pub working_dir: String,
    /// kura が管理するリポジトリ本体のパス (sandbox で共有 `.git` を求めるのに使う)
    pub repo_dir: String,
    pub prompt: String,
    pub append_system_prompt: Option<String>,
    pub model: String,
    pub permission_mode: String,
    /// true の場合、親エージェント用に短命 One-shot (`--restricted --json-schema`) で起動する
    pub one_shot: bool,
    /// `--json-schema` で構造化出力を強制する場合の JSON Schema 文字列
    pub json_schema: Option<String>,
    /// 既存 Claude Code セッションを `--resume` で再開する場合の外部セッション ID
    pub resume_session_id: Option<String>,
    /// `--mcp-config` (+ `--strict-mcp-config`) へ渡す MCP 設定 JSON
    #[serde(default)]
    pub mcp_config_json: Option<String>,
    /// `--tools` で許可する組み込みツール一覧（例: "Read,Grep,Glob"）
    #[serde(default)]
    pub builtin_tools: Option<String>,
    /// `--allowedTools` で自動許可するツールパターン一覧（例: ["Read", "Grep", "Glob", "mcp__kura__*"]）
    #[serde(default)]
    pub allowed_tools: Vec<String>,
    /// `--add-dir` で追加アクセスを許可するディレクトリ（マルチリポジトリや worktree の参照用）
    #[serde(default)]
    pub add_dirs: Vec<String>,
    /// `--permission-prompts` の指定（例: "none"）
    #[serde(default)]
    pub permission_prompts: Option<String>,
    /// `--effort` の指定（例: "low", "medium", "high"）
    #[serde(default)]
    pub effort: Option<String>,
    /// `--max-budget-usd` の上限指定（Claude Code の暴走防止用）
    #[serde(default)]
    pub max_budget_usd: Option<f64>,
    /// Optional skill name configured for this repository/role (without leading `/` or `$`).
    #[serde(default)]
    pub skill: Option<String>,
}

impl AgentLaunchSpec {
    /// Names of MCP servers explicitly configured or required by kura for this session
    /// (from `mcp_config_json`'s `mcpServers` keys and `mcp__<server>__*` entries in `allowed_tools`).
    pub fn configured_mcp_servers(&self) -> HashSet<String> {
        let mut servers = HashSet::new();
        if let Some(raw) = self.mcp_config_json.as_deref()
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(raw)
            && let Some(map) = val.get("mcpServers").and_then(serde_json::Value::as_object)
        {
            servers.extend(map.keys().cloned());
        }
        for tool in &self.allowed_tools {
            if let Some(rest) = tool.strip_prefix("mcp__")
                && let Some((name, _)) = rest.split_once("__")
                && !name.is_empty()
            {
                servers.insert(name.to_string());
            }
        }
        servers
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunnerHandle {
    pub session_id: SessionId,
    pub external_session_id: Option<String>,
    pub pid: Option<u32>,
}

/// バックグラウンドで動作中のエージェントプロセスから `KuraEngine` へ届く非同期イベント。
#[derive(Debug, Clone)]
pub enum RunnerEvent {
    SessionBound {
        session_id: SessionId,
        external_session_id: String,
    },
    Log {
        session_id: SessionId,
        level: LogLevel,
        message: String,
    },
    Progress {
        session_id: SessionId,
        progress_pct: u8,
    },
    TodoUpdated {
        session_id: SessionId,
        todos: Vec<TodoItem>,
    },
    Summary {
        session_id: SessionId,
        text: String,
    },
    Tokens {
        session_id: SessionId,
        tokens_used: u64,
        usage: TokenUsage,
    },
    Finished {
        session_id: SessionId,
        success: bool,
        final_text: String,
        structured_output: Option<serde_json::Value>,
        error: Option<String>,
    },
}

/// Claude Code CLI や将来的な別エージェントバックエンドを差し替え可能にする抽象境界。
pub trait AgentRunner: Send + Sync {
    fn launch(&self, spec: &AgentLaunchSpec) -> Result<RunnerHandle>;
    fn stop(&self, session_id: &SessionId) -> Result<()>;
    fn drain_events(&self) -> Vec<RunnerEvent>;
}
