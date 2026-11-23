use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Ensure an isolated git worktree exists for a given Sub Issue so multiple
/// Claude Code workers can run concurrently across repositories without conflicts.
pub fn ensure_worktree(
    repo_path: &Path,
    default_branch: &str,
    worktree_root: &Path,
    repo_name: &str,
    issue_key: &str,
) -> Result<(PathBuf, String)> {
    let slug = sanitize_slug(issue_key);
    let branch_name = format!("kura/{slug}");
    let target_dir = worktree_root.join(sanitize_slug(repo_name)).join(&slug);

    if target_dir.join(".git").exists() {
        return Ok((target_dir, branch_name));
    }

    if !repo_path.exists() {
        bail!("Repository path does not exist: {}", repo_path.display());
    }

    if let Some(parent) = target_dir.parent() {
        fs::create_dir_all(parent).with_context(|| {
            format!("Failed to create worktree parent dir {}", parent.display())
        })?;
    }

    // Choose start ref: prefer default_branch if it resolves to a commit, else fall back to HEAD.
    let start_ref = if git_commit_exists(repo_path, default_branch) {
        default_branch.to_string()
    } else if git_commit_exists(repo_path, "HEAD") {
        "HEAD".to_string()
    } else {
        bail!(
            "Repository '{}' has no commits yet (neither '{}' nor HEAD resolves to a commit). \
             Create an initial commit (e.g. `git add -A && git commit -m \"Initial commit\"`) \
             so kura can create isolated git worktrees.",
            repo_path.display(),
            default_branch
        );
    };

    let output = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["worktree", "add", "-B", &branch_name])
        .arg(&target_dir)
        .arg(&start_ref)
        .output()
        .with_context(|| {
            format!(
                "Failed to execute git worktree add in {}",
                repo_path.display()
            )
        })?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("git worktree add failed: {}", stderr.trim());
    }

    Ok((target_dir, branch_name))
}

/// Check whether `git_ref` resolves to a valid commit in `repo_path`.
pub fn git_commit_exists(repo_path: &Path, git_ref: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .args(["rev-parse", "--verify", &format!("{git_ref}^{{commit}}")])
        .output()
        .is_ok_and(|out| out.status.success())
}

fn sanitize_slug(raw: &str) -> String {
    raw.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_and_reuses_isolated_worktree() {
        let base = std::env::temp_dir().join(format!(
            "kura-wt-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let wt_root = base.join("worktrees");
        fs::create_dir_all(&repo).unwrap();

        let run = |args: &[&str]| {
            let out = Command::new("git")
                .current_dir(&repo)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };

        run(&["init"]);
        run(&["config", "user.email", "test@kura.dev"]);
        run(&["config", "user.name", "Kura Test"]);
        fs::write(repo.join("README.md"), "hello\n").unwrap();
        run(&["add", "README.md"]);
        run(&["commit", "-m", "initial"]);

        let (wt_path, branch) =
            ensure_worktree(&repo, "main", &wt_root, "api-server", "CORE-101").unwrap();
        assert_eq!(branch, "kura/core-101");
        assert!(wt_path.join("README.md").exists());

        // Calling a second time reuses the existing worktree idempotently
        let (wt_path_2, branch_2) =
            ensure_worktree(&repo, "main", &wt_root, "api-server", "CORE-101").unwrap();
        assert_eq!(wt_path, wt_path_2);
        assert_eq!(branch, branch_2);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn unborn_repo_returns_actionable_initial_commit_error() {
        let base = std::env::temp_dir().join(format!(
            "kura-wt-unborn-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let repo = base.join("repo");
        let wt_root = base.join("worktrees");
        fs::create_dir_all(&repo).unwrap();

        let out = Command::new("git")
            .current_dir(&repo)
            .args(["init"])
            .output()
            .unwrap();
        assert!(out.status.success());

        let err = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-16").unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("no commits yet"),
            "expected actionable unborn-repo error, got: {msg}"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
