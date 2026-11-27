use super::Text;
use kura_core::Language;

impl Text {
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

    pub const fn header_hb_run(self) -> &'static str {
        "HB: RUN"
    }

    pub const fn header_hb_err(self) -> &'static str {
        "HB: ERR"
    }

    pub const fn header_hb_on(self) -> &'static str {
        "HB: ON"
    }

    pub const fn header_hb_off(self) -> &'static str {
        "HB: OFF"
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

    pub const fn action_review_menu(self) -> &'static str {
        self.pick("review menu", "レビュー操作")
    }

    pub const fn action_dismiss(self) -> &'static str {
        self.pick("dismiss", "消去")
    }

    pub const fn action_mute(self) -> &'static str {
        self.pick("mute", "ミュート")
    }

    pub const fn action_unmute(self) -> &'static str {
        self.pick("unmute", "ミュート解除")
    }

    pub const fn action_start(self) -> &'static str {
        self.pick("start", "開始")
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

    pub const fn action_sync(self) -> &'static str {
        self.pick("sync", "同期")
    }

    pub const fn action_sort(self) -> &'static str {
        self.pick("sort", "並び替え")
    }

    pub const fn action_review(self) -> &'static str {
        self.pick("review", "レビュー")
    }

    pub const fn action_agent(self) -> &'static str {
        self.pick("agent", "エージェント")
    }

    pub const fn action_open(self) -> &'static str {
        self.pick("open", "開く")
    }

    pub const fn action_filter(self) -> &'static str {
        self.pick("filter", "フィルタ")
    }

    pub const fn action_actions(self) -> &'static str {
        self.pick("actions", "アクション")
    }

    pub const fn action_help(self) -> &'static str {
        self.pick("help", "ヘルプ")
    }

    pub const fn action_quit(self) -> &'static str {
        self.pick("quit", "終了")
    }

    pub const fn compact_back(self) -> &'static str {
        self.pick("← Back", "← 戻る")
    }

    pub const fn compact_detail(self) -> &'static str {
        self.pick("Detail", "詳細")
    }

    pub const fn compact_all(self) -> &'static str {
        self.pick("All", "全て")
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
}
