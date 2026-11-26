use crate::config::{LocalMergeStrategy, ReviewMode};
use crate::model::{DiffFileStat, Issue, IssueDiff, ReviewSummary};
use anyhow::{Context, Result, bail};
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;

pub const DEFAULT_MAX_DIFF_BYTES: usize = 64 * 1024;
pub const PR_DRAFT_MAX_DIFF_BYTES: usize = 24 * 1024;
const PR_TEMPLATE_MAX_BYTES: usize = 4 * 1024;
const REPO_GUIDELINE_MAX_BYTES: usize = 3 * 1024;
const RECENT_PR_LIMIT: &str = "3";
const RECENT_PR_BODY_MAX_BYTES: usize = 1536;

/// Context gathered from the repository and worktree for the Parent Agent to draft a PR
/// following the repository's own conventions (template, guidelines, commit style, and diff).
#[derive(Debug, Clone, Default)]
pub struct PrDraftContext {
    pub base_branch: String,
    pub commits_ahead: usize,
    pub pr_template: Option<(String, String)>,
    pub repo_guidelines: Vec<(String, String)>,
    pub recent_base_commits: Vec<String>,
    /// `(title, body)` of recently merged PRs, the strongest signal of the repository's PR language and format.
    pub recent_prs: Vec<(String, String)>,
    pub branch_commits: String,
    pub diff_stat: String,
    pub unified_diff: String,
    pub diff_truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveReviewMode {
    GithubPr,
    Local,
}

impl EffectiveReviewMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::GithubPr => "github_pr",
            Self::Local => "local",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ReviewDiagnosis {
    pub configured: ReviewMode,
    pub effective: EffectiveReviewMode,
    pub github_remote: Option<String>,
    pub gh_authenticated: bool,
}

/// Returns true if `url` points to a GitHub repository.
pub fn is_github_url(url: &str) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("https://github.com/")
        || lower.starts_with("http://github.com/")
        || lower.starts_with("git@github.com:")
        || lower.starts_with("ssh://git@github.com/")
        || lower.starts_with("git://github.com/")
}

/// Detect whether `repo_path` has a remote pointing to GitHub (prefers `origin`).
pub fn detect_github_remote(repo_path: &Path) -> Option<String> {
    if let Some(url) = git_remote_url(repo_path, "origin")
        && is_github_url(&url)
    {
        return Some(url);
    }

    let out = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["remote"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    for name in String::from_utf8_lossy(&out.stdout).lines() {
        let name = name.trim();
        if name.is_empty() || name == "origin" {
            continue;
        }
        if let Some(url) = git_remote_url(repo_path, name)
            && is_github_url(&url)
        {
            return Some(url);
        }
    }
    None
}

fn git_remote_url(repo_path: &Path, remote: &str) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["remote", "get-url", remote])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if url.is_empty() { None } else { Some(url) }
}

/// Check whether GitHub CLI (`gh`) is installed and authenticated.
pub fn is_gh_authenticated() -> bool {
    Command::new("gh")
        .args(["auth", "status"])
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Check whether a binary exists in `PATH`.
pub fn binary_in_path(name: &str) -> bool {
    if name.contains('/') {
        return Path::new(name).is_file();
    }
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| dir.join(name).is_file())
}

/// Determine the effective review mode for `repo_path`.
pub fn resolve_effective_review_mode(
    repo_path: &Path,
    configured: ReviewMode,
) -> EffectiveReviewMode {
    match configured {
        ReviewMode::Local => EffectiveReviewMode::Local,
        ReviewMode::GithubPr => EffectiveReviewMode::GithubPr,
        ReviewMode::Auto => {
            if detect_github_remote(repo_path).is_some() && is_gh_authenticated() {
                EffectiveReviewMode::GithubPr
            } else {
                EffectiveReviewMode::Local
            }
        }
    }
}

pub fn diagnose_repo_review(repo_path: &Path, configured: ReviewMode) -> ReviewDiagnosis {
    let github_remote = detect_github_remote(repo_path);
    let gh_authenticated = is_gh_authenticated();
    let effective = match configured {
        ReviewMode::Local => EffectiveReviewMode::Local,
        ReviewMode::GithubPr => EffectiveReviewMode::GithubPr,
        ReviewMode::Auto => {
            if github_remote.is_some() && gh_authenticated {
                EffectiveReviewMode::GithubPr
            } else {
                EffectiveReviewMode::Local
            }
        }
    };
    ReviewDiagnosis {
        configured,
        effective,
        github_remote,
        gh_authenticated,
    }
}

/// Check whether `dir` has uncommitted (staged, unstaged, or untracked) changes.
pub fn has_uncommitted_changes(dir: &Path) -> Result<bool> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["status", "--porcelain"])
        .output()
        .with_context(|| format!("Failed to run git status in {}", dir.display()))?;
    if !out.status.success() {
        bail!(
            "git status failed in {}: {}",
            dir.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(!String::from_utf8_lossy(&out.stdout).trim().is_empty())
}

/// If the worktree has uncommitted changes after a worker exits, stage and commit them
/// so the branch has a clean commit ready for diffing, PR creation, or local merge.
/// Returns `Ok(true)` if an automatic commit was created, `Ok(false)` if already clean.
pub fn ensure_worktree_committed(
    worktree_path: &Path,
    issue_key: &str,
    issue_title: &str,
) -> Result<bool> {
    if !has_uncommitted_changes(worktree_path)? {
        return Ok(false);
    }

    let add = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["add", "-A"])
        .output()
        .with_context(|| format!("Failed to stage changes in {}", worktree_path.display()))?;
    if !add.status.success() {
        bail!(
            "git add -A failed: {}",
            String::from_utf8_lossy(&add.stderr).trim()
        );
    }

    let msg = format!("{issue_key}: {issue_title}");
    let commit = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["commit", "-m", &msg])
        .output()
        .with_context(|| format!("Failed to commit changes in {}", worktree_path.display()))?;
    if !commit.status.success() {
        bail!(
            "git commit failed: {}",
            String::from_utf8_lossy(&commit.stderr).trim()
        );
    }
    Ok(true)
}

pub fn resolve_base_ref(worktree_path: &Path, default_branch: &str) -> String {
    let local_branch = default_branch
        .strip_prefix("origin/")
        .unwrap_or(default_branch);
    let origin_ref = format!("origin/{local_branch}");
    if crate::worktree::git_commit_exists(worktree_path, &origin_ref) {
        return origin_ref;
    }
    if crate::worktree::git_commit_exists(worktree_path, local_branch) {
        return local_branch.to_string();
    }
    "HEAD".to_string()
}

/// Collect compact review metadata for a worktree compared against `default_branch`.
pub fn collect_review_summary(worktree_path: &Path, default_branch: &str) -> Result<ReviewSummary> {
    if !worktree_path.exists() {
        bail!("Worktree does not exist: {}", worktree_path.display());
    }

    let base_ref = resolve_base_ref(worktree_path, default_branch);
    let dirty = has_uncommitted_changes(worktree_path).unwrap_or(false);

    let (commits_ahead, commit_subjects) = collect_commits(worktree_path, &base_ref);
    let files = collect_file_stats(worktree_path, &base_ref, dirty);
    let insertions = files.iter().map(|f| f.insertions).sum();
    let deletions = files.iter().map(|f| f.deletions).sum();
    let conflict_files = detect_merge_conflicts_against_base(worktree_path, default_branch, "HEAD");

    Ok(ReviewSummary {
        base_branch: base_ref,
        commits_ahead,
        files_changed: files.len(),
        insertions,
        deletions,
        has_uncommitted_changes: dirty,
        commit_subjects,
        conflict_files,
    })
}

/// Collect detailed diff data (commits, per-file stats, unified diff) on demand for the Diff tab.
pub fn collect_issue_diff(
    issue: &Issue,
    worktree_path: &Path,
    repo_path: &Path,
    default_branch: &str,
    configured_mode: ReviewMode,
    max_diff_bytes: usize,
) -> Result<IssueDiff> {
    if !worktree_path.exists() {
        bail!("Worktree does not exist: {}", worktree_path.display());
    }

    let base_ref = resolve_base_ref(worktree_path, default_branch);
    let dirty = has_uncommitted_changes(worktree_path).unwrap_or(false);
    let (_, commits) = collect_commits(worktree_path, &base_ref);
    let files = collect_file_stats(worktree_path, &base_ref, dirty);
    let total_insertions = files.iter().map(|f| f.insertions).sum();
    let total_deletions = files.iter().map(|f| f.deletions).sum();

    let diff_arg = if dirty {
        base_ref.clone()
    } else {
        format!("{base_ref}...HEAD")
    };
    let diff_out = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["diff", &diff_arg])
        .output()
        .with_context(|| format!("Failed to run git diff in {}", worktree_path.display()))?;

    let mut raw_diff = String::from_utf8_lossy(&diff_out.stdout).to_string();

    // Note untracked files if any exist
    if dirty {
        let untracked = Command::new("git")
            .arg("-C")
            .arg(worktree_path)
            .args(["ls-files", "--others", "--exclude-standard"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
            .unwrap_or_default();
        let untracked_lines: Vec<&str> = untracked
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if !untracked_lines.is_empty() {
            if !raw_diff.is_empty() && !raw_diff.ends_with('\n') {
                raw_diff.push('\n');
            }
            raw_diff.push_str("# Untracked files (not yet committed):\n");
            for f in untracked_lines {
                raw_diff.push_str(&format!("#   ? {f}\n"));
            }
        }
    }

    let (unified_diff, truncated) = truncate_utf8(&raw_diff, max_diff_bytes);
    let github_pr_available = match configured_mode {
        ReviewMode::Local => false,
        ReviewMode::GithubPr => true,
        ReviewMode::Auto => detect_github_remote(repo_path).is_some(),
    };
    let conflict_files = detect_merge_conflicts_against_base(worktree_path, default_branch, "HEAD");

    Ok(IssueDiff {
        issue_id: issue.id.clone(),
        base_branch: base_ref,
        branch_name: issue.branch_name.clone(),
        worktree_path: Some(worktree_path.to_string_lossy().to_string()),
        commits,
        files,
        total_insertions,
        total_deletions,
        has_uncommitted_changes: dirty,
        unified_diff,
        truncated,
        pr_url: issue.pr_url.clone(),
        github_pr_available,
        conflict_files,
    })
}

fn collect_commits(worktree_path: &Path, base_ref: &str) -> (usize, Vec<String>) {
    let range = format!("{base_ref}..HEAD");
    let count = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["rev-list", "--count", &range])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<usize>()
                .ok()
        })
        .unwrap_or(0);

    let subjects = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["log", "--format=%h %s", "-n", "20", &range])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();

    (count, subjects)
}

fn collect_file_stats(worktree_path: &Path, base_ref: &str, dirty: bool) -> Vec<DiffFileStat> {
    let range = if dirty {
        base_ref.to_string()
    } else {
        format!("{base_ref}...HEAD")
    };

    let mut status_map: HashMap<String, String> = HashMap::new();
    if let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["diff", "--name-status", &range])
        .output()
        && out.status.success()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 2 {
                let st = parts[0].chars().next().unwrap_or('M').to_string();
                let path = parts.last().unwrap().to_string();
                status_map.insert(path, st);
            }
        }
    }

    let mut files = Vec::new();
    if let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["diff", "--numstat", &range])
        .output()
        && out.status.success()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() >= 3 {
                let ins = parts[0].parse::<usize>().unwrap_or(0);
                let del = parts[1].parse::<usize>().unwrap_or(0);
                let path = parts[2].to_string();
                let status = status_map.get(&path).cloned().unwrap_or_else(|| "M".into());
                files.push(DiffFileStat {
                    status,
                    path,
                    insertions: ins,
                    deletions: del,
                });
            }
        }
    }

    files
}

fn truncate_utf8(s: &str, max_bytes: usize) -> (String, bool) {
    if s.len() <= max_bytes {
        return (s.to_string(), false);
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    (s[..end].to_string(), true)
}

/// Collect repository conventions (PR template, CLAUDE.md/CONTRIBUTING.md, recent commits)
/// along with the worktree's branch commits and diff so the Parent Agent can author a PR
/// that accurately reflects the changes and matches the repository's style.
pub fn collect_pr_draft_context(
    worktree_path: &Path,
    default_branch: &str,
) -> Result<PrDraftContext> {
    if !worktree_path.exists() {
        bail!("Worktree does not exist: {}", worktree_path.display());
    }

    let base_ref = resolve_base_ref(worktree_path, default_branch);
    let range = format!("{base_ref}..HEAD");
    let diff_range = format!("{base_ref}...HEAD");

    let commits_ahead = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["rev-list", "--count", &range])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<usize>()
                .ok()
        })
        .unwrap_or(0);

    let recent_base_commits = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["log", &base_ref, "-n", "15", "--format=%s"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();

    let branch_commits = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["log", &range, "--format=%h %s%n%b---"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    let diff_stat = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["diff", "--stat", &diff_range])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    let raw_diff = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["diff", &diff_range])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let (unified_diff, diff_truncated) = truncate_utf8(&raw_diff, PR_DRAFT_MAX_DIFF_BYTES);

    let pr_template = read_pr_template(worktree_path);
    let repo_guidelines = read_repo_guidelines(worktree_path);
    let recent_prs = read_recent_merged_prs(worktree_path);

    Ok(PrDraftContext {
        base_branch: base_ref,
        commits_ahead,
        pr_template,
        repo_guidelines,
        recent_base_commits,
        recent_prs,
        branch_commits,
        diff_stat,
        unified_diff,
        diff_truncated,
    })
}

fn read_pr_template(root: &Path) -> Option<(String, String)> {
    let candidates = [
        ".github/pull_request_template.md",
        ".github/PULL_REQUEST_TEMPLATE.md",
        "docs/pull_request_template.md",
        "docs/PULL_REQUEST_TEMPLATE.md",
        "pull_request_template.md",
        "PULL_REQUEST_TEMPLATE.md",
    ];
    for rel in candidates {
        let p = root.join(rel);
        if let Ok(content) = std::fs::read_to_string(&p) {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                let (text, _) = truncate_utf8(trimmed, PR_TEMPLATE_MAX_BYTES);
                return Some((rel.to_string(), text));
            }
        }
    }

    let tpl_dir = root.join(".github/PULL_REQUEST_TEMPLATE");
    if let Ok(entries) = std::fs::read_dir(&tpl_dir) {
        let mut md_files: Vec<_> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            })
            .collect();
        md_files.sort();
        for path in md_files {
            if let Ok(content) = std::fs::read_to_string(&path) {
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    let rel = path
                        .strip_prefix(root)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .to_string();
                    let (text, _) = truncate_utf8(trimmed, PR_TEMPLATE_MAX_BYTES);
                    return Some((rel, text));
                }
            }
        }
    }
    None
}

fn read_repo_guidelines(root: &Path) -> Vec<(String, String)> {
    let candidates = [
        "CLAUDE.md",
        "AGENTS.md",
        "CONTRIBUTING.md",
        ".github/CONTRIBUTING.md",
    ];
    let mut out = Vec::new();
    for rel in candidates {
        let p = root.join(rel);
        if let Ok(content) = std::fs::read_to_string(&p) {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                let (text, truncated) = truncate_utf8(trimmed, REPO_GUIDELINE_MAX_BYTES);
                let final_text = if truncated {
                    format!("{text}\n...(truncated)")
                } else {
                    text
                };
                out.push((rel.to_string(), final_text));
            }
        }
    }
    out
}

fn read_recent_merged_prs(root: &Path) -> Vec<(String, String)> {
    Command::new("gh")
        .current_dir(root)
        .args([
            "pr",
            "list",
            "--state",
            "merged",
            "--limit",
            RECENT_PR_LIMIT,
            "--json",
            "title,body",
        ])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_recent_prs(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or_default()
}

fn parse_recent_prs(json: &str) -> Vec<(String, String)> {
    #[derive(serde::Deserialize)]
    struct GhPr {
        title: String,
        #[serde(default)]
        body: String,
    }
    serde_json::from_str::<Vec<GhPr>>(json)
        .unwrap_or_default()
        .into_iter()
        .map(|pr| {
            let (body, truncated) = truncate_utf8(pr.body.trim(), RECENT_PR_BODY_MAX_BYTES);
            let body = if truncated {
                format!("{body}\n...(truncated)")
            } else {
                body
            };
            (pr.title.trim().to_string(), body)
        })
        .collect()
}

/// Ensure the Linear issue URL is present in the PR body for traceability.
pub fn ensure_linear_url_in_body(body: &str, linear_url: &str) -> String {
    let trimmed_body = body.trim();
    let trimmed_url = linear_url.trim();
    if trimmed_url.is_empty() || trimmed_body.contains(trimmed_url) {
        return trimmed_body.to_string();
    }
    if trimmed_body.is_empty() {
        format!("Linear: {trimmed_url}")
    } else {
        format!("{trimmed_body}\n\nLinear: {trimmed_url}")
    }
}

/// Push `branch_name` to `origin` and open (or return an existing) GitHub PR with the given title & body.
pub fn create_github_pr_with_content(
    worktree_path: &Path,
    default_branch: &str,
    branch_name: &str,
    title: &str,
    body: &str,
    draft: bool,
) -> Result<String> {
    let summary = collect_review_summary(worktree_path, default_branch)?;
    if summary.commits_ahead == 0 {
        bail!(
            "No commits ahead of '{}' on branch '{}'; nothing to open a PR for",
            summary.base_branch,
            branch_name
        );
    }

    push_branch(worktree_path, branch_name)?;

    // Idempotent: if a PR already exists for this branch, return its URL
    if let Ok(existing) = Command::new("gh")
        .current_dir(worktree_path)
        .args(["pr", "view", branch_name, "--json", "url", "--jq", ".url"])
        .output()
        && existing.status.success()
    {
        let url = String::from_utf8_lossy(&existing.stdout).trim().to_string();
        if !url.is_empty() {
            return Ok(url);
        }
    }

    let mut cmd = Command::new("gh");
    cmd.current_dir(worktree_path).args([
        "pr",
        "create",
        "--base",
        default_branch,
        "--head",
        branch_name,
        "--title",
        title.trim(),
        "--body",
        body.trim(),
    ]);
    if draft {
        cmd.arg("--draft");
    }

    let out = cmd
        .output()
        .context("Failed to execute `gh pr create` (is GitHub CLI installed?)")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("gh pr create failed: {}", stderr.trim());
    }

    let url = String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find(|l| l.trim().starts_with("http"))
        .map(|l| l.trim().to_string())
        .unwrap_or_else(|| String::from_utf8_lossy(&out.stdout).trim().to_string());

    if url.is_empty() {
        bail!("gh pr create succeeded but returned no PR URL");
    }
    Ok(url)
}

/// Push `branch_name` to `origin` and open (or return an existing) GitHub PR for `issue`
/// using fallback title/body derived directly from the Linear issue.
pub fn create_github_pr(
    worktree_path: &Path,
    default_branch: &str,
    branch_name: &str,
    issue: &Issue,
    draft: bool,
) -> Result<String> {
    ensure_worktree_committed(worktree_path, &issue.key, &issue.title)?;
    let title = format!("{}: {}", issue.key, issue.title);
    let body = ensure_linear_url_in_body(&issue.description, &issue.linear_url);
    create_github_pr_with_content(
        worktree_path,
        default_branch,
        branch_name,
        &title,
        &body,
        draft,
    )
}

/// Push the worktree branch to `origin`.
pub fn push_branch(worktree_path: &Path, branch_name: &str) -> Result<()> {
    let out = Command::new("git")
        .arg("-C")
        .arg(worktree_path)
        .args(["push", "-u", "origin", branch_name])
        .output()
        .with_context(|| format!("Failed to run git push in {}", worktree_path.display()))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("git push failed: {}", stderr.trim());
    }
    Ok(())
}

/// Merge a GitHub PR via `gh pr merge` (or succeed immediately if already merged).
pub fn merge_github_pr(
    worktree_path: &Path,
    pr_url: &str,
    strategy: LocalMergeStrategy,
) -> Result<()> {
    // Check current PR state first so if the user already merged via GitHub/rui we just finish cleanly.
    if let Ok(view) = Command::new("gh")
        .current_dir(worktree_path)
        .args(["pr", "view", pr_url, "--json", "state,isDraft"])
        .output()
        && view.status.success()
        && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&view.stdout)
    {
        if val.get("state").and_then(|v| v.as_str()) == Some("MERGED") {
            return Ok(());
        }
        if val.get("isDraft").and_then(|v| v.as_bool()) == Some(true) {
            let ready = Command::new("gh")
                .current_dir(worktree_path)
                .args(["pr", "ready", pr_url])
                .output()
                .context("Failed to execute `gh pr ready`")?;
            if !ready.status.success() {
                bail!(
                    "gh pr ready failed: {}",
                    String::from_utf8_lossy(&ready.stderr).trim()
                );
            }
        }
    }

    let strategy_flag = match strategy {
        LocalMergeStrategy::Merge => "--merge",
        LocalMergeStrategy::Squash => "--squash",
        LocalMergeStrategy::FfOnly => "--rebase",
    };

    let out = Command::new("gh")
        .current_dir(worktree_path)
        .args(["pr", "merge", pr_url, strategy_flag, "--delete-branch"])
        .output()
        .context("Failed to execute `gh pr merge`")?;
    if !out.status.success() {
        bail!(
            "gh pr merge failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Merge `branch_name` into `default_branch` inside the main local repository (`repo_path`).
pub fn merge_local_branch(
    repo_path: &Path,
    default_branch: &str,
    branch_name: &str,
    strategy: LocalMergeStrategy,
    commit_msg: &str,
) -> Result<()> {
    if !repo_path.exists() {
        bail!("Repository path does not exist: {}", repo_path.display());
    }

    if has_uncommitted_changes(repo_path)? {
        bail!(
            "Main repository '{}' has uncommitted changes. Commit or stash them before approving.",
            repo_path.display()
        );
    }

    let current_branch = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .with_context(|| format!("Failed to determine HEAD branch in {}", repo_path.display()))?;
    let current = String::from_utf8_lossy(&current_branch.stdout)
        .trim()
        .to_string();

    if current != default_branch {
        // When main checkout is on another branch, allow safe fast-forward ref update if possible.
        let is_ancestor = Command::new("git")
            .arg("-C")
            .arg(repo_path)
            .args(["merge-base", "--is-ancestor", default_branch, branch_name])
            .status()
            .is_ok_and(|s| s.success());
        if is_ancestor {
            let refspec = format!("{branch_name}:{default_branch}");
            let ff = Command::new("git")
                .arg("-C")
                .arg(repo_path)
                .args(["fetch", ".", &refspec])
                .output()
                .context("Failed to fast-forward local branch")?;
            if ff.status.success() {
                return Ok(());
            }
        }
        bail!(
            "Repository '{}' is currently checked out on '{}', not '{}'. \
             Switch to '{}' to merge '{}' locally.",
            repo_path.display(),
            current,
            default_branch,
            default_branch,
            branch_name
        );
    }

    match strategy {
        LocalMergeStrategy::Merge => {
            let out = Command::new("git")
                .arg("-C")
                .arg(repo_path)
                .args(["merge", "--no-ff", "-m", commit_msg, branch_name])
                .output()
                .context("Failed to execute git merge")?;
            if !out.status.success() {
                let conflicts = collect_conflicted_files(repo_path);
                let _ = Command::new("git")
                    .arg("-C")
                    .arg(repo_path)
                    .args(["merge", "--abort"])
                    .output();
                bail!(
                    "{}",
                    format_merge_failure(&conflicts, &out, default_branch, "Local merge")
                );
            }
        }
        LocalMergeStrategy::Squash => {
            let out = Command::new("git")
                .arg("-C")
                .arg(repo_path)
                .args(["merge", "--squash", branch_name])
                .output()
                .context("Failed to execute git merge --squash")?;
            if !out.status.success() {
                let conflicts = collect_conflicted_files(repo_path);
                let _ = Command::new("git")
                    .arg("-C")
                    .arg(repo_path)
                    .args(["reset", "--hard", "HEAD"])
                    .output();
                bail!(
                    "{}",
                    format_merge_failure(&conflicts, &out, default_branch, "Local squash merge")
                );
            }
            if has_uncommitted_changes(repo_path)? {
                let commit = Command::new("git")
                    .arg("-C")
                    .arg(repo_path)
                    .args(["commit", "-m", commit_msg])
                    .output()
                    .context("Failed to commit squashed changes")?;
                if !commit.status.success() {
                    let detail = format_git_output(&commit);
                    bail!("Failed to commit squashed merge: {detail}");
                }
            }
        }
        LocalMergeStrategy::FfOnly => {
            let out = Command::new("git")
                .arg("-C")
                .arg(repo_path)
                .args(["merge", "--ff-only", branch_name])
                .output()
                .context("Failed to execute git merge --ff-only")?;
            if !out.status.success() {
                let detail = format_git_output(&out);
                bail!("Fast-forward merge failed: {detail}");
            }
        }
    }

    Ok(())
}

fn resolve_commit_oid(repo_or_worktree: &Path, rev: &str) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_or_worktree)
        .args(["rev-parse", "--verify", &format!("{rev}^{{commit}}")])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let oid = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if oid.is_empty() { None } else { Some(oid) }
}

/// Non-destructively detect files that would conflict if `head_ref` were merged into
/// either local `<default_branch>` or `origin/<default_branch>`.
/// Skips duplicate `git merge-tree` invocations when both refs point to the same commit,
/// and deduplicates conflicting file paths while preserving discovery order.
pub fn detect_merge_conflicts_against_base(
    repo_or_worktree: &Path,
    default_branch: &str,
    head_ref: &str,
) -> Vec<String> {
    if !repo_or_worktree.exists() {
        return Vec::new();
    }
    let local_ref = default_branch
        .strip_prefix("origin/")
        .unwrap_or(default_branch);
    let origin_ref = format!("origin/{local_ref}");
    let candidates = [local_ref, origin_ref.as_str()];

    let mut seen_oids: Vec<String> = Vec::new();
    let mut merged_conflicts: Vec<String> = Vec::new();

    for candidate in candidates {
        let Some(oid) = resolve_commit_oid(repo_or_worktree, candidate) else {
            continue;
        };
        if seen_oids.contains(&oid) {
            continue;
        }
        seen_oids.push(oid);

        for file in detect_merge_conflicts(repo_or_worktree, candidate, head_ref) {
            if !merged_conflicts.contains(&file) {
                merged_conflicts.push(file);
            }
        }
    }

    merged_conflicts
}

/// Non-destructively detect files that would conflict if `head_ref` were merged into `base_ref`,
/// using `git merge-tree --write-tree` (does not modify the index or working tree).
/// Returns an empty vector if there are no conflicts or if `git merge-tree --write-tree` is unavailable.
pub fn detect_merge_conflicts(
    repo_or_worktree: &Path,
    base_ref: &str,
    head_ref: &str,
) -> Vec<String> {
    if !repo_or_worktree.exists() || base_ref == head_ref {
        return Vec::new();
    }
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(repo_or_worktree)
        .args([
            "merge-tree",
            "--write-tree",
            "--name-only",
            "--no-messages",
            base_ref,
            head_ref,
        ])
        .output()
    else {
        return Vec::new();
    };
    // Exit code 0 = clean merge; 1 = merge conflicts; anything else = invalid ref / unsupported git version.
    if out.status.code() != Some(1) {
        return Vec::new();
    }
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .skip(1) // first line is the resulting tree OID
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn collect_conflicted_files(repo_path: &Path) -> Vec<String> {
    Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["diff", "--name-only", "--diff-filter=U"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn format_merge_failure(
    conflicts: &[String],
    out: &std::process::Output,
    default_branch: &str,
    action: &str,
) -> String {
    if !conflicts.is_empty() {
        let preview = if conflicts.len() <= 3 {
            conflicts.join(", ")
        } else {
            format!(
                "{} (+{} more)",
                conflicts[..3].join(", "),
                conflicts.len() - 3
            )
        };
        return format!(
            "Merge conflict in {preview} (aborted cleanly — merge `{default_branch}` or press [M] to ask worker to resolve)"
        );
    }
    let detail = format_git_output(out);
    format!("{action} failed (aborted cleanly): {detail}")
}

fn format_git_output(out: &std::process::Output) -> String {
    let mut parts: Vec<String> = Vec::new();
    for raw in [
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout),
    ] {
        for line in raw.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("Recorded preimage for ") {
                continue;
            }
            parts.push(trimmed.to_string());
        }
    }
    if parts.is_empty() {
        "git command exited with non-zero status".into()
    } else {
        parts.join(" | ")
    }
}

/// Remove a Sub Issue's worktree directory and delete its local branch.
pub fn remove_worktree_and_branch(
    repo_path: &Path,
    worktree_path: Option<&Path>,
    branch_name: Option<&str>,
) -> Result<()> {
    if let Some(wt) = worktree_path
        && wt.exists()
    {
        let out = Command::new("git")
            .arg("-C")
            .arg(repo_path)
            .args(["worktree", "remove", "--force"])
            .arg(wt)
            .output()
            .with_context(|| format!("Failed to remove worktree {}", wt.display()))?;
        if !out.status.success() {
            // Fall back to removing directory and pruning
            let _ = std::fs::remove_dir_all(wt);
        }
    }

    let _ = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["worktree", "prune"])
        .output();

    if let Some(branch) = branch_name {
        let _ = Command::new("git")
            .arg("-C")
            .arg(repo_path)
            .args(["branch", "-D", branch])
            .output();
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktree::ensure_worktree;
    use std::fs;

    fn init_temp_repo(
        prefix: &str,
    ) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        let base = std::env::temp_dir().join(format!(
            "{prefix}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let wt_root = base.join("worktrees");
        fs::create_dir_all(&repo).unwrap();

        let run = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(&repo)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };

        run(&["init", "-b", "main"]);
        run(&["config", "user.email", "test@kura.dev"]);
        run(&["config", "user.name", "Kura Test"]);
        fs::write(repo.join("README.md"), "hello\n").unwrap();
        run(&["add", "README.md"]);
        run(&["commit", "-m", "Initial commit"]);

        (base, repo, wt_root)
    }

    #[test]
    fn detects_github_urls_correctly() {
        assert!(is_github_url("https://github.com/sixeight/kura.git"));
        assert!(is_github_url("git@github.com:sixeight/kura.git"));
        assert!(is_github_url("ssh://git@github.com/sixeight/kura.git"));
        assert!(!is_github_url("https://gitlab.com/sixeight/kura.git"));
        assert!(!is_github_url("/tmp/local-bare.git"));
    }

    #[test]
    fn auto_commits_collects_diff_merges_locally_and_cleans_worktree() {
        let (base, repo, wt_root) = init_temp_repo("kura-review-flow");

        let (wt, branch) = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-10").unwrap();
        // Simulate worker writing a new file without committing
        fs::write(wt.join("feature.rs"), "pub fn answer() -> u32 { 42 }\n").unwrap();
        assert!(has_uncommitted_changes(&wt).unwrap());

        // Auto-commit fallback stages & commits cleanly
        let committed = ensure_worktree_committed(&wt, "SIX-10", "Add answer helper").unwrap();
        assert!(committed);
        assert!(!has_uncommitted_changes(&wt).unwrap());

        // Calling again is a no-op
        assert!(!ensure_worktree_committed(&wt, "SIX-10", "Add answer helper").unwrap());

        let summary = collect_review_summary(&wt, "main").unwrap();
        assert_eq!(summary.commits_ahead, 1);
        assert_eq!(summary.files_changed, 1);
        assert_eq!(summary.insertions, 1);
        assert_eq!(summary.deletions, 0);
        assert!(!summary.has_uncommitted_changes);

        let dummy_issue = Issue {
            id: crate::model::IssueId("id-1".into()),
            key: "SIX-10".into(),
            title: "Add answer helper".into(),
            description: String::new(),
            repo_id: crate::model::RepoId("kura".into()),
            kind: crate::model::IssueKind::Parent,
            status: crate::model::IssueStatus::InReview,
            linear_url: String::new(),
            branch_name: Some(branch.clone()),
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        };
        let diff = collect_issue_diff(
            &dummy_issue,
            &wt,
            &repo,
            "main",
            ReviewMode::Auto,
            DEFAULT_MAX_DIFF_BYTES,
        )
        .unwrap();
        assert_eq!(diff.files.len(), 1);
        assert_eq!(diff.files[0].path, "feature.rs");
        assert!(diff.unified_diff.contains("pub fn answer()"));
        assert!(!diff.github_pr_available);

        // Local merge into main
        merge_local_branch(
            &repo,
            "main",
            &branch,
            LocalMergeStrategy::Squash,
            "SIX-10: Add answer helper",
        )
        .unwrap();
        assert!(repo.join("feature.rs").exists());

        // Cleanup worktree and branch
        remove_worktree_and_branch(&repo, Some(&wt), Some(&branch)).unwrap();
        assert!(!wt.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn local_merge_refuses_dirty_main_repo() {
        let (base, repo, wt_root) = init_temp_repo("kura-review-dirty");
        let (wt, branch) = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-11").unwrap();
        fs::write(wt.join("a.txt"), "hi\n").unwrap();
        ensure_worktree_committed(&wt, "SIX-11", "Add a.txt").unwrap();

        // Dirty main repo
        fs::write(repo.join("dirty.txt"), "uncommitted\n").unwrap();

        let err = merge_local_branch(
            &repo,
            "main",
            &branch,
            LocalMergeStrategy::Merge,
            "Merge SIX-11",
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("uncommitted changes"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn local_merge_conflict_reports_conflicting_files_even_with_rerere() {
        let (base, repo, wt_root) = init_temp_repo("kura-review-conflict");

        // Enable rerere so git writes `Recorded preimage for ...` to stderr while CONFLICT goes to stdout
        let rerere = Command::new("git")
            .current_dir(&repo)
            .args(["config", "rerere.enabled", "true"])
            .output()
            .unwrap();
        assert!(rerere.status.success());

        let (wt, branch) = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-12").unwrap();
        fs::write(wt.join("README.md"), "branch change\n").unwrap();
        ensure_worktree_committed(&wt, "SIX-12", "Update README on branch").unwrap();

        // Conflicting change on main
        fs::write(repo.join("README.md"), "main change\n").unwrap();
        for args in [
            &["add", "README.md"][..],
            &["commit", "-m", "Update README on main"][..],
        ] {
            let out = Command::new("git")
                .current_dir(&repo)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success());
        }

        // Non-destructive conflict check detects the conflict without touching the working tree
        assert_eq!(
            detect_merge_conflicts(&wt, "main", "HEAD"),
            vec!["README.md".to_string()]
        );
        let summary = collect_review_summary(&wt, "main").unwrap();
        assert_eq!(summary.conflict_files, vec!["README.md".to_string()]);
        assert!(!has_uncommitted_changes(&wt).unwrap());

        let err = merge_local_branch(
            &repo,
            "main",
            &branch,
            LocalMergeStrategy::Merge,
            "Merge SIX-12",
        )
        .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("Merge conflict in README.md"), "got: {msg}");
        assert!(!msg.contains("Recorded preimage"), "got: {msg}");
        // Repo should be cleanly aborted back to main
        assert!(!has_uncommitted_changes(&repo).unwrap());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn collects_pr_template_guidelines_recent_commits_and_diff_for_parent_draft() {
        let (base, repo, wt_root) = init_temp_repo("kura-pr-draft-ctx");

        // Add repo conventions on main: PR template + CLAUDE.md + conventional commit
        fs::create_dir_all(repo.join(".github")).unwrap();
        fs::write(
            repo.join(".github/pull_request_template.md"),
            "## Summary\n\n## Test Plan\n",
        )
        .unwrap();
        fs::write(
            repo.join("CLAUDE.md"),
            "Use Conventional Commits (feat:, fix:) and write PRs in English.\n",
        )
        .unwrap();
        for args in [
            &["add", ".github/pull_request_template.md", "CLAUDE.md"][..],
            &["commit", "-m", "chore: add PR template and repo guidelines"][..],
        ] {
            let out = Command::new("git")
                .current_dir(&repo)
                .args(args)
                .output()
                .unwrap();
            assert!(out.status.success());
        }

        let (wt, _branch) = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-20").unwrap();
        fs::write(
            wt.join("lib.rs"),
            "pub fn greet() -> &'static str { \"hello\" }\n",
        )
        .unwrap();
        ensure_worktree_committed(&wt, "SIX-20", "Add greet helper").unwrap();

        let ctx = collect_pr_draft_context(&wt, "main").unwrap();
        assert_eq!(ctx.commits_ahead, 1);
        let (tpl_path, tpl_body) = ctx.pr_template.expect("PR template detected");
        assert_eq!(tpl_path, ".github/pull_request_template.md");
        assert!(tpl_body.contains("## Test Plan"));
        assert!(
            ctx.repo_guidelines
                .iter()
                .any(|(p, c)| p == "CLAUDE.md" && c.contains("Conventional Commits"))
        );
        assert!(
            ctx.recent_base_commits
                .iter()
                .any(|s| s.contains("chore: add PR template"))
        );
        assert!(ctx.branch_commits.contains("SIX-20: Add greet helper"));
        assert!(ctx.diff_stat.contains("lib.rs"));
        assert!(ctx.unified_diff.contains("pub fn greet()"));

        assert_eq!(
            ensure_linear_url_in_body("## Summary\nDone", "https://linear.app/x/SIX-20"),
            "## Summary\nDone\n\nLinear: https://linear.app/x/SIX-20"
        );
        // Does not duplicate if already included
        assert_eq!(
            ensure_linear_url_in_body(
                "## Summary\nSee https://linear.app/x/SIX-20",
                "https://linear.app/x/SIX-20"
            ),
            "## Summary\nSee https://linear.app/x/SIX-20"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn parses_recent_pr_titles_and_bodies_from_gh_json() {
        let json = serde_json::json!([
            {"title": "SIX-21: Rexの通知プロトコルに対応する", "body": "## 概要\n- 通知を送る\n"},
            {"title": "fix(tui): empty body", "body": "   "}
        ])
        .to_string();
        let prs = parse_recent_prs(&json);
        assert_eq!(prs.len(), 2);
        assert_eq!(prs[0].0, "SIX-21: Rexの通知プロトコルに対応する");
        assert_eq!(prs[0].1, "## 概要\n- 通知を送る");
        assert_eq!(prs[1].1, "");

        let long_body = "あ".repeat(RECENT_PR_BODY_MAX_BYTES);
        let json = serde_json::json!([{ "title": "t", "body": long_body }]).to_string();
        let prs = parse_recent_prs(&json);
        assert!(prs[0].1.len() <= RECENT_PR_BODY_MAX_BYTES + "\n...(truncated)".len());
        assert!(prs[0].1.ends_with("...(truncated)"));

        assert!(parse_recent_prs("not json").is_empty());
    }

    #[test]
    fn detects_conflicts_against_origin_base_when_local_base_is_stale_and_deduplicates() {
        let base = std::env::temp_dir().join(format!(
            "kura-origin-conflict-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let bare = base.join("origin.git");
        let repo = base.join("repo");
        let other = base.join("other");
        let wt_root = base.join("worktrees");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&repo).unwrap();

        let run_git = |dir: &Path, args: &[&str]| {
            let out = Command::new("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} in {} failed: {}",
                args,
                dir.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        };

        run_git(&bare, &["init", "--bare", "-b", "main"]);
        run_git(&repo, &["init", "-b", "main"]);
        run_git(&repo, &["config", "user.email", "test@kura.dev"]);
        run_git(&repo, &["config", "user.name", "Kura Test"]);
        fs::write(repo.join("README.md"), "base readme\n").unwrap();
        fs::write(repo.join("shared.txt"), "base shared\n").unwrap();
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-m", "Initial commit"]);
        run_git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
        run_git(&repo, &["push", "-u", "origin", "main"]);

        // Create feature worktree from initial main
        let (wt, branch) = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-88").unwrap();
        fs::write(wt.join("README.md"), "branch readme\n").unwrap();
        fs::write(wt.join("shared.txt"), "branch shared\n").unwrap();
        ensure_worktree_committed(&wt, "SIX-88", "Update README and shared").unwrap();

        // Advance origin/main via a second clone so local `main` remains stale
        run_git(
            &base,
            &["clone", bare.to_str().unwrap(), other.to_str().unwrap()],
        );
        run_git(&other, &["config", "user.email", "other@kura.dev"]);
        run_git(&other, &["config", "user.name", "Other"]);
        fs::write(other.join("README.md"), "origin readme\n").unwrap();
        fs::write(other.join("shared.txt"), "origin shared\n").unwrap();
        run_git(&other, &["add", "."]);
        run_git(&other, &["commit", "-m", "Advance origin/main"]);
        run_git(&other, &["push", "origin", "main"]);

        // Fetch origin so origin/main moves ahead while local main stays at initial commit
        run_git(&repo, &["fetch", "origin"]);

        // Local main alone does not conflict with branch
        assert!(detect_merge_conflicts(&wt, "main", "HEAD").is_empty());
        // Helper detects origin/main conflicts even though local main is stale
        let mut origin_conflicts = detect_merge_conflicts_against_base(&wt, "main", "HEAD");
        origin_conflicts.sort();
        assert_eq!(
            origin_conflicts,
            vec!["README.md".to_string(), "shared.txt".to_string()]
        );

        let summary = collect_review_summary(&wt, "main").unwrap();
        let mut summary_conflicts = summary.conflict_files.clone();
        summary_conflicts.sort();
        assert_eq!(
            summary_conflicts,
            vec!["README.md".to_string(), "shared.txt".to_string()]
        );

        let dummy_issue = Issue {
            id: crate::model::IssueId("id-88".into()),
            key: "SIX-88".into(),
            title: "Conflict check".into(),
            description: String::new(),
            repo_id: crate::model::RepoId("kura".into()),
            kind: crate::model::IssueKind::Parent,
            status: crate::model::IssueStatus::InReview,
            linear_url: String::new(),
            branch_name: Some(branch),
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        };
        let diff = collect_issue_diff(
            &dummy_issue,
            &wt,
            &repo,
            "main",
            ReviewMode::Auto,
            DEFAULT_MAX_DIFF_BYTES,
        )
        .unwrap();
        let mut diff_conflicts = diff.conflict_files;
        diff_conflicts.sort();
        assert_eq!(
            diff_conflicts,
            vec!["README.md".to_string(), "shared.txt".to_string()]
        );

        // Also advance local main with a conflicting README.md edit and verify deduplication
        fs::write(repo.join("README.md"), "local main readme\n").unwrap();
        run_git(&repo, &["add", "README.md"]);
        run_git(&repo, &["commit", "-m", "Local main README conflict"]);

        let merged = detect_merge_conflicts_against_base(&wt, "main", "HEAD");
        assert_eq!(merged.len(), 2, "got: {merged:?}");
        assert!(merged.contains(&"README.md".to_string()));
        assert!(merged.contains(&"shared.txt".to_string()));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_base_ref_prefers_origin_over_stale_local_default_branch() {
        let base = std::env::temp_dir().join(format!(
            "kura-review-origin-base-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let bare = base.join("origin.git");
        let repo = base.join("repo");
        let other = base.join("other");
        let wt_root = base.join("worktrees");
        fs::create_dir_all(&bare).unwrap();
        fs::create_dir_all(&repo).unwrap();

        let run_git = |dir: &Path, args: &[&str]| {
            let out = Command::new("git")
                .current_dir(dir)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} in {} failed: {}",
                args,
                dir.display(),
                String::from_utf8_lossy(&out.stderr)
            );
        };

        run_git(&bare, &["init", "--bare", "-b", "main"]);
        run_git(&repo, &["init", "-b", "main"]);
        run_git(&repo, &["config", "user.email", "test@kura.dev"]);
        run_git(&repo, &["config", "user.name", "Kura Test"]);
        fs::write(repo.join("README.md"), "initial\n").unwrap();
        run_git(&repo, &["add", "."]);
        run_git(&repo, &["commit", "-m", "Initial commit"]);
        run_git(&repo, &["remote", "add", "origin", bare.to_str().unwrap()]);
        run_git(&repo, &["push", "-u", "origin", "main"]);

        // Advance origin/main without advancing local main
        run_git(
            &base,
            &["clone", bare.to_str().unwrap(), other.to_str().unwrap()],
        );
        run_git(&other, &["config", "user.email", "other@kura.dev"]);
        run_git(&other, &["config", "user.name", "Other"]);
        fs::write(other.join("upstream.txt"), "upstream change\n").unwrap();
        run_git(&other, &["add", "."]);
        run_git(&other, &["commit", "-m", "Upstream commit on origin/main"]);
        run_git(&other, &["push", "origin", "main"]);

        // ensure_worktree fetches origin/main and branches from it
        let (wt, _branch) = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-101").unwrap();
        fs::write(wt.join("worker.txt"), "worker change\n").unwrap();
        ensure_worktree_committed(&wt, "SIX-101", "Add worker file").unwrap();

        assert_eq!(resolve_base_ref(&wt, "main"), "origin/main");
        let summary = collect_review_summary(&wt, "main").unwrap();
        assert_eq!(summary.base_branch, "origin/main");
        assert_eq!(summary.commits_ahead, 1);
        assert_eq!(summary.files_changed, 1);

        let _ = fs::remove_dir_all(&base);
    }
}
