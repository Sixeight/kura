use super::Text;

impl Text {
    // ── Header & Footer ───────────────────────────────────────────────────

    pub const fn all_repos(self) -> &'static str {
        self.pick("All Repos", "全リポジトリ")
    }

    pub const fn header_backlog_hidden(self) -> &'static str {
        self.pick("backlog hidden", "Backlog非表示")
    }

    pub const fn header_daemon_disconnected(self) -> &'static str {
        self.pick("offline", "切断")
    }

    pub const fn header_daemon_outdated(self) -> &'static str {
        self.pick("outdated", "旧版")
    }

    pub const fn header_hb_run(self) -> &'static str {
        "HB: RUN"
    }

    pub const fn header_hb_err(self) -> &'static str {
        "HB: ERR"
    }

    pub const fn action_clear(self) -> &'static str {
        self.pick("clear", "解除")
    }

    pub const fn action_search(self) -> &'static str {
        self.pick("search", "検索")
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

    pub const fn action_start(self) -> &'static str {
        self.pick("start", "開始")
    }

    pub const fn action_conflicts(self) -> &'static str {
        self.pick("conflicts", "コンフリクト")
    }

    pub const fn action_diff(self) -> &'static str {
        self.pick("diff", "差分")
    }

    pub const fn action_pause(self) -> &'static str {
        self.pick("pause", "一時停止")
    }

    pub const fn action_resume(self) -> &'static str {
        self.pick("resume", "再開")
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

    pub const fn action_actions(self) -> &'static str {
        self.pick("actions", "アクション")
    }

    pub const fn action_help(self) -> &'static str {
        self.pick("help", "ヘルプ")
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
}
