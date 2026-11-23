use crate::config::{ReviewConfig, expand_tilde};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Default read/write timeout for `rui` control socket requests.
pub const DEFAULT_RUI_TIMEOUT: Duration = Duration::from_secs(3);

/// Subset of `rui_core::remote_control::RemoteCommand` used by `kura`.
/// Serialized as single-line NDJSON matching `rui`'s `#[serde(rename_all = "snake_case")]` wire format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RuiCommand {
    OpenPr { pr: u64 },
    Refresh,
    Notify { message: String },
}

/// Subset of `rui_core::remote_control::RemoteReply` returned by `rui`'s `control.sock`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RuiReply {
    Done { message: String },
    Rejected(String),
}

/// Resolve `rui`'s cache directory following XDG Base Directory Specification,
/// matching `rui_core::paths::cache_dir()`:
/// `$XDG_CACHE_HOME/rui` when set to a non-empty absolute path, else `$HOME/.cache/rui`.
fn rui_cache_dir_with_env(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    if let Some(value) = env("XDG_CACHE_HOME") {
        let base = PathBuf::from(value);
        if base.is_absolute() {
            return Some(base.join("rui"));
        }
    }
    let home = env("HOME").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(home).join(".cache").join("rui"))
}

/// Return the default `rui` control socket path for `owner`/`repo`:
/// `<rui_cache_dir>/<owner>_<repo>/control.sock`.
pub fn default_rui_socket_path(owner: &str, repo: &str) -> Option<PathBuf> {
    default_rui_socket_path_with_env(owner, repo, |name| std::env::var_os(name))
}

fn default_rui_socket_path_with_env(
    owner: &str,
    repo: &str,
    env: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    let owner = owner.trim();
    let repo = repo.trim();
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    Some(
        rui_cache_dir_with_env(env)?
            .join(format!("{owner}_{repo}"))
            .join("control.sock"),
    )
}

/// Resolve the `rui` control socket path, preferring an explicit config override (with `~` expansion)
/// over the auto-detected per-repository default path.
pub fn resolve_rui_socket_path(
    configured: Option<&str>,
    owner: &str,
    repo: &str,
) -> Option<PathBuf> {
    resolve_rui_socket_path_with_env(configured, owner, repo, |name| std::env::var_os(name))
}

fn resolve_rui_socket_path_with_env(
    configured: Option<&str>,
    owner: &str,
    repo: &str,
    env: impl Fn(&str) -> Option<OsString>,
) -> Option<PathBuf> {
    if let Some(raw) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(expand_tilde(raw));
    }
    default_rui_socket_path_with_env(owner, repo, env)
}

/// Extract `(owner, repo)` from a GitHub remote URL or GitHub PR URL.
pub fn parse_github_owner_repo(url: &str) -> Option<(String, String)> {
    let trimmed = url.trim();
    let rest = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("git@github.com:"))
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"))
        .or_else(|| trimmed.strip_prefix("git://github.com/"))?;

    let mut parts = rest.split('/');
    let owner = parts.next()?.trim();
    let raw_repo = parts.next()?.trim();
    let repo = raw_repo.strip_suffix(".git").unwrap_or(raw_repo);
    let repo = repo.split(['?', '#']).next().unwrap_or(repo).trim();
    if owner.is_empty() || repo.is_empty() {
        return None;
    }
    Some((owner.to_string(), repo.to_string()))
}

/// Extract a GitHub PR number from either a PR URL (e.g. `https://github.com/owner/repo/pull/42`)
/// or a numeric string (`"42"` / `"#42"`).
pub fn parse_pr_number(pr_url_or_number: &str) -> Result<u64> {
    let trimmed = pr_url_or_number.trim();
    if trimmed.is_empty() {
        bail!("PR URL or number is empty");
    }

    let numeric_candidate = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if let Ok(num) = numeric_candidate.parse::<u64>()
        && num > 0
    {
        return Ok(num);
    }

    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment);
    let segments: Vec<&str> = without_query.trim_end_matches('/').split('/').collect();
    for pair in segments.windows(2) {
        if pair[0] == "pull"
            && let Ok(num) = pair[1].parse::<u64>()
            && num > 0
        {
            return Ok(num);
        }
    }

    bail!("Could not extract PR number from `{pr_url_or_number}`")
}

/// Client for communicating with a running `rui` instance over its Unix domain `control.sock`.
#[derive(Debug, Clone)]
pub struct RuiClient {
    socket_path: PathBuf,
    timeout: Duration,
}

impl RuiClient {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
            timeout: DEFAULT_RUI_TIMEOUT,
        }
    }

    pub fn with_timeout(socket_path: impl Into<PathBuf>, timeout: Duration) -> Self {
        Self {
            socket_path: socket_path.into(),
            timeout,
        }
    }

    /// Build a client from `ReviewConfig` and target repository `(owner, repo)`.
    /// Returns `None` when `rui_enabled` is `false` or the socket path cannot be resolved.
    pub fn from_config(review: &ReviewConfig, owner: &str, repo: &str) -> Option<Self> {
        if !review.rui_enabled {
            return None;
        }
        let path = resolve_rui_socket_path(review.rui_socket_path.as_deref(), owner, repo)?;
        Some(Self::new(path))
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Best-effort check whether `rui` is currently listening on `socket_path`.
    /// Never panics or hangs; `rui` silently ignores connections closed without a request.
    pub fn is_available(&self) -> bool {
        if !self.socket_path.exists() {
            return false;
        }
        UnixStream::connect(&self.socket_path).is_ok()
    }

    /// Ask the running `rui` to open the given PR (accepts a PR URL or PR number string).
    pub fn open_pr(&self, pr_url_or_number: &str) -> Result<String> {
        let pr = parse_pr_number(pr_url_or_number)?;
        self.open_pr_number(pr)
    }

    /// Ask the running `rui` to open PR `#pr`.
    pub fn open_pr_number(&self, pr: u64) -> Result<String> {
        if pr == 0 {
            bail!("PR number must be greater than 0");
        }
        self.send(&RuiCommand::OpenPr { pr })
    }

    /// Ask the running `rui` to refresh its PR list from GitHub.
    pub fn refresh(&self) -> Result<String> {
        self.send(&RuiCommand::Refresh)
    }

    /// Send a status notification message to the running `rui`.
    /// `rui`'s `notify` command accepts a single `message` string, so non-empty `title` and
    /// `message` are formatted as `"{title}: {message}"`.
    pub fn notify(&self, title: &str, message: &str) -> Result<String> {
        let formatted = format_notification(title, message);
        if formatted.is_empty() {
            bail!("Notification title and message cannot both be empty");
        }
        self.send(&RuiCommand::Notify { message: formatted })
    }

    fn send(&self, command: &RuiCommand) -> Result<String> {
        let mut stream = UnixStream::connect(&self.socket_path).with_context(|| {
            format!(
                "Failed to connect to rui control socket at {}",
                self.socket_path.display()
            )
        })?;
        stream
            .set_read_timeout(Some(self.timeout))
            .context("Failed to set read timeout on rui control socket")?;
        stream
            .set_write_timeout(Some(self.timeout))
            .context("Failed to set write timeout on rui control socket")?;

        let mut payload =
            serde_json::to_vec(command).context("Failed to serialize rui control command")?;
        payload.push(b'\n');
        stream
            .write_all(&payload)
            .context("Failed to write command to rui control socket")?;
        stream
            .flush()
            .context("Failed to flush command to rui control socket")?;

        let mut line = String::new();
        let bytes = BufReader::new(stream)
            .read_line(&mut line)
            .with_context(|| {
                format!(
                    "Failed to read reply from rui control socket at {}",
                    self.socket_path.display()
                )
            })?;
        if bytes == 0 || line.trim().is_empty() {
            bail!(
                "rui closed control socket without answering ({})",
                self.socket_path.display()
            );
        }

        let reply: RuiReply = serde_json::from_str(&line)
            .with_context(|| format!("Invalid JSON reply from rui: {}", line.trim()))?;
        match reply {
            RuiReply::Done { message } => Ok(message),
            RuiReply::Rejected(reason) => bail!("rui rejected command: {reason}"),
        }
    }
}

fn format_notification(title: &str, message: &str) -> String {
    let title = title.trim();
    let message = message.trim();
    match (title.is_empty(), message.is_empty()) {
        (true, true) => String::new(),
        (false, true) => title.to_string(),
        (true, false) => message.to_string(),
        (false, false) => format!("{title}: {message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::fs;
    use std::os::unix::net::UnixListener;
    use std::sync::mpsc;
    use std::thread;

    fn temp_socket_path(label: &str) -> (PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "kura-rui-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("control.sock");
        (dir, sock)
    }

    fn spawn_mock_rui_server(
        sock_path: PathBuf,
        reply_json: Value,
    ) -> (mpsc::Receiver<String>, thread::JoinHandle<()>) {
        let listener = UnixListener::bind(&sock_path).unwrap();
        let (tx, rx) = mpsc::channel();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            tx.send(line).unwrap();

            let mut reply = serde_json::to_vec(&reply_json).unwrap();
            reply.push(b'\n');
            stream.write_all(&reply).unwrap();
            stream.flush().unwrap();
        });
        (rx, handle)
    }

    #[test]
    fn default_socket_path_follows_xdg_cache_and_home_fallback() {
        let env_from = |pairs: &[(&str, &str)]| {
            let map: HashMap<String, OsString> = pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), OsString::from(v)))
                .collect();
            move |name: &str| map.get(name).cloned()
        };

        assert_eq!(
            default_rui_socket_path_with_env(
                "Sixeight",
                "kura",
                env_from(&[("XDG_CACHE_HOME", "/tmp/xdg-cache"), ("HOME", "/home/u")]),
            ),
            Some(PathBuf::from(
                "/tmp/xdg-cache/rui/Sixeight_kura/control.sock"
            ))
        );

        assert_eq!(
            default_rui_socket_path_with_env(
                "Sixeight",
                "kura",
                env_from(&[("XDG_CACHE_HOME", "relative/path"), ("HOME", "/home/u")]),
            ),
            Some(PathBuf::from(
                "/home/u/.cache/rui/Sixeight_kura/control.sock"
            ))
        );

        assert_eq!(
            default_rui_socket_path_with_env("Sixeight", "kura", env_from(&[])),
            None
        );
        assert_eq!(
            default_rui_socket_path_with_env("", "kura", env_from(&[("HOME", "/home/u")])),
            None
        );
    }

    #[test]
    fn resolve_socket_path_prefers_explicit_override_with_tilde_expansion() {
        let resolved =
            resolve_rui_socket_path_with_env(Some("~/custom/rui.sock"), "Sixeight", "kura", |_| {
                Some(OsString::from("/unused"))
            })
            .unwrap();
        assert_eq!(resolved, expand_tilde("~/custom/rui.sock"));

        let fallback = resolve_rui_socket_path_with_env(Some("   "), "Sixeight", "kura", |name| {
            (name == "XDG_CACHE_HOME").then(|| OsString::from("/var/cache"))
        })
        .unwrap();
        assert_eq!(
            fallback,
            PathBuf::from("/var/cache/rui/Sixeight_kura/control.sock")
        );
    }

    #[test]
    fn from_config_respects_rui_enabled_and_socket_override() {
        let disabled = ReviewConfig {
            rui_enabled: false,
            rui_socket_path: Some("/tmp/rui.sock".into()),
            ..Default::default()
        };
        assert!(RuiClient::from_config(&disabled, "Sixeight", "kura").is_none());

        let enabled = ReviewConfig {
            rui_enabled: true,
            rui_socket_path: Some("/tmp/explicit-rui.sock".into()),
            ..Default::default()
        };
        let client = RuiClient::from_config(&enabled, "Sixeight", "kura").unwrap();
        assert_eq!(client.socket_path(), Path::new("/tmp/explicit-rui.sock"));
    }

    #[test]
    fn parse_github_owner_repo_handles_remote_and_pr_urls() {
        assert_eq!(
            parse_github_owner_repo("https://github.com/Sixeight/kura.git"),
            Some(("Sixeight".into(), "kura".into()))
        );
        assert_eq!(
            parse_github_owner_repo("git@github.com:Sixeight/kura.git"),
            Some(("Sixeight".into(), "kura".into()))
        );
        assert_eq!(
            parse_github_owner_repo("ssh://git@github.com/Sixeight/kura.git"),
            Some(("Sixeight".into(), "kura".into()))
        );
        assert_eq!(
            parse_github_owner_repo("https://github.com/Sixeight/kura/pull/42"),
            Some(("Sixeight".into(), "kura".into()))
        );
        assert_eq!(
            parse_github_owner_repo("https://gitlab.com/Sixeight/kura.git"),
            None
        );
    }

    #[test]
    fn parse_pr_number_accepts_numbers_and_urls() {
        assert_eq!(parse_pr_number("42").unwrap(), 42);
        assert_eq!(parse_pr_number("#42").unwrap(), 42);
        assert_eq!(
            parse_pr_number("https://github.com/Sixeight/kura/pull/123").unwrap(),
            123
        );
        assert_eq!(
            parse_pr_number("https://github.com/Sixeight/kura/pull/123/files?w=1#diff").unwrap(),
            123
        );
        assert!(parse_pr_number("").is_err());
        assert!(parse_pr_number("0").is_err());
        assert!(parse_pr_number("https://github.com/Sixeight/kura/issues/123").is_err());
    }

    #[test]
    fn open_pr_sends_rui_protocol_payload_and_reads_done_reply() {
        let (dir, sock) = temp_socket_path("open-pr");
        let (rx, handle) =
            spawn_mock_rui_server(sock.clone(), json!({"done": {"message": "Opened PR #42"}}));

        let client = RuiClient::new(&sock);
        let msg = client
            .open_pr("https://github.com/Sixeight/kura/pull/42")
            .unwrap();
        assert_eq!(msg, "Opened PR #42");

        let raw_request = rx.recv().unwrap();
        assert!(raw_request.ends_with('\n'));
        let parsed: Value = serde_json::from_str(&raw_request).unwrap();
        assert_eq!(parsed, json!({"open_pr": {"pr": 42}}));

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_sends_rui_protocol_payload() {
        let (dir, sock) = temp_socket_path("refresh");
        let (rx, handle) = spawn_mock_rui_server(
            sock.clone(),
            json!({"done": {"message": "Refresh requested"}}),
        );

        let client = RuiClient::new(&sock);
        let msg = client.refresh().unwrap();
        assert_eq!(msg, "Refresh requested");

        let raw_request = rx.recv().unwrap();
        assert!(raw_request.ends_with('\n'));
        let parsed: Value = serde_json::from_str(&raw_request).unwrap();
        assert_eq!(parsed, json!("refresh"));

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn notify_sends_rui_protocol_payload() {
        let (dir, sock) = temp_socket_path("notify");
        let (rx, handle) =
            spawn_mock_rui_server(sock.clone(), json!({"done": {"message": "Notified"}}));

        let client = RuiClient::new(&sock);
        let msg = client.notify("kura", "PR #42 ready for review").unwrap();
        assert_eq!(msg, "Notified");

        let raw_request = rx.recv().unwrap();
        assert!(raw_request.ends_with('\n'));
        let parsed: Value = serde_json::from_str(&raw_request).unwrap();
        assert_eq!(
            parsed,
            json!({"notify": {"message": "kura: PR #42 ready for review"}})
        );

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejected_reply_returns_error() {
        let (dir, sock) = temp_socket_path("rejected");
        let (_rx, handle) = spawn_mock_rui_server(
            sock.clone(),
            json!({"rejected": "GitHub API budget cooldown"}),
        );

        let client = RuiClient::new(&sock);
        let err = client.refresh().unwrap_err();
        assert!(err.to_string().contains("GitHub API budget cooldown"));

        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_socket_is_unavailable_and_fails_cleanly() {
        let (dir, sock) = temp_socket_path("missing");
        let client = RuiClient::new(&sock);

        assert!(!client.is_available());
        assert!(client.open_pr("42").is_err());
        assert!(client.refresh().is_err());
        assert!(client.notify("kura", "hello").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn is_available_returns_true_when_listener_is_bound() {
        let (dir, sock) = temp_socket_path("avail");
        let _listener = UnixListener::bind(&sock).unwrap();
        let client = RuiClient::new(&sock);
        assert!(client.is_available());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unresponsive_server_times_out_without_hanging() {
        let (dir, sock) = temp_socket_path("timeout");
        let listener = UnixListener::bind(&sock).unwrap();
        let (done_tx, done_rx) = mpsc::channel::<()>();
        let handle = thread::spawn(move || {
            let (_stream, _) = listener.accept().unwrap();
            // Hold the connection open without writing a reply until the test releases it.
            let _ = done_rx.recv();
        });

        let client = RuiClient::with_timeout(&sock, Duration::from_millis(100));
        let err = client.refresh().unwrap_err();
        assert!(err.to_string().contains("Failed to read reply"));

        let _ = done_tx.send(());
        handle.join().unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}
