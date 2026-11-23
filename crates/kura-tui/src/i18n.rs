use crate::app::{DetailTab, UsageSortMode, ViewMode};
use kura_core::{
    AttentionSeverity, IssueStatus, Language, ParentMessageSender, ParentState, SessionRole,
    SessionStatus,
};

/// Typed UI string localizer backed by `kura_core::Language`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Text {
    lang: Language,
}

impl Text {
    pub const fn new(lang: Language) -> Self {
        Self { lang }
    }

    #[inline]
    const fn pick(self, en: &'static str, ja: &'static str) -> &'static str {
        match self.lang {
            Language::En => en,
            Language::Ja => ja,
        }
    }

    // ── Domain enums ──────────────────────────────────────────────────────

    pub const fn view_name(self, view: ViewMode) -> &'static str {
        match view {
            ViewMode::Tree => self.pick("Tree", "ツリー"),
            ViewMode::Inbox => self.pick("Inbox", "受信箱"),
            ViewMode::Board => self.pick("Board", "ボード"),
            ViewMode::Usage => self.pick("Usage", "使用量"),
            ViewMode::Settings => self.pick("Settings", "設定"),
        }
    }

    pub const fn detail_tab_label(self, tab: DetailTab) -> &'static str {
        match tab {
            DetailTab::Overview => self.pick("Overview", "概要"),
            DetailTab::Logs => self.pick("Logs", "ログ"),
            DetailTab::ParentMemo => self.pick("Parent Memo", "親メモ"),
            DetailTab::Diff => self.pick("Diff", "差分"),
        }
    }

    pub const fn issue_status(self, status: IssueStatus) -> &'static str {
        match status {
            IssueStatus::Backlog => self.pick("Backlog", "バックログ"),
            IssueStatus::Ready => self.pick("Ready", "待機中"),
            IssueStatus::InProgress => self.pick("Running", "実行中"),
            IssueStatus::WaitingHuman => self.pick("Needs Human", "要確認"),
            IssueStatus::InReview => self.pick("In Review", "レビュー待ち"),
            IssueStatus::Done => self.pick("Done", "完了"),
            IssueStatus::Archived => self.pick("Archived", "アーカイブ"),
            IssueStatus::Failed => self.pick("Failed", "失敗"),
        }
    }

    pub const fn session_status(self, status: SessionStatus) -> &'static str {
        match status {
            SessionStatus::Queued => self.pick("Queued", "待機中"),
            SessionStatus::Running => self.pick("Running", "実行中"),
            SessionStatus::WaitingHuman => self.pick("Waiting Human", "確認待ち"),
            SessionStatus::Paused => self.pick("Paused", "一時停止"),
            SessionStatus::Completed => self.pick("Completed", "完了"),
            SessionStatus::Failed => self.pick("Failed", "失敗"),
        }
    }

    pub const fn session_role(self, role: SessionRole) -> &'static str {
        match role {
            SessionRole::ParentOrchestrator => self.pick("Parent", "親"),
            SessionRole::SubWorker => self.pick("Worker", "ワーカー"),
            SessionRole::Reviewer => self.pick("Reviewer", "レビュアー"),
        }
    }

    pub const fn parent_state(self, state: ParentState) -> &'static str {
        match state {
            ParentState::Idle => self.pick("Idle", "未起動"),
            ParentState::Sleeping => self.pick("Sleeping (0 tok/s)", "待機中 (0 tok/s)"),
            ParentState::Awake => self.pick("Awake (One-shot)", "稼働中 (ワンショット)"),
            ParentState::WaitingHuman => self.pick("Waiting Human", "確認待ち"),
            ParentState::Completed => self.pick("Completed", "完了"),
        }
    }

    pub const fn attention_severity(self, sev: AttentionSeverity) -> &'static str {
        match sev {
            AttentionSeverity::Blocker => self.pick("BLOCKER", "ブロッカー"),
            AttentionSeverity::Approval => self.pick("APPROVAL", "承認待ち"),
            AttentionSeverity::Decision => self.pick("DECISION", "意思決定"),
        }
    }

    pub const fn sender_label(self, sender: ParentMessageSender) -> &'static str {
        match sender {
            ParentMessageSender::Operator => self.pick("You", "あなた"),
            ParentMessageSender::Parent => self.pick("Parent", "親"),
        }
    }

    pub const fn linear_priority(self, priority: i32) -> Option<&'static str> {
        match priority {
            1 => Some(self.pick("Urgent", "緊急")),
            2 => Some(self.pick("High", "高")),
            3 => Some(self.pick("Medium", "中")),
            4 => Some(self.pick("Low", "低")),
            _ => None,
        }
    }

    pub const fn usage_sort(self, mode: UsageSortMode) -> &'static str {
        match mode {
            UsageSortMode::Tokens => self.pick("tokens", "トークン"),
            UsageSortMode::Cost => self.pick("cost", "コスト"),
            UsageSortMode::Sessions => self.pick("sessions", "セッション"),
        }
    }

    // ── Header & Footer ───────────────────────────────────────────────────

    pub const fn header_repo(self) -> &'static str {
        self.pick("repo ", "リポジトリ ")
    }

    pub const fn all_repos(self) -> &'static str {
        self.pick("All Repos", "全リポジトリ")
    }

    pub const fn header_backlog_hidden(self) -> &'static str {
        self.pick("backlog hidden", "Backlog非表示")
    }

    pub const fn header_parent(self) -> &'static str {
        self.pick("parent ", "親 ")
    }

    pub fn header_parent_awake(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("{count} awake"),
            Language::Ja => format!("{count} 稼働中"),
        }
    }

    pub fn header_parent_sleep(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("{count} sleep"),
            Language::Ja => format!("{count} 待機"),
        }
    }

    pub const fn header_workers(self) -> &'static str {
        self.pick("workers ", "ワーカー ")
    }

    pub fn header_needs_human(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("! {count} needs human"),
            Language::Ja => format!("! {count} 要確認"),
        }
    }

    pub fn header_review(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("◈ {count} review"),
            Language::Ja => format!("◈ {count} レビュー"),
        }
    }

    pub const fn header_clear(self) -> &'static str {
        self.pick("clear", "問題なし")
    }

    pub const fn header_daemon_disconnected(self) -> &'static str {
        self.pick("  |  daemon disconnected", "  |  デーモン切断")
    }

    pub const fn header_daemon_outdated(self) -> &'static str {
        self.pick("  |  daemon outdated", "  |  デーモン旧版")
    }

    pub const fn header_syncing(self) -> &'static str {
        self.pick("  |  syncing...", "  |  同期中...")
    }

    pub const fn action_clear(self) -> &'static str {
        self.pick("clear", "解除")
    }

    pub const fn action_search(self) -> &'static str {
        self.pick("search", "検索")
    }

    pub const fn action_view(self) -> &'static str {
        self.pick("view", "画面")
    }

    pub const fn action_move(self) -> &'static str {
        self.pick("move", "移動")
    }

    pub const fn action_tab(self) -> &'static str {
        self.pick("tab", "タブ")
    }

    pub const fn action_select(self) -> &'static str {
        self.pick("select", "選択")
    }

    pub const fn action_column(self) -> &'static str {
        self.pick("column", "列")
    }

    pub const fn action_card(self) -> &'static str {
        self.pick("card", "カード")
    }

    pub const fn action_resolve(self) -> &'static str {
        self.pick("resolve", "回答")
    }

    pub const fn action_dismiss(self) -> &'static str {
        self.pick("dismiss", "消去")
    }

    pub const fn action_start(self) -> &'static str {
        self.pick("start", "開始")
    }

    pub const fn action_todo(self) -> &'static str {
        self.pick("todo", "Todo化")
    }

    pub const fn action_conflicts(self) -> &'static str {
        self.pick("conflicts", "コンフリクト")
    }

    pub const fn action_diff(self) -> &'static str {
        self.pick("diff", "差分")
    }

    pub const fn action_scroll(self) -> &'static str {
        self.pick("scroll", "スクロール")
    }

    pub const fn action_open_pr(self) -> &'static str {
        self.pick("open PR", "PRを開く")
    }

    pub const fn action_viewer(self) -> &'static str {
        self.pick("viewer", "ビューア")
    }

    pub const fn action_pr(self) -> &'static str {
        self.pick("PR", "PR")
    }

    pub const fn action_create_pr_lower(self) -> &'static str {
        self.pick("create PR", "PR作成")
    }

    pub const fn action_resolve_conflicts_lower(self) -> &'static str {
        self.pick("resolve conflicts", "コンフリクト解消")
    }

    pub const fn action_changes(self) -> &'static str {
        self.pick("changes", "修正依頼")
    }

    pub const fn action_approve(self) -> &'static str {
        self.pick("approve", "承認")
    }

    pub const fn action_approve_merge_lower(self) -> &'static str {
        self.pick("approve & merge", "承認・マージ")
    }

    pub const fn action_pause(self) -> &'static str {
        self.pick("pause", "一時停止")
    }

    pub const fn action_resume(self) -> &'static str {
        self.pick("resume", "再開")
    }

    pub const fn action_attach(self) -> &'static str {
        self.pick("attach", "接続")
    }

    pub const fn action_msg(self) -> &'static str {
        self.pick("msg", "メッセージ")
    }

    pub const fn action_fold(self) -> &'static str {
        self.pick("fold", "開閉")
    }

    pub const fn action_repo(self) -> &'static str {
        self.pick("repo", "リポジトリ")
    }

    pub const fn action_sync(self) -> &'static str {
        self.pick("sync", "同期")
    }

    pub const fn action_sort(self) -> &'static str {
        self.pick("sort", "並び替え")
    }

    pub const fn action_archived(self) -> &'static str {
        self.pick("archived", "アーカイブ")
    }

    pub const fn action_worker(self) -> &'static str {
        self.pick("worker", "ワーカー")
    }

    pub const fn action_help(self) -> &'static str {
        self.pick("help", "ヘルプ")
    }

    pub const fn action_quit(self) -> &'static str {
        self.pick("quit", "終了")
    }

    pub const fn search_input_hint(self) -> &'static str {
        self.pick("   ⏎ apply   esc clear", "   ⏎ 適用   esc 解除")
    }

    pub const fn mode_demo(self) -> &'static str {
        self.pick("linear · demo", "linear · デモ")
    }

    pub const fn mode_live(self) -> &'static str {
        self.pick("linear · live", "linear · ライブ")
    }

    pub fn mode_daemon(self, pid: u32) -> String {
        match self.lang {
            Language::En => format!("daemon · pid {pid}"),
            Language::Ja => format!("デーモン · pid {pid}"),
        }
    }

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
            "→ Press s or Enter to start Parent Orchestrator",
            "→ s または Enter で親オーケストレーターを開始",
        )
    }

    pub const fn press_enter_to_answer(self) -> &'static str {
        self.pick(
            "Press Enter or a to answer / approve, or x to dismiss",
            "Enter または a で回答・承認、x で消去",
        )
    }

    pub const fn ready_for_review(self) -> &'static str {
        self.pick("◈ READY FOR REVIEW", "◈ レビュー待ち")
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
        self.pick("(press L for full stream)", "(L で全ログを表示)")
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
            "GitHub ready (P to create PR)",
            "GitHub 連携可 (P で PR 作成)",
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
            "Approve is disabled until conflicts are resolved — press [M] to ask worker to resolve.",
            "コンフリクトが解消されるまで承認できません — [M] でワーカーに解消を依頼してください。",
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

    // ── Inbox view ────────────────────────────────────────────────────────

    pub fn attention_inbox_title(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("Attention Inbox ({count})"),
            Language::Ja => format!("確認待ち受信箱 ({count})"),
        }
    }

    pub const fn inbox_clear_title(self) -> &'static str {
        self.pick(
            "Inbox clear — no pending decisions or reviews",
            "確認待ちはありません — 判断待ちやレビュー待ちは 0 件です",
        )
    }

    pub const fn inbox_clear_subtitle(self) -> &'static str {
        self.pick(
            "Agents are running autonomously. Press 1 for Tree view to inspect progress and parent memos.",
            "エージェントは自律的に稼働中です。1 キーでツリー画面に戻り、進捗や親メモを確認できます。",
        )
    }

    pub const fn card_badge_conflict(self) -> &'static str {
        self.pick("! CONFLICT ", "! コンフリクト ")
    }

    pub const fn card_badge_review(self) -> &'static str {
        self.pick("◈ REVIEW   ", "◈ レビュー ")
    }

    pub const fn question(self) -> &'static str {
        self.pick("Question", "質問")
    }

    pub const fn context(self) -> &'static str {
        self.pick("Context", "背景")
    }

    pub const fn options_heading(self) -> &'static str {
        self.pick("Options  ", "選択肢  ")
    }

    pub const fn options_plain(self) -> &'static str {
        self.pick("Options", "選択肢")
    }

    pub const fn press_enter_or_a_to_answer(self) -> &'static str {
        self.pick(
            "(Enter/a: answer · x: dismiss)",
            "(Enter/a: 回答 · x: 消去)",
        )
    }

    pub const fn decision_details_title(self) -> &'static str {
        self.pick(" Decision Details ", " 判断の詳細 ")
    }

    pub const fn review_details_title(self) -> &'static str {
        self.pick(" Review Details ", " レビュー詳細 ")
    }

    pub const fn sessions_title(self) -> &'static str {
        self.pick(" Sessions ", " セッション ")
    }

    pub const fn activity_title(self) -> &'static str {
        self.pick(" Activity ", " アクティビティ ")
    }

    pub const fn sessions_table_headers(self) -> [&'static str; 11] {
        match self.lang {
            Language::En => [
                "Issue", "Repo", "Role", "Harness", "Model", "Effort", "Status", "Prog", "Time",
                "Tok", "Activity",
            ],
            Language::Ja => [
                "イシュー",
                "リポジトリ",
                "役割",
                "ハーネス",
                "モデル",
                "強度",
                "状態",
                "進捗",
                "経過",
                "消費",
                "アクティビティ",
            ],
        }
    }

    // ── Live progress ─────────────────────────────────────────────────────

    pub fn live_activity_title(self, count: usize) -> String {
        match self.lang {
            Language::En => format!(" Live ({count}) "),
            Language::Ja => format!(" 稼働中 ({count}) "),
        }
    }

    pub const fn live_badge(self) -> &'static str {
        "LIVE"
    }

    pub fn scrolled_badge(self, lines: u16) -> String {
        format!("↑ +{lines}")
    }

    pub fn tools_count(self, count: usize) -> String {
        match self.lang {
            Language::En => {
                if count == 1 {
                    "1 tool".into()
                } else {
                    format!("{count} tools")
                }
            }
            Language::Ja => format!("{count} ツール"),
        }
    }

    pub const fn activity_age_live(self) -> &'static str {
        self.pick("live", "稼働中")
    }

    pub fn activity_age_ago(self, elapsed: &str) -> String {
        match self.lang {
            Language::En => format!("{elapsed} ago"),
            Language::Ja => format!("{elapsed}前"),
        }
    }

    pub const fn label_now(self) -> &'static str {
        self.pick("Now       ", "実行中    ")
    }

    pub const fn parent_running_stream(self) -> &'static str {
        self.pick("Parent Orchestrator Stream", "親オーケストレーター ログ")
    }

    // ── Board view ────────────────────────────────────────────────────────

    pub const fn board_col_needs_human(self) -> &'static str {
        self.pick("Needs Human", "要確認")
    }

    pub const fn board_col_queued(self) -> &'static str {
        self.pick("Queued", "待機中")
    }

    pub const fn board_col_running(self) -> &'static str {
        self.pick("Running", "実行中")
    }

    pub const fn board_col_done_review(self) -> &'static str {
        self.pick("Done / Review", "完了 / レビュー")
    }

    pub const fn board_empty(self) -> &'static str {
        self.pick("  Empty", "  なし")
    }

    pub const fn board_badge_done(self) -> &'static str {
        self.pick("  done", "  完了")
    }

    pub const fn board_badge_conflict(self) -> &'static str {
        self.pick("  ! conflict", "  ! コンフリクト")
    }

    pub const fn board_badge_review(self) -> &'static str {
        self.pick("  review", "  レビュー")
    }

    pub const fn board_badge_paused(self) -> &'static str {
        self.pick("  paused", "  一時停止")
    }

    pub const fn board_badge_waiting(self) -> &'static str {
        self.pick("  waiting", "  待機中")
    }

    // ── Usage view ────────────────────────────────────────────────────────

    pub const fn usage_total_consumption(self) -> &'static str {
        self.pick(" Total Consumption ", " 総消費量 ")
    }

    pub const fn usage_worker_vs_parent(self) -> &'static str {
        self.pick(" Worker vs Parent ", " ワーカー vs 親 ")
    }

    pub const fn usage_breakdown_title(self) -> &'static str {
        self.pick(" Breakdown (cr/cw/out/in) ", " 内訳 (cr/cw/out/in) ")
    }

    pub const fn usage_scope_all_issues(self) -> &'static str {
        self.pick("all issues", "全イシュー")
    }

    pub const fn usage_scope_active_only(self) -> &'static str {
        self.pick("active only", "アクティブのみ")
    }

    pub const fn usage_scope_short_all(self) -> &'static str {
        self.pick("all", "全て")
    }

    pub const fn usage_scope_short_active(self) -> &'static str {
        self.pick("active", "アクティブ")
    }

    pub fn usage_issues_count(self, n: usize) -> String {
        match self.lang {
            Language::En => format!("{n} issues"),
            Language::Ja => format!("{n} イシュー"),
        }
    }

    pub fn usage_sessions_count(self, n: usize) -> String {
        match self.lang {
            Language::En => format!("{n} sessions"),
            Language::Ja => format!("{n} セッション"),
        }
    }

    pub fn usage_cache_read_scope(self, pct: u64, scope: &str) -> String {
        match self.lang {
            Language::En => format!("cache read {pct}%  ·  {scope}"),
            Language::Ja => format!("キャッシュ読込 {pct}%  ·  {scope}"),
        }
    }

    pub fn usage_legacy_scope(self, scope: &str) -> String {
        match self.lang {
            Language::En => format!("legacy totals only  ·  {scope}"),
            Language::Ja => format!("合算値のみ  ·  {scope}"),
        }
    }

    pub fn usage_worker_line(self, tok: &str, pct: u64, runs: usize) -> String {
        match self.lang {
            Language::En => format!("Worker  {tok:>6} ({pct:>2}%) · {runs} runs"),
            Language::Ja => format!("ワーカー {tok:>6} ({pct:>2}%) · {runs} 回"),
        }
    }

    pub fn usage_parent_line(self, tok: &str, pct: u64, wakes: usize) -> String {
        match self.lang {
            Language::En => format!("Parent  {tok:>6} ({pct:>2}%) · {wakes} wakes"),
            Language::Ja => format!("親       {tok:>6} ({pct:>2}%) · {wakes} 回起動"),
        }
    }

    pub fn usage_by_issue(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("Usage by Issue ({count})"),
            Language::Ja => format!("イシュー別使用量 ({count})"),
        }
    }

    pub fn usage_sort_and_scope(self, sort: &str, scope: &str) -> String {
        match self.lang {
            Language::En => format!("  ·  sort: {sort}  ·  {scope} "),
            Language::Ja => format!("  ·  並び: {sort}  ·  {scope} "),
        }
    }

    pub const fn usage_empty(self) -> &'static str {
        self.pick(
            "No recorded token usage for the current filter.",
            "現在のフィルタに該当するトークン使用量はありません。",
        )
    }

    pub const fn usage_detail_title(self) -> &'static str {
        self.pick("Issue Breakdown & Sessions", "イシュー内訳とセッション")
    }

    pub const fn usage_select_issue_hint(self) -> &'static str {
        self.pick(
            "Select an issue on the left to inspect its token breakdown.",
            "左の一覧からイシューを選択するとトークン内訳を表示します。",
        )
    }

    pub const fn usage_total_label(self) -> &'static str {
        self.pick("Total   ", "合計    ")
    }

    pub const fn usage_cost_label(self) -> &'static str {
        self.pick("   Cost ", "   コスト ")
    }

    pub const fn usage_role_label(self) -> &'static str {
        self.pick("Role    ", "役割    ")
    }

    pub fn usage_role_detail(
        self,
        worker_tok: &str,
        worker_runs: usize,
        parent_tok: &str,
        parent_wakes: usize,
    ) -> String {
        match self.lang {
            Language::En => format!(
                "Worker {worker_tok} ({worker_runs} runs)  ·  Parent {parent_tok} ({parent_wakes} wakes)"
            ),
            Language::Ja => format!(
                "ワーカー {worker_tok} ({worker_runs} 回)  ·  親 {parent_tok} ({parent_wakes} 回起動)"
            ),
        }
    }

    pub const fn usage_legacy_detail_note(self) -> &'static str {
        self.pick(
            "Detailed breakdown recorded on new sessions (legacy total shown above).",
            "詳細な内訳は新しいセッションから記録されます（上には合算値を表示しています）。",
        )
    }

    pub const fn usage_no_individual_sessions(self) -> &'static str {
        self.pick(
            "No individual session records (parent context aggregate only).",
            "個別のセッション記録はありません（親コンテキストの合算のみ）。",
        )
    }

    pub const fn usage_sessions_headers(self) -> [&'static str; 7] {
        match self.lang {
            Language::En => [
                "Role", "Harness", "Model", "Status", "Tokens", "Cost", "Started",
            ],
            Language::Ja => [
                "役割",
                "ハーネス",
                "モデル",
                "状態",
                "トークン",
                "コスト",
                "開始",
            ],
        }
    }

    // ── Modals ────────────────────────────────────────────────────────────

    pub const fn modal_attention_title(self) -> &'static str {
        self.pick(" Human Decision / Approval ", " 判断・承認 ")
    }

    pub const fn modal_custom_reply(self) -> &'static str {
        self.pick("Custom Reply", "自由入力で回答")
    }

    pub const fn hint_send(self) -> &'static str {
        self.pick(" send   ", " 送信   ")
    }

    pub const fn hint_clear(self) -> &'static str {
        self.pick(" clear   ", " クリア   ")
    }

    pub const fn hint_back_to_options(self) -> &'static str {
        self.pick(" back to options", " 選択肢に戻る")
    }

    pub const fn hint_select(self) -> &'static str {
        self.pick(" select   ", " 選択   ")
    }

    pub const fn hint_submit(self) -> &'static str {
        self.pick(" submit   ", " 決定   ")
    }

    pub const fn hint_confirm(self) -> &'static str {
        self.pick(" confirm   ", " 確定   ")
    }

    pub const fn hint_custom_reply(self) -> &'static str {
        self.pick(" custom reply   ", " 自由入力   ")
    }

    pub const fn hint_dismiss(self) -> &'static str {
        self.pick(" dismiss   ", " 消去   ")
    }

    pub const fn hint_cancel(self) -> &'static str {
        self.pick(" cancel", " キャンセル")
    }

    pub const fn hint_scroll(self) -> &'static str {
        self.pick(" scroll   ", " スクロール   ")
    }

    pub const fn hint_close(self) -> &'static str {
        self.pick(" close", " 閉じる")
    }

    pub fn modal_parent_message_title(self, key: &str) -> String {
        match self.lang {
            Language::En => format!(" Message Parent Agent — {key} "),
            Language::Ja => format!(" 親エージェントへメッセージ — {key} "),
        }
    }

    pub const fn no_messages_yet(self) -> &'static str {
        self.pick("No messages yet.", "メッセージはまだありません。")
    }

    pub const fn parent_message_empty_hint(self) -> &'static str {
        self.pick(
            "Send instructions, priority changes, or questions to the Parent Orchestrator.",
            "親オーケストレーターへ指示・優先度変更・質問を送信できます。",
        )
    }

    pub const fn parent_evaluating(self) -> &'static str {
        self.pick(
            "Parent orchestrator is evaluating...",
            "親オーケストレーターが処理中...",
        )
    }

    pub const fn worktree_branch_placeholder(self) -> &'static str {
        self.pick("(worktree branch)", "(ワークツリーブランチ)")
    }

    pub const fn branch_placeholder(self) -> &'static str {
        self.pick("(branch)", "(ブランチ)")
    }

    pub const fn modal_create_pr_title(self) -> &'static str {
        self.pick(
            " Create GitHub Pull Request ",
            " GitHub Pull Request を作成 ",
        )
    }

    pub const fn modal_create_pr_prompt(self) -> &'static str {
        self.pick(
            "Ask the Parent Agent to draft the PR title & body (following repo conventions), push the branch, and open a GitHub PR?",
            "親エージェントにリポジトリ規約に沿った PR タイトル・本文の下書き、ブランチの push、GitHub PR の作成を依頼しますか？",
        )
    }

    pub const fn modal_create_pr_options(self) -> [&'static str; 2] {
        match self.lang {
            Language::En => ["Create Draft PR (recommended)", "Create Ready PR"],
            Language::Ja => ["Draft PR を作成 (推奨)", "Ready PR を作成"],
        }
    }

    pub fn modal_approve_pr_desc(self, pr: &str, key: &str) -> String {
        match self.lang {
            Language::En => format!(
                "Merge GitHub PR ({pr}) via `gh pr merge` (or finish if already merged), \
                 clean up worktree, and mark {key} Done."
            ),
            Language::Ja => format!(
                "GitHub PR ({pr}) を `gh pr merge` でマージ（マージ済みなら完了処理）し、\
                 ワークツリーを削除して {key} を完了にします。"
            ),
        }
    }

    pub fn modal_approve_local_desc(
        self,
        branch: &str,
        base: &str,
        strategy: &str,
        key: &str,
    ) -> String {
        match self.lang {
            Language::En => format!(
                "Merge local branch `{branch}` into `{base}` (strategy: {strategy}), \
                 clean up worktree, and mark {key} Done."
            ),
            Language::Ja => format!(
                "ローカルブランチ `{branch}` を `{base}` にマージ（方式: {strategy}）し、\
                 ワークツリーを削除して {key} を完了にします。"
            ),
        }
    }

    pub const fn modal_approve_no_pr_warn_title(self) -> &'static str {
        self.pick(
            "! WARNING: GitHub remote detected, but no PR exists yet.",
            "! 警告: GitHub リモートが検出されましたが、PR がまだ作成されていません。",
        )
    }

    pub fn modal_approve_no_pr_warn_body(self, base: &str) -> String {
        match self.lang {
            Language::En => format!(
                "Approving now merges directly into local `{base}` without a PR or CI checks."
            ),
            Language::Ja => format!(
                "このまま承認すると PR や CI チェックを経ずにローカルの `{base}` へ直接マージされます。"
            ),
        }
    }

    pub fn modal_approve_options(self, warn_no_pr: bool, base: &str) -> Vec<String> {
        match (self.lang, warn_no_pr) {
            (Language::En, true) => vec![
                format!("Merge locally into `{base}` without PR"),
                "Create Draft PR instead".into(),
                "Cancel".into(),
            ],
            (Language::En, false) => vec!["Approve & Merge".into(), "Cancel".into()],
            (Language::Ja, true) => vec![
                format!("PR なしでローカルの `{base}` にマージ"),
                "代わりに Draft PR を作成".into(),
                "キャンセル".into(),
            ],
            (Language::Ja, false) => vec!["承認してマージ".into(), "キャンセル".into()],
        }
    }

    pub const fn modal_approve_without_pr_title(self) -> &'static str {
        self.pick(" Approve Without PR? ", " PR なしで承認しますか？ ")
    }

    pub const fn modal_approve_title(self) -> &'static str {
        self.pick(" Approve & Merge Task ", " タスクを承認・マージ ")
    }

    pub const fn modal_request_changes_title(self) -> &'static str {
        self.pick(" Request Changes ", " 修正を依頼 ")
    }

    pub const fn modal_request_changes_prompt(self) -> &'static str {
        self.pick(
            "Enter review feedback to send back to the worker (resumes via claude --resume):",
            "ワーカーに返すレビューフィードバックを入力してください (claude --resume で再開します):",
        )
    }

    pub const fn hint_send_resume_worker(self) -> &'static str {
        self.pick(" send & resume worker   ", " 送信してワーカーを再開   ")
    }

    pub fn modal_conflict_files_header(self, base: &str, count: usize) -> String {
        match self.lang {
            Language::En => format!("! Merge conflict with `{base}` in {count} file(s):"),
            Language::Ja => format!("! `{base}` とのマージコンフリクト ({count} ファイル):"),
        }
    }

    pub fn modal_no_local_conflict(self, base: &str) -> String {
        match self.lang {
            Language::En => format!(
                "No local conflict detected against `{base}` right now (useful if the remote PR has conflicts with `origin/{base}`)."
            ),
            Language::Ja => format!(
                "現時点で `{base}` とのローカルコンフリクトは検出されませんでした（リモート PR が `origin/{base}` と競合している場合に使えます）。"
            ),
        }
    }

    pub fn modal_resolve_conflicts_prompt(self, target_ref: &str, branch: &str) -> String {
        match self.lang {
            Language::En => format!(
                "Resume the worker (`claude --resume`) to merge `{target_ref}` into `{branch}`, resolve conflicts cleanly, run tests, and commit?"
            ),
            Language::Ja => format!(
                "ワーカーを再開 (`claude --resume`) して `{target_ref}` を `{branch}` にマージし、コンフリクト解消・テスト実行・コミットを行わせますか？"
            ),
        }
    }

    pub fn modal_resolve_conflicts_options(self, target_ref: &str) -> [String; 2] {
        match self.lang {
            Language::En => [
                format!("Ask worker to resolve conflicts against `{target_ref}`"),
                "Cancel".into(),
            ],
            Language::Ja => [
                format!("ワーカーに `{target_ref}` とのコンフリクト解消を依頼"),
                "キャンセル".into(),
            ],
        }
    }

    pub const fn modal_conflict_title(self, has_conflicts: bool) -> &'static str {
        if has_conflicts {
            self.pick(
                " Merge Conflict — Ask Worker to Resolve ",
                " マージコンフリクト — ワーカーに解消を依頼 ",
            )
        } else {
            self.pick(
                " Sync Base / Resolve Conflicts ",
                " ベース同期 / コンフリクト解消 ",
            )
        }
    }

    pub const fn modal_help_title(self) -> &'static str {
        self.pick(" Help ", " ヘルプ ")
    }

    pub const fn modal_notifications_title(self) -> &'static str {
        self.pick(" Notifications ", " 通知 ")
    }

    pub const fn modal_notifications_empty(self) -> &'static str {
        self.pick("No notifications yet", "通知はまだありません")
    }

    pub const fn modal_notifications_hint(self) -> &'static str {
        self.pick("j/k scroll · esc close", "j/k スクロール · esc で閉じる")
    }

    pub const fn modal_help_heading(self) -> &'static str {
        self.pick("kura — Keybindings", "kura — キー操作一覧")
    }

    pub const fn modal_help_or(self) -> &'static str {
        self.pick(" or ", " または ")
    }

    pub const fn modal_help_to_close(self) -> &'static str {
        self.pick(" to close", " で閉じる")
    }

    pub const fn help_bindings(self) -> [(&'static str, &'static str); 32] {
        match self.lang {
            Language::En => [
                (
                    "1-5 / , / Tab",
                    "Switch view (Tree / Inbox / Board / Usage / Settings)",
                ),
                ("r / R", "Cycle repo filter / Sync Linear issues"),
                ("b", "Show / hide Backlog issues"),
                ("j / k  (↑ / ↓)", "Move selection"),
                ("gg / G", "Jump to top / bottom"),
                ("Ctrl+d / Ctrl+u", "Move half-page down / up"),
                ("{ / }", "Jump to previous / next parent group"),
                ("Space", "Fold / unfold parent issue group"),
                ("/  (esc)", "Search tasks by key or title (clear)"),
                ("h / l  (← / →)", "Switch detail tab / Board column"),
                ("o / L / m / d", "Jump to Overview / Logs / Memo / Diff"),
                ("J / K", "Scroll Diff tab down / up"),
                (
                    "Click / Wheel",
                    "Select row, view, or tab / Move or scroll Diff",
                ),
                ("v / V", "Open review viewer / Run AI review agent"),
                ("O", "Open issue in Linear (browser)"),
                ("P", "Create GitHub PR for Sub Issue (manual)"),
                ("C", "Request changes (resume worker with feedback)"),
                ("M", "Ask worker to resolve merge conflicts"),
                ("A", "Approve & merge Sub Issue (PR or local)"),
                ("Enter / a", "Resolve decision (or start Ready parent)"),
                ("x", "Dismiss pending attention notification"),
                ("T", "Move Backlog issue to Todo"),
                ("s", "Start selected issue (parent or sub-issue)"),
                ("S", "Split parent issue into Sub Issues & run"),
                ("w", "Wake parent orchestrator (one-shot)"),
                ("c", "Message parent orchestrator agent"),
                ("p", "Pause / resume selected worker"),
                ("t", "Attach to worker's agent session"),
                ("W", "Switch worker harness, model, and effort"),
                ("n", "Notification history"),
                ("Q / Ctrl+C", "Quit"),
                ("?", "Toggle this help"),
            ],
            Language::Ja => [
                (
                    "1-5 / , / Tab",
                    "画面切替 (ツリー / 受信箱 / ボード / 使用量 / 設定)",
                ),
                ("r / R", "リポジトリフィルタ切替 / Linear 同期"),
                ("b", "Backlog イシューの表示・非表示切替"),
                ("j / k  (↑ / ↓)", "選択を移動"),
                ("gg / G", "先頭 / 末尾へジャンプ"),
                ("Ctrl+d / Ctrl+u", "半ページ下 / 上へ移動"),
                ("{ / }", "前 / 次の親グループへジャンプ"),
                ("Space", "親イシューグループの開閉"),
                ("/  (esc)", "キーやタイトルでタスクを検索 (解除)"),
                ("h / l  (← / →)", "詳細タブ切替 / ボード列移動"),
                ("o / L / m / d", "概要 / ログ / 親メモ / 差分タブへ移動"),
                ("J / K", "差分タブを下 / 上へスクロール"),
                (
                    "Click / Wheel",
                    "行・画面・タブを選択 / 移動・差分スクロール",
                ),
                ("v / V", "レビュービューアを開く / AI レビュー実行"),
                ("O", "イシューを Linear で開く (ブラウザ)"),
                ("P", "サブイシューの GitHub PR を作成 (手動)"),
                ("C", "修正依頼 (フィードバック付きでワーカー再開)"),
                ("M", "ワーカーにマージコンフリクト解消を依頼"),
                ("A", "サブイシューを承認・マージ (PR / ローカル)"),
                ("Enter / a", "判断に回答 (待機中の親なら開始)"),
                ("x", "確認待ち通知を消去"),
                ("T", "Backlog イシューを Todo へ移動"),
                ("s", "選択中のイシューを開始 (親・サブ)"),
                ("S", "親イシューをサブイシューに分割して実行"),
                ("w", "親オーケストレーターを起動 (ワンショット)"),
                ("c", "親オーケストレーターへメッセージ送信"),
                ("p", "選択中のワーカーを一時停止・再開"),
                ("t", "ワーカーのエージェントセッションに接続"),
                ("W", "ワーカーのハーネス・モデル・強度を切替"),
                ("n", "通知の履歴"),
                ("Q / Ctrl+C", "終了"),
                ("?", "このヘルプを表示・閉じる"),
            ],
        }
    }

    // ── Notifications ─────────────────────────────────────────────────────

    pub fn notif_agent_failed_with_title(self, title: &str) -> String {
        match self.lang {
            Language::En => format!("agent failed: {title}"),
            Language::Ja => format!("エージェント失敗: {title}"),
        }
    }

    pub const fn notif_agent_failed(self) -> &'static str {
        self.pick("agent failed", "エージェント失敗")
    }

    pub fn notif_needs_decision(self, title: &str) -> String {
        match self.lang {
            Language::En => format!("needs a decision: {title}"),
            Language::Ja => format!("判断待ち: {title}"),
        }
    }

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
            "Parent issue already started (press [w] to wake parent)",
            "親イシューは既に開始済みです ([w] で親を起動できます)",
        )
    }

    pub const fn toast_parent_started(self) -> &'static str {
        self.pick(
            "Parent agent woken (one-shot) — dispatching workers soon",
            "親エージェントを起動しました (ワンショット) — まもなくワーカーを割り当てます",
        )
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

    pub fn toast_cannot_approve_conflict(self, key: &str, preview: &str) -> String {
        match self.lang {
            Language::En => {
                format!("Cannot approve {key}: merge conflict in {preview} — press [M] to resolve")
            }
            Language::Ja => {
                format!("{key} を承認できません: {preview} でマージコンフリクト — [M] で解消")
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
}
