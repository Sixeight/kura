//! kura の各ライフサイクルイベント完了時に、実行結果サマリを整形して Linear チケットへ
//! 非同期コメント投稿するモジュール。

use crate::config::{LinearCommentsConfig, LocalMergeStrategy};
use crate::linear::LinearClient;
use crate::model::{AgentReview, ReviewSummary, ReviewVerdict};
use std::sync::mpsc;
use std::thread;

/// `final_report` をコメントに埋め込む際の既定最大文字数（Unicode スカラー値単位）。
pub const DEFAULT_MAX_FINAL_REPORT_CHARS: usize = 3_000;

/// 実装完了コメントに含めるコミット一覧の最大件数。
pub const DEFAULT_MAX_COMMIT_SUBJECTS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinearCommentEvent {
    WorkerCompleted,
    PrCreated,
    ReviewCompleted,
    Approved,
}

impl LinearCommentEvent {
    pub fn is_enabled(self, cfg: &LinearCommentsConfig) -> bool {
        if !cfg.enabled {
            return false;
        }
        match self {
            Self::WorkerCompleted => cfg.on_worker_completed,
            Self::PrCreated => cfg.on_pr_created,
            Self::ReviewCompleted => cfg.on_review_completed,
            Self::Approved => cfg.on_approved,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WorkerCompleted => "worker completion",
            Self::PrCreated => "PR creation",
            Self::ReviewCompleted => "AI review",
            Self::Approved => "approval/merge",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalMergeMethod<'a> {
    GithubPr {
        pr_url: Option<&'a str>,
        strategy: Option<LocalMergeStrategy>,
        target_branch: Option<&'a str>,
    },
    Local {
        strategy: LocalMergeStrategy,
        target_branch: &'a str,
    },
}

fn format_change_stats(summary: &ReviewSummary) -> String {
    let base = summary.base_branch.trim();
    if base.is_empty() {
        format!(
            "{} file(s), +{} / -{} ({} commit(s))",
            summary.files_changed, summary.insertions, summary.deletions, summary.commits_ahead
        )
    } else {
        format!(
            "{} file(s), +{} / -{} ({} commit(s) ahead of `{base}`)",
            summary.files_changed, summary.insertions, summary.deletions, summary.commits_ahead
        )
    }
}

/// 長大なレポートを指定文字数で安全にトランケートする（UTF-8 文字境界安全）。
pub fn truncate_report(report: &str, max_chars: usize) -> String {
    let trimmed = report.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if max_chars == 0 {
        return "...(truncated)".into();
    }
    let mut chars = trimmed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}\n\n...(truncated)", head.trim_end())
    } else {
        head
    }
}

/// 1. 実装完了イベント用 Markdown コメントを整形する。
pub fn format_worker_completed_comment(
    branch_name: Option<&str>,
    summary: Option<&ReviewSummary>,
    final_report: Option<&str>,
    max_report_chars: usize,
) -> String {
    let mut out = String::from("### Implementation Completed\n");

    let mut meta_lines = Vec::new();
    if let Some(branch) = branch_name.map(str::trim).filter(|s| !s.is_empty()) {
        meta_lines.push(format!("- **Branch**: `{branch}`"));
    }
    if let Some(s) = summary {
        meta_lines.push(format!("- **Changes**: {}", format_change_stats(s)));
    }
    if !meta_lines.is_empty() {
        out.push('\n');
        for line in meta_lines {
            out.push_str(&line);
            out.push('\n');
        }
    }

    if let Some(s) = summary
        && !s.commit_subjects.is_empty()
    {
        out.push_str("\n#### Commits\n");
        let total = s.commit_subjects.len();
        for subject in s.commit_subjects.iter().take(DEFAULT_MAX_COMMIT_SUBJECTS) {
            let trimmed = subject.trim();
            if !trimmed.is_empty() {
                out.push_str(&format!("- {trimmed}\n"));
            }
        }
        if total > DEFAULT_MAX_COMMIT_SUBJECTS {
            let remaining = total - DEFAULT_MAX_COMMIT_SUBJECTS;
            out.push_str(&format!("- ... and {remaining} more commit(s)\n"));
        }
    }

    if let Some(report) = final_report.map(str::trim).filter(|s| !s.is_empty()) {
        let body = truncate_report(report, max_report_chars);
        out.push_str("\n#### Summary\n\n");
        out.push_str(&body);
        out.push('\n');
    }

    out.trim_end().to_string()
}

/// 2. PR 作成イベント用 Markdown コメントを整形する。
pub fn format_pr_created_comment(
    pr_url: &str,
    branch_name: Option<&str>,
    summary: Option<&ReviewSummary>,
) -> String {
    let mut out = String::from("### Pull Request Created\n\n");
    out.push_str(&format!("- **PR**: {}\n", pr_url.trim()));
    if let Some(branch) = branch_name.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("- **Branch**: `{branch}`\n"));
    }
    if let Some(s) = summary {
        out.push_str(&format!("- **Changes**: {}\n", format_change_stats(s)));
    }
    out.trim_end().to_string()
}

/// 3. AI レビュー完了イベント用 Markdown コメントを整形する。
pub fn format_review_completed_comment(review: &AgentReview) -> String {
    let mut out = format!(
        "### AI Review Completed (Round {}) — {}\n",
        review.round,
        review.verdict.label()
    );

    let summary = review.summary.trim();
    if !summary.is_empty() {
        out.push('\n');
        out.push_str(summary);
        out.push('\n');
    }

    let auto_fix_line = if review.auto_fix_dispatched {
        "Dispatched (worker resumed to address findings)"
    } else if review.verdict == ReviewVerdict::ChangesRequested && review.auto_fix_limit_reached {
        "Not dispatched (auto-fix round limit reached; awaiting human review)"
    } else {
        "Not dispatched"
    };
    out.push_str(&format!("\n- **Auto-fix**: {auto_fix_line}\n"));

    if !review.findings.is_empty() {
        out.push_str(&format!("\n#### Findings ({})\n", review.findings.len()));
        for finding in &review.findings {
            let loc = finding
                .file
                .as_deref()
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(|p| format!(" `{p}`"))
                .unwrap_or_default();
            out.push_str(&format!(
                "- **[{}]**{loc}: {}\n",
                finding.severity.trim(),
                finding.message.trim()
            ));
        }
    }

    out.trim_end().to_string()
}

/// 4. 承認・マージ完了イベント用 Markdown コメントを整形する。
pub fn format_approved_comment(
    merge_method: ApprovalMergeMethod<'_>,
    branch_name: Option<&str>,
) -> String {
    let mut out = String::from("### Approved & Merged\n\n");
    match merge_method {
        ApprovalMergeMethod::GithubPr {
            pr_url,
            strategy,
            target_branch,
        } => {
            let mut details = Vec::new();
            if let Some(s) = strategy {
                details.push(s.label().to_string());
            }
            if let Some(target) = target_branch.map(str::trim).filter(|s| !s.is_empty()) {
                details.push(format!("into `{target}`"));
            }
            if details.is_empty() {
                out.push_str("- **Merge**: GitHub PR\n");
            } else {
                out.push_str(&format!(
                    "- **Merge**: GitHub PR ({})\n",
                    details.join(", ")
                ));
            }
            if let Some(url) = pr_url.map(str::trim).filter(|s| !s.is_empty()) {
                out.push_str(&format!("- **PR**: {url}\n"));
            }
        }
        ApprovalMergeMethod::Local {
            strategy,
            target_branch,
        } => {
            let target = target_branch.trim();
            if target.is_empty() {
                out.push_str(&format!("- **Merge**: Local ({})\n", strategy.label()));
            } else {
                out.push_str(&format!(
                    "- **Merge**: Local ({}) into `{target}`\n",
                    strategy.label()
                ));
            }
        }
    }
    if let Some(branch) = branch_name.map(str::trim).filter(|s| !s.is_empty()) {
        out.push_str(&format!("- **Branch**: `{branch}`\n"));
    }
    out.trim_end().to_string()
}

pub struct CommentPostJob {
    pub client: LinearClient,
    pub issue_id: String,
    pub issue_key: String,
    pub event: LinearCommentEvent,
    pub body: String,
}

pub struct CommentPostResult {
    pub issue_id: String,
    pub issue_key: String,
    pub event: LinearCommentEvent,
    pub outcome: Result<(), String>,
}

/// Linear へのコメント投稿を 1 本のスレッドで順に処理する。
/// 実装完了 → PR 作成 → レビュー完了 → 承認/マージ の順序を崩さないため。
pub struct CommentPusher {
    pub jobs: mpsc::Sender<CommentPostJob>,
    pub results: mpsc::Receiver<CommentPostResult>,
}

impl CommentPusher {
    pub fn spawn() -> Self {
        let (job_tx, job_rx) = mpsc::channel::<CommentPostJob>();
        let (result_tx, result_rx) = mpsc::channel();
        thread::spawn(move || {
            for job in job_rx {
                let outcome = job
                    .client
                    .post_comment(&job.issue_id, &job.body)
                    .map_err(|e| format!("{e:#}"));
                let sent = result_tx.send(CommentPostResult {
                    issue_id: job.issue_id,
                    issue_key: job.issue_key,
                    event: job.event,
                    outcome,
                });
                if sent.is_err() {
                    break;
                }
            }
        });
        Self {
            jobs: job_tx,
            results: result_rx,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ReviewFinding;
    use chrono::Utc;

    fn sample_summary() -> ReviewSummary {
        ReviewSummary {
            base_branch: "main".into(),
            commits_ahead: 2,
            files_changed: 4,
            insertions: 120,
            deletions: 15,
            has_uncommitted_changes: false,
            commit_subjects: vec![
                "abc1234 feat: add comment pusher".into(),
                "def5678 test: add formatter unit tests".into(),
            ],
            conflict_files: vec![],
        }
    }

    #[test]
    fn event_enablement_respects_master_and_per_event_flags() {
        let all_on = LinearCommentsConfig::default();
        for ev in [
            LinearCommentEvent::WorkerCompleted,
            LinearCommentEvent::PrCreated,
            LinearCommentEvent::ReviewCompleted,
            LinearCommentEvent::Approved,
        ] {
            assert!(ev.is_enabled(&all_on));
        }

        let master_off = LinearCommentsConfig {
            enabled: false,
            ..Default::default()
        };
        for ev in [
            LinearCommentEvent::WorkerCompleted,
            LinearCommentEvent::PrCreated,
            LinearCommentEvent::ReviewCompleted,
            LinearCommentEvent::Approved,
        ] {
            assert!(!ev.is_enabled(&master_off));
        }

        let only_pr_off = LinearCommentsConfig {
            on_pr_created: false,
            ..Default::default()
        };
        assert!(LinearCommentEvent::WorkerCompleted.is_enabled(&only_pr_off));
        assert!(!LinearCommentEvent::PrCreated.is_enabled(&only_pr_off));
        assert!(LinearCommentEvent::ReviewCompleted.is_enabled(&only_pr_off));
        assert!(LinearCommentEvent::Approved.is_enabled(&only_pr_off));
    }

    #[test]
    fn formats_worker_completed_comment_with_full_metadata() {
        let summary = sample_summary();
        let body = format_worker_completed_comment(
            Some("kura/six-67"),
            Some(&summary),
            Some("実装を完了し、全テストが通過しました。"),
            DEFAULT_MAX_FINAL_REPORT_CHARS,
        );
        assert!(body.contains("### Implementation Completed"));
        assert!(body.contains("- **Branch**: `kura/six-67`"));
        assert!(
            body.contains("- **Changes**: 4 file(s), +120 / -15 (2 commit(s) ahead of `main`)")
        );
        assert!(body.contains("#### Commits"));
        assert!(body.contains("- abc1234 feat: add comment pusher"));
        assert!(body.contains("- def5678 test: add formatter unit tests"));
        assert!(body.contains("#### Summary"));
        assert!(body.contains("実装を完了し、全テストが通過しました。"));
    }

    #[test]
    fn formats_worker_completed_comment_with_empty_inputs() {
        let body = format_worker_completed_comment(None, None, Some("   "), 100);
        assert_eq!(body, "### Implementation Completed");
    }

    #[test]
    fn truncates_long_multibyte_final_report_safely() {
        let report = "あいうえおかきくけこさしすせそ";
        let truncated = truncate_report(report, 5);
        assert_eq!(truncated, "あいうえお\n\n...(truncated)");

        let body = format_worker_completed_comment(Some("feat/x"), None, Some(report), 5);
        assert!(body.contains("あいうえお\n\n...(truncated)"));
        assert!(!body.contains("かきくけこ"));
    }

    #[test]
    fn caps_commit_subject_list_when_very_long() {
        let mut summary = sample_summary();
        summary.commit_subjects = (0..25).map(|i| format!("c{i:02} commit {i}")).collect();
        summary.commits_ahead = 25;

        let body = format_worker_completed_comment(Some("feat/many"), Some(&summary), None, 1000);
        assert!(body.contains("- c00 commit 0"));
        assert!(body.contains("- c19 commit 19"));
        assert!(!body.contains("- c20 commit 20"));
        assert!(body.contains("... and 5 more commit(s)"));
    }

    #[test]
    fn formats_pr_created_comment_with_and_without_summary() {
        let summary = sample_summary();
        let full = format_pr_created_comment(
            "https://github.com/acme/repo/pull/42",
            Some("kura/six-67"),
            Some(&summary),
        );
        assert!(full.contains("### Pull Request Created"));
        assert!(full.contains("- **PR**: https://github.com/acme/repo/pull/42"));
        assert!(full.contains("- **Branch**: `kura/six-67`"));
        assert!(full.contains("4 file(s), +120 / -15"));

        let minimal = format_pr_created_comment("https://github.com/acme/repo/pull/42", None, None);
        assert_eq!(
            minimal,
            "### Pull Request Created\n\n- **PR**: https://github.com/acme/repo/pull/42"
        );
    }

    #[test]
    fn formats_review_completed_comment_for_approved_and_changes_requested() {
        let approved = AgentReview {
            verdict: ReviewVerdict::Approved,
            summary: "Looks clean and well-tested.".into(),
            findings: vec![],
            round: 1,
            reviewed_at: Utc::now(),
            auto_fix_dispatched: false,
            auto_fix_limit_reached: false,
        };
        let body = format_review_completed_comment(&approved);
        assert!(body.contains("### AI Review Completed (Round 1) — Approved"));
        assert!(body.contains("Looks clean and well-tested."));
        assert!(body.contains("- **Auto-fix**: Not dispatched"));
        assert!(!body.contains("#### Findings"));

        let changes = AgentReview {
            verdict: ReviewVerdict::ChangesRequested,
            summary: "Found a bug in error handling.".into(),
            findings: vec![
                ReviewFinding {
                    severity: "critical".into(),
                    file: Some("src/lib.rs".into()),
                    message: "Missing error propagation".into(),
                },
                ReviewFinding {
                    severity: "suggestion".into(),
                    file: None,
                    message: "Consider adding a unit test".into(),
                },
            ],
            round: 2,
            reviewed_at: Utc::now(),
            auto_fix_dispatched: true,
            auto_fix_limit_reached: false,
        };
        let body = format_review_completed_comment(&changes);
        assert!(body.contains("### AI Review Completed (Round 2) — Changes Requested"));
        assert!(body.contains("- **Auto-fix**: Dispatched"));
        assert!(body.contains("#### Findings (2)"));
        assert!(body.contains("- **[critical]** `src/lib.rs`: Missing error propagation"));
        assert!(body.contains("- **[suggestion]**: Consider adding a unit test"));
    }

    #[test]
    fn formats_approved_comment_for_github_pr_and_local_merge() {
        let pr = format_approved_comment(
            ApprovalMergeMethod::GithubPr {
                pr_url: Some("https://github.com/acme/repo/pull/42"),
                strategy: Some(LocalMergeStrategy::Squash),
                target_branch: Some("main"),
            },
            Some("kura/six-67"),
        );
        assert!(pr.contains("### Approved & Merged"));
        assert!(pr.contains("- **Merge**: GitHub PR (squash, into `main`)"));
        assert!(pr.contains("- **PR**: https://github.com/acme/repo/pull/42"));
        assert!(pr.contains("- **Branch**: `kura/six-67`"));

        let local = format_approved_comment(
            ApprovalMergeMethod::Local {
                strategy: LocalMergeStrategy::FfOnly,
                target_branch: "main",
            },
            Some("kura/six-67"),
        );
        assert!(local.contains("### Approved & Merged"));
        assert!(local.contains("- **Merge**: Local (ff_only) into `main`"));
        assert!(local.contains("- **Branch**: `kura/six-67`"));
    }
}
