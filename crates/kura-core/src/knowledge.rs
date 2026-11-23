use crate::config::KnowledgeConfig;
use anyhow::{Context, Result, bail};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const ENTRY_MARKER: &str = "<!-- kura-entry -->";
const TRUNCATION_SUFFIX: &str = "\n… (truncated)";

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Scope of a shared knowledge document or inbox file.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KnowledgeScope {
    Global,
    Repo(String),
}

impl KnowledgeScope {
    pub fn label(&self) -> &str {
        match self {
            Self::Global => "global",
            Self::Repo(repo_id) => repo_id.as_str(),
        }
    }
}

/// A single raw knowledge entry appended to an inbox file before consolidation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxEntry {
    /// RFC3339 timestamp when the entry was recorded (defaults to current UTC time if blank).
    #[serde(default)]
    pub recorded_at: String,
    /// Optional Linear issue key (e.g. `"SIX-78"`).
    #[serde(default)]
    pub issue_key: Option<String>,
    /// Optional harness label (e.g. `"claude-code"`, `"codex"`).
    #[serde(default)]
    pub harness: Option<String>,
    /// Optional categorization tags.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Markdown body of the entry.
    pub content: String,
}

impl InboxEntry {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            recorded_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
            issue_key: None,
            harness: None,
            tags: Vec::new(),
            content: content.into(),
        }
    }

    pub fn with_recorded_at(mut self, recorded_at: impl Into<String>) -> Self {
        self.recorded_at = recorded_at.into();
        self
    }

    pub fn with_issue_key(mut self, issue_key: impl Into<String>) -> Self {
        self.issue_key = Some(issue_key.into());
        self
    }

    pub fn with_harness(mut self, harness: impl Into<String>) -> Self {
        self.harness = Some(harness.into());
        self
    }

    pub fn with_tags(mut self, tags: Vec<String>) -> Self {
        self.tags = tags;
        self
    }

    fn format_markdown(&self) -> Result<String> {
        let body = self.content.trim();
        if body.is_empty() {
            bail!("inbox entry content cannot be empty");
        }

        let timestamp = if self.recorded_at.trim().is_empty() {
            Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
        } else {
            self.recorded_at.trim().to_string()
        };

        let mut header_parts = vec![timestamp];
        if let Some(issue) = self
            .issue_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            header_parts.push(format!("issue: {issue}"));
        }
        if let Some(harness) = self
            .harness
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            header_parts.push(format!("harness: {harness}"));
        }
        let clean_tags: Vec<&str> = self
            .tags
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !clean_tags.is_empty() {
            header_parts.push(format!("tags: {}", clean_tags.join(", ")));
        }

        Ok(format!(
            "{ENTRY_MARKER}\n### {}\n\n{body}",
            header_parts.join(" | ")
        ))
    }
}

/// Output of a consolidation run to apply atomically to the knowledge store.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsolidationUpdate {
    /// Replacement Markdown for `global.md`, if updated.
    #[serde(default)]
    pub global: Option<String>,
    /// Replacement Markdown for `repos/<repo_id>.md`, keyed by `repo_id`.
    #[serde(default)]
    pub repos: BTreeMap<String, String>,
    /// Inbox scopes that were consumed by this consolidation run and should be cleared.
    #[serde(default)]
    pub processed_inboxes: Vec<KnowledgeScope>,
}

/// Summary returned by [`KnowledgeStore::apply_consolidation`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConsolidationResult {
    pub updated_scopes: Vec<KnowledgeScope>,
    pub cleared_inboxes: Vec<KnowledgeScope>,
}

/// Validate `repo_id` so it is safe to use as a single `<repo_id>.md` filename component.
pub fn validate_repo_id(repo_id: &str) -> Result<&str> {
    let trimmed = repo_id.trim();
    if trimmed.is_empty() || trimmed != repo_id {
        bail!("invalid repo_id: must be non-empty without leading or trailing whitespace");
    }
    if repo_id.eq_ignore_ascii_case("global") {
        bail!("invalid repo_id: 'global' is reserved for the global knowledge scope");
    }
    if repo_id.starts_with('.') || repo_id.contains("..") {
        bail!("invalid repo_id '{repo_id}': relative path segments are not allowed");
    }
    if repo_id.contains('/') || repo_id.contains('\\') || repo_id.contains('\0') {
        bail!("invalid repo_id '{repo_id}': path separators and NUL bytes are not allowed");
    }
    if !repo_id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        bail!(
            "invalid repo_id '{repo_id}': only ASCII alphanumerics, '-', '_', and '.' are allowed"
        );
    }
    Ok(repo_id)
}

/// Markdown-backed shared knowledge storage.
///
/// Layout under `root`:
/// - `global.md`
/// - `repos/<repo_id>.md`
/// - `inbox/global.md`
/// - `inbox/<repo_id>.md`
#[derive(Debug, Clone)]
pub struct KnowledgeStore {
    root: PathBuf,
}

impl KnowledgeStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn from_config(config: &KnowledgeConfig) -> Self {
        Self::new(config.resolved_dir())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve the Markdown file path for a consolidated knowledge scope.
    pub fn scope_path(&self, scope: &KnowledgeScope) -> Result<PathBuf> {
        match scope {
            KnowledgeScope::Global => Ok(self.root.join("global.md")),
            KnowledgeScope::Repo(repo_id) => {
                let id = validate_repo_id(repo_id)?;
                Ok(self.root.join("repos").join(format!("{id}.md")))
            }
        }
    }

    /// Resolve the Markdown file path for a scope's inbox.
    pub fn inbox_path(&self, scope: &KnowledgeScope) -> Result<PathBuf> {
        match scope {
            KnowledgeScope::Global => Ok(self.root.join("inbox").join("global.md")),
            KnowledgeScope::Repo(repo_id) => {
                let id = validate_repo_id(repo_id)?;
                Ok(self.root.join("inbox").join(format!("{id}.md")))
            }
        }
    }

    /// Read a scope's Markdown file, returning an empty string if it does not exist yet.
    pub fn read_scope(&self, scope: &KnowledgeScope) -> Result<String> {
        let path = self.scope_path(scope)?;
        read_optional_file(&path)
    }

    /// Atomically write a scope's Markdown file, creating parent directories as needed.
    pub fn write_scope_atomic(&self, scope: &KnowledgeScope, content: &str) -> Result<()> {
        let path = self.scope_path(scope)?;
        let normalized = normalize_markdown(content);
        write_atomic(&path, normalized.as_bytes())
    }

    /// Append a formatted knowledge entry with provenance metadata to the scope's inbox atomically.
    pub fn append_inbox_entry(&self, scope: &KnowledgeScope, entry: &InboxEntry) -> Result<()> {
        let path = self.inbox_path(scope)?;
        let formatted = entry.format_markdown()?;
        let existing = read_optional_file(&path)?;
        let combined = if existing.trim().is_empty() {
            format!("{formatted}\n")
        } else {
            format!("{}\n\n{formatted}\n", existing.trim_end())
        };
        write_atomic(&path, combined.as_bytes())
    }

    /// Read a scope's inbox file, returning an empty string if it does not exist yet.
    pub fn read_inbox(&self, scope: &KnowledgeScope) -> Result<String> {
        let path = self.inbox_path(scope)?;
        read_optional_file(&path)
    }

    /// Remove a scope's inbox file if it exists.
    pub fn clear_inbox(&self, scope: &KnowledgeScope) -> Result<()> {
        let path = self.inbox_path(scope)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => {
                Err(e).with_context(|| format!("Failed to clear inbox file: {}", path.display()))
            }
        }
    }

    /// Count the number of entries currently queued in a scope's inbox.
    pub fn count_inbox_entries(&self, scope: &KnowledgeScope) -> Result<usize> {
        let content = self.read_inbox(scope)?;
        Ok(count_entries_in_markdown(&content))
    }

    /// Count all pending entries across `inbox/global.md` and every `inbox/<repo_id>.md`.
    pub fn count_all_inbox_entries(&self) -> Result<usize> {
        let mut total = self.count_inbox_entries(&KnowledgeScope::Global)?;
        for repo_id in self.list_repo_ids()? {
            total += self.count_inbox_entries(&KnowledgeScope::Repo(repo_id))?;
        }
        Ok(total)
    }

    /// List sorted, deduplicated repository IDs present in `repos/` or `inbox/`.
    pub fn list_repo_ids(&self) -> Result<Vec<String>> {
        let mut ids = BTreeSet::new();
        collect_repo_ids_in_dir(&self.root.join("repos"), false, &mut ids)?;
        collect_repo_ids_in_dir(&self.root.join("inbox"), true, &mut ids)?;
        Ok(ids.into_iter().collect())
    }

    /// List all scopes that currently have non-empty inbox files (`Global` first, then repos sorted).
    pub fn list_inbox_scopes(&self) -> Result<Vec<KnowledgeScope>> {
        let mut scopes = Vec::new();
        if !self.read_inbox(&KnowledgeScope::Global)?.trim().is_empty() {
            scopes.push(KnowledgeScope::Global);
        }
        for repo_id in self.list_repo_ids()? {
            let scope = KnowledgeScope::Repo(repo_id);
            if !self.read_inbox(&scope)?.trim().is_empty() {
                scopes.push(scope);
            }
        }
        Ok(scopes)
    }

    /// Format `global.md` and optional `repos/<repo_id>.md` for prompt injection within `max_chars`
    /// Unicode scalar values. Returns `Ok(None)` when there is no knowledge content or `max_chars == 0`.
    pub fn format_for_prompt(
        &self,
        repo_id: Option<&str>,
        max_chars: usize,
    ) -> Result<Option<String>> {
        if max_chars == 0 {
            return Ok(None);
        }

        let validated_repo_id = match repo_id {
            Some(id) => Some(validate_repo_id(id)?),
            None => None,
        };

        let global_raw = self.read_scope(&KnowledgeScope::Global)?;
        let global_body = Some(global_raw.trim()).filter(|s| !s.is_empty());

        let repo_raw = match validated_repo_id {
            Some(id) => self.read_scope(&KnowledgeScope::Repo(id.to_string()))?,
            None => String::new(),
        };
        let repo_section = validated_repo_id.and_then(|id| {
            let trimmed = repo_raw.trim();
            (!trimmed.is_empty()).then_some((id, trimmed))
        });

        let formatted = match (global_body, repo_section) {
            (Some(global), Some((id, repo))) => format_two_sections(
                "## Global Knowledge",
                global,
                &format!("## Repository Knowledge ({id})"),
                repo,
                max_chars,
            ),
            (Some(global), None) => format_single_section("## Global Knowledge", global, max_chars),
            (None, Some((id, repo))) => {
                format_single_section(&format!("## Repository Knowledge ({id})"), repo, max_chars)
            }
            (None, None) => return Ok(None),
        };

        Ok(Some(formatted))
    }

    /// Validate all targets in `update`, write consolidated scope files atomically,
    /// and then clear all `processed_inboxes`.
    pub fn apply_consolidation(&self, update: &ConsolidationUpdate) -> Result<ConsolidationResult> {
        // Validate every repo_id up front so invalid input never leaves partial writes.
        for repo_id in update.repos.keys() {
            validate_repo_id(repo_id)?;
        }
        for scope in &update.processed_inboxes {
            if let KnowledgeScope::Repo(repo_id) = scope {
                validate_repo_id(repo_id)?;
            }
        }

        let mut result = ConsolidationResult::default();

        if let Some(global_content) = &update.global {
            self.write_scope_atomic(&KnowledgeScope::Global, global_content)?;
            result.updated_scopes.push(KnowledgeScope::Global);
        }

        for (repo_id, content) in &update.repos {
            let scope = KnowledgeScope::Repo(repo_id.clone());
            self.write_scope_atomic(&scope, content)?;
            result.updated_scopes.push(scope);
        }

        let mut seen = BTreeSet::new();
        for scope in &update.processed_inboxes {
            if seen.insert(scope.clone()) {
                self.clear_inbox(scope)?;
                result.cleared_inboxes.push(scope.clone());
            }
        }

        Ok(result)
    }
}

fn read_optional_file(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(content) => Ok(content),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => {
            Err(e).with_context(|| format!("Failed to read knowledge file: {}", path.display()))
        }
    }
}

fn normalize_markdown(content: &str) -> String {
    if content.trim().is_empty() {
        return String::new();
    }
    if content.ends_with('\n') {
        content.to_string()
    } else {
        format!("{content}\n")
    }
}

fn write_atomic(path: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create directory: {}", parent.display()))?;
    }

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("knowledge.md");
    let tmp_path = path.with_file_name(format!(
        ".{file_name}.tmp.{}.{}.{}",
        std::process::id(),
        seq,
        nonce
    ));

    let write_res = (|| -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        file.write_all(contents)?;
        file.flush()?;
        Ok(())
    })();

    if let Err(e) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(e)
            .with_context(|| format!("Failed to write temporary file: {}", tmp_path.display()));
    }

    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(e)
            .with_context(|| format!("Failed to replace knowledge file: {}", path.display()));
    }

    Ok(())
}

fn count_entries_in_markdown(content: &str) -> usize {
    if content.trim().is_empty() {
        return 0;
    }
    let marker_count = content
        .lines()
        .filter(|line| line.trim() == ENTRY_MARKER)
        .count();
    if marker_count > 0 {
        return marker_count;
    }
    // Fallback for hand-edited inbox files without markers.
    let heading_count = content
        .lines()
        .filter(|line| line.starts_with("## ") || line.starts_with("### "))
        .count();
    if heading_count > 0 { heading_count } else { 1 }
}

fn collect_repo_ids_in_dir(
    dir: &Path,
    skip_global: bool,
    out: &mut BTreeSet<String>,
) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(e)
                .with_context(|| format!("Failed to read knowledge directory: {}", dir.display()));
        }
    };

    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Some(stem) = name.strip_suffix(".md") else {
            continue;
        };
        if skip_global && stem.eq_ignore_ascii_case("global") {
            continue;
        }
        if validate_repo_id(stem).is_ok() {
            out.insert(stem.to_string());
        }
    }
    Ok(())
}

fn format_single_section(header: &str, body: &str, max_chars: usize) -> String {
    let full = format!("{header}\n\n{body}");
    if full.chars().count() <= max_chars {
        return full;
    }
    let prefix = format!("{header}\n\n");
    let prefix_chars = prefix.chars().count();
    if max_chars <= prefix_chars {
        return take_chars(&full, max_chars);
    }
    let body_budget = max_chars - prefix_chars;
    format!("{prefix}{}", truncate_with_suffix(body, body_budget))
}

fn format_two_sections(
    header_a: &str,
    body_a: &str,
    header_b: &str,
    body_b: &str,
    max_chars: usize,
) -> String {
    let full = format!("{header_a}\n\n{body_a}\n\n{header_b}\n\n{body_b}");
    if full.chars().count() <= max_chars {
        return full;
    }

    let overhead = header_a.chars().count() + header_b.chars().count() + 6; // "\n\n" * 3
    if max_chars <= overhead {
        return take_chars(&full, max_chars);
    }

    let available = max_chars - overhead;
    let len_a = body_a.chars().count();
    let len_b = body_b.chars().count();
    let half = available / 2;

    let (budget_a, budget_b) = if len_a <= half {
        (len_a, available - len_a)
    } else if len_b <= available - half {
        (available - len_b, len_b)
    } else {
        (half, available - half)
    };

    let part_a = truncate_with_suffix(body_a, budget_a);
    let part_b = truncate_with_suffix(body_b, budget_b);
    let combined = format!("{header_a}\n\n{part_a}\n\n{header_b}\n\n{part_b}");
    if combined.chars().count() <= max_chars {
        combined
    } else {
        take_chars(&combined, max_chars)
    }
}

fn truncate_with_suffix(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let suffix_chars = TRUNCATION_SUFFIX.chars().count();
    if max_chars <= suffix_chars {
        return take_chars(text, max_chars);
    }
    let keep = max_chars - suffix_chars;
    let truncated = take_chars(text, keep);
    format!("{}{TRUNCATION_SUFFIX}", truncated.trim_end())
}

fn take_chars(text: &str, max_chars: usize) -> String {
    text.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_store(tag: &str) -> (PathBuf, KnowledgeStore) {
        let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "kura-knowledge-test-{tag}-{}-{seq}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = KnowledgeStore::new(&dir);
        (dir, store)
    }

    #[test]
    fn scope_atomic_read_write_and_default_empty() {
        let (dir, store) = temp_store("rw");

        assert_eq!(store.read_scope(&KnowledgeScope::Global).unwrap(), "");
        assert_eq!(
            store
                .read_scope(&KnowledgeScope::Repo("kura".into()))
                .unwrap(),
            ""
        );

        store
            .write_scope_atomic(&KnowledgeScope::Global, "- Use atomic rename")
            .unwrap();
        store
            .write_scope_atomic(&KnowledgeScope::Repo("kura".into()), "- Run cargo test")
            .unwrap();

        assert_eq!(
            store.read_scope(&KnowledgeScope::Global).unwrap(),
            "- Use atomic rename\n"
        );
        assert_eq!(
            store
                .read_scope(&KnowledgeScope::Repo("kura".into()))
                .unwrap(),
            "- Run cargo test\n"
        );

        // Overwrite atomically
        store
            .write_scope_atomic(&KnowledgeScope::Global, "- Updated global note\n")
            .unwrap();
        assert_eq!(
            store.read_scope(&KnowledgeScope::Global).unwrap(),
            "- Updated global note\n"
        );

        // No leftover temp files
        for entry in fs::read_dir(&dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().to_string();
            assert!(!name.contains(".tmp."), "unexpected temp file: {name}");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inbox_append_count_list_and_clear() {
        let (dir, store) = temp_store("inbox");
        let global = KnowledgeScope::Global;
        let repo = KnowledgeScope::Repo("kura".into());

        assert_eq!(store.count_inbox_entries(&global).unwrap(), 0);
        assert_eq!(store.count_all_inbox_entries().unwrap(), 0);
        assert!(store.list_inbox_scopes().unwrap().is_empty());

        store
            .append_inbox_entry(
                &global,
                &InboxEntry::new("Prefer `..Default::default()` in config tests.")
                    .with_recorded_at("2026-11-24T08:00:00Z")
                    .with_issue_key("SIX-78")
                    .with_harness("claude-code")
                    .with_tags(vec!["rust".into(), "testing".into()]),
            )
            .unwrap();

        store
            .append_inbox_entry(
                &repo,
                &InboxEntry::new("Keep `kura-core` config modules split by domain.")
                    .with_recorded_at("2026-11-24T08:05:00Z")
                    .with_issue_key("SIX-78")
                    .with_harness("antigravity"),
            )
            .unwrap();
        store
            .append_inbox_entry(
                &repo,
                &InboxEntry::new("Second entry for kura.").with_recorded_at("2026-11-24T08:10:00Z"),
            )
            .unwrap();

        assert_eq!(store.count_inbox_entries(&global).unwrap(), 1);
        assert_eq!(store.count_inbox_entries(&repo).unwrap(), 2);
        assert_eq!(store.count_all_inbox_entries().unwrap(), 3);
        assert_eq!(store.list_repo_ids().unwrap(), vec!["kura".to_string()]);
        assert_eq!(
            store.list_inbox_scopes().unwrap(),
            vec![global.clone(), repo.clone()]
        );

        let global_inbox = store.read_inbox(&global).unwrap();
        assert!(global_inbox.contains("2026-11-24T08:00:00Z"));
        assert!(global_inbox.contains("issue: SIX-78"));
        assert!(global_inbox.contains("harness: claude-code"));
        assert!(global_inbox.contains("tags: rust, testing"));
        assert!(global_inbox.contains("Prefer `..Default::default()` in config tests."));

        store.clear_inbox(&repo).unwrap();
        assert_eq!(store.count_inbox_entries(&repo).unwrap(), 0);
        assert_eq!(store.read_inbox(&repo).unwrap(), "");
        assert_eq!(store.count_all_inbox_entries().unwrap(), 1);
        // Clearing again is a no-op
        store.clear_inbox(&repo).unwrap();

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reject_path_traversal_and_invalid_repo_ids() {
        let (dir, store) = temp_store("traversal");

        let bad_ids = [
            "",
            "   ",
            " kura",
            "kura ",
            ".",
            "..",
            "../etc/passwd",
            "a/b",
            r"a\b",
            "foo..bar",
            ".hidden",
            "global",
            "GLOBAL",
            "repo\0id",
            "repo with spaces",
        ];

        for bad in bad_ids {
            assert!(
                validate_repo_id(bad).is_err(),
                "expected repo_id '{bad}' to be rejected"
            );
            let scope = KnowledgeScope::Repo(bad.to_string());
            assert!(store.read_scope(&scope).is_err());
            assert!(store.write_scope_atomic(&scope, "x").is_err());
            assert!(
                store
                    .append_inbox_entry(&scope, &InboxEntry::new("x"))
                    .is_err()
            );
            assert!(store.format_for_prompt(Some(bad), 1000).is_err());
        }

        // Valid IDs pass
        for good in ["kura", "my-repo", "repo_1", "app.v2"] {
            assert!(
                validate_repo_id(good).is_ok(),
                "expected repo_id '{good}' to be accepted"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_for_prompt_empty_and_budget_and_multibyte_safe() {
        let (dir, store) = temp_store("prompt");

        // Empty store returns None
        assert_eq!(store.format_for_prompt(None, 8000).unwrap(), None);
        assert_eq!(store.format_for_prompt(Some("kura"), 8000).unwrap(), None);

        // Whitespace-only files return None
        store
            .write_scope_atomic(&KnowledgeScope::Global, "   \n\t\n")
            .unwrap();
        assert_eq!(store.format_for_prompt(Some("kura"), 8000).unwrap(), None);

        // Japanese multibyte content within budget
        let global_ja = "共通ルール: 日本語の知見を安全に扱うこと。".repeat(20);
        let repo_ja = "リポジトリ固有: kura-coreの設計規約を守る。".repeat(20);
        store
            .write_scope_atomic(&KnowledgeScope::Global, &global_ja)
            .unwrap();
        store
            .write_scope_atomic(&KnowledgeScope::Repo("kura".into()), &repo_ja)
            .unwrap();

        // Full fit
        let full = store
            .format_for_prompt(Some("kura"), 8000)
            .unwrap()
            .unwrap();
        assert!(full.contains("## Global Knowledge"));
        assert!(full.contains("## Repository Knowledge (kura)"));
        assert!(full.contains(&global_ja));
        assert!(full.contains(&repo_ja));

        // Constrained budget: both sections appear, strictly <= max_chars, valid UTF-8
        let budget = 200;
        let trimmed = store
            .format_for_prompt(Some("kura"), budget)
            .unwrap()
            .unwrap();
        assert!(trimmed.chars().count() <= budget);
        assert!(trimmed.contains("## Global Knowledge"));
        assert!(trimmed.contains("## Repository Knowledge (kura)"));
        assert!(trimmed.contains("… (truncated)"));

        // Very small budgets never panic on multibyte characters
        for tiny in [1, 2, 5, 10, 25, 50] {
            let out = store
                .format_for_prompt(Some("kura"), tiny)
                .unwrap()
                .unwrap();
            assert!(out.chars().count() <= tiny);
        }
        assert_eq!(store.format_for_prompt(Some("kura"), 0).unwrap(), None);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_consolidation_writes_atomically_and_clears_processed_inboxes() {
        let (dir, store) = temp_store("consolidate");
        let global = KnowledgeScope::Global;
        let repo_a = KnowledgeScope::Repo("repo-a".into());
        let repo_b = KnowledgeScope::Repo("repo-b".into());

        store
            .append_inbox_entry(&global, &InboxEntry::new("global raw"))
            .unwrap();
        store
            .append_inbox_entry(&repo_a, &InboxEntry::new("repo-a raw"))
            .unwrap();
        store
            .append_inbox_entry(&repo_b, &InboxEntry::new("repo-b untouched"))
            .unwrap();

        // Invalid repo_id in update fails before touching anything
        let mut bad_repos = BTreeMap::new();
        bad_repos.insert("../escape".into(), "evil".into());
        let bad_update = ConsolidationUpdate {
            global: Some("should not be written".into()),
            repos: bad_repos,
            processed_inboxes: vec![global.clone()],
        };
        assert!(store.apply_consolidation(&bad_update).is_err());
        assert_eq!(store.read_scope(&global).unwrap(), "");
        assert_eq!(store.count_inbox_entries(&global).unwrap(), 1);

        // Valid consolidation updates global + repo-a and clears only processed inboxes
        let mut repos = BTreeMap::new();
        repos.insert("repo-a".into(), "- Consolidated repo-a knowledge".into());
        let update = ConsolidationUpdate {
            global: Some("- Consolidated global knowledge".into()),
            repos,
            processed_inboxes: vec![global.clone(), repo_a.clone()],
        };
        let res = store.apply_consolidation(&update).unwrap();
        assert_eq!(res.updated_scopes, vec![global.clone(), repo_a.clone()]);
        assert_eq!(res.cleared_inboxes, vec![global.clone(), repo_a.clone()]);

        assert_eq!(
            store.read_scope(&global).unwrap(),
            "- Consolidated global knowledge\n"
        );
        assert_eq!(
            store.read_scope(&repo_a).unwrap(),
            "- Consolidated repo-a knowledge\n"
        );
        assert_eq!(store.count_inbox_entries(&global).unwrap(), 0);
        assert_eq!(store.count_inbox_entries(&repo_a).unwrap(), 0);
        // Untouched repo-b inbox remains intact
        assert_eq!(store.count_inbox_entries(&repo_b).unwrap(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn list_repo_ids_merges_repos_and_inbox_without_global() {
        let (dir, store) = temp_store("list-repos");
        store
            .write_scope_atomic(&KnowledgeScope::Global, "global")
            .unwrap();
        store
            .write_scope_atomic(&KnowledgeScope::Repo("beta".into()), "b")
            .unwrap();
        store
            .append_inbox_entry(&KnowledgeScope::Global, &InboxEntry::new("g inbox"))
            .unwrap();
        store
            .append_inbox_entry(&KnowledgeScope::Repo("alpha".into()), &InboxEntry::new("a"))
            .unwrap();
        store
            .append_inbox_entry(&KnowledgeScope::Repo("beta".into()), &InboxEntry::new("b2"))
            .unwrap();

        assert_eq!(
            store.list_repo_ids().unwrap(),
            vec!["alpha".to_string(), "beta".to_string()]
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
