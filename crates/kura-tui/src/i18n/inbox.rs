use super::Text;
use kura_core::Language;

impl Text {
    // ── Inbox view ────────────────────────────────────────────────────────

    pub fn attention_inbox_title(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("Attention Inbox ({count})"),
            Language::Ja => format!("確認待ち受信箱 ({count})"),
        }
    }

    pub fn inbox_empty_filtered_title(self, repo: &str) -> String {
        match self.lang {
            Language::En => format!("No pending items in {repo}"),
            Language::Ja => format!("{repo} に確認待ちはありません"),
        }
    }

    pub fn inbox_empty_filtered_subtitle(self, hidden_count: usize) -> String {
        match self.lang {
            Language::En => {
                if hidden_count == 1 {
                    "1 item is waiting in another repository.".into()
                } else {
                    format!("{hidden_count} items are waiting in other repositories.")
                }
            }
            Language::Ja => format!("他のリポジトリに {hidden_count} 件の確認待ちがあります。"),
        }
    }

    pub const fn inbox_empty_running_title(self) -> &'static str {
        self.pick(
            "Inbox clear — agents are running",
            "確認待ちはありません — エージェント稼働中",
        )
    }

    pub fn inbox_empty_running_subtitle(
        self,
        running_sessions: usize,
        awake_parents: usize,
    ) -> String {
        match self.lang {
            Language::En => match (running_sessions, awake_parents) {
                (s, p) if s > 0 && p > 0 => {
                    let s_label = if s == 1 { "session" } else { "sessions" };
                    let p_label = if p == 1 { "parent" } else { "parents" };
                    format!("{s} running {s_label} · {p} awake {p_label}.")
                }
                (1, 0) => "1 session is currently running.".into(),
                (s, 0) => format!("{s} sessions are currently running."),
                (0, 1) => "1 parent agent is currently awake.".into(),
                (0, p) => format!("{p} parent agents are currently awake."),
                _ => unreachable!(),
            },
            Language::Ja => match (running_sessions, awake_parents) {
                (s, p) if s > 0 && p > 0 => {
                    format!("稼働中: セッション {s} 件 · 親エージェント {p} 件。")
                }
                (s, 0) => format!("{s} 件のセッションが稼働中です。"),
                (0, p) => format!("{p} 件の親エージェントが稼働中です。"),
                _ => unreachable!(),
            },
        }
    }

    pub const fn inbox_empty_idle_title(self) -> &'static str {
        self.pick(
            "Inbox clear — no active agents",
            "確認待ちはありません — 稼働中のエージェントはありません",
        )
    }

    pub const fn inbox_empty_idle_subtitle(self) -> &'static str {
        self.pick(
            "No pending decisions, reviews, or running agents right now.",
            "判断待ち・レビュー待ち・稼働中エージェントはいずれも 0 件です。",
        )
    }

    pub const fn inbox_hint_switch_repo(self) -> &'static str {
        self.pick("switch/clear repo filter", "リポジトリフィルタ切替・解除")
    }

    pub const fn inbox_hint_tree(self) -> &'static str {
        self.pick("Tree view", "ツリー画面")
    }

    pub const fn inbox_hint_monitor(self) -> &'static str {
        self.pick("Monitor progress", "モニター画面で進捗確認")
    }

    pub const fn inbox_hint_start_in_tree(self) -> &'static str {
        self.pick("start an issue in Tree", "ツリー画面からイシューを開始")
    }

    pub const fn inbox_hint_sync_linear(self) -> &'static str {
        self.pick("sync Linear", "Linear 同期")
    }

    pub const fn card_badge_conflict(self) -> &'static str {
        self.pick("! CONFLICT ", "! コンフリクト ")
    }

    pub const fn card_badge_review(self) -> &'static str {
        self.pick("◈ REVIEW   ", "◈ レビュー ")
    }

    pub const fn card_badge_open_pr(self) -> &'static str {
        self.pick("◈ OPEN PR  ", "◈ PR作成 ")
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
        self.pick("(Enter: answer · x: dismiss)", "(Enter: 回答 · x: 消去)")
    }

    pub const fn decision_details_title(self) -> &'static str {
        self.pick(" Decision Details ", " 判断の詳細 ")
    }

    pub const fn review_details_title(self) -> &'static str {
        self.pick(" Review Details ", " レビュー詳細 ")
    }

    pub const fn inbox_priority_heading(self) -> &'static str {
        self.pick("Supervisor Priority", "統括エージェント優先度")
    }

    pub const fn supervisor_global_scope(self) -> &'static str {
        self.pick("global", "全体")
    }

    pub const fn sessions_title(self) -> &'static str {
        self.pick(" Sessions ", " セッション ")
    }

    pub const fn activity_title(self) -> &'static str {
        self.pick(" Activity ", " アクティビティ ")
    }

    pub const fn compact_inbox_tab(self) -> &'static str {
        self.pick("Inbox", "受信")
    }

    pub const fn compact_sessions_tab(self) -> &'static str {
        self.pick("Sessions", "実行")
    }

    pub const fn compact_activity_tab(self) -> &'static str {
        self.pick("Log", "履歴")
    }

    pub const fn compact_workers_tab(self) -> &'static str {
        self.pick("Workers", "ワーカー")
    }

    pub const fn compact_milestones_tab(self) -> &'static str {
        self.pick("Timeline", "履歴")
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

    pub const fn parent_running_stream(self) -> &'static str {
        self.pick("Parent Orchestrator Stream", "親オーケストレーター ログ")
    }

    pub const fn session_phase(self, phase: kura_core::SessionPhase) -> &'static str {
        match phase {
            kura_core::SessionPhase::Starting => self.pick("Starting", "起動中"),
            kura_core::SessionPhase::Exploring => self.pick("Explore", "調査"),
            kura_core::SessionPhase::Implementing => self.pick("Implement", "実装"),
            kura_core::SessionPhase::Testing => self.pick("Verify", "検査"),
            kura_core::SessionPhase::Reviewing => self.pick("Review", "レビュー"),
            kura_core::SessionPhase::WrappingUp => self.pick("Finish", "仕上げ"),
        }
    }

    pub const fn phase_steps(self) -> [&'static str; 4] {
        match self.lang {
            Language::En => ["Explore", "Implement", "Verify", "Finish"],
            Language::Ja => ["調査", "実装", "検査", "完了"],
        }
    }

    pub const fn intent_heading(self) -> &'static str {
        self.pick("Focus     ", "方針・状況 ")
    }

    pub const fn artifacts_heading(self) -> &'static str {
        self.pick("Artifacts ", "成果物    ")
    }

    pub const fn checklist_heading(self) -> &'static str {
        self.pick("Checklist", "チェックリスト")
    }

    pub const fn milestones_title(self) -> &'static str {
        self.pick("Milestones", "マイルストーン")
    }

    pub fn monitor_workers_title(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("Parallel Workers ({count})"),
            Language::Ja => format!("並列ワーカー ({count})"),
        }
    }

    pub fn monitor_running_count(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("{count} running"),
            Language::Ja => format!("稼働中 {count}"),
        }
    }

    pub fn monitor_waiting_count(self, count: usize) -> String {
        match self.lang {
            Language::En => format!("{count} waiting"),
            Language::Ja => format!("待機 {count}"),
        }
    }

    pub fn monitor_files_count(self, count: usize) -> String {
        match self.lang {
            Language::En => {
                if count == 1 {
                    "1 file".into()
                } else {
                    format!("{count} files")
                }
            }
            Language::Ja => format!("{count} ファイル"),
        }
    }

    pub const fn monitor_open_hint(self) -> &'static str {
        self.pick("Enter: open in Tree", "Enter: ツリーで開く")
    }

    pub const fn monitor_empty(self) -> &'static str {
        self.pick(
            "No active or recent worker sessions yet.",
            "稼働中または最近のワーカーセッションはまだありません。",
        )
    }

    pub const fn monitor_no_milestones(self) -> &'static str {
        self.pick("No milestones yet.", "マイルストーンはまだありません。")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kura_core::SessionPhase;

    #[test]
    fn session_phase_testing_returns_verify_label() {
        assert_eq!(
            Text::new(Language::En).session_phase(SessionPhase::Testing),
            "Verify"
        );
        assert_eq!(
            Text::new(Language::Ja).session_phase(SessionPhase::Testing),
            "検査"
        );
    }

    #[test]
    fn phase_steps_uses_verify_for_third_step() {
        assert_eq!(
            Text::new(Language::En).phase_steps(),
            ["Explore", "Implement", "Verify", "Finish"]
        );
        assert_eq!(
            Text::new(Language::Ja).phase_steps(),
            ["調査", "実装", "検査", "完了"]
        );
    }
}
