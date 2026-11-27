use super::Text;

impl Text {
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

    pub const fn board_col_short(self, col: usize) -> &'static str {
        match col {
            0 => self.pick("Human", "確認"),
            1 => self.pick("Queue", "待機"),
            2 => self.pick("Run", "実行"),
            _ => self.pick("Done", "完了"),
        }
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

    pub const fn board_badge_muted(self) -> &'static str {
        self.pick("  muted", "  ミュート")
    }

    pub const fn board_badge_team_review(self) -> &'static str {
        self.pick(" · team", " · チーム")
    }

    pub const fn board_badge_open_pr(self) -> &'static str {
        self.pick("  open PR", "  PR作成")
    }

    pub const fn board_badge_paused(self) -> &'static str {
        self.pick("  paused", "  一時停止")
    }

    pub const fn board_badge_waiting(self) -> &'static str {
        self.pick("  waiting", "  待機中")
    }
}
