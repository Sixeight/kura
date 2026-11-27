use super::Text;
use kura_core::Language;

impl Text {
    // ── Tree view ─────────────────────────────────────────────────────────

    pub const fn tasks_title(self) -> &'static str {
        self.pick("Tasks", "タスク")
    }

    pub const fn badge_human(self) -> &'static str {
        self.pick("human  ", "要確認  ")
    }

    pub const fn badge_paused(self) -> &'static str {
        self.pick("paused  ", "一時停止  ")
    }

    pub const fn badge_muted(self) -> &'static str {
        self.pick("muted  ", "ミュート  ")
    }

    pub const fn badge_team_review(self) -> &'static str {
        self.pick("team  ", "チーム  ")
    }

    pub const fn badge_open_pr(self) -> &'static str {
        self.pick("open PR  ", "PR作成  ")
    }

    pub const fn badge_external(self) -> &'static str {
        self.pick("ext  ", "外部  ")
    }

    pub const fn badge_external_waiting(self) -> &'static str {
        self.pick("ext!  ", "外部要確認  ")
    }

    pub const fn status_review_muted(self) -> &'static str {
        self.pick("review muted", "レビューミュート中")
    }

    pub const fn status_team_review(self) -> &'static str {
        self.pick("team review", "チームレビュー待ち")
    }

    pub const fn status_open_pr(self) -> &'static str {
        self.pick("ready for PR", "PR 作成待ち")
    }

    pub const fn no_matching_tasks(self) -> &'static str {
        self.pick(
            "No tasks match the current filter.",
            "現在のフィルタに一致するタスクはありません。",
        )
    }

    pub const fn issue_kind_parent(self) -> &'static str {
        self.pick("Parent Issue", "親イシュー")
    }

    pub const fn issue_kind_sub(self) -> &'static str {
        self.pick("Sub Issue", "サブイシュー")
    }

    pub const fn press_s_to_start_parent(self) -> &'static str {
        self.pick(
            "→ Press s or Enter to start Parent Orchestrator (a r to refine spec)",
            "→ s または Enter で親オーケストレーターを開始 (a r で仕様検討)",
        )
    }

    pub const fn press_enter_to_answer(self) -> &'static str {
        self.pick(
            "Press Enter to answer / approve, or x to dismiss",
            "Enter で回答・承認、x で消去",
        )
    }

    pub const fn ready_for_review(self) -> &'static str {
        self.pick("◈ READY FOR REVIEW", "◈ レビュー待ち")
    }

    pub const fn review_muted_banner(self) -> &'static str {
        self.pick("◈ REVIEW MUTED", "◈ レビューミュート中")
    }

    pub const fn team_review_banner(self) -> &'static str {
        self.pick("◈ AWAITING TEAM REVIEW", "◈ チームレビュー待ち")
    }

    pub const fn open_pr_for_team_review_banner(self) -> &'static str {
        self.pick(
            "◈ OPEN PR FOR TEAM REVIEW",
            "◈ PR 作成待ち（チームレビュー）",
        )
    }

    pub const fn merge_conflict_banner(self) -> &'static str {
        self.pick("! MERGE CONFLICT", "! マージコンフリクト")
    }

    pub fn commits_and_files(self, commits: usize, files: usize) -> String {
        match self.lang {
            Language::En => format!("{commits} commit(s) · {files} file(s)  "),
            Language::Ja => format!("{commits} コミット · {files} ファイル  "),
        }
    }

    pub fn commits_count(self, commits: usize) -> String {
        match self.lang {
            Language::En => format!("{commits} commit(s)  "),
            Language::Ja => format!("{commits} コミット  "),
        }
    }

    pub fn more_items(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("(+{count} more)"),
            Language::Ja => format!("(他 {count} 件)"),
        }
    }

    pub fn conflicting_files_overview(self, preview: &str) -> String {
        match self.lang {
            Language::En => {
                format!("Conflicting files: {preview}  —  approve disabled until resolved")
            }
            Language::Ja => {
                format!("コンフリクト中のファイル: {preview}  —  解消するまで承認できません")
            }
        }
    }

    pub fn conflicting_files_inbox(self, preview: &str) -> String {
        match self.lang {
            Language::En => {
                format!("Conflicting files: {preview} — approve disabled until resolved")
            }
            Language::Ja => {
                format!("コンフリクト中のファイル: {preview} — 解消するまで承認できません")
            }
        }
    }

    pub const fn btn_review_menu(self) -> &'static str {
        self.pick("Review menu", "レビュー操作")
    }

    pub const fn btn_diff(self) -> &'static str {
        self.pick("Diff", "差分")
    }

    pub const fn btn_open_pr(self) -> &'static str {
        self.pick("Open PR", "PRを開く")
    }

    pub const fn btn_viewer(self) -> &'static str {
        self.pick("Viewer", "ビューア")
    }

    pub const fn btn_resolve_conflicts(self) -> &'static str {
        self.pick("Resolve conflicts", "コンフリクト解消")
    }

    pub const fn btn_create_pr(self) -> &'static str {
        self.pick("Create PR", "PR作成")
    }

    pub const fn btn_changes(self) -> &'static str {
        self.pick("Changes", "修正依頼")
    }

    pub const fn btn_request_changes(self) -> &'static str {
        self.pick("Request changes", "修正依頼")
    }

    pub const fn btn_approve_merge(self) -> &'static str {
        self.pick("Approve & merge", "承認・マージ")
    }

    pub const fn btn_approve(self) -> &'static str {
        self.pick("Approve", "承認")
    }

    pub const fn btn_mute_review(self) -> &'static str {
        self.pick("Mute", "ミュート")
    }

    pub const fn btn_unmute_review(self) -> &'static str {
        self.pick("Unmute", "ミュート解除")
    }

    pub const fn worker_report(self) -> &'static str {
        self.pick("Worker Report", "ワーカー報告")
    }

    pub const fn description(self) -> &'static str {
        self.pick("Description", "説明")
    }

    pub const fn parent_orchestrator(self) -> &'static str {
        self.pick("Parent Orchestrator", "親オーケストレーター")
    }

    pub fn wakes_count(self, count: u32) -> String {
        match self.lang {
            Language::En => format!("{count} wakes"),
            Language::Ja => format!("起動 {count} 回"),
        }
    }

    pub fn tok_total(self, tokens: u64) -> String {
        match self.lang {
            Language::En => format!("{tokens} tok total"),
            Language::Ja => format!("合計 {tokens} tok"),
        }
    }

    pub const fn last_wake(self) -> &'static str {
        self.pick("Last wake  ", "最終起動  ")
    }

    pub const fn latest_summary(self) -> &'static str {
        self.pick("Latest Summary", "最新サマリー")
    }

    pub const fn latest_message(self) -> &'static str {
        self.pick("Latest Message  ", "最新メッセージ  ")
    }

    pub const fn press_c_to_chat_parent(self) -> &'static str {
        self.pick(
            "(press c to chat with parent)",
            "(c で親エージェントと会話)",
        )
    }

    pub const fn press_c_to_send_parent_msg(self) -> &'static str {
        self.pick(
            "Press c to send a message to the Parent Orchestrator",
            "c で親オーケストレーターにメッセージを送信",
        )
    }

    pub const fn worker_session(self) -> &'static str {
        self.pick("Worker Session", "ワーカーセッション")
    }

    pub const fn label_usage(self) -> &'static str {
        self.pick("Usage     ", "使用量    ")
    }

    pub const fn label_model(self) -> &'static str {
        self.pick("Model     ", "モデル    ")
    }

    pub const fn label_worktree(self) -> &'static str {
        self.pick("Worktree  ", "ワークツリー ")
    }

    pub const fn recent_logs(self) -> &'static str {
        self.pick("Recent Logs  ", "最近のログ  ")
    }

    pub const fn press_l_for_full_stream(self) -> &'static str {
        self.pick("(press g l for full stream)", "(g l で全ログを表示)")
    }

    pub const fn waiting_parent_worker(self) -> &'static str {
        self.pick(
            "Not dispatched — the Parent Orchestrator dispatches a worker for this issue.",
            "未割り当て — 親オーケストレーターがこのイシューのワーカーを起動します。",
        )
    }

    pub const fn waiting_sub_worker(self) -> &'static str {
        self.pick(
            "Queued — waiting for the parent orchestrator to dispatch once dependencies clear.",
            "待機中 — 依存関係が解消され次第、親オーケストレーターが起動します。",
        )
    }

    pub const fn related_sub_event_stream(self) -> &'static str {
        self.pick(
            "Related Sub-Issue Event Stream",
            "関連サブイシューのイベント",
        )
    }

    pub const fn event_stream(self) -> &'static str {
        self.pick("Event Stream", "イベントストリーム")
    }

    pub const fn session_prefix(self) -> &'static str {
        self.pick("Session ", "セッション ")
    }

    pub const fn no_logs_yet(self) -> &'static str {
        self.pick("No logs yet.", "ログはまだありません。")
    }

    pub const fn issue_events(self) -> &'static str {
        self.pick("Issue Events", "イシューイベント")
    }

    pub fn parent_handoff_memo(self, key: &str) -> String {
        match self.lang {
            Language::En => format!("{key} Parent Handoff Memo  "),
            Language::Ja => format!("{key} 親引き継ぎメモ  "),
        }
    }

    pub const fn stateless_checkpoint_hint(self) -> &'static str {
        self.pick(
            "Stateless checkpoint — loaded fresh on each event-driven wake.",
            "ステートレスなチェックポイント — イベント駆動の起動ごとに新しく読み込まれます。",
        )
    }

    pub const fn summary(self) -> &'static str {
        self.pick("Summary", "サマリー")
    }

    pub const fn execution_plan(self) -> &'static str {
        self.pick("Execution Plan", "実行計画")
    }

    pub const fn recorded_decisions(self) -> &'static str {
        self.pick("Recorded Decisions", "記録された決定事項")
    }

    pub const fn no_decisions_yet(self) -> &'static str {
        self.pick(
            "  No decisions recorded yet.",
            "  決定事項はまだありません。",
        )
    }

    pub const fn messages_heading(self) -> &'static str {
        self.pick("Messages  ", "メッセージ  ")
    }

    pub const fn press_c_to_message_parent(self) -> &'static str {
        self.pick("(press c to message parent)", "(c で親にメッセージ)")
    }

    pub const fn no_messages_yet_indented(self) -> &'static str {
        self.pick("  No messages yet.", "  メッセージはまだありません。")
    }

    pub const fn queued_tag(self) -> &'static str {
        self.pick("  (queued)", "  (送信待ち)")
    }

    pub const fn no_parent_context(self) -> &'static str {
        self.pick(
            "No parent context available.",
            "親コンテキストはまだありません。",
        )
    }

    pub const fn select_sub_for_diff(self) -> &'static str {
        self.pick(
            "Select a Sub Issue to inspect its git diff, open an external viewer, create a PR, or approve.",
            "サブイシューを選択すると、git diff の確認・外部ビューア起動・PR作成・承認ができます。",
        )
    }

    pub fn failed_to_load_diff(self, err: &str) -> String {
        match self.lang {
            Language::En => format!("Failed to load diff: {err}"),
            Language::Ja => format!("差分の読み込みに失敗しました: {err}"),
        }
    }

    pub const fn older_daemon_tip(self) -> &'static str {
        self.pick(
            "Tip: if an older kura daemon is running, restart it with `kura daemon stop && kura`.",
            "ヒント: 古い kura デーモンが動いている場合は `kura daemon stop && kura` で再起動してください。",
        )
    }

    pub const fn loading_diff(self) -> &'static str {
        self.pick("Loading diff...", "差分を読み込み中...")
    }

    pub const fn older_daemon_fallback(self) -> &'static str {
        self.pick(
            "Older daemon detected — reading diff locally. Restart daemon (`kura daemon stop && kura`) for PR/Approve/Changes commands.",
            "古いデーモンを検出しました — 差分をローカルで読み込んでいます。PR/承認/修正依頼には `kura daemon stop && kura` で再起動してください。",
        )
    }

    pub const fn no_branch(self) -> &'static str {
        self.pick("(no branch)", "(ブランチなし)")
    }

    pub const fn uncommitted(self) -> &'static str {
        self.pick("uncommitted", "未コミット変更あり")
    }

    pub const fn github_ready_hint(self) -> &'static str {
        self.pick(
            "GitHub ready (r p to create PR)",
            "GitHub 連携可 (r p で PR 作成)",
        )
    }

    pub const fn local_review(self) -> &'static str {
        self.pick("Local review", "ローカルレビュー")
    }

    pub fn merge_conflict_with_base(self, base: &str, preview: &str) -> String {
        match self.lang {
            Language::En => format!("! Merge conflict with `{base}`: {preview}"),
            Language::Ja => format!("! `{base}` とのマージコンフリクト: {preview}"),
        }
    }

    pub const fn approve_disabled_conflict_hint(self) -> &'static str {
        self.pick(
            "Approve is disabled until conflicts are resolved — press [r m] to ask worker to resolve.",
            "コンフリクトが解消されるまで承認できません — [r m] でワーカーに解消を依頼してください。",
        )
    }

    pub const fn worktree_cleaned_up(self) -> &'static str {
        self.pick(
            "Worktree cleaned up after approval.",
            "承認後にワークツリーは削除されました。",
        )
    }

    pub const fn no_worktree_diff_yet(self) -> &'static str {
        self.pick(
            "No worktree diff available yet.",
            "ワークツリーの差分はまだありません。",
        )
    }

    pub const fn commits(self) -> &'static str {
        self.pick("Commits", "コミット")
    }

    pub fn changed_files(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("Changed Files ({count})"),
            Language::Ja => format!("変更ファイル ({count})"),
        }
    }

    pub const fn diff_heading(self) -> &'static str {
        self.pick("Diff", "差分")
    }

    pub const fn diff_truncated_hint(self) -> &'static str {
        self.pick(
            "… diff truncated — press [v] to inspect full diff in external viewer",
            "… 差分が省略されました — [v] で外部ビューアを開いて全体を確認してください",
        )
    }
}
