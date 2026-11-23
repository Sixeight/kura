use anyhow::{Context, Result, bail};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Ensure an isolated git worktree exists for a given Sub Issue so multiple
/// Claude Code workers can run concurrently across repositories without conflicts.
///
/// Worktrees are created with `git waku create` under
/// `<worktree_root>/<repo>/<branch with '/' replaced by '-'>` so waku's
/// configured link/copy targets and post-create hooks apply.
pub fn ensure_worktree(
    repo_path: &Path,
    default_branch: &str,
    worktree_root: &Path,
    repo_name: &str,
    issue_key: &str,
) -> Result<(PathBuf, String)> {
    let slug = sanitize_slug(issue_key);
    let branch_name = format!("kura/{slug}");
    let repo_dir = worktree_root.join(sanitize_slug(repo_name));

    // Worktrees created before kura used waku live at `<repo>/<issue-key>`.
    let issue_key_dir = repo_dir.join(&slug);
    if issue_key_dir.join(".git").exists() {
        return Ok((issue_key_dir, branch_name));
    }

    if !repo_path.exists() {
        bail!("Repository path does not exist: {}", repo_path.display());
    }

    fs::create_dir_all(&repo_dir).with_context(|| {
        format!(
            "Failed to create worktree parent dir {}",
            repo_dir.display()
        )
    })?;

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

    // --no-fetch: a background fetch would fail on repos without origin and could
    // fast-forward the branch under a running worker.
    run_waku(
        repo_path,
        &repo_dir,
        &["create", &branch_name, "--from", &start_ref, "--no-fetch"],
    )?;
    let path_output = run_waku(repo_path, &repo_dir, &["path", &branch_name])?;
    let target_dir = PathBuf::from(path_output.trim());

    if !target_dir.join(".git").exists() {
        bail!(
            "git waku did not create a worktree for {branch_name} at {}",
            target_dir.display()
        );
    }

    Ok((target_dir, branch_name))
}

fn run_waku(repo_path: &Path, worktrees_dir: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo_path)
        .arg("-c")
        .arg(format!("waku.worktrees.path={}", worktrees_dir.display()))
        .arg("waku")
        .args(args)
        .output()
        .with_context(|| format!("Failed to execute git waku in {}", repo_path.display()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "git waku {} failed (is git-waku installed on PATH?): {}",
            args.join(" "),
            stderr.trim()
        );
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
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

    fn temp_base(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "{prefix}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn git(repo: &Path, args: &[&str]) {
        let out = Command::new("git")
            .current_dir(repo)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    }

    fn init_repo_with_commit(repo: &Path) {
        fs::create_dir_all(repo).unwrap();
        git(repo, &["init", "-b", "main"]);
        git(repo, &["config", "user.email", "test@kura.dev"]);
        git(repo, &["config", "user.name", "Kura Test"]);
        fs::write(repo.join("README.md"), "hello\n").unwrap();
        fs::write(repo.join(".gitignore"), ".env\n").unwrap();
        git(repo, &["add", "README.md", ".gitignore"]);
        git(repo, &["commit", "-m", "initial"]);
    }

    #[test]
    fn creates_and_reuses_isolated_worktree() {
        let base = temp_base("kura-wt-test");
        let repo = base.join("repo");
        let wt_root = base.join("worktrees");
        init_repo_with_commit(&repo);

        let (wt_path, branch) =
            ensure_worktree(&repo, "main", &wt_root, "api-server", "CORE-101").unwrap();
        assert_eq!(branch, "kura/core-101");
        assert!(wt_path.join("README.md").exists());
        assert_eq!(
            wt_path,
            wt_root
                .join("api-server")
                .join("kura-core-101")
                .canonicalize()
                .unwrap()
        );

        // Calling a second time reuses the existing worktree idempotently
        let (wt_path_2, branch_2) =
            ensure_worktree(&repo, "main", &wt_root, "api-server", "CORE-101").unwrap();
        assert_eq!(wt_path, wt_path_2);
        assert_eq!(branch, branch_2);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn creates_worktree_with_waku_copy_include() {
        let base = temp_base("kura-wt-waku-test");
        let repo = base.join("repo");
        let wt_root = base.join("worktrees");
        init_repo_with_commit(&repo);
        fs::write(repo.join(".env"), "SECRET=1\n").unwrap();
        git(&repo, &["config", "waku.copy.include", ".env"]);

        let (wt_path, _) = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-17").unwrap();
        assert_eq!(
            fs::read_to_string(wt_path.join(".env")).unwrap(),
            "SECRET=1\n"
        );

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn reuses_worktree_at_issue_key_path() {
        let base = temp_base("kura-wt-issue-key-path-test");
        let repo = base.join("repo");
        let wt_root = base.join("worktrees");
        init_repo_with_commit(&repo);
        let existing = wt_root.join("kura").join("six-17");
        fs::create_dir_all(existing.parent().unwrap()).unwrap();
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-b",
                "kura/six-17",
                existing.to_str().unwrap(),
                "main",
            ],
        );

        let (wt_path, branch) = ensure_worktree(&repo, "main", &wt_root, "kura", "SIX-17").unwrap();
        assert_eq!(wt_path, existing);
        assert_eq!(branch, "kura/six-17");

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
