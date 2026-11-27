use crate::model::*;
use crate::store::StateStore;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, params};
use std::fs;
use std::path::Path;
use std::sync::Mutex;

/// SQLite (WAL mode) implementation of `StateStore`.
/// Persists multi-repo definitions, Linear issues, stateless parent handoff memos,
/// agent sessions, logs, human attention requests, and orchestrator events.
pub struct SqliteStore {
    conn: Mutex<Connection>,
}

impl SqliteStore {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create DB directory {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("Failed to open SQLite DB at {}", path.display()))?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS repositories (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                local_path TEXT NOT NULL,
                default_branch TEXT NOT NULL,
                linear_team TEXT NOT NULL,
                review_owner TEXT NOT NULL DEFAULT 'self',
                sort_order INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS issues (
                id TEXT PRIMARY KEY,
                issue_key TEXT NOT NULL,
                title TEXT NOT NULL,
                description TEXT NOT NULL,
                repo_id TEXT NOT NULL,
                parent_id TEXT,
                status_json TEXT NOT NULL,
                linear_url TEXT NOT NULL,
                branch_name TEXT,
                pr_url TEXT,
                review_json TEXT,
                agent_review_json TEXT,
                linear_fields_json TEXT,
                review_muted INTEGER NOT NULL DEFAULT 0,
                sort_order INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS parent_contexts (
                issue_id TEXT PRIMARY KEY,
                state_json TEXT NOT NULL,
                summary TEXT NOT NULL,
                plan_json TEXT NOT NULL,
                decisions_json TEXT NOT NULL,
                wake_count INTEGER NOT NULL,
                total_tokens INTEGER NOT NULL,
                last_woke_reason TEXT,
                last_woke_at TEXT,
                awake_ticks_remaining INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS sessions (
                id TEXT PRIMARY KEY,
                issue_id TEXT NOT NULL,
                repo_id TEXT NOT NULL,
                role_json TEXT NOT NULL,
                status_json TEXT NOT NULL,
                backend_json TEXT NOT NULL,
                model TEXT NOT NULL,
                effort TEXT,
                external_session_id TEXT,
                worktree_path TEXT,
                progress_pct INTEGER NOT NULL,
                tokens_used INTEGER NOT NULL,
                token_usage_json TEXT,
                started_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                logs_json TEXT NOT NULL,
                sort_order INTEGER NOT NULL,
                final_report TEXT
            );

            CREATE TABLE IF NOT EXISTS attention_requests (
                id TEXT PRIMARY KEY,
                issue_id TEXT NOT NULL,
                session_id TEXT NOT NULL,
                repo_id TEXT NOT NULL,
                role_json TEXT NOT NULL,
                severity_json TEXT NOT NULL,
                title TEXT NOT NULL,
                question TEXT NOT NULL,
                context TEXT NOT NULL,
                options_json TEXT NOT NULL,
                created_at TEXT NOT NULL,
                status_json TEXT NOT NULL,
                sort_order INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS system_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                repo_id TEXT,
                issue_key TEXT,
                message TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS parent_messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                parent_issue_id TEXT NOT NULL,
                sender_json TEXT NOT NULL,
                content TEXT NOT NULL,
                timestamp TEXT NOT NULL,
                delivered INTEGER NOT NULL DEFAULT 1
            );

            CREATE TABLE IF NOT EXISTS heartbeat_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                enabled INTEGER NOT NULL,
                interval_secs INTEGER NOT NULL,
                state_json TEXT NOT NULL,
                beat_count INTEGER NOT NULL,
                total_tokens INTEGER NOT NULL,
                last_beat_at TEXT,
                next_beat_at TEXT,
                last_summary TEXT,
                decisions_json TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS heartbeat_reports (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                timestamp TEXT NOT NULL,
                trigger_reason TEXT NOT NULL,
                summary TEXT NOT NULL,
                actions_taken_json TEXT NOT NULL,
                tokens_used INTEGER NOT NULL,
                success INTEGER NOT NULL,
                error TEXT
            );

            CREATE TABLE IF NOT EXISTS knowledge_state (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                enabled INTEGER NOT NULL,
                interval_secs INTEGER NOT NULL,
                min_entries INTEGER NOT NULL,
                state_json TEXT NOT NULL,
                consolidation_count INTEGER NOT NULL,
                total_tokens INTEGER NOT NULL,
                last_consolidated_at TEXT,
                next_consolidation_at TEXT,
                latest_summary TEXT,
                last_error TEXT,
                pending_inbox_count INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS inbox_priorities (
                target_kind TEXT NOT NULL,
                target_id TEXT NOT NULL,
                rank INTEGER NOT NULL,
                level_json TEXT NOT NULL,
                reason TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                sort_order INTEGER NOT NULL,
                PRIMARY KEY (target_kind, target_id)
            );

            CREATE TABLE IF NOT EXISTS pr_poll_states (
                issue_id TEXT PRIMARY KEY,
                processed_event_ids_json TEXT NOT NULL,
                closed_notified INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS pending_pr_feedback_attentions (
                attention_id TEXT PRIMARY KEY,
                issue_id TEXT NOT NULL,
                pr_url TEXT NOT NULL,
                event_ids_json TEXT NOT NULL,
                formatted_feedback TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS external_session_meta (
                session_id TEXT PRIMARY KEY,
                meta_json TEXT NOT NULL,
                sort_order INTEGER NOT NULL
            );
            "#,
        )?;

        // Backwards-compatible migration for existing DBs created before these columns existed
        let repo_cols: Vec<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(repositories)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            cols.filter_map(Result::ok).collect()
        };
        if !repo_cols.iter().any(|c| c == "review_owner") {
            conn.execute(
                "ALTER TABLE repositories ADD COLUMN review_owner TEXT NOT NULL DEFAULT 'self'",
                [],
            )?;
        }

        let issue_cols: Vec<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(issues)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            cols.filter_map(Result::ok).collect()
        };
        for col in ["review_json", "agent_review_json", "linear_fields_json"] {
            if !issue_cols.iter().any(|c| c == col) {
                conn.execute(&format!("ALTER TABLE issues ADD COLUMN {col} TEXT"), [])?;
            }
        }
        if !issue_cols.iter().any(|c| c == "review_muted") {
            conn.execute(
                "ALTER TABLE issues ADD COLUMN review_muted INTEGER NOT NULL DEFAULT 0",
                [],
            )?;
        }

        // Backwards-compatible migrations for existing DBs
        let session_cols: Vec<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(sessions)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            cols.filter_map(Result::ok).collect()
        };
        if !session_cols.iter().any(|c| c == "token_usage_json") {
            conn.execute("ALTER TABLE sessions ADD COLUMN token_usage_json TEXT", [])?;
        }
        if !session_cols.iter().any(|c| c == "final_report") {
            conn.execute("ALTER TABLE sessions ADD COLUMN final_report TEXT", [])?;
        }
        if !session_cols.iter().any(|c| c == "effort") {
            conn.execute("ALTER TABLE sessions ADD COLUMN effort TEXT", [])?;
        }
        if !session_cols.iter().any(|c| c == "progress_json") {
            conn.execute("ALTER TABLE sessions ADD COLUMN progress_json TEXT", [])?;
        }

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }
}

impl StateStore for SqliteStore {
    fn load(&self) -> Result<StateSnapshot> {
        let conn = self.conn.lock().unwrap();
        let mut repos = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, name, local_path, default_branch, linear_team, review_owner
                 FROM repositories ORDER BY sort_order ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                let review_owner_raw: String = row.get(5)?;
                Ok(Repository {
                    id: RepoId(row.get(0)?),
                    name: row.get(1)?,
                    local_path: row.get(2)?,
                    default_branch: row.get(3)?,
                    linear_team: row.get(4)?,
                    review_owner: crate::config::ReviewOwner::from_label(&review_owner_raw),
                })
            })?;
            for r in rows {
                repos.push(r?);
            }
        }

        let mut issues = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, issue_key, title, description, repo_id, parent_id,
                        status_json, linear_url, branch_name, pr_url, review_json,
                        agent_review_json, linear_fields_json, review_muted
                 FROM issues ORDER BY sort_order ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                let parent_id: Option<String> = row.get(5)?;
                let status_json: String = row.get(6)?;
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    parent_id,
                    status_json,
                    row.get::<_, String>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, Option<String>>(12)?,
                    row.get::<_, i64>(13)?,
                ))
            })?;
            for r in rows {
                let (
                    id,
                    key,
                    title,
                    description,
                    repo_id,
                    parent_id,
                    status_json,
                    linear_url,
                    branch_name,
                    pr_url,
                    review_json,
                    agent_review_json,
                    linear_fields_json,
                    review_muted,
                ) = r?;
                let kind = match parent_id {
                    Some(pid) => IssueKind::Sub {
                        parent_id: IssueId(pid),
                    },
                    None => IssueKind::Parent,
                };
                let review_summary = match review_json {
                    Some(raw) => serde_json::from_str(&raw).ok(),
                    None => None,
                };
                let agent_review =
                    agent_review_json.and_then(|raw| serde_json::from_str(&raw).ok());
                let linear_fields =
                    linear_fields_json.and_then(|raw| serde_json::from_str(&raw).ok());
                issues.push(Issue {
                    id: IssueId(id),
                    key,
                    title,
                    description,
                    repo_id: RepoId(repo_id),
                    kind,
                    status: serde_json::from_str(&status_json)?,
                    linear_url,
                    branch_name,
                    pr_url,
                    review_summary,
                    agent_review,
                    linear_fields,
                    review_muted: review_muted != 0,
                });
            }
        }

        let mut parent_contexts = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT issue_id, state_json, summary, plan_json, decisions_json,
                        wake_count, total_tokens, last_woke_reason, last_woke_at,
                        awake_ticks_remaining
                 FROM parent_contexts",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, u32>(5)?,
                    row.get::<_, u64>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, Option<String>>(8)?,
                    row.get::<_, u8>(9)?,
                ))
            })?;
            for r in rows {
                let (
                    issue_id,
                    state_json,
                    summary,
                    plan_json,
                    decisions_json,
                    wake_count,
                    total_tokens,
                    last_woke_reason,
                    last_woke_at,
                    awake_ticks_remaining,
                ) = r?;
                let parsed_woke_at = match last_woke_at {
                    Some(s) => Some(parse_ts(&s)?),
                    None => None,
                };
                parent_contexts.push(ParentContext {
                    issue_id: IssueId(issue_id),
                    state: serde_json::from_str(&state_json)?,
                    summary,
                    plan: serde_json::from_str(&plan_json)?,
                    decisions: serde_json::from_str(&decisions_json)?,
                    messages: Vec::new(),
                    wake_count,
                    total_tokens,
                    last_woke_reason,
                    last_woke_at: parsed_woke_at,
                    awake_ticks_remaining,
                });
            }
        }

        {
            let mut stmt = conn.prepare(
                "SELECT parent_issue_id, sender_json, content, timestamp, delivered
                 FROM parent_messages ORDER BY id ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                ))
            })?;
            for r in rows {
                let (parent_issue_id, sender_json, content, ts, delivered) = r?;
                if let Some(ctx) = parent_contexts
                    .iter_mut()
                    .find(|c| c.issue_id.0 == parent_issue_id)
                {
                    ctx.messages.push(ParentMessage {
                        sender: serde_json::from_str(&sender_json)?,
                        content,
                        timestamp: parse_ts(&ts)?,
                        delivered: delivered != 0,
                    });
                }
            }
        }

        let mut sessions = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, issue_id, repo_id, role_json, status_json, backend_json,
                        model, effort, external_session_id, worktree_path, progress_pct,
                        tokens_used, token_usage_json, started_at, updated_at, logs_json, final_report,
                        progress_json
                 FROM sessions ORDER BY sort_order ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    (
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, Option<String>>(7)?,
                        row.get::<_, Option<String>>(8)?,
                        row.get::<_, Option<String>>(9)?,
                    ),
                    (
                        row.get::<_, u8>(10)?,
                        row.get::<_, u64>(11)?,
                        row.get::<_, Option<String>>(12)?,
                        row.get::<_, String>(13)?,
                        row.get::<_, String>(14)?,
                        row.get::<_, String>(15)?,
                        row.get::<_, Option<String>>(16)?,
                        row.get::<_, Option<String>>(17)?,
                    ),
                ))
            })?;
            for r in rows {
                let (
                    (
                        id,
                        issue_id,
                        repo_id,
                        role_json,
                        status_json,
                        backend_json,
                        model,
                        effort,
                        external_session_id,
                        worktree_path,
                    ),
                    (
                        progress_pct,
                        tokens_used,
                        token_usage_json,
                        started_at,
                        updated_at,
                        logs_json,
                        final_report,
                        progress_json,
                    ),
                ) = r?;
                let token_usage = match token_usage_json {
                    Some(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                    None => TokenUsage::default(),
                };
                let progress = match progress_json {
                    Some(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                    None => SessionProgress::default(),
                };
                sessions.push(AgentSession {
                    id: SessionId(id),
                    issue_id: IssueId(issue_id),
                    repo_id: RepoId(repo_id),
                    role: serde_json::from_str(&role_json)?,
                    status: serde_json::from_str(&status_json)?,
                    backend: serde_json::from_str(&backend_json)?,
                    model,
                    effort,
                    external_session_id,
                    worktree_path,
                    progress_pct,
                    tokens_used,
                    token_usage,
                    started_at: parse_ts(&started_at)?,
                    updated_at: parse_ts(&updated_at)?,
                    logs: serde_json::from_str(&logs_json)?,
                    final_report,
                    progress,
                });
            }
        }

        let mut attentions = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, issue_id, session_id, repo_id, role_json, severity_json,
                        title, question, context, options_json, created_at, status_json
                 FROM attention_requests ORDER BY sort_order ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, String>(9)?,
                    row.get::<_, String>(10)?,
                    row.get::<_, String>(11)?,
                ))
            })?;
            for r in rows {
                let (
                    id,
                    issue_id,
                    session_id,
                    repo_id,
                    role_json,
                    severity_json,
                    title,
                    question,
                    context,
                    options_json,
                    created_at,
                    status_json,
                ) = r?;
                attentions.push(AttentionRequest {
                    id: AttentionId(id),
                    issue_id: IssueId(issue_id),
                    session_id: SessionId(session_id),
                    repo_id: RepoId(repo_id),
                    role: serde_json::from_str(&role_json)?,
                    severity: serde_json::from_str(&severity_json)?,
                    title,
                    question,
                    context,
                    options: serde_json::from_str(&options_json)?,
                    created_at: parse_ts(&created_at)?,
                    status: serde_json::from_str(&status_json)?,
                });
            }
        }

        let mut events = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT timestamp, repo_id, issue_key, message
                 FROM system_events ORDER BY id ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })?;
            for r in rows {
                let (ts, repo_id, issue_key, message) = r?;
                events.push(SystemEvent {
                    timestamp: parse_ts(&ts)?,
                    repo_id: repo_id.map(RepoId),
                    issue_key,
                    message,
                });
            }
        }

        let mut heartbeat = HeartbeatContext::default();
        {
            let mut stmt = conn.prepare(
                "SELECT enabled, interval_secs, state_json, beat_count, total_tokens,
                        last_beat_at, next_beat_at, last_summary, decisions_json
                 FROM heartbeat_state WHERE id = 1",
            )?;
            let mut rows = stmt.query([])?;
            if let Some(row) = rows.next()? {
                let enabled: i64 = row.get(0)?;
                let interval_secs: u64 = row.get(1)?;
                let state_json: String = row.get(2)?;
                let beat_count: u32 = row.get(3)?;
                let total_tokens: u64 = row.get(4)?;
                let last_beat_at: Option<String> = row.get(5)?;
                let next_beat_at: Option<String> = row.get(6)?;
                let last_summary: Option<String> = row.get(7)?;
                let decisions_json: String = row.get(8)?;

                heartbeat = HeartbeatContext {
                    enabled: enabled != 0,
                    interval_secs,
                    state: serde_json::from_str(&state_json)?,
                    beat_count,
                    total_tokens,
                    last_beat_at: last_beat_at.as_deref().map(parse_ts).transpose()?,
                    next_beat_at: next_beat_at.as_deref().map(parse_ts).transpose()?,
                    last_summary,
                    decisions: serde_json::from_str(&decisions_json)?,
                    recent_reports: Vec::new(),
                };
            }
        }

        {
            let mut stmt = conn.prepare(
                "SELECT timestamp, trigger_reason, summary, actions_taken_json,
                        tokens_used, success, error
                 FROM heartbeat_reports ORDER BY id ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, u64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, Option<String>>(6)?,
                ))
            })?;
            for r in rows {
                let (
                    timestamp,
                    trigger_reason,
                    summary,
                    actions_taken_json,
                    tokens_used,
                    success,
                    error,
                ) = r?;
                heartbeat.recent_reports.push(HeartbeatReport {
                    timestamp: parse_ts(&timestamp)?,
                    trigger_reason,
                    summary,
                    actions_taken: serde_json::from_str(&actions_taken_json)?,
                    tokens_used,
                    success: success != 0,
                    error,
                });
            }
        }

        let mut knowledge = KnowledgeContext::default();
        {
            let mut stmt = conn.prepare(
                "SELECT enabled, interval_secs, min_entries, state_json, consolidation_count,
                        total_tokens, last_consolidated_at, next_consolidation_at, latest_summary,
                        last_error, pending_inbox_count
                 FROM knowledge_state WHERE id = 1",
            )?;
            let mut rows = stmt.query([])?;
            if let Some(row) = rows.next()? {
                let enabled: i64 = row.get(0)?;
                let interval_secs: u64 = row.get(1)?;
                let min_entries: usize = row.get(2)?;
                let state_json: String = row.get(3)?;
                let consolidation_count: u32 = row.get(4)?;
                let total_tokens: u64 = row.get(5)?;
                let last_consolidated_at: Option<String> = row.get(6)?;
                let next_consolidation_at: Option<String> = row.get(7)?;
                let latest_summary: Option<String> = row.get(8)?;
                let last_error: Option<String> = row.get(9)?;
                let pending_inbox_count: usize = row.get(10)?;

                knowledge = KnowledgeContext {
                    enabled: enabled != 0,
                    interval_secs,
                    min_entries,
                    state: serde_json::from_str(&state_json)?,
                    consolidation_count,
                    total_tokens,
                    last_consolidated_at: last_consolidated_at
                        .as_deref()
                        .map(parse_ts)
                        .transpose()?,
                    next_consolidation_at: next_consolidation_at
                        .as_deref()
                        .map(parse_ts)
                        .transpose()?,
                    latest_summary,
                    last_error,
                    pending_inbox_count,
                };
            }
        }

        let mut inbox_priorities = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT target_kind, target_id, rank, level_json, reason, updated_at
                 FROM inbox_priorities ORDER BY sort_order ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u32>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                ))
            })?;
            for r in rows {
                let (target_kind, target_id, rank, level_json, reason, updated_at) = r?;
                let target = match target_kind.as_str() {
                    "attention" => InboxTarget::Attention(AttentionId(target_id)),
                    "review" => InboxTarget::Review(IssueId(target_id)),
                    other => anyhow::bail!("Unknown inbox_priorities target_kind: {other}"),
                };
                inbox_priorities.push(InboxPriority {
                    target,
                    rank,
                    level: serde_json::from_str(&level_json)?,
                    reason,
                    updated_at: parse_ts(&updated_at)?,
                });
            }
        }

        let mut pr_poll_states = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT issue_id, processed_event_ids_json, closed_notified
                 FROM pr_poll_states ORDER BY issue_id ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?;
            for r in rows {
                let (issue_id, processed_event_ids_json, closed_notified) = r?;
                pr_poll_states.push(PrPollState {
                    issue_id: IssueId(issue_id),
                    processed_event_ids: serde_json::from_str(&processed_event_ids_json)?,
                    closed_notified: closed_notified != 0,
                });
            }
        }

        let mut pending_pr_feedback_attentions = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT attention_id, issue_id, pr_url, event_ids_json, formatted_feedback
                 FROM pending_pr_feedback_attentions ORDER BY attention_id ASC",
            )?;
            let rows = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?;
            for r in rows {
                let (attention_id, issue_id, pr_url, event_ids_json, formatted_feedback) = r?;
                pending_pr_feedback_attentions.push(PendingPrFeedbackAttention {
                    attention_id: AttentionId(attention_id),
                    issue_id: IssueId(issue_id),
                    pr_url,
                    event_ids: serde_json::from_str(&event_ids_json)?,
                    formatted_feedback,
                });
            }
        }

        let mut external_session_meta = Vec::new();
        {
            let mut stmt = conn
                .prepare("SELECT meta_json FROM external_session_meta ORDER BY sort_order ASC")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            for r in rows {
                let raw = r?;
                if let Ok(meta) = serde_json::from_str::<ExternalSessionMeta>(&raw) {
                    external_session_meta.push(meta);
                }
            }
        }

        Ok(StateSnapshot {
            repos,
            issues,
            parent_contexts,
            sessions,
            attentions,
            events,
            tick_count: 0,
            worker_settings: Default::default(),
            heartbeat,
            knowledge,
            inbox_priorities,
            pr_poll_states,
            pending_pr_feedback_attentions,
            external_session_meta,
        })
    }

    fn save(&mut self, state: &StateSnapshot) -> Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;

        tx.execute("DELETE FROM repositories", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO repositories (id, name, local_path, default_branch, linear_team, review_owner, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (idx, repo) in state.repos.iter().enumerate() {
                stmt.execute(params![
                    repo.id.0,
                    repo.name,
                    repo.local_path,
                    repo.default_branch,
                    repo.linear_team,
                    repo.review_owner.label(),
                    idx as i64,
                ])?;
            }
        }

        tx.execute("DELETE FROM issues", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO issues (
                    id, issue_key, title, description, repo_id, parent_id,
                    status_json, linear_url, branch_name, pr_url, review_json,
                    agent_review_json, linear_fields_json, review_muted, sort_order
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            )?;
            for (idx, issue) in state.issues.iter().enumerate() {
                let parent_id = issue.parent_id().map(|p| p.0.as_str());
                let review_json = issue
                    .review_summary
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?;
                let agent_review_json = issue
                    .agent_review
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?;
                let linear_fields_json = issue
                    .linear_fields
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?;
                stmt.execute(params![
                    issue.id.0,
                    issue.key,
                    issue.title,
                    issue.description,
                    issue.repo_id.0,
                    parent_id,
                    serde_json::to_string(&issue.status)?,
                    issue.linear_url,
                    issue.branch_name,
                    issue.pr_url,
                    review_json,
                    agent_review_json,
                    linear_fields_json,
                    i64::from(issue.review_muted),
                    idx as i64,
                ])?;
            }
        }

        tx.execute("DELETE FROM parent_contexts", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO parent_contexts (
                    issue_id, state_json, summary, plan_json, decisions_json,
                    wake_count, total_tokens, last_woke_reason, last_woke_at,
                    awake_ticks_remaining
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for ctx in &state.parent_contexts {
                stmt.execute(params![
                    ctx.issue_id.0,
                    serde_json::to_string(&ctx.state)?,
                    ctx.summary,
                    serde_json::to_string(&ctx.plan)?,
                    serde_json::to_string(&ctx.decisions)?,
                    ctx.wake_count,
                    ctx.total_tokens as i64,
                    ctx.last_woke_reason,
                    ctx.last_woke_at.map(|t| t.to_rfc3339()),
                    ctx.awake_ticks_remaining,
                ])?;
            }
        }

        tx.execute("DELETE FROM sessions", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO sessions (
                    id, issue_id, repo_id, role_json, status_json, backend_json,
                    model, effort, external_session_id, worktree_path, progress_pct,
                    tokens_used, token_usage_json, started_at, updated_at, logs_json, sort_order,
                    final_report, progress_json
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
            )?;
            for (idx, sess) in state.sessions.iter().enumerate() {
                let token_usage_json = if sess.token_usage.is_zero() {
                    None
                } else {
                    Some(serde_json::to_string(&sess.token_usage)?)
                };
                let progress_json = serde_json::to_string(&sess.progress)?;
                stmt.execute(params![
                    sess.id.0,
                    sess.issue_id.0,
                    sess.repo_id.0,
                    serde_json::to_string(&sess.role)?,
                    serde_json::to_string(&sess.status)?,
                    serde_json::to_string(&sess.backend)?,
                    sess.model,
                    sess.effort,
                    sess.external_session_id,
                    sess.worktree_path,
                    sess.progress_pct,
                    sess.tokens_used as i64,
                    token_usage_json,
                    sess.started_at.to_rfc3339(),
                    sess.updated_at.to_rfc3339(),
                    serde_json::to_string(&sess.logs)?,
                    idx as i64,
                    sess.final_report,
                    progress_json,
                ])?;
            }
        }

        tx.execute("DELETE FROM attention_requests", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO attention_requests (
                    id, issue_id, session_id, repo_id, role_json, severity_json,
                    title, question, context, options_json, created_at, status_json, sort_order
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            )?;
            for (idx, att) in state.attentions.iter().enumerate() {
                stmt.execute(params![
                    att.id.0,
                    att.issue_id.0,
                    att.session_id.0,
                    att.repo_id.0,
                    serde_json::to_string(&att.role)?,
                    serde_json::to_string(&att.severity)?,
                    att.title,
                    att.question,
                    att.context,
                    serde_json::to_string(&att.options)?,
                    att.created_at.to_rfc3339(),
                    serde_json::to_string(&att.status)?,
                    idx as i64,
                ])?;
            }
        }

        tx.execute("DELETE FROM system_events", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO system_events (timestamp, repo_id, issue_key, message)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for ev in &state.events {
                stmt.execute(params![
                    ev.timestamp.to_rfc3339(),
                    ev.repo_id.as_ref().map(|r| r.0.as_str()),
                    ev.issue_key,
                    ev.message,
                ])?;
            }
        }

        tx.execute("DELETE FROM parent_messages", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO parent_messages (parent_issue_id, sender_json, content, timestamp, delivered)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for ctx in &state.parent_contexts {
                for msg in &ctx.messages {
                    stmt.execute(params![
                        ctx.issue_id.0,
                        serde_json::to_string(&msg.sender)?,
                        msg.content,
                        msg.timestamp.to_rfc3339(),
                        i64::from(msg.delivered),
                    ])?;
                }
            }
        }

        tx.execute("DELETE FROM heartbeat_state", [])?;
        tx.execute(
            "INSERT INTO heartbeat_state (
                id, enabled, interval_secs, state_json, beat_count, total_tokens,
                last_beat_at, next_beat_at, last_summary, decisions_json
             ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                i64::from(state.heartbeat.enabled),
                state.heartbeat.interval_secs as i64,
                serde_json::to_string(&state.heartbeat.state)?,
                state.heartbeat.beat_count,
                state.heartbeat.total_tokens as i64,
                state.heartbeat.last_beat_at.map(|t| t.to_rfc3339()),
                state.heartbeat.next_beat_at.map(|t| t.to_rfc3339()),
                state.heartbeat.last_summary,
                serde_json::to_string(&state.heartbeat.decisions)?,
            ],
        )?;

        tx.execute("DELETE FROM heartbeat_reports", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO heartbeat_reports (
                    timestamp, trigger_reason, summary, actions_taken_json,
                    tokens_used, success, error
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for report in &state.heartbeat.recent_reports {
                stmt.execute(params![
                    report.timestamp.to_rfc3339(),
                    report.trigger_reason,
                    report.summary,
                    serde_json::to_string(&report.actions_taken)?,
                    report.tokens_used as i64,
                    i64::from(report.success),
                    report.error,
                ])?;
            }
        }

        tx.execute("DELETE FROM knowledge_state", [])?;
        tx.execute(
            "INSERT INTO knowledge_state (
                id, enabled, interval_secs, min_entries, state_json, consolidation_count,
                total_tokens, last_consolidated_at, next_consolidation_at, latest_summary,
                last_error, pending_inbox_count
             ) VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                i64::from(state.knowledge.enabled),
                state.knowledge.interval_secs as i64,
                state.knowledge.min_entries as i64,
                serde_json::to_string(&state.knowledge.state)?,
                state.knowledge.consolidation_count,
                state.knowledge.total_tokens as i64,
                state.knowledge.last_consolidated_at.map(|t| t.to_rfc3339()),
                state
                    .knowledge
                    .next_consolidation_at
                    .map(|t| t.to_rfc3339()),
                state.knowledge.latest_summary,
                state.knowledge.last_error,
                state.knowledge.pending_inbox_count as i64,
            ],
        )?;

        tx.execute("DELETE FROM inbox_priorities", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO inbox_priorities (
                    target_kind, target_id, rank, level_json, reason, updated_at, sort_order
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )?;
            for (idx, priority) in state.inbox_priorities.iter().enumerate() {
                let (target_kind, target_id) = match &priority.target {
                    InboxTarget::Attention(id) => ("attention", id.0.as_str()),
                    InboxTarget::Review(id) => ("review", id.0.as_str()),
                };
                stmt.execute(params![
                    target_kind,
                    target_id,
                    priority.rank,
                    serde_json::to_string(&priority.level)?,
                    priority.reason,
                    priority.updated_at.to_rfc3339(),
                    idx as i64,
                ])?;
            }
        }

        tx.execute("DELETE FROM pr_poll_states", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO pr_poll_states (issue_id, processed_event_ids_json, closed_notified)
                 VALUES (?1, ?2, ?3)",
            )?;
            for poll_state in &state.pr_poll_states {
                stmt.execute(params![
                    poll_state.issue_id.0,
                    serde_json::to_string(&poll_state.processed_event_ids)?,
                    i64::from(poll_state.closed_notified),
                ])?;
            }
        }

        tx.execute("DELETE FROM pending_pr_feedback_attentions", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO pending_pr_feedback_attentions (
                    attention_id, issue_id, pr_url, event_ids_json, formatted_feedback
                 ) VALUES (?1, ?2, ?3, ?4, ?5)",
            )?;
            for item in &state.pending_pr_feedback_attentions {
                stmt.execute(params![
                    item.attention_id.0,
                    item.issue_id.0,
                    item.pr_url,
                    serde_json::to_string(&item.event_ids)?,
                    item.formatted_feedback,
                ])?;
            }
        }

        tx.execute("DELETE FROM external_session_meta", [])?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO external_session_meta (session_id, meta_json, sort_order)
                 VALUES (?1, ?2, ?3)",
            )?;
            for (idx, meta) in state.external_session_meta.iter().enumerate() {
                stmt.execute(params![
                    meta.session_id.0,
                    serde_json::to_string(meta)?,
                    idx as i64,
                ])?;
            }
        }

        tx.commit()?;
        Ok(())
    }
}

fn parse_ts(raw: &str) -> Result<DateTime<Utc>> {
    Ok(DateTime::parse_from_rfc3339(raw)?.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seed::demo_snapshot;

    #[test]
    fn sqlite_store_round_trips_full_snapshot() {
        let mut store = SqliteStore::open_in_memory().unwrap();
        let snapshot = demo_snapshot();

        store.save(&snapshot).unwrap();
        let loaded = store.load().unwrap();

        assert_eq!(loaded.repos.len(), snapshot.repos.len());
        assert_eq!(loaded.issues.len(), snapshot.issues.len());
        assert_eq!(loaded.parent_contexts.len(), snapshot.parent_contexts.len());
        assert_eq!(
            loaded.parent_contexts[0].messages.len(),
            snapshot.parent_contexts[0].messages.len()
        );
        assert_eq!(loaded.sessions.len(), snapshot.sessions.len());
        assert_eq!(
            loaded.sessions[0].token_usage,
            snapshot.sessions[0].token_usage
        );
        assert_eq!(loaded.attentions.len(), snapshot.attentions.len());
        assert_eq!(loaded.events.len(), snapshot.events.len());
        assert_eq!(loaded.issues[0].key, snapshot.issues[0].key);
        for (loaded, saved) in loaded.issues.iter().zip(&snapshot.issues) {
            assert_eq!(loaded.linear_fields, saved.linear_fields, "{}", saved.key);
        }
        assert!(loaded.issues.iter().any(|i| i.linear_fields.is_some()));
    }

    #[test]
    fn sqlite_store_opens_db_created_before_linear_fields_column() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE issues (
                id TEXT PRIMARY KEY,
                issue_key TEXT NOT NULL,
                title TEXT NOT NULL,
                description TEXT NOT NULL,
                repo_id TEXT NOT NULL,
                parent_id TEXT,
                status_json TEXT NOT NULL,
                linear_url TEXT NOT NULL,
                branch_name TEXT,
                pr_url TEXT,
                review_json TEXT,
                sort_order INTEGER NOT NULL
            );
            INSERT INTO issues VALUES
                ('i-1', 'ENG-1', 't', 'd', 'r', NULL, '\"Ready\"', 'u', NULL, NULL, NULL, 0);",
        )
        .unwrap();

        let store = SqliteStore::init(conn).unwrap();
        let loaded = store.load().unwrap();

        assert_eq!(loaded.issues.len(), 1);
        assert_eq!(loaded.issues[0].linear_fields, None);
    }

    #[test]
    fn sqlite_store_round_trips_worker_final_report() {
        let mut store = SqliteStore::open_in_memory().unwrap();
        let mut snapshot = demo_snapshot();
        snapshot.sessions[0].final_report = Some("Added hi()\nTests pass".into());

        store.save(&snapshot).unwrap();
        let loaded = store.load().unwrap();

        assert_eq!(
            loaded.sessions[0].final_report.as_deref(),
            Some("Added hi()\nTests pass")
        );
        assert_eq!(
            loaded.sessions[1].final_report,
            snapshot.sessions[1].final_report
        );
    }

    #[test]
    fn sqlite_store_round_trips_session_effort_and_migrates_legacy_db() {
        let mut store = SqliteStore::open_in_memory().unwrap();
        let mut snapshot = demo_snapshot();
        snapshot.sessions[0].effort = Some("high".into());
        snapshot.sessions[1].effort = None;

        store.save(&snapshot).unwrap();
        let loaded = store.load().unwrap();

        assert_eq!(loaded.sessions[0].effort.as_deref(), Some("high"));
        assert_eq!(loaded.sessions[1].effort, None);

        // Legacy sessions table without `effort` column
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (
                id TEXT PRIMARY KEY,
                issue_id TEXT NOT NULL,
                repo_id TEXT NOT NULL,
                role_json TEXT NOT NULL,
                status_json TEXT NOT NULL,
                backend_json TEXT NOT NULL,
                model TEXT NOT NULL,
                external_session_id TEXT,
                worktree_path TEXT,
                progress_pct INTEGER NOT NULL,
                tokens_used INTEGER NOT NULL,
                token_usage_json TEXT,
                started_at TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                logs_json TEXT NOT NULL,
                sort_order INTEGER NOT NULL,
                final_report TEXT
            );
            INSERT INTO sessions VALUES (
                's-1', 'i-1', 'r-1', '\"SubWorker\"', '\"Running\"', '\"ClaudeCode\"',
                'opus', NULL, NULL, 50, 1000, NULL,
                '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '[]', 0, NULL
            );",
        )
        .unwrap();

        let store = SqliteStore::init(conn).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.sessions.len(), 1);
        assert_eq!(loaded.sessions[0].effort, None);
    }

    #[test]
    fn sqlite_store_round_trips_heartbeat_and_inbox_priorities() {
        let mut store = SqliteStore::open_in_memory().unwrap();
        let t1 = parse_ts("2026-11-23T10:00:00Z").unwrap();
        let t2 = parse_ts("2026-11-23T10:05:00Z").unwrap();
        let t3 = parse_ts("2026-11-23T10:10:00Z").unwrap();

        let snapshot = StateSnapshot {
            heartbeat: HeartbeatContext {
                enabled: true,
                interval_secs: 180,
                state: HeartbeatState::Paused,
                beat_count: 5,
                total_tokens: 42_000,
                last_beat_at: Some(t2),
                next_beat_at: Some(t3),
                last_summary: Some("Prioritized release blocker".into()),
                decisions: vec![
                    "Promoted ENG-101 to top of worker queue".into(),
                    "Flagged att-1 as critical".into(),
                ],
                recent_reports: vec![
                    HeartbeatReport {
                        timestamp: t1,
                        trigger_reason: "scheduled".into(),
                        summary: "All workers healthy".into(),
                        actions_taken: vec!["none".into()],
                        tokens_used: 1500,
                        success: true,
                        error: None,
                    },
                    HeartbeatReport {
                        timestamp: t2,
                        trigger_reason: "manual".into(),
                        summary: "Rate limit hit".into(),
                        actions_taken: vec!["reordered queue".into(), "updated inbox".into()],
                        tokens_used: 900,
                        success: false,
                        error: Some("429 Too Many Requests".into()),
                    },
                ],
            },
            inbox_priorities: vec![
                InboxPriority {
                    target: InboxTarget::Attention(AttentionId("att-1".into())),
                    rank: 1,
                    level: InboxPriorityLevel::Critical,
                    reason: "Blocks deployment".into(),
                    updated_at: t2,
                },
                InboxPriority {
                    target: InboxTarget::Review(IssueId("iss-2".into())),
                    rank: 2,
                    level: InboxPriorityLevel::Medium,
                    reason: "Routine refactor".into(),
                    updated_at: t2,
                },
            ],
            ..Default::default()
        };

        store.save(&snapshot).unwrap();
        let loaded = store.load().unwrap();

        assert_eq!(loaded.heartbeat, snapshot.heartbeat);
        assert_eq!(loaded.inbox_priorities, snapshot.inbox_priorities);
    }

    #[test]
    fn sqlite_store_opens_legacy_db_without_heartbeat_tables() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE repositories (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                local_path TEXT NOT NULL,
                default_branch TEXT NOT NULL,
                linear_team TEXT NOT NULL,
                sort_order INTEGER NOT NULL
            );
            INSERT INTO repositories VALUES ('r1', 'kura', '/tmp/kura', 'main', 'ENG', 0);",
        )
        .unwrap();

        let store = SqliteStore::init(conn).unwrap();
        let loaded = store.load().unwrap();

        assert_eq!(loaded.repos.len(), 1);
        assert_eq!(loaded.heartbeat, HeartbeatContext::default());
        assert_eq!(loaded.knowledge, KnowledgeContext::default());
        assert!(loaded.inbox_priorities.is_empty());
        assert!(loaded.pr_poll_states.is_empty());
        assert!(loaded.pending_pr_feedback_attentions.is_empty());
    }

    #[test]
    fn sqlite_store_round_trips_pr_poll_state_and_pending_attentions() {
        let mut store = SqliteStore::open_in_memory().unwrap();
        let snapshot = StateSnapshot {
            pr_poll_states: vec![PrPollState {
                issue_id: IssueId("iss-1".into()),
                processed_event_ids: vec!["review:PRR_1".into(), "comment:IC_2".into()],
                closed_notified: true,
            }],
            pending_pr_feedback_attentions: vec![PendingPrFeedbackAttention {
                attention_id: AttentionId("att-9".into()),
                issue_id: IssueId("iss-1".into()),
                pr_url: "https://github.com/Sixeight/kura/pull/42".into(),
                event_ids: vec!["inline:PRRC_3".into()],
                formatted_feedback: "Please fix line 10".into(),
            }],
            ..Default::default()
        };

        store.save(&snapshot).unwrap();
        let loaded = store.load().unwrap();

        assert_eq!(loaded.pr_poll_states, snapshot.pr_poll_states);
        assert_eq!(
            loaded.pending_pr_feedback_attentions,
            snapshot.pending_pr_feedback_attentions
        );
    }

    #[test]
    fn sqlite_store_round_trips_knowledge_context() {
        let mut store = SqliteStore::open_in_memory().unwrap();
        let now = Utc::now();
        let snapshot = StateSnapshot {
            knowledge: KnowledgeContext {
                enabled: false,
                interval_secs: 3600,
                min_entries: 5,
                state: KnowledgeState::Error,
                consolidation_count: 4,
                total_tokens: 9_800,
                last_consolidated_at: Some(now - chrono::Duration::hours(2)),
                next_consolidation_at: Some(now + chrono::Duration::hours(1)),
                latest_summary: Some("Merged 5 inbox entries into global.md".into()),
                last_error: Some("Temporary timeout".into()),
                pending_inbox_count: 2,
            },
            ..Default::default()
        };

        store.save(&snapshot).unwrap();
        let loaded = store.load().unwrap();

        assert_eq!(loaded.knowledge, snapshot.knowledge);
    }

    #[test]
    fn sqlite_store_round_trips_review_muted_and_migrates_legacy_issues_table() {
        // Legacy DB without `review_muted` column
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE issues (
                id TEXT PRIMARY KEY,
                issue_key TEXT NOT NULL,
                title TEXT NOT NULL,
                description TEXT NOT NULL,
                repo_id TEXT NOT NULL,
                parent_id TEXT,
                status_json TEXT NOT NULL,
                linear_url TEXT NOT NULL,
                branch_name TEXT,
                pr_url TEXT,
                review_json TEXT,
                agent_review_json TEXT,
                linear_fields_json TEXT,
                sort_order INTEGER NOT NULL
            );
            INSERT INTO issues VALUES (
                'i-1', 'SIX-89', 'Mute reviews', '', 'r-1', NULL,
                '\"InReview\"', 'https://linear.app/sixeight/issue/SIX-89',
                NULL, NULL, NULL, NULL, NULL, 0
            );",
        )
        .unwrap();

        let mut store = SqliteStore::init(conn).unwrap();
        let mut loaded = store.load().unwrap();
        assert_eq!(loaded.issues.len(), 1);
        assert!(!loaded.issues[0].review_muted);

        loaded.issues[0].review_muted = true;
        store.save(&loaded).unwrap();

        let reloaded = store.load().unwrap();
        assert!(reloaded.issues[0].review_muted);
    }

    #[test]
    fn sqlite_store_round_trips_repo_review_owner_and_migrates_legacy_repositories_table() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE repositories (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                local_path TEXT NOT NULL,
                default_branch TEXT NOT NULL,
                linear_team TEXT NOT NULL,
                sort_order INTEGER NOT NULL
            );
            INSERT INTO repositories VALUES (
                'r-1', 'team-app', '/tmp/team-app', 'main', 'ENG', 0
            );",
        )
        .unwrap();

        let mut store = SqliteStore::init(conn).unwrap();
        let mut loaded = store.load().unwrap();
        assert_eq!(loaded.repos.len(), 1);
        assert_eq!(
            loaded.repos[0].review_owner,
            crate::config::ReviewOwner::SelfReview
        );

        loaded.repos[0].review_owner = crate::config::ReviewOwner::Team;
        store.save(&loaded).unwrap();

        let reloaded = store.load().unwrap();
        assert_eq!(
            reloaded.repos[0].review_owner,
            crate::config::ReviewOwner::Team
        );
    }
}
