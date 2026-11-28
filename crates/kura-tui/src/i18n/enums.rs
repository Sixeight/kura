use super::Text;
use crate::app::{DetailTab, UsageSortMode, ViewMode};
use kura_core::{
    AttentionSeverity, HeartbeatState, InboxPriorityLevel, IssueStatus, ParentMessageSender,
    ParentState, SessionRole, SessionStatus,
};

impl Text {
    // ── Domain enums ──────────────────────────────────────────────────────

    pub const fn view_name(self, view: ViewMode) -> &'static str {
        match view {
            ViewMode::Tree => self.pick("Tree", "ツリー"),
            ViewMode::Inbox => self.pick("Inbox", "受信箱"),
            ViewMode::Board => self.pick("Board", "ボード"),
            ViewMode::Usage => self.pick("Usage", "使用量"),
            ViewMode::Settings => self.pick("Settings", "設定"),
            ViewMode::Timeline => self.pick("Timeline", "タイムライン"),
        }
    }

    pub const fn view_short_name(self, view: ViewMode) -> &'static str {
        match view {
            ViewMode::Tree => self.pick("Tree", "一覧"),
            ViewMode::Inbox => self.pick("Inbx", "受信"),
            ViewMode::Board => self.pick("Brd", "板"),
            ViewMode::Usage => self.pick("Use", "使用"),
            ViewMode::Settings => self.pick("Cfg", "設定"),
            ViewMode::Timeline => self.pick("Time", "推移"),
        }
    }

    pub const fn detail_tab_label(self, tab: DetailTab) -> &'static str {
        match tab {
            DetailTab::Overview => self.pick("Overview", "概要"),
            DetailTab::Logs => self.pick("Logs", "ログ"),
            DetailTab::ParentMemo => self.pick("Parent Memo", "親メモ"),
            DetailTab::Diff => self.pick("Diff", "差分"),
        }
    }

    pub const fn detail_tab_short_label(self, tab: DetailTab) -> &'static str {
        match tab {
            DetailTab::Overview => self.pick("Info", "概要"),
            DetailTab::Logs => self.pick("Logs", "ログ"),
            DetailTab::ParentMemo => self.pick("Memo", "メモ"),
            DetailTab::Diff => self.pick("Diff", "差分"),
        }
    }

    pub const fn issue_status(self, status: IssueStatus) -> &'static str {
        match status {
            IssueStatus::Backlog => self.pick("Backlog", "バックログ"),
            IssueStatus::Ready => self.pick("Ready", "待機中"),
            IssueStatus::InProgress => self.pick("Running", "実行中"),
            IssueStatus::WaitingHuman => self.pick("Needs Human", "要確認"),
            IssueStatus::InReview => self.pick("In Review", "レビュー待ち"),
            IssueStatus::Done => self.pick("Done", "完了"),
            IssueStatus::Archived => self.pick("Archived", "アーカイブ"),
            IssueStatus::Failed => self.pick("Failed", "失敗"),
        }
    }

    pub const fn session_status(self, status: SessionStatus) -> &'static str {
        match status {
            SessionStatus::Queued => self.pick("Queued", "待機中"),
            SessionStatus::Running => self.pick("Running", "実行中"),
            SessionStatus::WaitingHuman => self.pick("Waiting Human", "確認待ち"),
            SessionStatus::Paused => self.pick("Paused", "一時停止"),
            SessionStatus::Completed => self.pick("Completed", "完了"),
            SessionStatus::Failed => self.pick("Failed", "失敗"),
        }
    }

    pub const fn session_status_idle(self) -> &'static str {
        self.pick("Idle", "入力待ち")
    }

    pub const fn session_role(self, role: SessionRole) -> &'static str {
        match role {
            SessionRole::ParentOrchestrator => self.pick("Parent", "親"),
            SessionRole::SubWorker => self.pick("Worker", "ワーカー"),
            SessionRole::Reviewer => self.pick("Reviewer", "レビュアー"),
            SessionRole::Supervisor => self.pick("Supervisor", "統括"),
            SessionRole::Knowledge => self.pick("Knowledge", "知見"),
            SessionRole::External => self.pick("External", "外部"),
        }
    }

    pub const fn parent_state(self, state: ParentState) -> &'static str {
        match state {
            ParentState::Idle => self.pick("Idle", "未起動"),
            ParentState::Sleeping => self.pick("Sleeping (0 tok/s)", "待機中 (0 tok/s)"),
            ParentState::Awake => self.pick("Awake (One-shot)", "稼働中 (ワンショット)"),
            ParentState::WaitingHuman => self.pick("Waiting Human", "確認待ち"),
            ParentState::Completed => self.pick("Completed", "完了"),
        }
    }

    pub const fn attention_severity(self, sev: AttentionSeverity) -> &'static str {
        match sev {
            AttentionSeverity::Blocker => self.pick("BLOCKER", "ブロッカー"),
            AttentionSeverity::Approval => self.pick("APPROVAL", "承認待ち"),
            AttentionSeverity::Decision => self.pick("DECISION", "意思決定"),
        }
    }

    pub const fn sender_label(self, sender: ParentMessageSender) -> &'static str {
        match sender {
            ParentMessageSender::Operator => self.pick("You", "あなた"),
            ParentMessageSender::Parent => self.pick("Parent", "親"),
        }
    }

    pub const fn linear_priority(self, priority: i32) -> Option<&'static str> {
        match priority {
            1 => Some(self.pick("Urgent", "緊急")),
            2 => Some(self.pick("High", "高")),
            3 => Some(self.pick("Medium", "中")),
            4 => Some(self.pick("Low", "低")),
            _ => None,
        }
    }

    pub const fn usage_sort(self, mode: UsageSortMode) -> &'static str {
        match mode {
            UsageSortMode::Tokens => self.pick("tokens", "トークン"),
            UsageSortMode::Cost => self.pick("cost", "コスト"),
            UsageSortMode::Sessions => self.pick("sessions", "セッション"),
        }
    }

    pub const fn heartbeat_state(self, state: HeartbeatState) -> &'static str {
        match state {
            HeartbeatState::Idle => self.pick("Idle", "待機中"),
            HeartbeatState::Running => self.pick("Running", "実行中"),
            HeartbeatState::Paused => self.pick("Paused", "一時停止"),
            HeartbeatState::Error => self.pick("Error", "エラー"),
        }
    }

    pub const fn inbox_priority_badge(self, level: InboxPriorityLevel) -> &'static str {
        match level {
            InboxPriorityLevel::Critical => "CRITICAL",
            InboxPriorityLevel::High => "HIGH",
            InboxPriorityLevel::Medium => "MED",
            InboxPriorityLevel::Low => "LOW",
        }
    }
}
