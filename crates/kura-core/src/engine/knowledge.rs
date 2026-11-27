use super::*;
use crate::knowledge::{
    ConsolidationUpdate, InboxEntry, KnowledgeScope, KnowledgeStore, validate_repo_id,
};
use serde::{Deserialize, Serialize};

pub(super) const KNOWLEDGE_ISSUE_ID: &str = "__knowledge__";
pub(super) const KNOWLEDGE_REPO_ID: &str = "__global__";

/// JSON Schema enforced on one-shot knowledge consolidation runs (`--json-schema` / `--output-schema`).
pub const KNOWLEDGE_CONSOLIDATION_SCHEMA: &str = r#"{
  "type": "object",
  "additionalProperties": false,
  "required": ["summary", "global", "repos", "processed_inboxes"],
  "properties": {
    "summary": { "type": "string" },
    "global": { "type": ["string", "null"] },
    "repos": {
      "type": "array",
      "items": {
        "type": "object",
        "additionalProperties": false,
        "required": ["repo_id", "content"],
        "properties": {
          "repo_id": { "type": "string" },
          "content": { "type": "string" }
        }
      }
    },
    "processed_inboxes": {
      "type": "array",
      "items": { "type": "string" }
    }
  }
}"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoKnowledgeOutput {
    pub repo_id: String,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeConsolidationOutput {
    pub summary: String,
    #[serde(default)]
    pub global: Option<String>,
    #[serde(default)]
    pub repos: Vec<RepoKnowledgeOutput>,
    #[serde(default)]
    pub processed_inboxes: Vec<String>,
}

impl KnowledgeConsolidationOutput {
    /// Validate all repository IDs and convert the structured agent response into a
    /// [`ConsolidationUpdate`] suitable for [`KnowledgeStore::apply_consolidation`].
    pub fn into_update(&self, fallback_inboxes: &[KnowledgeScope]) -> Result<ConsolidationUpdate> {
        let mut repos = BTreeMap::new();
        for entry in &self.repos {
            let repo_id = validate_repo_id(entry.repo_id.trim())?;
            repos.insert(repo_id.to_string(), entry.content.clone());
        }

        let mut processed_inboxes = Vec::new();
        for raw in &self.processed_inboxes {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.eq_ignore_ascii_case("global") {
                processed_inboxes.push(KnowledgeScope::Global);
            } else {
                let repo_id = validate_repo_id(trimmed)?;
                processed_inboxes.push(KnowledgeScope::Repo(repo_id.to_string()));
            }
        }

        if processed_inboxes.is_empty()
            && !fallback_inboxes.is_empty()
            && (self.global.is_some() || !repos.is_empty())
        {
            processed_inboxes.extend(fallback_inboxes.iter().cloned());
        }

        Ok(ConsolidationUpdate {
            global: self.global.clone(),
            repos,
            processed_inboxes,
        })
    }
}

fn knowledge_system_prompt(agent_language: &str) -> String {
    let lang = format_language_for_prompt(agent_language);
    format!(
        "You are kura's stateless Knowledge Consolidation agent. \
         You maintain cross-harness shared Markdown knowledge files (`global.md` and `repos/<repo_id>.md`) \
         by integrating raw entries from `inbox/` files. \
         Merge duplicates, update or remove outdated/superseded information, organize entries under clear \
         Markdown headings, and keep each document concise and high-signal for prompt injection. \
         Do not edit files directly on disk; return the full consolidated Markdown in the structured \
         `KnowledgeConsolidationOutput` JSON (`summary`, `global`, `repos`, `processed_inboxes`). \
         Set `global` to `null` if `global.md` does not need changes, include only updated repositories in `repos`, \
         and list every consumed inbox scope label (`\"global\"` or `<repo_id>`) in `processed_inboxes`. \
         Write `summary` and knowledge content in {lang} (keep code, commands, file paths, and identifiers in English)."
    )
}

fn parse_consolidation_output(
    structured_output: Option<serde_json::Value>,
    final_text: &str,
) -> Result<KnowledgeConsolidationOutput> {
    if let Some(value) = structured_output {
        return serde_json::from_value(value)
            .context("Failed to deserialize structured knowledge consolidation output");
    }

    let trimmed = final_text.trim();
    if trimmed.is_empty() {
        bail!("Knowledge consolidation agent returned empty output");
    }
    if let Ok(parsed) = serde_json::from_str::<KnowledgeConsolidationOutput>(trimmed) {
        return Ok(parsed);
    }

    // Fallback: extract a fenced ```json ... ``` block if the runner emitted raw text.
    if let Some(start) = trimmed.find("```json") {
        let rest = &trimmed[start + "```json".len()..];
        if let Some(end) = rest.find("```") {
            let candidate = rest[..end].trim();
            return serde_json::from_str(candidate)
                .context("Failed to parse fenced JSON knowledge consolidation output");
        }
    }

    bail!("Knowledge consolidation output is not valid JSON matching KnowledgeConsolidationOutput")
}

impl KuraEngine {
    pub(super) fn sync_knowledge_config(&mut self) {
        if let EngineMode::Live { config, .. } = &self.mode {
            let effective_enabled =
                config.knowledge.enabled && config.knowledge.consolidate_enabled;
            self.state.knowledge.enabled = effective_enabled;
            self.state.knowledge.interval_secs = config.knowledge.consolidate_interval_secs;
            self.state.knowledge.min_entries = config.knowledge.consolidate_min_entries;
            if !effective_enabled {
                self.state.knowledge.next_consolidation_at = None;
            }
            let store = KnowledgeStore::from_config(&config.knowledge);
            if let Ok(count) = store.count_all_inbox_entries() {
                self.state.knowledge.pending_inbox_count = count;
            }
        }
    }

    pub(super) fn trigger_knowledge_consolidation(&mut self) -> Result<()> {
        if self.state.knowledge.state == KnowledgeState::Running {
            bail!("Knowledge consolidation is already running");
        }
        if self.is_demo() {
            self.run_demo_knowledge_consolidation("Manual knowledge consolidation");
            return Ok(());
        }
        self.launch_live_knowledge_consolidation("Manual knowledge consolidation", true)
    }

    pub(super) fn set_knowledge_consolidation_enabled(&mut self, enabled: bool) {
        self.state.knowledge.enabled = enabled;
        if let EngineMode::Live { config, .. } = &mut self.mode {
            config.knowledge.consolidate_enabled = enabled;
        }
        if enabled {
            if self.state.knowledge.interval_secs > 0
                && self.state.knowledge.next_consolidation_at.is_none()
            {
                let base = self
                    .state
                    .knowledge
                    .last_consolidated_at
                    .unwrap_or_else(Utc::now);
                self.state.knowledge.next_consolidation_at = Some(
                    base + chrono::Duration::seconds(self.state.knowledge.interval_secs as i64),
                );
            }
        } else {
            self.state.knowledge.next_consolidation_at = None;
        }
        let status = if enabled { "enabled" } else { "disabled" };
        self.push_event(None, None, format!("Knowledge consolidation {status}"));
    }

    pub(super) fn maybe_tick_live_knowledge(&mut self) -> bool {
        let (knowledge_enabled, consolidate_enabled, interval_secs, min_entries, store) =
            match &self.mode {
                EngineMode::Live { config, .. } => (
                    config.knowledge.enabled,
                    self.state.knowledge.enabled && config.knowledge.consolidate_enabled,
                    config.knowledge.consolidate_interval_secs,
                    config.knowledge.consolidate_min_entries,
                    KnowledgeStore::from_config(&config.knowledge),
                ),
                EngineMode::Demo => return false,
            };

        let mut changed = false;

        // Refresh pending inbox count periodically (~5s) so status views stay up to date.
        if self.state.tick_count.is_multiple_of(20)
            && let Ok(count) = store.count_all_inbox_entries()
            && count != self.state.knowledge.pending_inbox_count
        {
            self.state.knowledge.pending_inbox_count = count;
            changed = true;
        }

        if !knowledge_enabled || !consolidate_enabled || interval_secs == 0 {
            return changed;
        }
        if self.state.knowledge.state == KnowledgeState::Running {
            return changed;
        }

        let now = Utc::now();
        let interval = chrono::Duration::seconds(interval_secs as i64);

        let due_at = match self.state.knowledge.next_consolidation_at {
            Some(next) => next,
            None => {
                let next = match self.state.knowledge.last_consolidated_at {
                    Some(last) => last + interval,
                    None => now + interval,
                };
                self.state.knowledge.next_consolidation_at = Some(next);
                changed = true;
                next
            }
        };

        if now < due_at {
            return changed;
        }

        let pending = store.count_all_inbox_entries().unwrap_or(0);
        self.state.knowledge.pending_inbox_count = pending;

        if pending < min_entries {
            self.state.knowledge.next_consolidation_at = Some(now + interval);
            return true;
        }

        if let Err(e) =
            self.launch_live_knowledge_consolidation("Periodic knowledge consolidation", false)
        {
            self.state.knowledge.next_consolidation_at = Some(now + interval);
            self.state.knowledge.state = KnowledgeState::Error;
            self.state.knowledge.last_error = Some(format!("{e:#}"));
            self.push_event(
                None,
                None,
                format!("Failed to launch knowledge consolidation: {e:#}"),
            );
        }
        true
    }

    pub(super) fn launch_live_knowledge_consolidation(
        &mut self,
        trigger_reason: &str,
        manual: bool,
    ) -> Result<()> {
        if self.state.knowledge.state == KnowledgeState::Running {
            bail!("Knowledge consolidation is already running");
        }

        let (settings, model, effort, store, agent_language, interval_secs) = match &self.mode {
            EngineMode::Live { config, .. } => {
                let settings = config.agent_settings();
                let model = config
                    .knowledge
                    .effective_model(&settings.parent_model)
                    .to_string();
                let effort = config
                    .knowledge
                    .effective_effort(settings.parent_effort.as_deref());
                let store = KnowledgeStore::from_config(&config.knowledge);
                (
                    settings,
                    model,
                    effort,
                    store,
                    config.effective_agent_language().to_string(),
                    config.knowledge.consolidate_interval_secs,
                )
            }
            EngineMode::Demo => return Ok(()),
        };

        let pending = store.count_all_inbox_entries()?;
        self.state.knowledge.pending_inbox_count = pending;

        let global_doc = store.read_scope(&KnowledgeScope::Global)?;
        let repo_ids = store.list_repo_ids()?;
        let mut repo_docs: Vec<(String, String)> = Vec::new();
        for repo_id in &repo_ids {
            let content = store.read_scope(&KnowledgeScope::Repo(repo_id.clone()))?;
            if !content.trim().is_empty() {
                repo_docs.push((repo_id.clone(), content));
            }
        }

        let inbox_scopes = store.list_inbox_scopes()?;
        let mut inbox_docs: Vec<(KnowledgeScope, String)> = Vec::new();
        for scope in &inbox_scopes {
            let content = store.read_inbox(scope)?;
            if !content.trim().is_empty() {
                inbox_docs.push((scope.clone(), content));
            }
        }

        let has_any_target =
            !inbox_docs.is_empty() || !global_doc.trim().is_empty() || !repo_docs.is_empty();
        if !has_any_target {
            if manual {
                bail!("No knowledge documents or inbox entries to consolidate");
            }
            if interval_secs > 0 {
                self.state.knowledge.next_consolidation_at =
                    Some(Utc::now() + chrono::Duration::seconds(interval_secs as i64));
            }
            return Ok(());
        }

        let prompt = self.build_knowledge_consolidation_prompt(
            trigger_reason,
            &global_doc,
            &repo_docs,
            &inbox_docs,
        );

        let knowledge_dir = store.root().to_path_buf();
        let working_dir = if knowledge_dir.exists() {
            knowledge_dir.to_string_lossy().to_string()
        } else {
            self.state
                .repos
                .iter()
                .find(|r| Path::new(&r.local_path).exists())
                .map(|r| r.local_path.clone())
                .unwrap_or_else(|| ".".into())
        };

        let mut add_dirs = Vec::new();
        if knowledge_dir.exists() {
            let dir_str = knowledge_dir.to_string_lossy().to_string();
            if dir_str != working_dir {
                add_dirs.push(dir_str);
            }
        }

        let session_id = SessionId(self.next_id("knowledge"));
        let issue_id = IssueId(KNOWLEDGE_ISSUE_ID.into());
        let repo_id = self
            .state
            .repos
            .first()
            .map(|r| r.id.clone())
            .unwrap_or_else(|| RepoId(KNOWLEDGE_REPO_ID.into()));
        let now = Utc::now();

        let spec = AgentLaunchSpec {
            session_id: session_id.clone(),
            issue_id: issue_id.clone(),
            repo_id: repo_id.clone(),
            role: SessionRole::Knowledge,
            repo_dir: working_dir.clone(),
            working_dir,
            prompt,
            append_system_prompt: Some(knowledge_system_prompt(&agent_language)),
            model: model.clone(),
            permission_mode: settings.permission_mode,
            one_shot: true,
            json_schema: Some(KNOWLEDGE_CONSOLIDATION_SCHEMA.to_string()),
            resume_session_id: None,
            mcp_config_json: None,
            builtin_tools: Some("Read,Glob".into()),
            allowed_tools: vec!["Read".into(), "Glob".into()],
            add_dirs,
            permission_prompts: Some("none".into()),
            effort: effort.clone(),
            max_budget_usd: None,
            skill: None,
        };

        if let EngineMode::Live {
            config, runners, ..
        } = &mut self.mode
        {
            runners.launch(settings.backend, config, &spec)?;
        }

        self.state.knowledge.state = KnowledgeState::Running;
        self.state.knowledge.last_error = None;
        self.active_knowledge_inboxes = inbox_scopes;

        self.state.sessions.push(AgentSession {
            id: session_id,
            issue_id,
            repo_id,
            role: SessionRole::Knowledge,
            status: SessionStatus::Running,
            backend: settings.backend,
            model,
            effort,
            external_session_id: None,
            worktree_path: None,
            progress_pct: 10,
            tokens_used: 0,
            token_usage: TokenUsage::default(),
            started_at: now,
            updated_at: now,
            logs: vec![LogEntry {
                timestamp: now,
                level: LogLevel::Info,
                message: format!("Knowledge consolidation started: {trigger_reason}"),
            }],
            final_report: None,
            progress: SessionProgress::default(),
        });

        self.push_event(
            None,
            None,
            format!("Knowledge consolidation started ({trigger_reason})"),
        );
        Ok(())
    }

    fn build_knowledge_consolidation_prompt(
        &self,
        trigger_reason: &str,
        global_doc: &str,
        repo_docs: &[(String, String)],
        inbox_docs: &[(KnowledgeScope, String)],
    ) -> String {
        let now = Utc::now();
        let mut out = format!(
            "Knowledge Consolidation Run #{}\nTrigger: {trigger_reason}\nTimestamp: {}\n\n",
            self.state.knowledge.consolidation_count + 1,
            now.to_rfc3339()
        );

        out.push_str("=== Current global.md ===\n");
        if global_doc.trim().is_empty() {
            out.push_str("(empty)\n");
        } else {
            out.push_str(global_doc);
            if !global_doc.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push('\n');

        out.push_str("=== Current repos/<repo_id>.md ===\n");
        if repo_docs.is_empty() {
            out.push_str("(none)\n");
        } else {
            for (repo_id, content) in repo_docs {
                out.push_str(&format!("--- repos/{repo_id}.md ---\n"));
                out.push_str(content);
                if !content.ends_with('\n') {
                    out.push('\n');
                }
            }
        }
        out.push('\n');

        out.push_str("=== Pending inbox/ entries ===\n");
        if inbox_docs.is_empty() {
            out.push_str("(none)\n");
        } else {
            for (scope, content) in inbox_docs {
                out.push_str(&format!("--- inbox/{}.md ---\n", scope.label()));
                out.push_str(content);
                if !content.ends_with('\n') {
                    out.push('\n');
                }
            }
        }

        out.push_str(
            "\nConsolidate the inbox entries into `global.md` and `repos/<repo_id>.md`: \
             deduplicate overlapping points, update or remove outdated guidance, organize with clear \
             Markdown sections, and keep documents compact. Return JSON matching `KnowledgeConsolidationOutput` \
             with `summary`, `global` (full updated Markdown or null), `repos` (array of `{repo_id, content}`), \
             and `processed_inboxes` (array of scope labels such as `\"global\"` or `<repo_id>`).",
        );
        out
    }

    pub(super) fn handle_live_knowledge_finished(
        &mut self,
        session_id: &SessionId,
        success: bool,
        final_text: &str,
        structured_output: Option<serde_json::Value>,
        error: Option<String>,
    ) {
        let now = Utc::now();
        if let Some(sess) = self.state.sessions.iter_mut().find(|s| &s.id == session_id) {
            sess.status = if success {
                SessionStatus::Completed
            } else {
                SessionStatus::Failed
            };
            sess.progress_pct = if success { 100 } else { sess.progress_pct };
            sess.updated_at = now;
            let report_text = final_text.trim();
            if !report_text.is_empty() {
                sess.final_report = Some(report_text.to_string());
            }
        }

        let fallback_inboxes = std::mem::take(&mut self.active_knowledge_inboxes);
        let next_at = if self.state.knowledge.enabled && self.state.knowledge.interval_secs > 0 {
            Some(now + chrono::Duration::seconds(self.state.knowledge.interval_secs as i64))
        } else {
            None
        };
        self.state.knowledge.next_consolidation_at = next_at;

        if !success {
            let err_msg = error.unwrap_or_else(|| "Knowledge consolidation failed".into());
            self.state.knowledge.state = KnowledgeState::Error;
            self.state.knowledge.last_error = Some(err_msg.clone());
            self.push_event(
                None,
                None,
                format!("Knowledge consolidation failed: {err_msg}"),
            );
            return;
        }

        let store = match &self.mode {
            EngineMode::Live { config, .. } => KnowledgeStore::from_config(&config.knowledge),
            EngineMode::Demo => return,
        };

        let output = match parse_consolidation_output(structured_output, final_text) {
            Ok(out) => out,
            Err(e) => {
                let msg = format!("{e:#}");
                self.state.knowledge.state = KnowledgeState::Error;
                self.state.knowledge.last_error = Some(msg.clone());
                self.push_event(
                    None,
                    None,
                    format!("Knowledge consolidation rejected invalid output: {msg}"),
                );
                return;
            }
        };

        let update = match output.into_update(&fallback_inboxes) {
            Ok(u) => u,
            Err(e) => {
                let msg = format!("{e:#}");
                self.state.knowledge.state = KnowledgeState::Error;
                self.state.knowledge.last_error = Some(msg.clone());
                self.push_event(
                    None,
                    None,
                    format!("Knowledge consolidation validation failed: {msg}"),
                );
                return;
            }
        };

        let applied = match store.apply_consolidation(&update) {
            Ok(res) => res,
            Err(e) => {
                let msg = format!("{e:#}");
                self.state.knowledge.state = KnowledgeState::Error;
                self.state.knowledge.last_error = Some(msg.clone());
                self.push_event(
                    None,
                    None,
                    format!("Knowledge consolidation failed to write files: {msg}"),
                );
                return;
            }
        };

        let summary = {
            let trimmed = output.summary.trim();
            if trimmed.is_empty() {
                format!(
                    "Updated {} scope(s), cleared {} inbox(es)",
                    applied.updated_scopes.len(),
                    applied.cleared_inboxes.len()
                )
            } else {
                trimmed.to_string()
            }
        };

        self.state.knowledge.consolidation_count += 1;
        self.state.knowledge.last_consolidated_at = Some(now);
        self.state.knowledge.state = KnowledgeState::Idle;
        self.state.knowledge.last_error = None;
        self.state.knowledge.latest_summary = Some(summary.clone());
        self.state.knowledge.pending_inbox_count = store.count_all_inbox_entries().unwrap_or(0);

        self.push_event(
            None,
            None,
            format!(
                "Knowledge consolidation #{} completed: {}",
                self.state.knowledge.consolidation_count,
                truncate_preview(&summary, 80)
            ),
        );
    }

    pub(super) fn run_demo_knowledge_consolidation(&mut self, trigger_reason: &str) {
        let now = Utc::now();
        let cleared = self.state.knowledge.pending_inbox_count;
        let next_at = if self.state.knowledge.enabled && self.state.knowledge.interval_secs > 0 {
            Some(now + chrono::Duration::seconds(self.state.knowledge.interval_secs as i64))
        } else {
            None
        };
        let summary = format!(
            "Demo consolidation ({trigger_reason}): merged {cleared} pending inbox entry(ies)"
        );

        self.state.knowledge.consolidation_count += 1;
        self.state.knowledge.last_consolidated_at = Some(now);
        self.state.knowledge.next_consolidation_at = next_at;
        self.state.knowledge.state = KnowledgeState::Idle;
        self.state.knowledge.last_error = None;
        self.state.knowledge.latest_summary = Some(summary.clone());
        self.state.knowledge.pending_inbox_count = 0;

        self.push_event(
            None,
            None,
            format!(
                "Knowledge consolidation #{} completed: {}",
                self.state.knowledge.consolidation_count,
                truncate_preview(&summary, 80)
            ),
        );
    }
}

pub(super) const SHARED_KNOWLEDGE_SECTION_HEADER: &str = "Shared Knowledge (cross-harness):";

const MAX_EXTRACTED_ENTRY_CHARS: usize = 2000;
const MIN_SUBSTANTIVE_TEXT_CHARS: usize = 12;
const LEAD_EXCERPT_CHARS: usize = 400;

impl KuraEngine {
    /// Build the optional shared knowledge prompt section for `repo_id` when
    /// `[knowledge].enabled` is true.
    ///
    /// Returns `None` in Demo mode, when disabled, when no knowledge is available,
    /// or if reading fails — never blocks agent launch.
    pub(super) fn format_shared_knowledge_prompt_section(
        &self,
        repo_id: Option<&str>,
    ) -> Option<String> {
        let config = match &self.mode {
            EngineMode::Live { config, .. } => config,
            EngineMode::Demo => return None,
        };
        if !config.knowledge.enabled {
            return None;
        }
        let store = KnowledgeStore::from_config(&config.knowledge);
        let max_chars = config.knowledge.inject_max_chars;
        let effective_repo = repo_id.filter(|id| validate_repo_id(id).is_ok());
        match store.format_for_prompt(effective_repo, max_chars) {
            Ok(Some(formatted)) if !formatted.trim().is_empty() => {
                Some(format!("{SHARED_KNOWLEDGE_SECTION_HEADER}\n\n{formatted}"))
            }
            Ok(_) | Err(_) => None,
        }
    }

    /// Extract reusable knowledge from a completed Worker session and append it to
    /// `inbox/<repo_id>.md` (or `inbox/global.md` if `repo_id` is not a valid repo scope).
    ///
    /// Failures are recorded in the event log and never block the completion workflow.
    pub(super) fn extract_knowledge_from_worker_completion(
        &mut self,
        session_id: &SessionId,
        issue_id: &IssueId,
        repo_id: &RepoId,
        issue_key: &str,
        final_text: &str,
    ) {
        let store = match &self.mode {
            EngineMode::Live { config, .. }
                if config.knowledge.enabled && config.knowledge.auto_extract =>
            {
                KnowledgeStore::from_config(&config.knowledge)
            }
            _ => return,
        };

        let issue_title = self
            .state
            .issue_by_id(issue_id)
            .map(|i| i.title.as_str())
            .unwrap_or("");
        let Some(body) = extract_worker_knowledge_body(issue_title, final_text) else {
            return;
        };

        let harness = self
            .state
            .sessions
            .iter()
            .find(|s| &s.id == session_id)
            .map(|s| s.backend.label().to_string());

        let mut tags = vec!["worker".to_string()];
        tags.extend(detect_knowledge_tags(&body));

        let mut entry = InboxEntry::new(body)
            .with_issue_key(issue_key)
            .with_tags(tags);
        if let Some(h) = harness {
            entry = entry.with_harness(h);
        }

        let scope = target_knowledge_scope(repo_id);
        if let Err(e) = store.append_inbox_entry(&scope, &entry) {
            self.push_event(
                Some(repo_id.clone()),
                Some(issue_key.to_string()),
                format!("Warning: failed to extract worker knowledge for {issue_key}: {e:#}"),
            );
        }
    }

    /// Extract reusable knowledge from a completed Review Agent session and append it to
    /// `inbox/<repo_id>.md` (or `inbox/global.md` if `repo_id` is not a valid repo scope).
    ///
    /// Failures are recorded in the event log and never block the review workflow.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn extract_knowledge_from_review_completion(
        &mut self,
        session_id: &SessionId,
        issue_id: &IssueId,
        repo_id: &RepoId,
        issue_key: &str,
        output: &ReviewDecisionOutput,
        verdict: ReviewVerdict,
        round: u32,
    ) {
        let store = match &self.mode {
            EngineMode::Live { config, .. }
                if config.knowledge.enabled && config.knowledge.auto_extract =>
            {
                KnowledgeStore::from_config(&config.knowledge)
            }
            _ => return,
        };

        let issue_title = self
            .state
            .issue_by_id(issue_id)
            .map(|i| i.title.as_str())
            .unwrap_or("");
        let Some(body) = extract_review_knowledge_body(issue_title, output, verdict, round) else {
            return;
        };

        let harness = self
            .state
            .sessions
            .iter()
            .find(|s| &s.id == session_id)
            .map(|s| s.backend.label().to_string());

        let verdict_tag = match verdict {
            ReviewVerdict::Approved => "approved",
            ReviewVerdict::ChangesRequested => "changes-requested",
        };
        let mut tags = vec!["review".to_string(), verdict_tag.to_string()];
        tags.extend(detect_knowledge_tags(&body));

        let mut entry = InboxEntry::new(body)
            .with_issue_key(issue_key)
            .with_tags(tags);
        if let Some(h) = harness {
            entry = entry.with_harness(h);
        }

        let scope = target_knowledge_scope(repo_id);
        if let Err(e) = store.append_inbox_entry(&scope, &entry) {
            self.push_event(
                Some(repo_id.clone()),
                Some(issue_key.to_string()),
                format!("Warning: failed to extract review knowledge for {issue_key}: {e:#}"),
            );
        }
    }
}

fn target_knowledge_scope(repo_id: &RepoId) -> KnowledgeScope {
    if validate_repo_id(&repo_id.0).is_ok() {
        KnowledgeScope::Repo(repo_id.0.clone())
    } else {
        KnowledgeScope::Global
    }
}

fn extract_worker_knowledge_body(issue_title: &str, final_text: &str) -> Option<String> {
    let trimmed = final_text.trim();
    if is_trivial_acknowledgement(trimmed) {
        return None;
    }

    let body = if trimmed.chars().count() <= MAX_EXTRACTED_ENTRY_CHARS {
        trimmed.to_string()
    } else {
        condense_long_report(trimmed, MAX_EXTRACTED_ENTRY_CHARS)
    };

    let title = issue_title.trim();
    if title.is_empty() {
        Some(body)
    } else {
        Some(truncate_chars(
            &format!("**Worker report ({title})**\n\n{body}"),
            MAX_EXTRACTED_ENTRY_CHARS,
        ))
    }
}

fn extract_review_knowledge_body(
    issue_title: &str,
    output: &ReviewDecisionOutput,
    verdict: ReviewVerdict,
    round: u32,
) -> Option<String> {
    let findings: Vec<&ReviewFinding> = output
        .findings
        .iter()
        .filter(|f| !f.message.trim().is_empty())
        .collect();
    let feedback = output
        .feedback_for_worker
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let summary = output.summary.trim();

    if findings.is_empty() && feedback.is_none() && is_trivial_acknowledgement(summary) {
        return None;
    }

    let mut out = String::new();
    let title = issue_title.trim();
    if title.is_empty() {
        out.push_str(&format!(
            "**Review (round {round}, verdict: {})**\n",
            verdict.label()
        ));
    } else {
        out.push_str(&format!(
            "**Review ({title}, round {round}, verdict: {})**\n",
            verdict.label()
        ));
    }

    if !summary.is_empty() {
        out.push_str(&format!("\nSummary: {summary}\n"));
    }

    if !findings.is_empty() {
        out.push_str("\nFindings:\n");
        for f in findings {
            let loc = f
                .file
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|p| format!(" ({p})"))
                .unwrap_or_default();
            out.push_str(&format!(
                "- [{}]{loc}: {}\n",
                f.severity.trim(),
                f.message.trim()
            ));
        }
    }

    if let Some(fb) = feedback {
        out.push_str(&format!("\nFeedback for worker:\n{fb}\n"));
    }

    Some(truncate_chars(out.trim(), MAX_EXTRACTED_ENTRY_CHARS))
}

fn is_trivial_acknowledgement(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    let normalized = trimmed
        .trim_end_matches(['.', '!', '。', '！'])
        .trim()
        .to_ascii_lowercase();
    if matches!(
        normalized.as_str(),
        "ok" | "done"
            | "lgtm"
            | "looks good"
            | "looks good to me"
            | "approved"
            | "completed"
            | "完了"
            | "完了しました"
            | "問題ありません"
            | "問題なし"
    ) {
        return true;
    }
    trimmed.chars().count() < MIN_SUBSTANTIVE_TEXT_CHARS
}

fn condense_long_report(text: &str, max_chars: usize) -> String {
    let lead = text
        .split("\n\n")
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| truncate_chars(s, LEAD_EXCERPT_CHARS))
        .unwrap_or_default();

    let mut high_signal: Vec<&str> = Vec::new();
    let mut in_signal_section = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            in_signal_section = is_high_signal_line(trimmed);
            if in_signal_section {
                high_signal.push(trimmed);
            }
        } else if (in_signal_section && !trimmed.is_empty()) || is_high_signal_line(trimmed) {
            high_signal.push(trimmed);
        }
    }

    if high_signal.is_empty() {
        return truncate_chars(text, max_chars);
    }

    let mut combined = String::new();
    if !lead.is_empty() {
        combined.push_str(&lead);
        combined.push_str("\n\n");
    }
    combined.push_str(&high_signal.join("\n"));
    truncate_chars(combined.trim(), max_chars)
}

fn is_high_signal_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    const KEYWORDS: &[&str] = &[
        "convention",
        "guideline",
        "design",
        "architecture",
        "caveat",
        "gotcha",
        "pitfall",
        "workaround",
        "warning",
        "important",
        "note:",
        "test",
        "cargo ",
        "verify",
        "verification",
        "sandbox",
        "environment",
        "conflict",
        "規約",
        "設計",
        "注意",
        "ハマり",
        "罠",
        "制約",
        "テスト",
        "検証",
        "環境",
        "手順",
        "知見",
    ];
    KEYWORDS.iter().any(|kw| lower.contains(kw))
}

fn detect_knowledge_tags(text: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    let mut tags = Vec::new();
    if ["test", "cargo test", "pytest", "jest", "テスト", "検証"]
        .iter()
        .any(|kw| lower.contains(kw))
    {
        tags.push("testing".to_string());
    }
    if [
        "convention",
        "guideline",
        "agents.md",
        "default::default",
        "規約",
        "設計",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        tags.push("convention".to_string());
    }
    if [
        "caveat",
        "gotcha",
        "pitfall",
        "workaround",
        "warning",
        "注意",
        "ハマり",
        "罠",
        "制約",
        "conflict",
        "コンフリクト",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        tags.push("pitfall".to_string());
    }
    if [
        "sandbox",
        "nono",
        "environment",
        "permission",
        "環境",
        "権限",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
    {
        tags.push("environment".to_string());
    }
    tags
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    if max_chars <= 1 {
        return text.chars().take(max_chars).collect();
    }
    let kept: String = text.chars().take(max_chars - 1).collect();
    format!("{}…", kept.trim_end())
}
