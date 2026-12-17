use crate::model::*;
use chrono::{Duration, Utc};

/// Generates a sample dataset demonstrating multi-repo Linear Parent/Sub Issues,
/// stateless one-shot parent orchestrators, and human-in-the-loop attention requests.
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
            title: "OIDC / OAuth2 SSO login support (cross-repo)".into(),
            description: "Introduce SSO authentication across api-server and web-console. Parent orchestrator coordinates dependencies while dispatching Sub Issues in parallel.".into(),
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
            title: "Implement OIDC Discovery & JWKS verifier client".into(),
            description: "Fetch OIDC IdP metadata in api-server with JWKS caching and signature verification.".into(),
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
            title: "SSO callback API & session issuance".into(),
            description: "Implement state/nonce validation and account linking for existing users.".into(),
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
            title: "Add SSO button & error handling to login page".into(),
            description: "Add per-organization SSO login button and callback view in web-console.".into(),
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
            title: "Add E2E authentication flow integration tests".into(),
            description: "Add E2E tests using a mock IdP across api-server and web-console. Starts after CORE-102/103 finish.".into(),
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
            title: "Stripe Webhook idempotency keys & retry resilience".into(),
            description: "Prevent double billing from duplicate webhook event deliveries.".into(),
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
            title: "Add webhook_events table & unique constraint migration".into(),
            description: "Adds a NOT NULL column to an existing table; requires production migration strategy approval.".into(),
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
            title: "Idempotent retry worker & race-condition tests".into(),
            description: "Implement row-level locking and concurrent delivery race-condition tests.".into(),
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
            title: "Expose webhook retry metrics on dashboard".into(),
            description: "Backlog Sub Issue deferred outside the current scope.".into(),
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
            title: "Load multi-repo config file (kura.toml)".into(),
            description: "Map local repositories to Linear teams and labels via TOML. Press [s] to start the parent orchestrator.".into(),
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
            title: "Define kura.toml schema & validation".into(),
            description: "Parse repository list and worktree root with serde + toml and validate paths.".into(),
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
            title: "Auto-detect repositories & implement init command".into(),
            description: "Interactively register git repositories under the current directory via `kura init`.".into(),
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
            title: "Document kura.toml configuration examples in README".into(),
            description: "Small standalone task with no Sub Issues. Starting it dispatches a worker directly.".into(),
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
            title: "Add JSON output to kura status command".into(),
            description: "Backlog task. Toggle visibility with [b] or promote to Todo with [T].".into(),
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
            title: "Design JSON schema for status output".into(),
            description: "Parent is in Backlog, while this Sub Issue is already promoted to Todo.".into(),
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
            summary: "CORE-101 completed. CORE-102 is awaiting a human decision on auto-linking existing email accounts. CORE-103 (web-console) is running in parallel. CORE-104 will auto-dispatch once both finish.".into(),
            plan: vec![
                "[x] 1. CORE-101: Implement JWKS client in api-server".into(),
                "[!] 2. CORE-102: Callback API (waiting on product decision)".into(),
                "[~] 3. CORE-103: web-console login UI in progress".into(),
                "[ ] 4. CORE-104: Cross-repo E2E integration tests".into(),
            ],
            decisions: vec![
                "Use 15-minute JWKS cache TTL with forced refresh on kid miss (CORE-101)".into(),
                "Run api-server and web-console in separate git worktrees in parallel".into(),
            ],
            messages: vec![
                ParentMessage {
                    sender: ParentMessageSender::Operator,
                    content: "Hold CORE-104 E2E tests until both CORE-102 and CORE-103 are complete.".into(),
                    timestamp: now - Duration::minutes(6),
                    delivered: true,
                },
                ParentMessage {
                    sender: ParentMessageSender::Parent,
                    content: "Understood. I will dispatch CORE-104 automatically once both CORE-102 and CORE-103 finish.".into(),
                    timestamp: now - Duration::minutes(5),
                    delivered: true,
                },
            ],
            wake_count: 3,
            total_tokens: 18_420,
            last_woke_reason: Some("Received CORE-101 completion -> dispatched CORE-102/103 and slept".into()),
            last_woke_at: Some(now - Duration::minutes(4)),
            awake_ticks_remaining: 0,
        },
        ParentContext {
            issue_id: p2.clone(),
            state: ParentState::Sleeping,
            summary: "CORE-121 is awaiting human approval due to production table lock risk. CORE-122 worker logic is proceeding in parallel.".into(),
            plan: vec![
                "[!] 1. CORE-121: Awaiting webhook_events migration approval".into(),
                "[~] 2. CORE-122: Implementing idempotent retry worker & race tests".into(),
            ],
            decisions: vec![
                "Store Stripe event.id directly as VARCHAR(128) PK without SHA-256 hashing".into(),
            ],
            messages: vec![],
            wake_count: 2,
            total_tokens: 11_250,
            last_woke_reason: Some("Initial plan created on parent start -> dispatched 2 sub-issues and slept".into()),
            last_woke_at: Some(now - Duration::minutes(9)),
            awake_ticks_remaining: 0,
        },
        ParentContext {
            issue_id: p3.clone(),
            state: ParentState::Idle,
            summary: "Not started. Synced from Linear. Press [s] to wake the parent orchestrator, generate a plan, and dispatch Sub Issues.".into(),
            plan: vec![
                "[ ] 1. CLI-43: Define kura.toml schema & validation".into(),
                "[ ] 2. CLI-44: Implement init subcommand".into(),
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
                    message: "Created PR #412 and completed session".into(),
                },
            ],
            final_report: Some(
                "Implemented OIDC discovery and JWKS verification in src/auth/oidc_jwks.rs.\n\
                 - Caches JWKS for 15 minutes with forced refresh on unknown kid\n\
                 - cargo test auth::oidc: 14 passed\n\
                 Opened PR #412."
                    .into(),
            ),
            progress: SessionProgress {
                phase: SessionPhase::WrappingUp,
                current_summary: Some("Implemented OIDC discovery & JWKS verification and opened PR #412".into()),
                blocker_note: None,
                todos: vec![
                    TodoItem {
                        content: "Fetch OIDC discovery metadata endpoint".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "Implement JWKS cache & kid refresh".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "Add unit tests and open PR".into(),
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
                    message: "Started in worktree api-server/core-102".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(7),
                    level: LogLevel::Tool,
                    message: "Edit src/routes/auth_sso.rs (state/nonce validation)".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(2),
                    level: LogLevel::Warn,
                    message: "Raised decision request: auto-linking policy for existing email accounts is unspecified"
                        .into(),
                },
            ],
            final_report: None,
            progress: SessionProgress {
                phase: SessionPhase::Implementing,
                current_summary: Some(
                    "Implemented state/nonce validation; awaiting decision on auto-linking existing email accounts"
                        .into(),
                ),
                blocker_note: Some(
                    "Raised decision request: auto-linking policy for existing email accounts is unspecified".into(),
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
                    message: "Started in worktree web-console/core-103".into(),
                },
                LogEntry {
                    timestamp: now - Duration::minutes(5),
                    level: LogLevel::Tool,
                    message: "Edit src/pages/LoginPage.tsx (org domain input & SSO button)"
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
                    "Added org domain input & SSO button to login page; running auth unit tests"
                        .into(),
                ),
                blocker_note: None,
                todos: vec![
                    TodoItem {
                        content: "Inspect existing login form structure".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "Implement org domain input & SSO redirect button".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "Verify auth error handling and unit tests".into(),
                        status: TodoStatus::InProgress,
                        active_form: Some("Running & verifying auth tests".into()),
                    },
                    TodoItem {
                        content: "Self-review diff and commit".into(),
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
                        "Raised approval request for adding NOT NULL constraint to invoices table"
                            .into(),
                },
            ],
            final_report: None,
            progress: SessionProgress {
                phase: SessionPhase::Exploring,
                current_summary: Some(
                    "Reviewing migration steps; awaiting approval for NOT NULL constraint on invoices"
                        .into(),
                ),
                blocker_note: Some(
                    "Raised approval request for adding NOT NULL constraint to invoices table"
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
                    message: "Writing concurrent retry race-condition tests...".into(),
                },
            ],
            final_report: None,
            progress: SessionProgress {
                phase: SessionPhase::Implementing,
                current_summary: Some(
                    "Added SELECT FOR UPDATE SKIP LOCKED guard; writing concurrent retry race tests"
                        .into(),
                ),
                blocker_note: None,
                todos: vec![
                    TodoItem {
                        content: "Implement webhook worker locking".into(),
                        status: TodoStatus::Completed,
                        active_form: None,
                    },
                    TodoItem {
                        content: "Write concurrent retry race-condition tests".into(),
                        status: TodoStatus::InProgress,
                        active_form: Some("Writing concurrent retry race-condition tests".into()),
                    },
                    TodoItem {
                        content: "Verify full test suite passes with cargo test".into(),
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
            title: "Auto-link policy for SSO users with matching email".into(),
            question: "When OIDC login returns an email matching an existing password account, should we link them automatically?".into(),
            context: "Even with email_verified=true from the IdP, we can either require a one-time password confirmation to prevent account takeover, or auto-link when the organization domain is verified.".into(),
            options: vec![
                "Auto-link when email_verified=true and org domain matches (Recommended)".into(),
                "Always require password re-verification for manual linking".into(),
                "Reject auto-linking and prompt the user to contact an admin".into(),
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
            title: "Approve 2-phase zero-downtime DB migration".into(),
            question: "Switch the invoices table (~12M rows) column addition to a 2-phase migration (nullable column + backfill + NOT VALID constraint)?".into(),
            context: "The Linear Sub Issue specifies a single migration, but splitting it into 2 phases avoids a full table lock on Postgres in production.".into(),
            options: vec![
                "Approve: proceed with 2-phase zero-downtime migration (Recommended)".into(),
                "Keep single migration (schedule during maintenance window)".into(),
                "Send back to parent orchestrator to split into separate Sub Issues".into(),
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
            message: "Parent one-shot wake (4,820 tok) -> dispatched CORE-121, CORE-122 and slept"
                .into(),
        },
        SystemEvent {
            timestamp: now - Duration::minutes(4),
            repo_id: Some(repo_api.clone()),
            issue_key: Some("CORE-100".into()),
            message: "Detected CORE-101 completion -> woke parent (3,190 tok) -> updated memo and slept"
                .into(),
        },
        SystemEvent {
            timestamp: now - Duration::minutes(3),
            repo_id: Some(repo_api.clone()),
            issue_key: Some("CORE-121".into()),
            message: "[APPROVAL] Sent production migration strategy request to Attention Inbox".into(),
        },
        SystemEvent {
            timestamp: now - Duration::minutes(2),
            repo_id: Some(repo_api),
            issue_key: Some("CORE-102".into()),
            message: "[DECISION] Sent SSO auto-linking policy question to Attention Inbox".into(),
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
