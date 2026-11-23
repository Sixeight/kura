use super::Text;
use kura_core::Language;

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

    pub const fn help_bindings(self) -> [(&'static str, &'static str); 35] {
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
                (
                    "Enter / a",
                    "Resolve decision / Review menu / Start Ready parent",
                ),
                ("x", "Dismiss pending attention notification"),
                ("T", "Move Backlog issue to Todo"),
                ("s", "Start selected issue (parent or sub-issue)"),
                ("f", "Refine spec for Backlog/Ready parent (no worker)"),
                ("S", "Split parent issue into Sub Issues & run"),
                ("w", "Wake parent orchestrator (one-shot)"),
                ("c", "Message parent orchestrator agent"),
                ("p", "Pause / resume selected worker"),
                ("t", "Attach to worker's agent session"),
                ("W", "Switch worker harness, model, and effort"),
                ("H", "Supervisor heartbeat status & controls"),
                ("Ctrl+k / Alt+k", "Consolidate knowledge / Toggle auto"),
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
                (
                    "Enter / a",
                    "判断に回答 / レビュー操作メニュー / 待機中の親を開始",
                ),
                ("x", "確認待ち通知を消去"),
                ("T", "Backlog イシューを Todo へ移動"),
                ("s", "選択中のイシューを開始 (親・サブ)"),
                ("f", "Backlog/Ready の親イシューの仕様検討を開始 (実装せず)"),
                ("S", "親イシューをサブイシューに分割して実行"),
                ("w", "親オーケストレーターを起動 (ワンショット)"),
                ("c", "親オーケストレーターへメッセージ送信"),
                ("p", "選択中のワーカーを一時停止・再開"),
                ("t", "ワーカーのエージェントセッションに接続"),
                ("W", "ワーカーのハーネス・モデル・強度を切替"),
                ("H", "統括ハートビートの状況確認・操作"),
                ("Ctrl+k / Alt+k", "知見を手動整理 / 定期整理を切替"),
                ("n", "通知の履歴"),
                ("Q / Ctrl+C", "終了"),
                ("?", "このヘルプを表示・閉じる"),
            ],
        }
    }
}
