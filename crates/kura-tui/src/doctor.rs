use anyhow::Result;
use kura_core::{
    IPC_PROTOCOL_VERSION, IpcClient, KuraConfig, SandboxBackendKind, diagnose_repo_review,
    diagnose_sandbox,
};
use std::path::{Path, PathBuf};

fn diagnose_linear_workspace(
    ws: &kura_core::config::ResolvedLinearWorkspace,
    ws_repos: &[kura_core::config::RepoConfig],
    show_header: bool,
) -> Result<Vec<kura_core::Issue>> {
    let ws_teams: Vec<&str> = ws_repos.iter().map(|r| r.linear_team.as_str()).collect();
    if show_header {
        println!("\nLinear Workspace: {}", ws.display_name());
        println!("  Configured teams: {:?}", ws_teams);
        println!(
            "  Parent label filter: {}",
            ws.normalized_label()
                .unwrap_or("(none — all parent issues)")
        );
        println!(
            "  Parent assignee filter: {}",
            ws.assignee_filter_display()
                .as_deref()
                .unwrap_or("(none — all assignees)")
        );
    }

    if ws.undefined {
        println!("  [ERR] {}", ws.api_key_hint());
        return Ok(Vec::new());
    }

    let Some(api_key) = ws.api_key.clone() else {
        println!("  [ERR] Linear API key missing ({})", ws.api_key_hint());
        return Ok(Vec::new());
    };
    println!("  Linear API key: OK (loaded)");

    let client = kura_core::LinearClient::new(api_key)?;
    let diag = match client.diagnose() {
        Ok(d) => d,
        Err(err) => {
            println!("  [ERR] Linear diagnose failed: {err:#}");
            return Ok(Vec::new());
        }
    };
    println!("\nLinear Viewer: {}", diag.viewer);
    println!("Available Teams:");
    for (key, name) in &diag.teams {
        let marker = if ws_teams.iter().any(|t| t.eq_ignore_ascii_case(key)) {
            "<- configured"
        } else {
            ""
        };
        println!("  - {:<8} {} {}", key, name, marker);
    }

    println!("\nRecent 10 Issues in Workspace:");
    for i in &diag.recent_issues {
        let kind = match &i.parent_key {
            Some(p) => format!("sub of {p}"),
            None => "parent".into(),
        };
        let labels = if i.labels.is_empty() {
            "(no labels)".into()
        } else {
            i.labels.join(", ")
        };
        let assignee = i.assignee.as_deref().unwrap_or("(unassigned)");
        println!(
            "  - {:<10} [team:{} | {} | {} | assignee:{}] labels=[{}] {}",
            i.identifier, i.team_key, kind, i.state_name, assignee, labels, i.title
        );
    }

    if ws_repos.is_empty() {
        return Ok(Vec::new());
    }

    let assignees = ws.normalized_assignees();
    let matched =
        match client.fetch_issues_for_workspace(ws_repos, ws.normalized_label(), &assignees) {
            Ok(m) => m,
            Err(err) => {
                println!("  [ERR] Failed to fetch matching issues: {err:#}");
                return Ok(Vec::new());
            }
        };
    println!(
        "\nCurrent config matches {} issue(s) (parents + subs):",
        matched.len()
    );
    for issue in &matched {
        let repo_name = ws_repos
            .iter()
            .find(|r| r.id == issue.repo_id.0)
            .map(|r| r.name.as_str())
            .unwrap_or(issue.repo_id.0.as_str());
        let prefix = if issue.is_parent() {
            "  -"
        } else {
            "    └─"
        };
        println!(
            "{prefix} {:<10} [{} | {}] {}",
            issue.key,
            issue.status.label(),
            repo_name,
            issue.title
        );
    }

    Ok(matched)
}

pub(crate) fn run_doctor(config_path: &Path) -> Result<()> {
    println!("Config: {}", config_path.display());
    if !config_path.exists() {
        println!("  [ERR] Config file not found. Run `kura init` first.");
        return Ok(());
    }
    let cfg = KuraConfig::load(config_path)?;
    let teams: Vec<&str> = cfg.repos.iter().map(|r| r.linear_team.as_str()).collect();
    println!("  Configured teams: {:?}", teams);
    println!(
        "  Configured parent label filter: {}",
        cfg.linear
            .label
            .as_deref()
            .unwrap_or("(none — all parent issues)")
    );
    println!(
        "  Configured parent assignee filter: {}",
        cfg.linear
            .assignee_filter_display()
            .as_deref()
            .unwrap_or("(none — all assignees)")
    );

    let sb = diagnose_sandbox(&cfg.sandbox);
    println!("\nSandbox:");
    match sb.backend {
        SandboxBackendKind::None => {
            println!("  backend: none (agents run directly on host)");
        }
        _ => {
            let bin = sb.binary.as_deref().unwrap_or("(default)");
            let bin_status = if sb.binary_found { "OK" } else { "ERR" };
            println!(
                "  [{bin_status}] backend={}, binary={bin}",
                sb.backend.label()
            );
            if let Some(hv_ok) = sb.hypervisor_ok {
                let hv_status = if hv_ok { "OK" } else { "ERR" };
                println!("  [{hv_status}] hypervisor available");
            }
            if sb.backend == SandboxBackendKind::Hyperlight {
                let hl = &cfg.sandbox.hyperlight;
                let net_desc = if !hl.net_allow.is_empty() {
                    format!("allow-list ({})", hl.net_allow.join(", "))
                } else if hl.network {
                    "enabled (--net)".into()
                } else {
                    "disabled (default-deny)".into()
                };
                println!(
                    "  hyperlight: runtime={}, initrd={}, snapshot={}, network={net_desc}",
                    hl.runtime.as_deref().unwrap_or("(unset)"),
                    hl.initrd.as_deref().unwrap_or("(unset)"),
                    hl.snapshot.as_deref().unwrap_or("(unset)"),
                );
            }
            for err in &sb.errors {
                println!("  [ERR]  {err}");
            }
            for warn in &sb.warnings {
                println!("  [WARN] {warn}");
            }
        }
    }

    println!("\nRepositories & Review Modes:");
    println!(
        "  Review defaults: mode={}, pr_creation={:?}, local_merge={}, viewer={}, pr_viewer={}",
        cfg.review.mode.label(),
        cfg.review.pr_creation,
        cfg.review.local_merge_strategy.label(),
        cfg.review
            .viewer_command
            .as_deref()
            .unwrap_or("(default: git diff | $PAGER)"),
        cfg.review
            .pr_viewer_command
            .as_deref()
            .unwrap_or("(default: gh pr view --web)")
    );
    for (repo, repo_cfg) in cfg.repositories().iter().zip(cfg.repos.iter()) {
        let path = Path::new(&repo.local_path);
        let configured_mode = repo_cfg.effective_review_mode(cfg.review.mode);
        let ws_tag = match repo_cfg.normalized_linear_workspace() {
            Some(ws) => format!(" | linear_workspace={ws}"),
            None => String::new(),
        };
        if !path.exists() {
            println!(
                "  [ERR] {} -> path does not exist: {}{}",
                repo.name, repo.local_path, ws_tag
            );
        } else {
            let diag = diagnose_repo_review(path, configured_mode);
            let review_info = match &diag.github_remote {
                Some(url) => format!(
                    "review={} (github remote ok, gh_auth={}, remote={url})",
                    diag.effective.label(),
                    diag.gh_authenticated
                ),
                None => format!(
                    "review={} (no GitHub remote -> local diff/merge)",
                    diag.effective.label()
                ),
            };
            if kura_core::git_commit_exists(path, &repo.default_branch) {
                println!(
                    "  [OK]  {} -> {} (branch: {}) | {}{}",
                    repo.name, repo.local_path, repo.default_branch, review_info, ws_tag
                );
            } else if kura_core::git_commit_exists(path, "HEAD") {
                println!(
                    "  [OK]  {} -> {} (default_branch '{}' not found, will fall back to HEAD) | {}{}",
                    repo.name, repo.local_path, repo.default_branch, review_info, ws_tag
                );
            } else {
                println!(
                    "  [ERR] {} -> {} has no git commits yet (HEAD is unborn; run `git add -A && git commit -m \"Initial commit\"` so kura can create worktrees){}",
                    repo.name, repo.local_path, ws_tag
                );
            }
        }
    }

    let workspace_groups = cfg.linear_workspace_groups();
    let multi_workspace = workspace_groups.len() > 1
        || workspace_groups
            .first()
            .is_some_and(|(ws, _)| ws.name.is_some());

    let mut matched = Vec::new();
    if workspace_groups.is_empty() {
        let ws = cfg.linear.resolve_workspace(None);
        matched.extend(diagnose_linear_workspace(&ws, &[], false)?);
    } else {
        for (ws, ws_repos) in &workspace_groups {
            matched.extend(diagnose_linear_workspace(ws, ws_repos, multi_workspace)?);
        }
    }

    let socket_path = cfg.socket_path();
    let ipc = IpcClient::new(&socket_path);
    if let Ok(status) = ipc.fetch_status() {
        println!(
            "\nRunning Daemon: pid {} (protocol v{}, synced {} issue(s))",
            status.pid,
            status.protocol_version,
            status.state.issues.len()
        );
        if let Some(daemon_cfg) = &status.config_path {
            println!("  daemon config:   {daemon_cfg}");
            let expected =
                std::fs::canonicalize(config_path).unwrap_or_else(|_| config_path.to_path_buf());
            let actual =
                std::fs::canonicalize(daemon_cfg).unwrap_or_else(|_| PathBuf::from(daemon_cfg));
            if expected != actual {
                println!(
                    "  [WARN] Daemon is watching {} instead of {}.",
                    actual.display(),
                    expected.display()
                );
            }
        }
        if status.protocol_version != IPC_PROTOCOL_VERSION {
            println!(
                "  [WARN] Outdated daemon (v{}, current binary expects v{IPC_PROTOCOL_VERSION}). Run `kura daemon restart` (or `--force` if workers are active) so config changes reload automatically.",
                status.protocol_version
            );
        } else {
            let daemon_keys: std::collections::HashSet<&str> =
                status.state.issues.iter().map(|i| i.key.as_str()).collect();
            let missing: Vec<&str> = matched
                .iter()
                .map(|i| i.key.as_str())
                .filter(|k| !daemon_keys.contains(k))
                .collect();
            if !missing.is_empty() {
                println!(
                    "  [WARN] {} matched issue(s) not yet in daemon state: {}",
                    missing.len(),
                    missing.join(", ")
                );
                println!("         Press [R] in TUI to sync now, or run `kura daemon restart`.");
            }
        }
    }
    Ok(())
}
