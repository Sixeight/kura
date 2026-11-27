use super::Text;
use kura_core::Language;

impl Text {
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

    pub fn notif_external_needs_attention(self, detail: &str) -> String {
        match self.lang {
            Language::En => format!("external claude waiting: {detail}"),
            Language::Ja => format!("外部 claude 確認待ち: {detail}"),
        }
    }

    pub const fn notif_ready_for_pr(self) -> &'static str {
        self.pick("Ready for PR", "PR作成待ち")
    }
}
