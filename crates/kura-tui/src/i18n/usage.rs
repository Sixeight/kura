use super::Text;
use kura_core::Language;

impl Text {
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
}
