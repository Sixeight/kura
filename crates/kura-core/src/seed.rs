use crate::model::*;
use chrono::{Duration, Utc};

/// 複数リポジトリ × Linear 親/Sub Issue × 短命親エージェント × 人間判断待ち
/// を体感するためのダミーデータセットを生成する。
pub fn demo_snapshot() -> StateSnapshot {
    let now = Utc::now();

    let repo_api = RepoId("repo-api".into());
    let repo_web = RepoId("repo-web".into());
    let repo_cli = RepoId("repo-cli".into());

    let repos = vec![
        Repository {
            id: repo_api.clone(),
            name: "api-server".into(),
            local_path: "~/src/acme/api-server".into(),
            default_branch: "main".into(),
            linear_team: "CORE".into(),
            review_owner: crate::config::ReviewOwner::SelfReview,
        },
        Repository {
            id: repo_web.clone(),
            name: "web-console".into(),
            local_path: "~/src/acme/web-console".into(),
            default_branch: "main".into(),
            linear_team: "CORE".into(),
            review_owner: crate::config::ReviewOwner::SelfReview,
        },
        Repository {
            id: repo_cli.clone(),
            name: "kura-cli".into(),
            local_path: "~/src/acme/kura-cli".into(),
            default_branch: "main".into(),
            linear_team: "CLI".into(),
            review_owner: crate::config::ReviewOwner::SelfReview,
        },
    ];

    // Parent 1: Cross-repo SSO implementation
    let p1 = IssueId("issue-core-100".into());
    let p1_s1 = IssueId("issue-core-101".into());
    let p1_s2 = IssueId("issue-core-102".into());
    let p1_s3 = IssueId("issue-core-103".into());
    let p1_s4 = IssueId("issue-core-104".into());

    // Parent 2: Billing webhook idempotency (api-server)
    let p2 = IssueId("issue-core-120".into());
    let p2_s1 = IssueId("issue-core-121".into());
    let p2_s2 = IssueId("issue-core-122".into());

    // Parent 3: Ready to start from TUI (kura-cli)
    let p3 = IssueId("issue-cli-42".into());
    let p3_s1 = IssueId("issue-cli-43".into());
    let p3_s2 = IssueId("issue-cli-44".into());

    // Parent 4: no sub-issues; its own worker implements it
    let p4 = IssueId("issue-cli-50".into());
    let p5 = IssueId("issue-cli-60".into());
    let p5_s1 = IssueId("issue-cli-61".into());
    let p2_s3 = IssueId("issue-core-123".into());

    let issues = vec![
        // --- Parent 1 ---
        Issue {
            id: p1.clone(),
            key: "CORE-100".into(),
            title: "OIDC / OAuth2 SSO ログイン対応 (横断タスク)".into(),
            description: "api-server と web-console に跨る SSO 認証基盤の導入。親エージェントが依存順を制御しつつ Sub Issue を並列実行中。".into(),
            repo_id: repo_api.clone(),
            kind: IssueKind::Parent,
            status: IssueStatus::InProgress,
            linear_url: "https://linear.app/acme/issue/CORE-100".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        Issue {
            id: p1_s1.clone(),
            key: "CORE-101".into(),
            title: "OIDC Discovery & JWKS 検証クライアント実装".into(),
            description: "api-server に OIDC IdP メタデータ取得と JWKS キャッシュ・署名検証を実装する。".into(),
            repo_id: repo_api.clone(),
            kind: IssueKind::Sub { parent_id: p1.clone() },
            status: IssueStatus::InReview,
            linear_url: "https://linear.app/acme/issue/CORE-101".into(),
            branch_name: Some("kura/core-101".into()),
            pr_url: Some("https://github.com/acme/api-server/pull/412".into()),
            review_summary: Some(ReviewSummary {
                base_branch: "main".into(),
                commits_ahead: 2,
                files_changed: 3,
                insertions: 214,
                deletions: 18,
                has_uncommitted_changes: false,
                commit_subjects: vec![
                    "a3f1c2e CORE-101: Add OIDC discovery & JWKS verifier".into(),
                    "9d84b10 CORE-101: Add unit tests for kid rotation & TTL cache".into(),
                ],
                conflict_files: vec![],
            }),
            agent_review: Some(AgentReview {
                verdict: ReviewVerdict::Approved,
                summary: "JWKS cache TTL, kid rotation fallback, and signature validation look clean and well-tested.".into(),
                findings: vec![ReviewFinding {
                    severity: "suggestion".into(),
                    file: Some("src/auth/jwks.rs".into()),
                    message: "Consider adding a metric counter for JWKS refresh failures in a follow-up.".into(),
                }],
                round: 1,
                reviewed_at: now - Duration::minutes(17),
                auto_fix_dispatched: false,
                auto_fix_limit_reached: false,
            }),
            linear_fields: Some(LinearFields {
                state_name: "In Review".into(),
                priority: 2,
                assignee: Some("Alice".into()),
                labels: vec!["backend".into(), "auth".into()],
            }),
            review_muted: false,
        },
        Issue {
            id: p1_s2.clone(),
            key: "CORE-102".into(),
            title: "SSO コールバック API & セッション発行".into(),
            description: "state/nonce 検証と既存ユーザーへのアカウント紐付けロジックを実装。".into(),
            repo_id: repo_api.clone(),
            kind: IssueKind::Sub { parent_id: p1.clone() },
            status: IssueStatus::WaitingHuman,
            linear_url: "https://linear.app/acme/issue/CORE-102".into(),
            branch_name: Some("kura/core-102".into()),
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        Issue {
            id: p1_s3.clone(),
            key: "CORE-103".into(),
            title: "ログイン画面への SSO ボタン・エラーハンドリング追加".into(),
            description: "web-console 側に組織別 SSO ボタンとコールバック処理画面を実装する。".into(),
            repo_id: repo_web.clone(),
            kind: IssueKind::Sub { parent_id: p1.clone() },
            status: IssueStatus::InProgress,
            linear_url: "https://linear.app/acme/issue/CORE-103".into(),
            branch_name: Some("kura/core-103".into()),
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        Issue {
            id: p1_s4.clone(),
            key: "CORE-104".into(),
            title: "E2E 認証フロー統合テスト追加".into(),
            description: "api-server + web-console のモック IdP を使った E2E テストを追加。CORE-102/103 完了後に着手。".into(),
            repo_id: repo_web.clone(),
            kind: IssueKind::Sub { parent_id: p1.clone() },
            status: IssueStatus::Ready,
            linear_url: "https://linear.app/acme/issue/CORE-104".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        // --- Parent 2 ---
        Issue {
            id: p2.clone(),
            key: "CORE-120".into(),
            title: "Stripe Webhook の冪等性キー管理・再送耐性強化".into(),
            description: "重複配信された請求イベントによる二重計上を防ぐ。".into(),
            repo_id: repo_api.clone(),
            kind: IssueKind::Parent,
            status: IssueStatus::InProgress,
            linear_url: "https://linear.app/acme/issue/CORE-120".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        Issue {
            id: p2_s1.clone(),
            key: "CORE-121".into(),
            title: "webhook_events テーブル追加とユニーク制約マイグレーション".into(),
            description: "既存テーブルへの NOT NULL カラム追加を伴うため、本番マイグレーション方針の確認が必要。".into(),
            repo_id: repo_api.clone(),
            kind: IssueKind::Sub { parent_id: p2.clone() },
            status: IssueStatus::WaitingHuman,
            linear_url: "https://linear.app/acme/issue/CORE-121".into(),
            branch_name: Some("kura/core-121".into()),
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        Issue {
            id: p2_s2.clone(),
            key: "CORE-122".into(),
            title: "リトライワーカーの冪等処理とテストケース拡充".into(),
            description: "同時到着レースコンディションの再現テストとロック制御を実装。".into(),
            repo_id: repo_api.clone(),
            kind: IssueKind::Sub { parent_id: p2.clone() },
            status: IssueStatus::InProgress,
            linear_url: "https://linear.app/acme/issue/CORE-122".into(),
            branch_name: Some("kura/core-122".into()),
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        Issue {
            id: p2_s3.clone(),
            key: "CORE-123".into(),
            title: "Webhook 再送のメトリクスをダッシュボードに出す".into(),
            description: "Backlog の Sub Issue。今回のスコープ外で後回し。".into(),
            repo_id: repo_api.clone(),
            kind: IssueKind::Sub { parent_id: p2.clone() },
            status: IssueStatus::Backlog,
            linear_url: "https://linear.app/acme/issue/CORE-123".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        // --- Parent 3 (Idle / Ready to launch!) ---
        Issue {
            id: p3.clone(),
            key: "CLI-42".into(),
            title: "複数リポジトリ定義ファイル (kura.toml) の読み込み実装".into(),
            description: "ローカル複数リポジトリと Linear チーム/ラベルの対応付けを TOML で定義できるようにする。[s] キーで親エージェントを開始できます。".into(),
            repo_id: repo_cli.clone(),
            kind: IssueKind::Parent,
            status: IssueStatus::Ready,
            linear_url: "https://linear.app/acme/issue/CLI-42".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        Issue {
            id: p3_s1.clone(),
            key: "CLI-43".into(),
            title: "kura.toml スキーマ定義とバリデーション".into(),
            description: "serde + toml でリポジトリ一覧と worktree ベースパスを読み込み、存在チェックを行う。".into(),
            repo_id: repo_cli.clone(),
            kind: IssueKind::Sub { parent_id: p3.clone() },
            status: IssueStatus::Ready,
            linear_url: "https://linear.app/acme/issue/CLI-43".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        Issue {
            id: p3_s2.clone(),
            key: "CLI-44".into(),
            title: "リポジトリ自動検出と init サブコマンド実装".into(),
            description: "`kura init` でカレントディレクトリ配下の git リポジトリを対話登録する。".into(),
            repo_id: repo_cli.clone(),
            kind: IssueKind::Sub { parent_id: p3.clone() },
            status: IssueStatus::Ready,
            linear_url: "https://linear.app/acme/issue/CLI-44".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        // --- Parent 4 (no sub-issues) ---
        Issue {
            id: p4.clone(),
            key: "CLI-50".into(),
            title: "README に kura.toml の設定例を追記する".into(),
            description: "Sub Issue を持たない小さなタスク。[s] キーで開始すると、この Issue 自体をワーカーが実装する。".into(),
            repo_id: repo_cli.clone(),
            kind: IssueKind::Parent,
            status: IssueStatus::Ready,
            linear_url: "https://linear.app/acme/issue/CLI-50".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        // --- Parent 5 (Backlog) ---
        Issue {
            id: p5.clone(),
            key: "CLI-60".into(),
            title: "kura status コマンドの JSON 出力".into(),
            description: "Backlog のタスク。[b] で表示を切り替え、[T] で Todo に変更できる。".into(),
            repo_id: repo_cli.clone(),
            kind: IssueKind::Parent,
            status: IssueStatus::Backlog,
            linear_url: "https://linear.app/acme/issue/CLI-60".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
        Issue {
            id: p5_s1.clone(),
            key: "CLI-61".into(),
            title: "status の JSON スキーマを決める".into(),
            description: "親は Backlog だが、この Sub Issue は先に Todo になっている。".into(),
            repo_id: repo_cli.clone(),
            kind: IssueKind::Sub { parent_id: p5.clone() },
            status: IssueStatus::Ready,
            linear_url: "https://linear.app/acme/issue/CLI-61".into(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        },
    ];

    let parent_contexts = vec![
        ParentContext {
            issue_id: p1.clone(),
            state: ParentState::Sleeping,
            summary: "CORE-101 完了済み。CORE-102 は既存メールアカウント自動統合の仕様判断待ち。CORE-103 (web-console) は並列進行中。CORE-104 は両方の完了後に自動起動予定。".into(),
            plan: vec![
                "[x] 1. CORE-101: api-server 側 JWKS クライアント実装".into(),
                "[!] 2. CORE-102: コールバック API (人間の仕様確認待ち)".into(),
                "[~] 3. CORE-103: web-console ログイン UI 実装中".into(),
                "[ ] 4. CORE-104: クロスリポジトリ E2E テスト".into(),
            ],
            decisions: vec![
                "JWKS キャッシュ TTL は 15 分 + kid ミス時強制リフレッシュを採用 (CORE-101)".into(),
                "api-server と web-console の worktree を分離して並列実行".into(),
            ],
            messages: vec![
                ParentMessage {
                    sender: ParentMessageSender::Operator,
                    content: "CORE-104 の E2E テストは CORE-102 と CORE-103 の完了後に進めてください".into(),
                    timestamp: now - Duration::minutes(6),
                    delivered: true,
                },
                ParentMessage {
                    sender: ParentMessageSender::Parent,
                    content: "了解しました。CORE-102 と CORE-103 が両方完了したタイミングで CORE-104 をディスパッチします。".into(),
                    timestamp: now - Duration::minutes(5),
                    delivered: true,
                },
            ],
            wake_count: 3,
            total_tokens: 18_420,
            last_woke_reason: Some("CORE-101 完了イベントを受信 → CORE-102/103 を起動してスリープ".into()),
            last_woke_at: Some(now - Duration::minutes(4)),
            awake_ticks_remaining: 0,
        },
        ParentContext {
            issue_id: p2.clone(),
            state: ParentState::Sleeping,
            summary: "CORE-121 のスキーマ変更にダウンタイム懸念があるため人間に承認依頼中。CORE-122 のロジック側は先行して実装中。".into(),
            plan: vec![
                "[!] 1. CORE-121: webhook_events マイグレーション承認待ち".into(),
                "[~] 2. CORE-122: リトライワーカー冪等処理・レーステスト実装中".into(),
            ],
            decisions: vec![
                "冪等キーは Stripe event.id を SHA-256 せずそのまま VARCHAR(128) PK とする".into(),
            ],
            messages: vec![],
            wake_count: 2,
            total_tokens: 11_250,
            last_woke_reason: Some("親 Issue 開始時の計画生成 → Sub 2 件を起動してスリープ".into()),
            last_woke_at: Some(now - Duration::minutes(9)),
            awake_ticks_remaining: 0,
        },
        ParentContext {
            issue_id: p3.clone(),
            state: ParentState::Idle,
            summary: "未開始。Linear から取り込み済み。[s] キーで親エージェントを短命起動すると計画作成と Sub Issue のディスパッチを開始します。".into(),
            plan: vec![
                "[ ] 1. CLI-43: kura.toml スキーマ定義とバリデーション".into(),
                "[ ] 2. CLI-44: init サブコマンド実装".into(),
            ],
            decisions: vec![],
            messages: vec![],
            wake_count: 0,
            total_tokens: 0,
            last_woke_reason: None,
            last_woke_at: None,
            awake_ticks_remaining: 0,
        },
    ];

    let s_101 = SessionId("sess-core-101-1".into());
    let s_102 = SessionId("sess-core-102-1".into());
    let s_103 = SessionId("sess-core-103-1".into());
    let s_121 = SessionId("sess-core-121-1".into());
    let s_122 = SessionId("sess-core-122-1".into());

    let sessions = vec![
        AgentSession {
            id: s_101.clone(),
            issue_id: p1_s1.clone(),
            repo_id: repo_api.clone(),
            role: SessionRole::SubWorker,
            status: SessionStatus::Completed,
            backend: AgentBackend::Simulated,
            model: "claude-opus-4-6".into(),
            effort: Some("high".into()),
            external_session_id: None,
            worktree_path: Some("~/.kura/worktrees/api-server/core-101".into()),
            progress_pct: 100,
            tokens_used: 42_180,
            token_usage: TokenUsage {
                input_tokens: 480,
                output_tokens: 2_900,
                cache_creation_input_tokens: 6_800,
                cache_read_input_tokens: 32_000,
                cost_usd: 0.40,
            },
            started_at: now - Duration::minutes(18),
            updated_at: now - Duration::minutes(5),
            logs: vec![
                LogEntry {
                    timestamp: now - Duration::minutes(17),
                    level: LogLevel::Tool,
                    message: "Read src/auth/mod.rs & Cargo.toml".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(10),
                    level: LogLevel::Tool,
                    message: "Edit src/auth/oidc_jwks.rs (+214 lines)".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(6),
                    level: LogLevel::Success,
                    message: "cargo test auth::oidc -> 14 passed, 0 failed".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(5),
                    level: LogLevel::Success,
                    message: "PR #412 を作成してセッション完了".into(),
                },
            ],
            final_report: Some(
                "OIDC discovery と JWKS 検証を src/auth/oidc_jwks.rs に実装した。\n\
                 - JWKS は 15 分キャッシュし、kid が見つからなければ強制リフレッシュする\n\
                 - cargo test auth::oidc: 14 passed\n\
                 PR #412 を作成済み。"
                    .into(),
            ),
            progress: SessionProgress {
                phase: SessionPhase::WrappingUp,
                current_summary: Some("OIDC discovery と JWKS 検証を実装し PR #412 を作成完了".into()),
                blocker_note: None,
                todos: vec![
                    TodoItem {
                        content: "OIDC discovery エンドポイント取得".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "JWKS キャッシュと kid リフレッシュ".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "ユニットテストと PR 作成".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                ],
                milestones: vec![
                    SessionMilestone {
                        timestamp: now - Duration::minutes(17),
                        phase: SessionPhase::Exploring,
                        label: "Exploring codebase".into(),
                    },
                    SessionMilestone {
                        timestamp: now - Duration::minutes(10),
                        phase: SessionPhase::Implementing,
                        label: "Implementing changes".into(),
                    },
                    SessionMilestone {
                        timestamp: now - Duration::minutes(6),
                        phase: SessionPhase::Testing,
                        label: "Running tests & checks".into(),
                    },
                    SessionMilestone {
                        timestamp: now - Duration::minutes(5),
                        phase: SessionPhase::WrappingUp,
                        label: "Wrapping up".into(),
                    },
                ],
                activity_history: vec![2, 4, 3, 6, 8, 5, 4, 7, 3, 2, 1],
                window_events: 0,
            },
        },
        AgentSession {
            id: s_102.clone(),
            issue_id: p1_s2.clone(),
            repo_id: repo_api.clone(),
            role: SessionRole::SubWorker,
            status: SessionStatus::WaitingHuman,
            backend: AgentBackend::Simulated,
            model: "claude-opus-4-6".into(),
            effort: Some("high".into()),
            external_session_id: None,
            worktree_path: Some("~/.kura/worktrees/api-server/core-102".into()),
            progress_pct: 55,
            tokens_used: 29_800,
            token_usage: TokenUsage {
                input_tokens: 320,
                output_tokens: 1_980,
                cache_creation_input_tokens: 5_500,
                cache_read_input_tokens: 22_000,
                cost_usd: 0.29,
            },
            started_at: now - Duration::minutes(12),
            updated_at: now - Duration::minutes(2),
            logs: vec![
                LogEntry {
                    timestamp: now - Duration::minutes(11),
                    level: LogLevel::Info,
                    message: "worktree api-server/core-102 で作業開始".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(7),
                    level: LogLevel::Tool,
                    message: "Edit src/routes/auth_sso.rs (state/nonce 検証を実装)".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(2),
                    level: LogLevel::Warn,
                    message: "既存メールアカウントとの自動リンク仕様が未定義のため判断待ちを起票"
                        .into(),
                },
            ],
            final_report: None,
            progress: SessionProgress {
                phase: SessionPhase::Implementing,
                current_summary: Some(
                    "state/nonce 検証まで実装済み。既存メールアカウントとの自動リンク仕様の確認待ち"
                        .into(),
                ),
                blocker_note: Some(
                    "既存メールアカウントとの自動リンク仕様が未定義のため判断待ちを起票".into(),
                ),
                todos: vec![],
                milestones: vec![SessionMilestone {
                    timestamp: now - Duration::minutes(7),
                    phase: SessionPhase::Implementing,
                    label: "Implementing changes".into(),
                }],
                activity_history: vec![1, 3, 5, 4, 2, 0, 0],
                window_events: 0,
            },
        },
        AgentSession {
            id: s_103.clone(),
            issue_id: p1_s3.clone(),
            repo_id: repo_web.clone(),
            role: SessionRole::SubWorker,
            status: SessionStatus::Running,
            backend: AgentBackend::Simulated,
            model: "claude-opus-4-6".into(),
            effort: Some("high".into()),
            external_session_id: None,
            worktree_path: Some("~/.kura/worktrees/web-console/core-103".into()),
            progress_pct: 68,
            tokens_used: 31_450,
            token_usage: TokenUsage {
                input_tokens: 350,
                output_tokens: 2_100,
                cache_creation_input_tokens: 5_200,
                cache_read_input_tokens: 23_800,
                cost_usd: 0.30,
            },
            started_at: now - Duration::minutes(10),
            updated_at: now - Duration::seconds(15),
            logs: vec![
                LogEntry {
                    timestamp: now - Duration::minutes(9),
                    level: LogLevel::Info,
                    message: "worktree web-console/core-103 で作業開始".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(5),
                    level: LogLevel::Tool,
                    message: "Edit src/pages/LoginPage.tsx (組織ドメイン入力と SSO ボタン追加)"
                        .into(),
                },
                LogEntry {
                    timestamp: now - Duration::seconds(30),
                    level: LogLevel::Tool,
                    message: "Run pnpm test --filter web-console auth".into(),
                },
            ],
            final_report: None,
            progress: SessionProgress {
                phase: SessionPhase::Testing,
                current_summary: Some(
                    "ログイン画面に組織ドメイン入力と SSO ボタンを追加し、認証テストを実行中"
                        .into(),
                ),
                blocker_note: None,
                todos: vec![
                    TodoItem {
                        content: "既存ログインフォームの構成を調査".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "組織ドメイン入力と SSO リダイレクトボタンを実装".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "認証エラーハンドリングとユニットテストを検証".into(),
                        status: TodoStatus::InProgress,
                        active_form: Some("認証テストを実行・検証中".into()),
                    },
                    TodoItem {
                        content: "差分をセルフレビューしてコミット".into(),
                        status: TodoStatus::Pending,
                        active_form: None,
                    },
                ],
                milestones: vec![
                    SessionMilestone {
                        timestamp: now - Duration::minutes(9),
                        phase: SessionPhase::Exploring,
                        label: "Exploring codebase".into(),
                    },
                    SessionMilestone {
                        timestamp: now - Duration::minutes(5),
                        phase: SessionPhase::Implementing,
                        label: "Implementing changes".into(),
                    },
                    SessionMilestone {
                        timestamp: now - Duration::seconds(30),
                        phase: SessionPhase::Testing,
                        label: "Running tests & checks".into(),
                    },
                ],
                activity_history: vec![1, 3, 5, 4, 7, 8, 6, 5, 7, 4],
                window_events: 0,
            },
        },
        AgentSession {
            id: s_121.clone(),
            issue_id: p2_s1.clone(),
            repo_id: repo_api.clone(),
            role: SessionRole::SubWorker,
            status: SessionStatus::WaitingHuman,
            backend: AgentBackend::Simulated,
            model: "claude-opus-4-6".into(),
            effort: Some("high".into()),
            external_session_id: None,
            worktree_path: Some("~/.kura/worktrees/api-server/core-121".into()),
            progress_pct: 40,
            tokens_used: 19_600,
            token_usage: TokenUsage {
                input_tokens: 200,
                output_tokens: 1_200,
                cache_creation_input_tokens: 4_200,
                cache_read_input_tokens: 14_000,
                cost_usd: 0.19,
            },
            started_at: now - Duration::minutes(9),
            updated_at: now - Duration::minutes(3),
            logs: vec![
                LogEntry {
                    timestamp: now - Duration::minutes(8),
                    level: LogLevel::Tool,
                    message: "Read migrations/20261101_billing.sql".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(3),
                    level: LogLevel::Warn,
                    message:
                        "既存 invoices テーブルに NOT NULL 制約を貼る手順について承認待ちを起票"
                            .into(),
                },
            ],
            final_report: None,
            progress: SessionProgress {
                phase: SessionPhase::Exploring,
                current_summary: Some(
                    "マイグレーション手順を確認中。既存テーブルの NOT NULL 制約追加の承認待ち"
                        .into(),
                ),
                blocker_note: Some(
                    "既存 invoices テーブルに NOT NULL 制約を貼る手順について承認待ちを起票"
                        .into(),
                ),
                todos: vec![],
                milestones: vec![SessionMilestone {
                    timestamp: now - Duration::minutes(8),
                    phase: SessionPhase::Exploring,
                    label: "Exploring codebase".into(),
                }],
                activity_history: vec![2, 4, 3, 1, 0, 0],
                window_events: 0,
            },
        },
        AgentSession {
            id: s_122.clone(),
            issue_id: p2_s2.clone(),
            repo_id: repo_api.clone(),
            role: SessionRole::SubWorker,
            status: SessionStatus::Running,
            backend: AgentBackend::Simulated,
            model: "claude-opus-4-6".into(),
            effort: Some("high".into()),
            external_session_id: None,
            worktree_path: Some("~/.kura/worktrees/api-server/core-122".into()),
            progress_pct: 42,
            tokens_used: 22_900,
            token_usage: TokenUsage {
                input_tokens: 250,
                output_tokens: 1_450,
                cache_creation_input_tokens: 4_700,
                cache_read_input_tokens: 16_500,
                cost_usd: 0.22,
            },
            started_at: now - Duration::minutes(8),
            updated_at: now - Duration::seconds(20),
            logs: vec![
                LogEntry {
                    timestamp: now - Duration::minutes(7),
                    level: LogLevel::Tool,
                    message: "Edit src/workers/stripe_webhook.rs (SELECT FOR UPDATE SKIP LOCKED)"
                        .into(),
                },
                LogEntry {
                    timestamp: now - Duration::seconds(25),
                    level: LogLevel::Info,
                    message: "並列リトライ競合テストを作成中...".into(),
                },
            ],
            final_report: None,
            progress: SessionProgress {
                phase: SessionPhase::Implementing,
                current_summary: Some(
                    "SELECT FOR UPDATE SKIP LOCKED で二重処理を防止し、並列リトライの競合テストを作成中"
                        .into(),
                ),
                blocker_note: None,
                todos: vec![
                    TodoItem {
                        content: "Webhook ワーカーの排他制御を実装".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "並列リトライ競合テストを作成".into(),
                        status: TodoStatus::InProgress,
                        active_form: Some("並列リトライ競合テストを作成中".into()),
                    },
                    TodoItem {
                        content: "cargo test で全テスト通過を確認".into(),
                        status: TodoStatus::Pending,
                        active_form: None,
                    },
                ],
                milestones: vec![
                    SessionMilestone {
                        timestamp: now - Duration::minutes(8),
                        phase: SessionPhase::Exploring,
                        label: "Exploring codebase".into(),
                    },
                    SessionMilestone {
                        timestamp: now - Duration::minutes(7),
                        phase: SessionPhase::Implementing,
                        label: "Implementing changes".into(),
                    },
                ],
                activity_history: vec![2, 3, 6, 5, 4, 6, 7, 5],
                window_events: 0,
            },
        },
    ];

    let attentions = vec![
        AttentionRequest {
            id: AttentionId("att-1".into()),
            issue_id: p1_s2.clone(),
            session_id: s_102,
            repo_id: repo_api.clone(),
            role: SessionRole::SubWorker,
            severity: AttentionSeverity::Decision,
            title: "既存メール一致ユーザーの SSO 自動統合ポリシー".into(),
            question: "OIDC ログイン時に既存パスワードユーザーと同じ email が返った場合、自動でアカウント統合してよいですか？".into(),
            context: "email_verified=true の IdP でも、アカウント乗っ取り防止のため初回のみパスワード確認を挟む案と、信頼済み組織ドメインなら自動統合する案があります。".into(),
            options: vec![
                "email_verified=true かつ組織ドメイン一致なら自動統合する (推奨)".into(),
                "常に初回パスワード再確認を要求して手動リンクさせる".into(),
                "自動統合せずエラーを返して管理者に連絡させる".into(),
            ],
            created_at: now - Duration::minutes(2),
            status: AttentionStatus::Pending,
        },
        AttentionRequest {
            id: AttentionId("att-2".into()),
            issue_id: p2_s1.clone(),
            session_id: s_121,
            repo_id: repo_api.clone(),
            role: SessionRole::SubWorker,
            severity: AttentionSeverity::Approval,
            title: "本番 DB マイグレーションの 2 段階デプロイ承認".into(),
            question: "invoices テーブル (約 1,200 万行) へのカラム追加を NULL 許容 + バックフィル + NOT VALID 制約の 2 段階マイグレーションに切り替えてよいですか？".into(),
            context: "Linear の Sub Issue 仕様には単一マイグレーションとありますが、Postgres でテーブルロックを避けるため 2 段階分割を提案します。".into(),
            options: vec![
                "承認: 2 段階ゼロダウンタイム構成で進める (推奨)".into(),
                "単一マイグレーションのまま進める (メンテナンス枠で実施)".into(),
                "親エージェントに仕様を差し戻して Sub Issue を分割する".into(),
            ],
            created_at: now - Duration::minutes(3),
            status: AttentionStatus::Pending,
        },
    ];

    let events = vec![
        SystemEvent {
            timestamp: now - Duration::minutes(9),
            repo_id: Some(repo_api.clone()),
            issue_key: Some("CORE-120".into()),
            message: "親エージェント短命起動 (4,820 tok) → CORE-121, CORE-122 を開始してスリープ"
                .into(),
        },
        SystemEvent {
            timestamp: now - Duration::minutes(4),
            repo_id: Some(repo_api.clone()),
            issue_key: Some("CORE-100".into()),
            message: "CORE-101 完了を検知 → 親エージェント起動 (3,190 tok) → 進捗更新してスリープ"
                .into(),
        },
        SystemEvent {
            timestamp: now - Duration::minutes(3),
            repo_id: Some(repo_api.clone()),
            issue_key: Some("CORE-121".into()),
            message: "[APPROVAL] 本番マイグレーション方針の確認を人間に送信".into(),
        },
        SystemEvent {
            timestamp: now - Duration::minutes(2),
            repo_id: Some(repo_api),
            issue_key: Some("CORE-102".into()),
            message: "[DECISION] SSO 自動統合ポリシーの確認を人間に送信".into(),
        },
    ];

    StateSnapshot {
        repos,
        issues,
        parent_contexts,
        sessions,
        attentions,
        events,
        tick_count: 0,
        worker_settings: WorkerSettingsState {
            harness: AgentBackend::ClaudeCode,
            model: "opus".into(),
            effort: None,
            overridden: false,
            harness_defaults: crate::config::KuraConfig::default().worker_defaults(),
        },
        knowledge: KnowledgeContext {
            pending_inbox_count: 3,
            ..Default::default()
        },
        ..Default::default()
    }
}
