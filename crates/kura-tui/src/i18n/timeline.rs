use super::Text;
use crate::app::TimelineSortMode;
use kura_core::Language;

impl Text {
    // ── Timeline view ─────────────────────────────────────────────────────

    pub fn timeline_title(self, visible: usize, total: usize, active_only: bool) -> String {
        match (self.lang, active_only) {
            (Language::En, true) => format!("Agent Progress Timeline ({visible}/{total} · active)"),
            (Language::En, false) => format!("Agent Progress Timeline ({visible})"),
            (Language::Ja, true) => {
                format!("エージェント進捗タイムライン ({visible}/{total} · 稼働中)")
            }
            (Language::Ja, false) => format!("エージェント進捗タイムライン ({visible})"),
        }
    }

    pub fn timeline_running_count(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("{count} running"),
            Language::Ja => format!("稼働中 {count}"),
        }
    }

    pub fn timeline_waiting_count(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("{count} waiting"),
            Language::Ja => format!("確認待ち {count}"),
        }
    }

    pub fn timeline_paused_count(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("{count} paused"),
            Language::Ja => format!("一時停止 {count}"),
        }
    }

    pub fn timeline_done_count(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("{count} done"),
            Language::Ja => format!("完了 {count}"),
        }
    }

    pub const fn timeline_filter_all(self) -> &'static str {
        self.pick("All", "全件")
    }

    pub const fn timeline_filter_active(self) -> &'static str {
        self.pick("Active", "稼働中のみ")
    }

    pub const fn timeline_sort_label(self, mode: TimelineSortMode) -> &'static str {
        match mode {
            TimelineSortMode::Status => self.pick("Status", "状態順"),
            TimelineSortMode::Progress => self.pick("Progress", "進捗順"),
            TimelineSortMode::Recent => self.pick("Recent", "更新順"),
        }
    }

    pub const fn timeline_open_hint(self) -> &'static str {
        self.pick("open in Tree", "ツリーで開く")
    }

    pub const fn timeline_sort_hint(self) -> &'static str {
        self.pick("sort", "並び替え")
    }

    pub const fn timeline_axis_agent(self) -> &'static str {
        self.pick("AGENT / ISSUE", "エージェント / イシュー")
    }

    pub const fn timeline_axis_meta(self) -> &'static str {
        self.pick("PROG   TIME", "進捗   経過")
    }

    pub const fn timeline_empty(self) -> &'static str {
        self.pick(
            "No active or recent agent sessions yet.",
            "稼働中または最近のエージェントセッションはまだありません。",
        )
    }

    pub const fn timeline_empty_active(self) -> &'static str {
        self.pick(
            "No active agents right now. Press [f a] to show completed sessions.",
            "現在稼働中のエージェントはありません。[f a] で完了済みも表示できます。",
        )
    }

    pub const fn timeline_progress_steps_title(self) -> &'static str {
        self.pick("Progress Timeline", "進捗タイムライン")
    }

    pub const fn timeline_recent_activity_title(self) -> &'static str {
        self.pick("Recent Activity", "直近のアクティビティ")
    }

    pub const fn timeline_legend_done(self) -> &'static str {
        self.pick("Done", "完了")
    }

    pub const fn timeline_legend_active(self) -> &'static str {
        self.pick("Active", "進行中")
    }

    pub const fn timeline_legend_waiting(self) -> &'static str {
        self.pick("Waiting", "確認待ち")
    }

    pub const fn timeline_legend_pending(self) -> &'static str {
        self.pick("Remaining", "未着手")
    }

    pub const fn timeline_waiting_label(self) -> &'static str {
        self.pick("Waiting", "確認待ち")
    }

    pub const fn timeline_paused_label(self) -> &'static str {
        self.pick("Paused", "一時停止")
    }

    pub const fn timeline_queued_label(self) -> &'static str {
        self.pick("Queued", "待機中")
    }

    pub const fn compact_timeline_lanes_tab(self) -> &'static str {
        self.pick("Timeline", "一覧")
    }

    pub const fn compact_timeline_detail_tab(self) -> &'static str {
        self.pick("Detail", "詳細")
    }

    pub const fn wk_timeline_active_only(self) -> &'static str {
        self.pick("Active sessions only", "稼働中のみ表示")
    }

    pub const fn wk_timeline_sort(self) -> &'static str {
        self.pick("Cycle timeline sort", "並び順を切替")
    }

    pub const fn inbox_hint_timeline(self) -> &'static str {
        self.pick("Timeline progress", "タイムラインで進捗確認")
    }
}
