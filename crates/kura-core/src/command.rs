use crate::model::{AgentBackend, AttentionId, ExternalHookPayload, IssueId, SessionId};
use serde::{Deserialize, Serialize};

/// UI 層から kura-core に対して発行できる操作コマンド。
/// TUI / Web UI / CLI いずれからも同じ Command 境界で操作する。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Command {
    /// Linear から最新の親 Issue / Sub Issue を同期する
    SyncLinear,
    /// Linear の親 Issue に対してオーケストレーションを開始する（セッション生成の唯一の入口）
    StartParentIssue { issue_id: IssueId },
    /// 親 Issue を強いモデルで分析し、Sub Issue に分割して実行する
    DecomposeParentIssue { issue_id: IssueId },
    /// Backlog / Ready の親 Issue に対して実装を進めず仕様検討のみを開始する
    RefineParentIssue { issue_id: IssueId },
    /// Sub Issue を InProgress にして親エージェントを起動（または再評価キューに追加）する
    StartSubIssue { issue_id: IssueId },
    /// 親エージェントを明示的に短命起動して進捗確認・次手判断させる
    WakeParent { issue_id: IssueId, reason: String },
    /// 親 Issue の管理エージェントへメッセージを送信し、短命起動して応答・反映させる
    SendParentMessage { issue_id: IssueId, message: String },
    /// Sub Issue の Worker エージェントへメッセージ・追加指示を送信する（停止・完了・一時停止中なら再開する）
    SendWorkerMessage { issue_id: IssueId, message: String },
    /// 実行中セッションの一時停止 / 再開をトグルする
    TogglePauseSession { session_id: SessionId },
    /// 人間の判断待ちリクエストに回答し、対象エージェントを再開させる
    ResolveAttention {
        attention_id: AttentionId,
        answer: String,
    },
    /// 人間の判断待ちリクエストをエージェント再開なしで取り下げる（別手段で解決済みの場合）
    DismissAttention { attention_id: AttentionId },
    /// 完了した Sub Issue の GitHub PR を作成（または最新コミットを push）する
    CreatePullRequest { issue_id: IssueId, draft: bool },
    /// レビュー中の Sub Issue に修正フィードバックを送り、Worker を再開する
    RequestChanges { issue_id: IssueId, feedback: String },
    /// In Review の Issue に対して Review エージェントを手動起動（または再実行）する
    RunReview { issue_id: IssueId },
    /// ベースブランチとのマージコンフリクト解消を Worker に依頼して再開する
    ResolveConflicts { issue_id: IssueId },
    /// レビュー済みの Sub Issue を承認・マージし、worktree をクリーンアップして完了にする
    ApproveIssue { issue_id: IssueId },
    /// レビュー依頼のミュート状態を設定する
    SetReviewMuted { issue_id: IssueId, muted: bool },
    /// Backlog の Issue を Ready にし、Linear の state も Todo に変える
    MoveIssueToTodo { issue_id: IssueId },
    /// Issue の Linear ワークフローステータスを指定した状態に変更する
    SetLinearStatus {
        issue_id: IssueId,
        state_name: String,
        #[serde(default)]
        state_id: Option<String>,
        #[serde(default)]
        state_type: Option<String>,
    },
    /// Sub Issue の worktree / ブランチを破棄して Ready に戻す
    DiscardWorktree { issue_id: IssueId },
    /// config.toml を書き換えずに Sub Worker のハーネス・モデル・effort をランタイム上書きする
    SetWorkerConfig {
        harness: AgentBackend,
        model: String,
        effort: Option<String>,
    },
    /// Sub Worker のランタイム上書きを解除して config.toml のデフォルトに戻す
    ResetWorkerConfig,
    /// 統括エージェント（ハートビート）を手動でワンショット実行する
    TriggerHeartbeat,
    /// 統括エージェント（ハートビート）の自動実行をランタイムで有効/無効切替する
    SetHeartbeatEnabled { enabled: bool },
    /// 共有知見の定期整理ジョブを手動でワンショット実行する
    TriggerKnowledgeConsolidation,
    /// 共有知見の定期整理ジョブの自動実行をランタイムで有効/無効切替する
    SetKnowledgeConsolidationEnabled { enabled: bool },
    /// 待機中 Worker キューの優先順位を変更する
    ReorderWorkerQueue { issue_ids: Vec<IssueId> },
    /// 外部エージェント（ターミナル直叩きの claude 等）のフックイベントを取り込む
    ReportExternalHook(Box<ExternalHookPayload>),
    /// 外部エージェントのセッションを kura の一覧から取り除く
    DismissExternalSession { session_id: SessionId },
    /// バックグラウンドイベントを処理し、デモモードでは 1 ステップ進める
    Tick,
}
