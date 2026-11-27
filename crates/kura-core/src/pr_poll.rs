use crate::rui::{parse_github_owner_repo, parse_pr_number};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

pub const PR_FEEDBACK_APPROVE_OPTION: &str = "承認して Worker を再開する";
pub const PR_FEEDBACK_IGNORE_OPTION: &str = "無視して既読にする";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum GhPrState {
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GhPrFeedbackKind {
    ChangesRequested,
    ReviewComment,
    IssueComment,
    InlineComment,
}

impl GhPrFeedbackKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::ChangesRequested => "CHANGES_REQUESTED",
            Self::ReviewComment => "Review",
            Self::IssueComment => "Comment",
            Self::InlineComment => "Inline",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GhPrFeedbackItem {
    /// Stable unique identifier for deduplication (e.g. `review:<id>`, `comment:<id>`, `inline:<id>`).
    pub id: String,
    pub kind: GhPrFeedbackKind,
    pub author: String,
    pub body: String,
    pub path: Option<String>,
    pub line: Option<u64>,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhPrSnapshot {
    pub url: String,
    pub state: GhPrState,
    pub feedback: Vec<GhPrFeedbackItem>,
}

#[derive(Debug, Deserialize)]
struct GhAuthor {
    #[serde(default)]
    login: String,
}

#[derive(Debug, Deserialize)]
struct GhReviewRaw {
    #[serde(default)]
    id: Option<String>,
    #[serde(default, rename = "databaseId")]
    database_id: Option<u64>,
    #[serde(default)]
    author: Option<GhAuthor>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    state: String,
    #[serde(default, rename = "submittedAt")]
    submitted_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GhCommentRaw {
    #[serde(default)]
    id: Option<String>,
    #[serde(default, rename = "databaseId")]
    database_id: Option<u64>,
    #[serde(default)]
    author: Option<GhAuthor>,
    #[serde(default)]
    body: String,
    #[serde(default, rename = "createdAt")]
    created_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GhPrViewRaw {
    #[serde(default)]
    url: String,
    state: String,
    #[serde(default)]
    reviews: Vec<GhReviewRaw>,
    #[serde(default)]
    comments: Vec<GhCommentRaw>,
}

#[derive(Debug, Deserialize)]
struct GhInlineCommentRaw {
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    node_id: Option<String>,
    #[serde(default)]
    user: Option<GhAuthor>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    line: Option<u64>,
    #[serde(default)]
    original_line: Option<u64>,
    #[serde(default)]
    created_at: Option<String>,
}

fn non_empty_trimmed(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

fn author_login(author: Option<GhAuthor>) -> String {
    author
        .and_then(|a| non_empty_trimmed(Some(&a.login)))
        .unwrap_or_else(|| "unknown".into())
}

/// Parse the JSON output of `gh pr view <pr_url> --json state,reviews,comments,url`.
pub fn parse_gh_pr_view_json(json: &str) -> Result<GhPrSnapshot> {
    let raw: GhPrViewRaw =
        serde_json::from_str(json).context("Failed to parse `gh pr view` JSON")?;

    let state = match raw.state.trim().to_ascii_uppercase().as_str() {
        "OPEN" => GhPrState::Open,
        "MERGED" => GhPrState::Merged,
        "CLOSED" => GhPrState::Closed,
        other => bail!("Unknown GitHub PR state: {other}"),
    };

    let mut feedback = Vec::new();

    for review in raw.reviews {
        let state_upper = review.state.trim().to_ascii_uppercase();
        let body = review.body.trim().to_string();
        let kind = match state_upper.as_str() {
            "CHANGES_REQUESTED" => GhPrFeedbackKind::ChangesRequested,
            "COMMENTED" if !body.is_empty() => GhPrFeedbackKind::ReviewComment,
            _ => continue,
        };
        let author = author_login(review.author);
        let created_at = non_empty_trimmed(review.submitted_at.as_deref());
        let id = non_empty_trimmed(review.id.as_deref())
            .or_else(|| review.database_id.map(|n| n.to_string()))
            .map(|raw_id| format!("review:{raw_id}"))
            .unwrap_or_else(|| {
                format!(
                    "review:{}:{}:{}",
                    author,
                    created_at.as_deref().unwrap_or(""),
                    state_upper
                )
            });

        feedback.push(GhPrFeedbackItem {
            id,
            kind,
            author,
            body,
            path: None,
            line: None,
            created_at,
        });
    }

    for comment in raw.comments {
        let body = comment.body.trim().to_string();
        if body.is_empty() {
            continue;
        }
        let author = author_login(comment.author);
        let created_at = non_empty_trimmed(comment.created_at.as_deref());
        let id = non_empty_trimmed(comment.id.as_deref())
            .or_else(|| comment.database_id.map(|n| n.to_string()))
            .map(|raw_id| format!("comment:{raw_id}"))
            .unwrap_or_else(|| {
                format!("comment:{}:{}", author, created_at.as_deref().unwrap_or(""))
            });

        feedback.push(GhPrFeedbackItem {
            id,
            kind: GhPrFeedbackKind::IssueComment,
            author,
            body,
            path: None,
            line: None,
            created_at,
        });
    }

    Ok(GhPrSnapshot {
        url: raw.url.trim().to_string(),
        state,
        feedback,
    })
}

/// Parse the JSON output of `gh api repos/{owner}/{repo}/pulls/{number}/comments`.
pub fn parse_gh_inline_comments_json(json: &str) -> Result<Vec<GhPrFeedbackItem>> {
    let raw_items: Vec<GhInlineCommentRaw> =
        serde_json::from_str(json).context("Failed to parse GitHub PR inline comments JSON")?;

    let mut out = Vec::new();
    for item in raw_items {
        let body = item.body.trim().to_string();
        if body.is_empty() {
            continue;
        }
        let author = author_login(item.user);
        let path = non_empty_trimmed(item.path.as_deref());
        let line = item.line.or(item.original_line);
        let created_at = non_empty_trimmed(item.created_at.as_deref());
        let id = non_empty_trimmed(item.node_id.as_deref())
            .or_else(|| item.id.map(|n| n.to_string()))
            .map(|raw_id| format!("inline:{raw_id}"))
            .unwrap_or_else(|| {
                format!(
                    "inline:{}:{}:{}",
                    author,
                    created_at.as_deref().unwrap_or(""),
                    path.as_deref().unwrap_or("")
                )
            });

        out.push(GhPrFeedbackItem {
            id,
            kind: GhPrFeedbackKind::InlineComment,
            author,
            body,
            path,
            line,
            created_at,
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhOpenPr {
    pub head_ref_name: String,
    pub url: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhOpenPrRaw {
    #[serde(default)]
    head_ref_name: String,
    #[serde(default)]
    url: String,
}

/// Parse the JSON output of `gh pr list --state open --limit 100 --json headRefName,url`.
pub fn parse_gh_open_prs_json(json: &str) -> Result<Vec<GhOpenPr>> {
    let raw_items: Vec<GhOpenPrRaw> =
        serde_json::from_str(json).context("Failed to parse `gh pr list` JSON")?;
    Ok(raw_items
        .into_iter()
        .filter_map(|item| {
            let head_ref_name = item.head_ref_name.trim().to_string();
            let url = item.url.trim().to_string();
            if head_ref_name.is_empty() || url.is_empty() {
                None
            } else {
                Some(GhOpenPr { head_ref_name, url })
            }
        })
        .collect())
}

/// Fetch open GitHub PRs for the repository at `work_dir` via `gh pr list`.
pub fn list_open_github_prs(work_dir: &Path) -> Result<Vec<GhOpenPr>> {
    let out = Command::new("gh")
        .current_dir(work_dir)
        .args([
            "pr",
            "list",
            "--state",
            "open",
            "--limit",
            "100",
            "--json",
            "headRefName,url",
        ])
        .output()
        .context("Failed to execute `gh pr list`")?;
    if !out.status.success() {
        bail!(
            "gh pr list failed in {}: {}",
            work_dir.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    parse_gh_open_prs_json(&String::from_utf8_lossy(&out.stdout))
}

fn normalize_branch_ref(branch: &str) -> &str {
    let trimmed = branch.trim();
    trimmed.strip_prefix("refs/heads/").unwrap_or(trimmed)
}

fn branch_contains_issue_key(branch: &str, issue_key: &str) -> bool {
    let needle = issue_key.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return false;
    }
    let haystack = branch.to_ascii_lowercase();
    let bytes = haystack.as_bytes();
    let mut start = 0;
    while let Some(offset) = haystack[start..].find(&needle) {
        let idx = start + offset;
        let end = idx + needle.len();
        let before_ok = idx == 0 || !bytes[idx - 1].is_ascii_alphanumeric();
        let after_ok = end == bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        start = idx + 1;
    }
    false
}

/// Find an open GitHub PR matching an issue by exact branch name first, then by `kura/<key>`
/// worktree branch convention, and finally by issue-key token match on the PR head branch.
pub fn find_matching_open_pr<'a>(
    open_prs: &'a [GhOpenPr],
    branch_name: Option<&str>,
    issue_key: &str,
) -> Option<&'a GhOpenPr> {
    if let Some(branch) = branch_name
        .map(normalize_branch_ref)
        .filter(|b| !b.is_empty())
        && let Some(found) = open_prs
            .iter()
            .find(|pr| normalize_branch_ref(&pr.head_ref_name) == branch)
    {
        return Some(found);
    }

    let trimmed_key = issue_key.trim();
    if trimmed_key.is_empty() {
        return None;
    }

    let kura_branch = format!("kura/{}", trimmed_key.to_ascii_lowercase());
    if let Some(found) = open_prs
        .iter()
        .find(|pr| normalize_branch_ref(&pr.head_ref_name).eq_ignore_ascii_case(&kura_branch))
    {
        return Some(found);
    }

    open_prs
        .iter()
        .find(|pr| branch_contains_issue_key(normalize_branch_ref(&pr.head_ref_name), trimmed_key))
}

/// Fetch the latest GitHub PR state, reviews, conversation comments, and (when open)
/// inline review comments via `gh`.
pub fn poll_github_pr(work_dir: &Path, pr_url: &str) -> Result<GhPrSnapshot> {
    let out = Command::new("gh")
        .current_dir(work_dir)
        .args(["pr", "view", pr_url, "--json", "state,reviews,comments,url"])
        .output()
        .context("Failed to execute `gh pr view`")?;
    if !out.status.success() {
        bail!(
            "gh pr view failed for {pr_url}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }

    let mut snapshot = parse_gh_pr_view_json(&String::from_utf8_lossy(&out.stdout))?;
    if snapshot.url.is_empty() {
        snapshot.url = pr_url.to_string();
    }

    if snapshot.state == GhPrState::Open
        && let Some((owner, repo)) = parse_github_owner_repo(pr_url)
        && let Ok(pr_number) = parse_pr_number(pr_url)
    {
        let endpoint = format!("repos/{owner}/{repo}/pulls/{pr_number}/comments");
        if let Ok(inline_out) = Command::new("gh")
            .current_dir(work_dir)
            .args(["api", "--paginate", &endpoint])
            .output()
            && inline_out.status.success()
            && let Ok(inline_items) =
                parse_gh_inline_comments_json(&String::from_utf8_lossy(&inline_out.stdout))
        {
            let mut seen: HashSet<String> =
                snapshot.feedback.iter().map(|f| f.id.clone()).collect();
            for item in inline_items {
                if seen.insert(item.id.clone()) {
                    snapshot.feedback.push(item);
                }
            }
        }
    }

    Ok(snapshot)
}

/// Returns true if an operator's answer to a PR feedback confirmation attention means
/// rejecting/ignoring the feedback (marking it as read without resuming the worker).
pub fn is_pr_feedback_ignore_answer(answer: &str) -> bool {
    let trimmed = answer.trim();
    if trimmed == PR_FEEDBACK_IGNORE_OPTION {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "ignore" | "reject" | "dismiss" | "skip" | "no" | "cancel"
    ) || trimmed.contains("無視")
        || trimmed.contains("却下")
        || trimmed.contains("既読")
}

/// Format newly detected GitHub PR feedback items for display in a confirmation `AttentionRequest`.
pub fn format_pr_feedback_attention_context(pr_url: &str, items: &[GhPrFeedbackItem]) -> String {
    let mut lines = Vec::new();
    lines.push(format!("PR: {pr_url}"));
    lines.push(String::new());
    for item in items {
        let loc = match (&item.path, item.line) {
            (Some(p), Some(l)) => format!(" ({p}:{l})"),
            (Some(p), None) => format!(" ({p})"),
            _ => String::new(),
        };
        if item.body.is_empty() {
            lines.push(format!(
                "- [{}] @{}{}: (コメント本文なし)",
                item.kind.label(),
                item.author,
                loc
            ));
        } else {
            lines.push(format!(
                "- [{}] @{}{}: {}",
                item.kind.label(),
                item.author,
                loc,
                item.body
            ));
        }
    }
    lines.join("\n")
}

/// Format newly detected GitHub PR feedback items as actionable instructions for `request_changes`.
pub fn format_pr_feedback_for_worker(
    issue_key: &str,
    pr_url: &str,
    items: &[GhPrFeedbackItem],
) -> String {
    let mut out = format!(
        "GitHub PR review feedback for {issue_key} ({pr_url}). Please address the following review items, verify tests, commit, and push updates to the PR branch:\n"
    );
    for (idx, item) in items.iter().enumerate() {
        let loc = match (&item.path, item.line) {
            (Some(p), Some(l)) => format!(" ({p}:{l})"),
            (Some(p), None) => format!(" ({p})"),
            _ => String::new(),
        };
        let body = if item.body.is_empty() {
            "Changes requested on the PR (see review/diff)."
        } else {
            item.body.as_str()
        };
        out.push_str(&format!(
            "\n{}. [{}] @{}{}:\n{}\n",
            idx + 1,
            item.kind.label(),
            item.author,
            loc,
            body
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_open_pr_with_changes_requested_reviews_and_comments() {
        let raw = json!({
            "url": "https://github.com/Sixeight/kura/pull/42",
            "state": "OPEN",
            "reviews": [
                {
                    "id": "PRR_1",
                    "author": { "login": "sixeight" },
                    "body": "Please handle empty input",
                    "state": "CHANGES_REQUESTED",
                    "submittedAt": "2026-11-23T10:00:00Z"
                },
                {
                    "id": "PRR_2",
                    "author": { "login": "reviewer" },
                    "body": "",
                    "state": "CHANGES_REQUESTED",
                    "submittedAt": "2026-11-23T10:01:00Z"
                },
                {
                    "id": "PRR_3",
                    "author": { "login": "reviewer" },
                    "body": "   ",
                    "state": "COMMENTED",
                    "submittedAt": "2026-11-23T10:02:00Z"
                },
                {
                    "databaseId": 999,
                    "author": { "login": "alice" },
                    "body": "Nit: rename variable",
                    "state": "COMMENTED",
                    "submittedAt": "2026-11-23T10:03:00Z"
                },
                {
                    "id": "PRR_4",
                    "author": { "login": "bob" },
                    "body": "LGTM",
                    "state": "APPROVED",
                    "submittedAt": "2026-11-23T10:04:00Z"
                }
            ],
            "comments": [
                {
                    "id": "IC_1",
                    "author": { "login": "sixeight" },
                    "body": "Can we add a regression test?",
                    "createdAt": "2026-11-23T10:05:00Z"
                },
                {
                    "id": "IC_2",
                    "author": { "login": "bot" },
                    "body": "   ",
                    "createdAt": "2026-11-23T10:06:00Z"
                }
            ]
        })
        .to_string();

        let snap = parse_gh_pr_view_json(&raw).unwrap();
        assert_eq!(snap.url, "https://github.com/Sixeight/kura/pull/42");
        assert_eq!(snap.state, GhPrState::Open);
        assert_eq!(snap.feedback.len(), 4);

        assert_eq!(snap.feedback[0].id, "review:PRR_1");
        assert_eq!(snap.feedback[0].kind, GhPrFeedbackKind::ChangesRequested);
        assert_eq!(snap.feedback[0].author, "sixeight");
        assert_eq!(snap.feedback[0].body, "Please handle empty input");

        assert_eq!(snap.feedback[1].id, "review:PRR_2");
        assert_eq!(snap.feedback[1].kind, GhPrFeedbackKind::ChangesRequested);
        assert_eq!(snap.feedback[1].body, "");

        assert_eq!(snap.feedback[2].id, "review:999");
        assert_eq!(snap.feedback[2].kind, GhPrFeedbackKind::ReviewComment);
        assert_eq!(snap.feedback[2].author, "alice");

        assert_eq!(snap.feedback[3].id, "comment:IC_1");
        assert_eq!(snap.feedback[3].kind, GhPrFeedbackKind::IssueComment);
        assert_eq!(snap.feedback[3].body, "Can we add a regression test?");
    }

    #[test]
    fn parses_merged_and_closed_pr_states() {
        let merged = json!({
            "url": "https://github.com/Sixeight/kura/pull/43",
            "state": "MERGED",
            "reviews": [],
            "comments": []
        })
        .to_string();
        assert_eq!(
            parse_gh_pr_view_json(&merged).unwrap().state,
            GhPrState::Merged
        );

        let closed = json!({
            "url": "https://github.com/Sixeight/kura/pull/44",
            "state": "CLOSED",
            "reviews": [],
            "comments": []
        })
        .to_string();
        assert_eq!(
            parse_gh_pr_view_json(&closed).unwrap().state,
            GhPrState::Closed
        );

        let invalid = json!({
            "url": "https://github.com/Sixeight/kura/pull/45",
            "state": "UNKNOWN"
        })
        .to_string();
        assert!(parse_gh_pr_view_json(&invalid).is_err());
    }

    #[test]
    fn parses_inline_review_comments_json() {
        let raw = json!([
            {
                "id": 1001,
                "node_id": "PRRC_abc",
                "user": { "login": "sixeight" },
                "body": "Avoid unwrap() in production code",
                "path": "crates/kura-core/src/pr_poll.rs",
                "line": 42,
                "created_at": "2026-11-23T10:10:00Z"
            },
            {
                "id": 1002,
                "user": { "login": "alice" },
                "body": "Use original_line fallback",
                "path": "src/lib.rs",
                "line": null,
                "original_line": 17,
                "created_at": "2026-11-23T10:11:00Z"
            },
            {
                "id": 1003,
                "user": { "login": "bob" },
                "body": "   ",
                "path": "src/lib.rs",
                "line": 5
            }
        ])
        .to_string();

        let items = parse_gh_inline_comments_json(&raw).unwrap();
        assert_eq!(items.len(), 2);

        assert_eq!(items[0].id, "inline:PRRC_abc");
        assert_eq!(items[0].kind, GhPrFeedbackKind::InlineComment);
        assert_eq!(items[0].author, "sixeight");
        assert_eq!(
            items[0].path.as_deref(),
            Some("crates/kura-core/src/pr_poll.rs")
        );
        assert_eq!(items[0].line, Some(42));

        assert_eq!(items[1].id, "inline:1002");
        assert_eq!(items[1].line, Some(17));
    }

    #[test]
    fn detects_ignore_answers_and_formats_feedback() {
        assert!(is_pr_feedback_ignore_answer(PR_FEEDBACK_IGNORE_OPTION));
        assert!(is_pr_feedback_ignore_answer("ignore"));
        assert!(is_pr_feedback_ignore_answer("無視する"));
        assert!(!is_pr_feedback_ignore_answer(PR_FEEDBACK_APPROVE_OPTION));
        assert!(!is_pr_feedback_ignore_answer("Fix this too"));

        let items = vec![GhPrFeedbackItem {
            id: "inline:1".into(),
            kind: GhPrFeedbackKind::InlineComment,
            author: "sixeight".into(),
            body: "Add null check".into(),
            path: Some("src/main.rs".into()),
            line: Some(12),
            created_at: None,
        }];
        let ctx = format_pr_feedback_attention_context(
            "https://github.com/Sixeight/kura/pull/42",
            &items,
        );
        assert!(ctx.contains("src/main.rs:12"));
        assert!(ctx.contains("Add null check"));

        let prompt = format_pr_feedback_for_worker(
            "SIX-63",
            "https://github.com/Sixeight/kura/pull/42",
            &items,
        );
        assert!(prompt.contains("SIX-63"));
        assert!(prompt.contains("src/main.rs:12"));
        assert!(prompt.contains("Add null check"));
    }

    #[test]
    fn parses_and_matches_open_prs_by_branch_or_issue_key() {
        let raw = json!([
            {
                "headRefName": "sixeight/six-12-something",
                "url": "https://github.com/Sixeight/kura/pull/12"
            },
            {
                "headRefName": "kura/six-120",
                "url": "https://github.com/Sixeight/kura/pull/120"
            },
            {
                "headRefName": "feat/custom-branch",
                "url": "https://github.com/Sixeight/kura/pull/200"
            }
        ])
        .to_string();

        let prs = parse_gh_open_prs_json(&raw).unwrap();
        assert_eq!(prs.len(), 3);

        // Exact branch name match takes precedence
        assert_eq!(
            find_matching_open_pr(&prs, Some("feat/custom-branch"), "SIX-12")
                .map(|p| p.url.as_str()),
            Some("https://github.com/Sixeight/kura/pull/200")
        );
        // kura/<key> match works when branch_name is missing or different
        assert_eq!(
            find_matching_open_pr(&prs, Some("sixeight/other"), "SIX-120").map(|p| p.url.as_str()),
            Some("https://github.com/Sixeight/kura/pull/120")
        );
        // Issue key token matching does not falsely match SIX-12 against SIX-120
        assert_eq!(
            find_matching_open_pr(&prs, None, "SIX-12").map(|p| p.url.as_str()),
            Some("https://github.com/Sixeight/kura/pull/12")
        );
        assert_eq!(find_matching_open_pr(&prs, None, "SIX-1"), None);
    }
}
