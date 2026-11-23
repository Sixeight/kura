use super::*;
use crate::knowledge::{InboxEntry, KnowledgeScope, KnowledgeStore, validate_repo_id};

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
