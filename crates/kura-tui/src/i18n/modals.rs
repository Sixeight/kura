use super::Text;
use crate::app::{ActionCategory, KeyPrefix};
use kura_core::Language;

#[derive(Debug, Clone, Copy)]
pub struct HelpSection {
    pub title: &'static str,
    pub bindings: &'static [(&'static str, &'static str)],
}

impl Text {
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

    pub const fn hint_run(self) -> &'static str {
        self.pick(" run   ", " 実行   ")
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

    pub const fn hint_reload(self) -> &'static str {
        self.pick(" reload   ", " 再取得   ")
    }

    pub const fn modal_linear_status_title(self) -> &'static str {
        self.pick(" Linear Status ", " Linear ステータス変更 ")
    }

    pub const fn modal_linear_status_current_label(self) -> &'static str {
        self.pick("Current: ", "現在: ")
    }

    pub const fn modal_linear_status_loading(self) -> &'static str {
        self.pick(
            "Loading Linear workflow states...",
            "Linear のワークフローステータスを取得中...",
        )
    }

    pub const fn modal_linear_status_retry_hint(self) -> &'static str {
        self.pick(
            "Press [r] to retry or [esc] to close.",
            "[r] で再試行、[esc] で閉じます。",
        )
    }

    pub const fn modal_linear_status_empty(self) -> &'static str {
        self.pick(
            "No Linear workflow states found for this team.",
            "このチームの Linear ワークフローステータスが見つかりませんでした。",
        )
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

    pub const fn modal_review_menu_title(self) -> &'static str {
        self.pick(" Review Actions ", " レビュー操作 ")
    }

    pub const fn modal_review_menu_prompt(self) -> &'static str {
        self.pick("Choose an action:", "実行する操作を選択:")
    }

    pub const fn review_menu_view_diff(self) -> &'static str {
        self.pick("View diff", "Diff を表示")
    }

    pub const fn review_menu_open_pr(self) -> &'static str {
        self.pick("Open PR", "PR を開く")
    }

    pub const fn review_menu_open_viewer(self) -> &'static str {
        self.pick("Open external viewer", "外部ビューアを開く")
    }

    pub const fn review_menu_resolve_conflicts(self) -> &'static str {
        self.pick("Ask worker to resolve conflicts", "コンフリクト解消を依頼")
    }

    pub const fn review_menu_create_pr(self) -> &'static str {
        self.pick("Create GitHub PR", "GitHub PR を作成")
    }

    pub const fn review_menu_run_review(self) -> &'static str {
        self.pick("Run AI review", "AI レビューを実行")
    }

    pub const fn review_menu_request_changes(self) -> &'static str {
        self.pick("Request changes", "修正を依頼")
    }

    pub const fn review_menu_approve(self) -> &'static str {
        self.pick("Approve & merge", "承認してマージ")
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

    pub fn modal_approve_no_changes_desc(self, key: &str) -> String {
        match self.lang {
            Language::En => format!(
                "No code changes to merge for {key}. Clean up the worktree and mark {key} Done."
            ),
            Language::Ja => format!(
                "{key} にはマージ対象のコード変更がありません。ワークツリーを片付けて {key} を完了にします。"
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

    pub const fn modal_approve_team_review_note(self) -> &'static str {
        self.pick(
            "Team review repo — confirm teammate approval on GitHub before merging.",
            "チームレビュー対象のリポジトリです — GitHub 上でチームメンバーの承認を確認してからマージしてください。",
        )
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

    pub const fn modal_heartbeat_title(self) -> &'static str {
        self.pick(" Supervisor Heartbeat ", " 統括ハートビート ")
    }

    pub const fn modal_heartbeat_status_label(self) -> &'static str {
        self.pick("Status: ", "状態: ")
    }

    pub const fn modal_heartbeat_enabled(self) -> &'static str {
        self.pick("ON", "有効")
    }

    pub const fn modal_heartbeat_disabled(self) -> &'static str {
        self.pick("OFF", "無効")
    }

    pub const fn modal_heartbeat_interval_label(self) -> &'static str {
        self.pick("Interval: ", "間隔: ")
    }

    pub const fn modal_heartbeat_beats_label(self) -> &'static str {
        self.pick("Beats: ", "回数: ")
    }

    pub const fn modal_heartbeat_tokens_label(self) -> &'static str {
        self.pick("Tokens: ", "トークン: ")
    }

    pub const fn modal_heartbeat_last_beat_label(self) -> &'static str {
        self.pick("Last beat: ", "最終実行: ")
    }

    pub const fn modal_heartbeat_next_beat_label(self) -> &'static str {
        self.pick("Next beat: ", "次回予定: ")
    }

    pub const fn modal_heartbeat_never(self) -> &'static str {
        self.pick("never", "未実行")
    }

    pub const fn modal_heartbeat_latest_summary(self) -> &'static str {
        self.pick("Latest Summary", "最新サマリー")
    }

    pub const fn modal_heartbeat_no_summary(self) -> &'static str {
        self.pick(
            "No heartbeat summary yet. Press [r] to run now.",
            "まだハートビートの実行結果はありません。[r] で手動実行できます。",
        )
    }

    pub const fn modal_heartbeat_recent_actions(self) -> &'static str {
        self.pick("Recent Actions", "直近アクション")
    }

    pub const fn modal_heartbeat_handoff_notes(self) -> &'static str {
        self.pick("Handoff Notes", "引き継ぎメモ")
    }

    pub const fn modal_heartbeat_history(self) -> &'static str {
        self.pick("History", "履歴")
    }

    pub const fn modal_heartbeat_no_history(self) -> &'static str {
        self.pick(
            "No heartbeat runs recorded yet.",
            "実行履歴はまだありません。",
        )
    }

    pub const fn hint_heartbeat_run(self) -> &'static str {
        self.pick(" run now   ", " 今すぐ実行   ")
    }

    pub const fn hint_heartbeat_toggle(self) -> &'static str {
        self.pick(" toggle on/off   ", " 有効/無効切替   ")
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

    pub const fn modal_help_search_placeholder(self) -> &'static str {
        self.pick("Press / to search...", "/ で検索...")
    }

    pub const fn modal_help_search_editing_placeholder(self) -> &'static str {
        self.pick("Type to filter keybindings...", "キー操作を検索...")
    }

    pub fn modal_help_search_empty(self, query: &str) -> String {
        match self.lang {
            Language::En => format!("No keybindings matching \"{query}\""),
            Language::Ja => format!("「{query}」に一致するキー操作はありません"),
        }
    }

    pub const fn hint_search(self) -> &'static str {
        self.pick(" search   ", " 検索   ")
    }

    pub const fn hint_apply(self) -> &'static str {
        self.pick(" apply   ", " 適用   ")
    }

    pub const fn hint_clear_filter(self) -> &'static str {
        self.pick(" clear   ", " 解除   ")
    }

    pub const fn hint_clear_filter_end(self) -> &'static str {
        self.pick(" clear", " 解除")
    }

    pub const fn modal_action_menu_title(self) -> &'static str {
        self.pick(" Actions ", " アクション ")
    }

    pub const fn modal_action_menu_empty(self) -> &'static str {
        self.pick(
            "No actions available for the current selection.",
            "現在の選択で実行できるアクションはありません。",
        )
    }

    pub const fn wk_prefix_title(self, prefix: KeyPrefix) -> &'static str {
        match prefix {
            KeyPrefix::Go => self.pick("Go", "移動"),
            KeyPrefix::Review => self.pick("Review", "レビュー"),
            KeyPrefix::Agent => self.pick("Agent & Issue", "エージェント・イシュー"),
            KeyPrefix::Open => self.pick("Open", "開く"),
            KeyPrefix::Filter => self.pick("Filter", "フィルタ"),
        }
    }

    pub const fn action_category_title(self, category: ActionCategory) -> &'static str {
        match category {
            ActionCategory::Primary => self.pick("Primary", "メイン"),
            ActionCategory::Review => self.pick("Review", "レビュー"),
            ActionCategory::Agent => self.pick("Agent & Issue", "エージェント・イシュー"),
            ActionCategory::Open => self.pick("Open & Tools", "外部・ツール"),
            ActionCategory::Filter => self.pick("Filter & Sync", "フィルタ・同期"),
        }
    }

    pub const fn wk_active_tag(self) -> &'static str {
        self.pick("current", "現在")
    }

    pub const fn wk_shown(self) -> &'static str {
        self.pick("shown", "表示")
    }

    pub const fn wk_hidden(self) -> &'static str {
        self.pick("hidden", "非表示")
    }

    pub const fn wk_jump_top(self) -> &'static str {
        self.pick("Jump to top", "先頭へ移動")
    }

    pub const fn wk_tab_overview(self) -> &'static str {
        self.pick("Overview tab", "概要タブ")
    }

    pub const fn wk_tab_logs(self) -> &'static str {
        self.pick("Logs tab", "ログタブ")
    }

    pub const fn wk_tab_memo(self) -> &'static str {
        self.pick("Parent Memo tab", "親メモタブ")
    }

    pub const fn wk_tab_diff(self) -> &'static str {
        self.pick("Diff tab", "差分タブ")
    }

    pub const fn wk_inspect_diff(self) -> &'static str {
        self.pick("Inspect diff", "差分を確認")
    }

    pub const fn wk_run_ai_review(self) -> &'static str {
        self.pick("Run AI review", "AI レビュー実行")
    }

    pub const fn wk_mute_review(self) -> &'static str {
        self.pick("Mute review request", "レビュー依頼をミュート")
    }

    pub const fn wk_unmute_review(self) -> &'static str {
        self.pick("Unmute review request", "レビューミュートを解除")
    }

    pub const fn wk_start_issue(self) -> &'static str {
        self.pick("Start issue", "イシューを開始")
    }

    pub const fn wk_refine_spec(self) -> &'static str {
        self.pick("Refine spec (no worker)", "仕様検討を開始 (実装せず)")
    }

    pub const fn wk_decompose_parent(self) -> &'static str {
        self.pick("Split parent into Sub Issues", "親をサブイシューに分割")
    }

    pub const fn wk_wake_parent(self) -> &'static str {
        self.pick("Wake parent (one-shot)", "親エージェントを起動")
    }

    pub const fn wk_message_parent(self) -> &'static str {
        self.pick("Message parent agent", "親エージェントと会話")
    }

    pub const fn wk_pause_resume(self) -> &'static str {
        self.pick("Pause / resume worker", "ワーカー一時停止・再開")
    }

    pub const fn wk_attach_worker(self) -> &'static str {
        self.pick("Attach worker session", "ワーカーセッションに接続")
    }

    pub const fn wk_move_to_todo(self) -> &'static str {
        self.pick("Move Backlog to Todo", "Backlog を Todo へ移動")
    }

    pub const fn wk_change_linear_status(self) -> &'static str {
        self.pick("Change Linear status", "Linear ステータスを変更")
    }

    pub const fn wk_fold_parent(self) -> &'static str {
        self.pick("Fold / unfold parent", "親グループを開閉")
    }

    pub const fn wk_resolve_attention(self) -> &'static str {
        self.pick("Resolve decision / approval", "判断・承認に回答")
    }

    pub const fn wk_dismiss_attention(self) -> &'static str {
        self.pick("Dismiss pending attention", "確認待ち通知を消去")
    }

    pub const fn wk_open_linear(self) -> &'static str {
        self.pick("Open in Linear", "Linear で開く")
    }

    pub const fn wk_worker_settings(self) -> &'static str {
        self.pick("Worker settings", "ワーカー設定")
    }

    pub const fn wk_heartbeat(self) -> &'static str {
        self.pick("Supervisor Heartbeat", "統括ハートビート")
    }

    pub const fn wk_notifications(self) -> &'static str {
        self.pick("Notification history", "通知履歴")
    }

    pub const fn wk_open_usage(self) -> &'static str {
        self.pick("Usage view", "使用量画面を開く")
    }

    pub const fn wk_open_settings(self) -> &'static str {
        self.pick("Settings view", "設定画面を開く")
    }

    pub const fn wk_toggle_details(self) -> &'static str {
        self.pick("Toggle detail metadata", "詳細メタ情報を表示切替")
    }

    pub const fn wk_repo_filter(self) -> &'static str {
        self.pick("Cycle repo filter", "リポジトリフィルタ切替")
    }

    pub const fn wk_toggle_backlog(self) -> &'static str {
        self.pick("Toggle Backlog", "Backlog 表示切替")
    }

    pub const fn wk_search_tasks(self) -> &'static str {
        self.pick("Search tasks", "タスクを検索")
    }

    pub const fn wk_clear_filters(self) -> &'static str {
        self.pick("Clear filters", "フィルタを解除")
    }

    pub const fn wk_usage_sort(self) -> &'static str {
        self.pick("Cycle usage sort", "使用量の並び順切替")
    }

    pub const fn wk_usage_archived(self) -> &'static str {
        self.pick("Toggle archived issues", "アーカイブ表示切替")
    }

    pub const fn wk_sync_linear(self) -> &'static str {
        self.pick("Sync Linear issues", "Linear イシューを同期")
    }

    pub fn help_sections(self) -> &'static [HelpSection] {
        const EN: &[HelpSection] = &[
            HelpSection {
                title: "Views & Navigation",
                bindings: &[
                    (
                        "1-6 / ,",
                        "Switch view (Tree / Inbox / Board / Timeline / Usage / Settings)",
                    ),
                    ("Tab / Shift+Tab", "Cycle views forward / backward"),
                    ("j / k  (↑ / ↓)", "Move selection"),
                    (
                        "h / l  (← / →)",
                        "Detail tab / Board column / Timeline sort / Settings pane",
                    ),
                    ("gg / G", "Jump to top / bottom"),
                    ("Ctrl+d / Ctrl+u", "Move half-page down / up"),
                    ("{ / }", "Previous / next parent group (Tree)"),
                    ("z / i", "Fold parent / toggle detail metadata (Tree)"),
                    ("J / K  (PgDn/Up)", "Scroll Diff / Logs tab"),
                    ("/  (esc)", "Search tasks by key or title (clear)"),
                    ("Click / Wheel", "Select row, view, or tab / Scroll"),
                ],
            },
            HelpSection {
                title: "Quick Actions",
                bindings: &[
                    ("Space", "Open context action menu (available actions)"),
                    (
                        "Enter",
                        "Primary action (resolve / review menu / start parent / open Tree)",
                    ),
                    ("s", "Start issue (Usage: cycle sort)"),
                    ("c", "Message parent orchestrator agent"),
                    ("p", "Pause / resume selected worker"),
                    ("d", "Open Diff tab"),
                    ("v", "Open PR / external review viewer"),
                    ("t", "Attach to worker session"),
                    ("x", "Dismiss pending attention / mute review"),
                    ("R", "Sync Linear issues"),
                ],
            },
            HelpSection {
                title: "r · Review Prefix",
                bindings: &[
                    ("r a", "Approve & merge (PR or local)"),
                    ("r c", "Request changes (resume worker with feedback)"),
                    ("r p", "Create GitHub PR (manual)"),
                    ("r r", "Run AI review agent"),
                    ("r m", "Resolve merge conflicts"),
                    ("r v", "Open PR / external review viewer"),
                    ("r d", "Inspect Diff tab"),
                    ("r x", "Mute / unmute review request"),
                ],
            },
            HelpSection {
                title: "a · Agent & Issue Prefix",
                bindings: &[
                    ("a s", "Start selected issue (parent or sub-issue)"),
                    ("a r", "Refine spec for Backlog/Ready parent (no worker)"),
                    ("a d", "Split parent issue into Sub Issues & run"),
                    ("a w", "Wake parent orchestrator (one-shot)"),
                    ("a c", "Message parent orchestrator agent"),
                    ("a p", "Pause / resume selected worker"),
                    ("a a", "Attach to worker session"),
                    ("a t", "Move Backlog issue to Todo"),
                    ("a l", "Change Linear status"),
                ],
            },
            HelpSection {
                title: "o · Open Prefix",
                bindings: &[
                    ("o l", "Open issue in Linear (browser)"),
                    ("o v", "Open PR / external review viewer"),
                    ("o t", "Attach to worker session"),
                    ("o w", "Worker settings (harness, model, effort)"),
                    ("o h", "Supervisor heartbeat status & controls"),
                    ("o n", "Notification history"),
                    ("o u", "Open Usage view"),
                    ("o s", "Open Settings view"),
                ],
            },
            HelpSection {
                title: "f · Filter & g · Go Prefix",
                bindings: &[
                    ("f r", "Cycle repo filter"),
                    ("f b", "Show / hide Backlog issues"),
                    ("f /", "Search tasks"),
                    ("f s / f a", "Usage: cycle sort / toggle archived"),
                    ("f c", "Clear search & repo filter"),
                    ("g g", "Jump to top"),
                    (
                        "g o / l / m / d",
                        "Jump to Overview / Logs / Memo / Diff tab",
                    ),
                ],
            },
            HelpSection {
                title: "Settings & System",
                bindings: &[
                    ("Enter / Space", "Edit or toggle field (Settings)"),
                    ("S / Ctrl+s / u", "Save / discard changes (Settings)"),
                    ("n / D / e", "Add repo / delete repo / open in $EDITOR"),
                    ("Ctrl+k / Alt+k", "Consolidate knowledge / Toggle auto"),
                    ("?", "Toggle this help"),
                    ("Q / Ctrl+C", "Quit (detaches TUI; daemon keeps running)"),
                ],
            },
        ];

        const JA: &[HelpSection] = &[
            HelpSection {
                title: "画面切替・移動",
                bindings: &[
                    (
                        "1-6 / ,",
                        "画面切替 (ツリー / 受信箱 / ボード / タイムライン / 使用量 / 設定)",
                    ),
                    ("Tab / Shift+Tab", "画面を次 / 前へ切替"),
                    ("j / k  (↑ / ↓)", "選択を移動"),
                    (
                        "h / l  (← / →)",
                        "詳細タブ切替 / ボード列移動 / タイムライン並び順 / 設定ペイン",
                    ),
                    ("gg / G", "先頭 / 末尾へジャンプ"),
                    ("Ctrl+d / Ctrl+u", "半ページ下 / 上へ移動"),
                    ("{ / }", "前 / 次の親グループへジャンプ (ツリー)"),
                    ("z / i", "親グループ開閉 / 詳細メタ情報の展開 (ツリー)"),
                    ("J / K  (PgDn/Up)", "差分 / ログタブをスクロール"),
                    ("/  (esc)", "キーやタイトルでタスクを検索 (解除)"),
                    ("Click / Wheel", "行・画面・タブを選択 / スクロール"),
                ],
            },
            HelpSection {
                title: "よく使う 1 キー操作",
                bindings: &[
                    ("Space", "コンテキストアクションメニューを開く"),
                    (
                        "Enter",
                        "メイン実行 (判断回答 / レビューメニュー / 親開始 / ツリーで開く)",
                    ),
                    ("s", "選択中のイシューを開始 (使用量画面: 並び替え)"),
                    ("c", "親オーケストレーターへメッセージ送信"),
                    ("p", "選択中のワーカーを一時停止・再開"),
                    ("d", "差分タブを開く"),
                    ("v", "PR / 外部レビュービューアを開く"),
                    ("t", "ワーカーのエージェントセッションに接続"),
                    ("x", "確認待ち通知を消去 / レビュー依頼をミュート"),
                    ("R", "Linear イシューを同期"),
                ],
            },
            HelpSection {
                title: "r · レビュー操作",
                bindings: &[
                    ("r a", "承認・マージ (PR / ローカル)"),
                    ("r c", "修正依頼 (フィードバック付きでワーカー再開)"),
                    ("r p", "GitHub PR を作成 (手動)"),
                    ("r r", "AI レビュー実行"),
                    ("r m", "ワーカーにマージコンフリクト解消を依頼"),
                    ("r v", "PR / 外部レビュービューアを開く"),
                    ("r d", "差分タブを確認"),
                    ("r x", "レビュー依頼をミュート・解除"),
                ],
            },
            HelpSection {
                title: "a · エージェント・イシュー操作",
                bindings: &[
                    ("a s", "選択中のイシューを開始 (親・サブ)"),
                    (
                        "a r",
                        "Backlog/Ready の親イシューの仕様検討を開始 (実装せず)",
                    ),
                    ("a d", "親イシューをサブイシューに分割して実行"),
                    ("a w", "親オーケストレーターを起動 (ワンショット)"),
                    ("a c", "親オーケストレーターへメッセージ送信"),
                    ("a p", "選択中のワーカーを一時停止・再開"),
                    ("a a", "ワーカーのエージェントセッションに接続"),
                    ("a t", "Backlog イシューを Todo へ移動"),
                    ("a l", "Linear ステータスを変更"),
                ],
            },
            HelpSection {
                title: "o · 開く (外部・モーダル)",
                bindings: &[
                    ("o l", "イシューを Linear で開く (ブラウザ)"),
                    ("o v", "PR / 外部レビュービューアを開く"),
                    ("o t", "ワーカーのエージェントセッションに接続"),
                    ("o w", "ワーカーのハーネス・モデル・強度を切替"),
                    ("o h", "統括ハートビートの状況確認・操作"),
                    ("o n", "通知履歴を表示"),
                    ("o u", "使用量画面を開く"),
                    ("o s", "設定画面を開く"),
                ],
            },
            HelpSection {
                title: "f · フィルタ / g · 移動",
                bindings: &[
                    ("f r", "リポジトリフィルタ切替"),
                    ("f b", "Backlog イシューの表示・非表示切替"),
                    ("f /", "タスクを検索"),
                    ("f s / f a", "使用量: 並び替え / アーカイブ表示切替"),
                    ("f c", "検索・リポジトリフィルタを解除"),
                    ("g g", "先頭へジャンプ"),
                    ("g o / l / m / d", "概要 / ログ / 親メモ / 差分タブへ移動"),
                ],
            },
            HelpSection {
                title: "設定・システム",
                bindings: &[
                    ("Enter / Space", "項目を編集・切替 (設定画面)"),
                    ("S / Ctrl+s / u", "設定を保存 / 未保存変更を破棄"),
                    ("n / D / e", "リポジトリ追加 / 削除 / $EDITOR で開く"),
                    ("Ctrl+k / Alt+k", "知見を手動整理 / 定期整理を切替"),
                    ("?", "このヘルプを表示・閉じる"),
                    ("Q / Ctrl+C", "終了 (TUI のみ終了しデーモンは継続)"),
                ],
            },
        ];

        match self.lang {
            Language::En => EN,
            Language::Ja => JA,
        }
    }

    #[cfg(test)]
    pub fn help_bindings(self) -> Vec<(&'static str, &'static str)> {
        self.help_sections()
            .iter()
            .flat_map(|s| s.bindings.iter().copied())
            .collect()
    }
}
