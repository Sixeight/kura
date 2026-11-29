use super::Text;
use crate::app::UsageSortMode;
use kura_core::{IssueStatus, Language};

impl Text {
    // ── Toasts ────────────────────────────────────────────────────────────

    pub const fn toast_outdated_daemon(self) -> &'static str {
        self.pick(
            "Outdated daemon with active workers — run `kura daemon restart --force` to upgrade & auto-resume",
            "稼働中ワーカーのある旧版デーモンを検出 — `kura daemon restart --force` で更新・自動再開できます",
        )
    }

    pub fn toast_error(self, err: impl std::fmt::Display) -> String {
        match self.lang {
            Language::En => format!("Error: {err}"),
            Language::Ja => format!("エラー: {err}"),
        }
    }

    pub fn toast_usage_sort(self, mode: UsageSortMode) -> String {
        let label = self.usage_sort(mode);
        match self.lang {
            Language::En => format!("Usage sort: {label}"),
            Language::Ja => format!("使用量の並び順: {label}"),
        }
    }

    pub fn toast_usage_scope(self, include_archived: bool) -> String {
        match (self.lang, include_archived) {
            (Language::En, true) => "Usage scope: all issues (incl. archived)".into(),
            (Language::En, false) => "Usage scope: active issues only".into(),
            (Language::Ja, true) => "使用量の対象: 全イシュー (アーカイブ含む)".into(),
            (Language::Ja, false) => "使用量の対象: アクティブなイシューのみ".into(),
        }
    }

    pub fn toast_repo_filter(self, label: &str) -> String {
        match self.lang {
            Language::En => format!("Repo filter: {label}"),
            Language::Ja => format!("リポジトリフィルタ: {label}"),
        }
    }

    pub const fn toast_backlog_shown(self) -> &'static str {
        self.pick("Backlog: shown", "Backlog: 表示")
    }

    pub const fn toast_backlog_hidden(self) -> &'static str {
        self.pick("Backlog: hidden", "Backlog: 非表示")
    }

    pub const fn toast_timeline_active_only(self) -> &'static str {
        self.pick("Timeline: active agents only", "タイムライン: 稼働中のみ表示")
    }

    pub const fn toast_timeline_all_sessions(self) -> &'static str {
        self.pick("Timeline: all agents", "タイムライン: 全エージェント表示")
    }

    pub const fn toast_only_backlog_to_todo(self) -> &'static str {
        self.pick(
            "Only Backlog issues can move to Todo",
            "Todo に移動できるのは Backlog イシューのみです",
        )
    }

    pub fn toast_moved_to_todo(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("Moved {key} to Todo"),
            Language::Ja => format!("{key} を Todo に移動しました"),
        }
    }

    pub fn toast_focused_external_pane(self, label: &str) -> String {
        match self.lang {
            Language::En => format!("Focused external pane ({label})"),
            Language::Ja => format!("外部セッションのペインへ移動しました ({label})"),
        }
    }

    pub fn toast_dismissed_external_session(self, label: &str) -> String {
        match self.lang {
            Language::En => format!("Dismissed external session ({label})"),
            Language::Ja => format!("外部セッションを一覧から消去しました ({label})"),
        }
    }

    pub const fn toast_select_issue_for_linear_status(self) -> &'static str {
        self.pick(
            "Select an issue to change its Linear status",
            "Linear ステータスを変更するイシューを選択してください",
        )
    }

    pub fn toast_linear_status_changed(self, key: &str, state_name: &str) -> String {
        match self.lang {
            Language::En => format!("Changed {key} Linear status to \"{state_name}\""),
            Language::Ja => format!("{key} の Linear ステータスを「{state_name}」に変更しました"),
        }
    }

    pub fn toast_linear_status_unchanged(self, key: &str, state_name: &str) -> String {
        match self.lang {
            Language::En => format!("{key} is already \"{state_name}\""),
            Language::Ja => format!("{key} はすでに「{state_name}」です"),
        }
    }

    pub const fn toast_demo_linear_sync_skipped(self) -> &'static str {
        self.pick(
            "Demo mode: Linear sync skipped",
            "デモモード: Linear 同期をスキップしました",
        )
    }

    pub const fn toast_syncing_linear(self) -> &'static str {
        self.pick(
            "Syncing issues from Linear...",
            "Linear からイシューを同期中...",
        )
    }

    pub const fn toast_select_issue_to_start(self) -> &'static str {
        self.pick(
            "Select an issue to start",
            "開始するイシューを選択してください",
        )
    }

    pub const fn toast_parent_already_started(self) -> &'static str {
        self.pick(
            "Parent issue already started (press [a w] to wake parent)",
            "親イシューは既に開始済みです ([a w] で親を起動できます)",
        )
    }

    pub const fn toast_parent_started(self) -> &'static str {
        self.pick(
            "Parent agent woken (one-shot) — dispatching workers soon",
            "親エージェントを起動しました (ワンショット) — まもなくワーカーを割り当てます",
        )
    }

    pub fn toast_refining_spec(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("Refining spec for {key} with planner model..."),
            Language::Ja => format!("{key} の仕様検討を開始しました (プランナーモデル)..."),
        }
    }

    pub const fn toast_parent_woken(self) -> &'static str {
        self.pick(
            "Parent agent woken (one-shot) — will sleep after evaluation",
            "親エージェントを起動しました (ワンショット) — 評価後に待機状態へ戻ります",
        )
    }

    pub const fn toast_no_active_session(self) -> &'static str {
        self.pick(
            "No active session for the selected issue",
            "選択中のイシューにアクティブなセッションがありません",
        )
    }

    pub const fn toast_only_running_or_paused(self) -> &'static str {
        self.pick(
            "Only Running or Paused sessions can be toggled",
            "切り替えできるのは実行中または一時停止中のセッションのみです",
        )
    }

    pub fn toast_no_worker_to_attach(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("{key}: no worker session to attach to"),
            Language::Ja => format!("{key}: 接続可能なワーカーセッションがありません"),
        }
    }

    pub fn toast_demo_attach_cmd(self, cmd: &str) -> String {
        match self.lang {
            Language::En => format!("Demo mode: would attach via `{cmd}` in the worktree"),
            Language::Ja => {
                format!("デモモード: ワークツリー内で `{cmd}` により接続します")
            }
        }
    }

    pub fn toast_cannot_attach_simulated(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("{key}: cannot attach to a simulated worker session"),
            Language::Ja => {
                format!("{key}: シミュレートされたワーカーセッションには接続できません")
            }
        }
    }

    pub fn toast_no_agent_session_yet(self, key: &str, backend_name: &str) -> String {
        match self.lang {
            Language::En => format!("{key}: worker has no {backend_name} session to attach to yet"),
            Language::Ja => {
                format!("{key}: 接続できる {backend_name} セッションがまだありません")
            }
        }
    }

    pub fn toast_worktree_missing(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("{key}: worker worktree is not on disk"),
            Language::Ja => format!("{key}: ワーカーのワークツリーがディスク上にありません"),
        }
    }

    pub const fn attach_exit_note_paused(self) -> &'static str {
        self.pick(
            "worker stays Paused, press p to resume it",
            "ワーカーは一時停止のままです (p で再開)",
        )
    }

    pub const fn attach_rex_auto_resume_note(self) -> &'static str {
        self.pick(
            "worker will auto-resume when closed",
            "閉じるとワーカーが自動再開します",
        )
    }

    pub const fn toast_no_pending_decision_check_inbox(self) -> &'static str {
        self.pick(
            "No pending decision on this issue (press [2] for Inbox)",
            "このイシューに判断待ちはありません ([2] で受信箱を確認)",
        )
    }

    pub const fn toast_no_pending_decisions_or_reviews(self) -> &'static str {
        self.pick(
            "No pending human decisions or reviews",
            "確認待ちやレビュー待ちはありません",
        )
    }

    pub const fn toast_select_issue_to_message_parent(self) -> &'static str {
        self.pick(
            "Select an issue to message its parent agent",
            "親エージェントへメッセージを送るイシューを選択してください",
        )
    }

    pub const fn toast_decision_sent(self) -> &'static str {
        self.pick(
            "Decision sent — agent resumed",
            "判断を送信しました — エージェントを再開します",
        )
    }

    pub fn toast_parent_message_queued(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("Queued message for {key} (parent is currently awake)"),
            Language::Ja => format!("{key} へのメッセージをキューしました (親エージェント稼働中)"),
        }
    }

    pub fn toast_parent_message_sent(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("Message sent to {key} — parent agent woken"),
            Language::Ja => format!("{key} へメッセージを送信しました — 親エージェントを起動"),
        }
    }

    pub const fn toast_select_sub_for_pr(self) -> &'static str {
        self.pick(
            "Select a Sub Issue to create a Pull Request",
            "Pull Request を作成するサブイシューを選択してください",
        )
    }

    pub fn toast_issue_already_status(self, key: &str, status: IssueStatus) -> String {
        let st = self.issue_status(status);
        match self.lang {
            Language::En => format!("{key} is already {st}"),
            Language::Ja => format!("{key} はすでに「{st}」です"),
        }
    }

    pub const fn toast_wait_worker_before_pr(self) -> &'static str {
        self.pick(
            "Wait for the worker to finish before creating a PR",
            "PR を作成する前にワーカーの完了を待ってください",
        )
    }

    pub fn toast_pr_already_exists(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("PR already exists for {key} (press [v] to open)"),
            Language::Ja => format!("{key} の PR は既に存在します ([v] で開く)"),
        }
    }

    pub fn toast_no_worktree_branch_yet(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("No worktree branch yet for {key}"),
            Language::Ja => format!("{key} のワークツリーブランチがまだありません"),
        }
    }

    pub fn toast_no_changes_for_pr(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("No code changes for {key} — nothing to open a PR for"),
            Language::Ja => format!("{key} にコード変更がないため PR を作成できません"),
        }
    }

    pub fn toast_github_pr_not_configured(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("GitHub PR is not configured for {key}"),
            Language::Ja => format!("{key} では GitHub PR が設定されていません"),
        }
    }

    pub const fn toast_select_sub_for_approve(self) -> &'static str {
        self.pick(
            "Select a Sub Issue to approve",
            "承認するサブイシューを選択してください",
        )
    }

    pub const fn toast_wait_worker_before_approve(self) -> &'static str {
        self.pick(
            "Wait for the worker to finish before approving",
            "承認する前にワーカーの完了を待ってください",
        )
    }

    pub fn toast_no_changes_to_approve(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("No changes to approve yet for {key}"),
            Language::Ja => format!("{key} に承認できる変更がまだありません"),
        }
    }

    pub fn toast_review_muted(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("Muted review request for {key}"),
            Language::Ja => format!("{key} のレビュー依頼をミュートしました"),
        }
    }

    pub fn toast_review_unmuted(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("Unmuted review request for {key}"),
            Language::Ja => format!("{key} のレビューミュートを解除しました"),
        }
    }

    pub const fn toast_no_review_to_mute(self) -> &'static str {
        self.pick(
            "Select an In Review issue to mute or unmute",
            "ミュート／解除するレビュー待ちイシューを選択してください",
        )
    }

    pub fn toast_cannot_approve_conflict(self, key: &str, preview: &str) -> String {
        match self.lang {
            Language::En => {
                format!(
                    "Cannot approve {key}: merge conflict in {preview} — press [r m] to resolve"
                )
            }
            Language::Ja => {
                format!("{key} を承認できません: {preview} でマージコンフリクト — [r m] で解消")
            }
        }
    }

    pub fn toast_cannot_create_pr_conflict(self, key: &str, preview: &str) -> String {
        match self.lang {
            Language::En => {
                format!(
                    "Cannot create PR for {key}: merge conflict in {preview} — press [r m] to resolve"
                )
            }
            Language::Ja => {
                format!(
                    "{key} の PR を作成できません: {preview} でマージコンフリクト — [r m] で解消"
                )
            }
        }
    }

    pub fn toast_cannot_run_review_conflict(self, key: &str, preview: &str) -> String {
        match self.lang {
            Language::En => {
                format!(
                    "Cannot run AI review for {key}: merge conflict in {preview} — press [r m] to resolve"
                )
            }
            Language::Ja => {
                format!(
                    "{key} の AI レビューを実行できません: {preview} でマージコンフリクト — [r m] で解消"
                )
            }
        }
    }

    pub const fn toast_select_sub_for_changes(self) -> &'static str {
        self.pick(
            "Select a Sub Issue to request changes",
            "修正依頼するサブイシューを選択してください",
        )
    }

    pub const fn toast_worker_already_running(self) -> &'static str {
        self.pick("Worker is already running", "ワーカーは既に実行中です")
    }

    pub fn toast_no_worker_or_changes(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("No worker session or changes yet for {key}"),
            Language::Ja => format!("{key} のワーカーセッションまたは変更がまだありません"),
        }
    }

    pub const fn toast_select_sub_for_conflicts(self) -> &'static str {
        self.pick(
            "Select a Sub Issue to resolve conflicts",
            "コンフリクトを解消するサブイシューを選択してください",
        )
    }

    pub fn toast_no_branch_or_worktree(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("No branch or worktree yet for {key}"),
            Language::Ja => format!("{key} のブランチまたはワークツリーがまだありません"),
        }
    }

    pub fn toast_no_linear_url(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("{key}: no Linear URL"),
            Language::Ja => format!("{key}: Linear URL がありません"),
        }
    }

    pub fn toast_demo_open_url(self, url: &str) -> String {
        match self.lang {
            Language::En => format!("Demo mode: would open {url}"),
            Language::Ja => format!("デモモード: {url} を開きます"),
        }
    }

    pub fn toast_no_browser_opener(self, url: &str) -> String {
        match self.lang {
            Language::En => format!("No browser opener found in PATH ({url})"),
            Language::Ja => format!("PATH にブラウザ起動コマンドが見つかりません ({url})"),
        }
    }

    pub const fn toast_select_sub_for_viewer(self) -> &'static str {
        self.pick(
            "Select a Sub Issue to open in review viewer",
            "レビュービューアで開くサブイシューを選択してください",
        )
    }

    pub fn toast_demo_open_pr_via(self, pr: &str, cmd: &str) -> String {
        match self.lang {
            Language::En => format!("Demo mode: would open {pr} via `{cmd}`"),
            Language::Ja => format!("デモモード: `{cmd}` で {pr} を開きます"),
        }
    }

    pub fn toast_demo_open_worktree_via(self, cmd: &str) -> String {
        match self.lang {
            Language::En => format!("Demo mode: would open worktree via `{cmd}`"),
            Language::Ja => format!("デモモード: `{cmd}` でワークツリーを開きます"),
        }
    }

    pub fn toast_opened_pr_in_rui(self, key: &str, detail: &str) -> String {
        let detail = detail.trim();
        match (self.lang, detail.is_empty()) {
            (Language::En, true) => format!("Opened {key} in rui"),
            (Language::En, false) => format!("Opened {key} in rui ({detail})"),
            (Language::Ja, true) => format!("{key} を rui で開きました"),
            (Language::Ja, false) => format!("{key} を rui で開きました ({detail})"),
        }
    }

    pub const fn toast_no_browser_or_gh(self) -> &'static str {
        self.pick(
            "No browser opener or `gh` found in PATH (set review.pr_viewer_command in config.toml)",
            "PATH にブラウザ起動コマンドも `gh` も見つかりません (config.toml で review.pr_viewer_command を設定してください)",
        )
    }

    pub fn toast_no_active_worktree_on_disk(self, key: &str) -> String {
        match self.lang {
            Language::En => {
                format!("No active worktree on disk for {key} (press [d] to inspect summary)")
            }
            Language::Ja => {
                format!(
                    "{key} のアクティブなワークツリーがディスク上にありません ([d] で概要を確認)"
                )
            }
        }
    }

    pub const fn toast_review_feedback_sent(self) -> &'static str {
        self.pick(
            "Review feedback sent — worker resumed",
            "レビューフィードバックを送信しました — ワーカーを再開します",
        )
    }

    pub fn toast_drafting_pr(self, draft: bool) -> String {
        match (self.lang, draft) {
            (Language::En, true) => "Parent agent drafting GitHub Draft PR...".into(),
            (Language::En, false) => "Parent agent drafting GitHub PR...".into(),
            (Language::Ja, true) => "親エージェントが GitHub Draft PR を下書き中...".into(),
            (Language::Ja, false) => "親エージェントが GitHub PR を下書き中...".into(),
        }
    }

    pub const fn toast_approved_merged(self) -> &'static str {
        self.pick("Approved & merged task", "タスクを承認・マージしました")
    }

    pub const fn toast_conflict_resolution_requested(self) -> &'static str {
        self.pick(
            "Conflict resolution requested — worker resumed",
            "コンフリクト解消を依頼しました — ワーカーを再開します",
        )
    }

    pub fn toast_opened(self, label: &str) -> String {
        match self.lang {
            Language::En => format!("Opened {label}"),
            Language::Ja => format!("{label} を開きました"),
        }
    }

    pub fn toast_failed_to_open(self, label: &str, err: impl std::fmt::Display) -> String {
        match self.lang {
            Language::En => format!("Failed to open {label}: {err}"),
            Language::Ja => format!("{label} を開けませんでした: {err}"),
        }
    }

    pub fn toast_opened_in_rex(self, label: &str) -> String {
        match self.lang {
            Language::En => format!("Opened {label} in Rex floating pane"),
            Language::Ja => format!("{label} を Rex フローティングペインで開きました"),
        }
    }

    pub fn toast_closed(self, label: &str) -> String {
        match self.lang {
            Language::En => format!("Closed {label}"),
            Language::Ja => format!("{label} を閉じました"),
        }
    }

    pub fn toast_exited_with_status(self, label: &str, code: &str) -> String {
        match self.lang {
            Language::En => format!("{label} exited with status {code}"),
            Language::Ja => format!("{label} がステータス {code} で終了しました"),
        }
    }

    pub fn toast_failed_to_launch(self, label: &str, err: impl std::fmt::Display) -> String {
        match self.lang {
            Language::En => format!("Failed to launch {label}: {err}"),
            Language::Ja => format!("{label} の起動に失敗しました: {err}"),
        }
    }

    pub const fn toast_heartbeat_triggered(self) -> &'static str {
        self.pick(
            "Supervisor heartbeat triggered",
            "統括ハートビートを実行しました",
        )
    }

    pub const fn toast_heartbeat_enabled(self) -> &'static str {
        self.pick(
            "Supervisor heartbeat enabled",
            "統括ハートビートを有効にしました",
        )
    }

    pub const fn toast_heartbeat_disabled(self) -> &'static str {
        self.pick(
            "Supervisor heartbeat disabled",
            "統括ハートビートを無効にしました",
        )
    }

    pub const fn toast_knowledge_consolidation_triggered(self) -> &'static str {
        self.pick(
            "Knowledge consolidation triggered",
            "知見の整理を実行しました",
        )
    }

    pub const fn toast_knowledge_consolidation_enabled(self) -> &'static str {
        self.pick(
            "Auto knowledge consolidation enabled",
            "知見の定期整理を有効にしました",
        )
    }

    pub const fn toast_knowledge_consolidation_disabled(self) -> &'static str {
        self.pick(
            "Auto knowledge consolidation disabled",
            "知見の定期整理を無効にしました",
        )
    }

    pub const fn toast_filters_cleared(self) -> &'static str {
        self.pick(
            "Cleared search and repository filter",
            "検索とリポジトリフィルタを解除しました",
        )
    }

    pub const fn toast_no_active_filters(self) -> &'static str {
        self.pick(
            "No active search or repository filter",
            "適用中の検索・リポジトリフィルタはありません",
        )
    }
}
