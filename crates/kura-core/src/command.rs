use crate::model::{AttentionId, IssueId, SessionId};
use serde::{Deserialize, Serialize};

/// UI 層から kura-core に対して発行できる操作コマンド。
/// TUI / Web UI / CLI いずれからも同じ Command 境界で操作する。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Command {
    /// Linear から最新の親 Issue / Sub Issue を同期する
    SyncLinear,
    /// Linear の親 Issue に対してオーケストレーションを開始する（セッション生成の唯一の入口）
    StartParentIssue { issue_id: IssueId },
    /// 親エージェントを明示的に短命起動して進捗確認・次手判断させる
    WakeParent { issue_id: IssueId, reason: String },
    /// 親 Issue の管理エージェントへメッセージを送信し、短命起動して応答・反映させる
    SendParentMessage { issue_id: IssueId, message: String },
    /// 実行中セッションの一時停止 / 再開をトグルする
    TogglePauseSession { session_id: SessionId },
    /// 人間の判断待ちリクエストに回答し、対象エージェントを再開させる
    ResolveAttention {
        attention_id: AttentionId,
        answer: String,
    },
    /// バックグラウンドイベントを処理し、デモモードでは 1 ステップ進める
    Tick,
}
