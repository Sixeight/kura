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
