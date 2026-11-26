use crate::config::{
    HarnessPurpose, KuraConfig, SandboxBackendKind, SandboxConfig, expand_tilde,
    normalize_sandbox_profile,
};
use crate::model::AgentBackend;
use crate::review::binary_in_path;
use crate::runner::AgentLaunchSpec;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// Environment variable set on every agent process spawned by `kura` so external hooks
/// (such as `kura hook claude` in `~/.claude/settings.json`) can ignore kura-managed sessions.
pub const KURA_MANAGED_ENV: &str = "KURA_MANAGED";

/// A program and its arguments, before or after sandbox wrapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLine {
    pub program: String,
    pub args: Vec<String>,
}

/// Directories and sockets the sandboxed agent may access.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxContext {
    pub working_dir: PathBuf,
    /// Read-write directories besides `working_dir`.
    pub writable_dirs: Vec<PathBuf>,
    /// Read-only directories (e.g. the shared `.git` of a linked worktree).
    pub readable_dirs: Vec<PathBuf>,
    /// Unix domain sockets the agent (or its MCP server) may connect to.
    pub unix_sockets: Vec<PathBuf>,
}

/// Wraps an agent command line with a sandbox tool such as nono or Agent Safehouse.
pub trait SandboxBackend: Send + Sync {
    fn name(&self) -> &'static str;
    fn wrap(&self, inner: CommandLine, ctx: &SandboxContext) -> CommandLine;
}

/// Runs the agent directly without a sandbox.
pub struct NoSandbox;

impl SandboxBackend for NoSandbox {
    fn name(&self) -> &'static str {
        "none"
    }

    fn wrap(&self, inner: CommandLine, _ctx: &SandboxContext) -> CommandLine {
        inner
    }
}

/// `nono run --read <dir>... --allow <dir>... [--profile <p>] [extra_args] -- <program> <args>`
pub struct NonoSandbox {
    pub binary: String,
    pub profile: Option<String>,
    pub extra_args: Vec<String>,
}

impl SandboxBackend for NonoSandbox {
    fn name(&self) -> &'static str {
        "nono"
    }

    fn wrap(&self, inner: CommandLine, ctx: &SandboxContext) -> CommandLine {
        let mut args = vec!["run".to_string()];
        for dir in &ctx.readable_dirs {
            args.push("--read".into());
            args.push(dir.to_string_lossy().into_owned());
        }
        for dir in std::iter::once(&ctx.working_dir).chain(&ctx.writable_dirs) {
            args.push("--allow".into());
            args.push(dir.to_string_lossy().into_owned());
        }
        for sock in &ctx.unix_sockets {
            args.push("--allow-unix-socket".into());
            args.push(sock.to_string_lossy().into_owned());
        }
        if let Some(profile) = normalize_sandbox_profile(self.profile.as_deref()) {
            args.push("--profile".into());
            args.push(profile);
        }
        args.extend(self.extra_args.iter().cloned());
        args.push("--".into());
        args.push(inner.program);
        args.extend(inner.args);
        CommandLine {
            program: self.binary.clone(),
            args,
        }
    }
}

/// `safehouse --workdir=<dir> [--add-dirs=a:b] [--add-dirs-ro=c:d] [extra_args] -- <program> <args>`
/// (macOS only). Safehouse itself also grants a linked worktree's shared `.git` read-write.
pub struct SafehouseSandbox {
    pub binary: String,
    pub extra_args: Vec<String>,
}

impl SandboxBackend for SafehouseSandbox {
    fn name(&self) -> &'static str {
        "safehouse"
    }

    fn wrap(&self, inner: CommandLine, ctx: &SandboxContext) -> CommandLine {
        let mut args = vec![format!("--workdir={}", ctx.working_dir.to_string_lossy())];
        for (flag, dirs) in [
            ("--add-dirs", &ctx.writable_dirs),
            ("--add-dirs-ro", &ctx.readable_dirs),
        ] {
            if !dirs.is_empty() {
                let joined = dirs
                    .iter()
                    .map(|d| d.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(":");
                args.push(format!("{flag}={joined}"));
            }
        }
        args.extend(self.extra_args.iter().cloned());
        args.push("--".into());
        args.push(inner.program);
        args.extend(inner.args);
        CommandLine {
            program: self.binary.clone(),
            args,
        }
    }
}

/// `hluk run [options] --mount ... [--net | --net-allow ...] [extra_args] -- <program> <args>`
/// or `hluk snapshot run <snapshot> [options] ... -- <program> <args>`.
pub struct HyperlightSandbox {
    pub binary: String,
    pub runtime: Option<String>,
    pub initrd: Option<PathBuf>,
    pub snapshot: Option<PathBuf>,
    pub network: bool,
    pub net_allow: Vec<String>,
    pub scratch_mb: Option<String>,
    pub guest_workdir: Option<String>,
    pub env_passthrough: Vec<String>,
    pub extra_args: Vec<String>,
}

impl HyperlightSandbox {
    pub fn wrap_with_env<F>(
        &self,
        inner: CommandLine,
        ctx: &SandboxContext,
        mut env_lookup: F,
    ) -> CommandLine
    where
        F: FnMut(&str) -> Option<String>,
    {
        let mut args = match &self.snapshot {
            Some(snapshot) => vec![
                "snapshot".into(),
                "run".into(),
                snapshot.to_string_lossy().into_owned(),
            ],
            None => vec!["run".into()],
        };

        if self.snapshot.is_none() {
            if let Some(runtime) = self
                .runtime
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                args.push("--runtime".into());
                args.push(runtime.to_string());
            }
            if let Some(initrd) = &self.initrd {
                args.push("--initrd".into());
                args.push(initrd.to_string_lossy().into_owned());
            }
        }
        if let Some(scratch_mb) = self
            .scratch_mb
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            args.push("--scratch-mb".into());
            args.push(scratch_mb.to_string());
        }

        // Mount read-only parents (e.g. a linked worktree's shared `.git`) before read-write
        // children so `:ro` does not shadow writable subdirectories.
        for dir in &ctx.readable_dirs {
            let p = dir.to_string_lossy();
            args.push("--mount".into());
            args.push(format!("{p}:{p}:ro"));
        }

        let wd = ctx.working_dir.to_string_lossy();
        let guest_wd = self
            .guest_workdir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        args.push("--mount".into());
        args.push(match guest_wd {
            Some(guest) => format!("{wd}:{guest}"),
            None => format!("{wd}:{wd}"),
        });

        for dir in &ctx.writable_dirs {
            if dir == &ctx.working_dir {
                continue;
            }
            let p = dir.to_string_lossy();
            args.push("--mount".into());
            args.push(format!("{p}:{p}"));
        }

        let net_allow: Vec<&str> = self
            .net_allow
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if !net_allow.is_empty() {
            for host in net_allow {
                args.push("--net-allow".into());
                args.push(host.to_string());
            }
        } else if self.network {
            args.push("--net".into());
        }

        for entry in &self.env_passthrough {
            let trimmed = entry.trim();
            if trimmed.is_empty() {
                continue;
            }
            if trimmed.contains('=') {
                args.push("--env".into());
                args.push(trimmed.to_string());
            } else if let Some(val) = env_lookup(trimmed) {
                args.push("--env".into());
                args.push(format!("{trimmed}={val}"));
            }
        }

        args.extend(self.extra_args.iter().cloned());
        args.push("--".into());
        args.push(inner.program);
        args.extend(inner.args);
        CommandLine {
            program: self.binary.clone(),
            args,
        }
    }
}

impl SandboxBackend for HyperlightSandbox {
    fn name(&self) -> &'static str {
        "hyperlight"
    }

    fn wrap(&self, inner: CommandLine, ctx: &SandboxContext) -> CommandLine {
        self.wrap_with_env(inner, ctx, |key| std::env::var(key).ok())
    }
}

fn resolve_sandbox_binary(configured: Option<&str>, default: &str) -> String {
    match configured.map(str::trim).filter(|s| !s.is_empty()) {
        Some(bin) => expand_tilde(bin).to_string_lossy().into_owned(),
        None => default.to_string(),
    }
}

pub fn build_sandbox(cfg: &SandboxConfig) -> Box<dyn SandboxBackend> {
    match cfg.backend {
        SandboxBackendKind::None => Box::new(NoSandbox),
        SandboxBackendKind::Nono => Box::new(NonoSandbox {
            binary: resolve_sandbox_binary(cfg.binary.as_deref(), "nono"),
            profile: cfg.normalized_profile(),
            extra_args: cfg.extra_args.clone(),
        }),
        SandboxBackendKind::Safehouse => Box::new(SafehouseSandbox {
            binary: resolve_sandbox_binary(cfg.binary.as_deref(), "safehouse"),
            extra_args: cfg.extra_args.clone(),
        }),
        SandboxBackendKind::Hyperlight => Box::new(HyperlightSandbox {
            binary: resolve_sandbox_binary(cfg.binary.as_deref(), "hluk"),
            runtime: cfg.hyperlight.runtime.clone(),
            initrd: cfg
                .hyperlight
                .initrd
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(expand_tilde),
            snapshot: cfg
                .hyperlight
                .snapshot
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(expand_tilde),
            network: cfg.hyperlight.network,
            net_allow: cfg.hyperlight.net_allow.clone(),
            scratch_mb: cfg.hyperlight.scratch_mb.clone(),
            guest_workdir: cfg.hyperlight.guest_workdir.clone(),
            env_passthrough: cfg.hyperlight.env_passthrough.clone(),
            extra_args: cfg.extra_args.clone(),
        }),
    }
}

/// Diagnostic result for the configured `[sandbox]` backend (used by `kura doctor`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxDiagnosis {
    pub backend: SandboxBackendKind,
    /// Resolved sandbox binary name or path (`None` when `backend == None`).
    pub binary: Option<String>,
    /// Whether the sandbox binary was found on PATH or at the configured path.
    pub binary_found: bool,
    /// Hypervisor availability check for VM backends (e.g. `/dev/kvm` on Linux).
    pub hypervisor_ok: Option<bool>,
    /// Hard configuration/environment problems that will prevent launches.
    pub errors: Vec<String>,
    /// Non-fatal warnings or hints for the operator.
    pub warnings: Vec<String>,
}

fn is_path_like(binary: &str) -> bool {
    binary.contains('/') || binary.contains('\\')
}

fn sandbox_binary_exists(binary: &str) -> bool {
    if is_path_like(binary) {
        Path::new(binary).is_file()
    } else {
        binary_in_path(binary)
    }
}

/// Inspect the configured sandbox backend and report missing binaries, paths, or hypervisor access.
pub fn diagnose_sandbox(cfg: &SandboxConfig) -> SandboxDiagnosis {
    let binary = match cfg.backend {
        SandboxBackendKind::None => None,
        SandboxBackendKind::Nono => Some(resolve_sandbox_binary(cfg.binary.as_deref(), "nono")),
        SandboxBackendKind::Safehouse => {
            Some(resolve_sandbox_binary(cfg.binary.as_deref(), "safehouse"))
        }
        SandboxBackendKind::Hyperlight => {
            Some(resolve_sandbox_binary(cfg.binary.as_deref(), "hluk"))
        }
    };

    let Some(bin) = binary.as_deref() else {
        return SandboxDiagnosis {
            backend: cfg.backend,
            binary: None,
            binary_found: true,
            hypervisor_ok: None,
            errors: Vec::new(),
            warnings: Vec::new(),
        };
    };

    let binary_found = sandbox_binary_exists(bin);
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut hypervisor_ok = None;

    if !binary_found {
        let hint = match cfg.backend {
            SandboxBackendKind::Hyperlight => {
                " (install via `cargo install hyperlight-unikraft` or see https://hyperlight-dev.github.io/hyperlight-unikraft/)"
            }
            _ => "",
        };
        if is_path_like(bin) {
            errors.push(format!("Sandbox binary `{bin}` not found{hint}."));
        } else {
            errors.push(format!("Sandbox binary `{bin}` not found in PATH{hint}."));
        }
    }

    for raw_dir in &cfg.allow_dirs {
        let trimmed = raw_dir.trim();
        if trimmed.is_empty() {
            continue;
        }
        let expanded = expand_tilde(trimmed);
        if !expanded.exists() {
            warnings.push(format!(
                "[sandbox] allow_dirs path does not exist: {}",
                expanded.display()
            ));
        }
    }

    if cfg.backend == SandboxBackendKind::Nono
        && let Some(profile) = cfg.normalized_profile()
        && is_path_like(&profile)
        && !Path::new(&profile).exists()
    {
        errors.push(format!(
            "[sandbox] nono profile path does not exist: {profile}"
        ));
    }

    if cfg.backend == SandboxBackendKind::Hyperlight {
        #[cfg(target_os = "linux")]
        {
            let kvm_path = Path::new("/dev/kvm");
            if !kvm_path.exists() {
                hypervisor_ok = Some(false);
                errors
                    .push("/dev/kvm not found; hyperlight-unikraft requires KVM on Linux.".into());
            } else {
                match std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(kvm_path)
                {
                    Ok(_) => {
                        hypervisor_ok = Some(true);
                    }
                    Err(err) => {
                        hypervisor_ok = Some(false);
                        errors.push(format!(
                            "/dev/kvm is not accessible ({err}); ensure your user has read/write access (e.g. `kvm` group)."
                        ));
                    }
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            hypervisor_ok = Some(true);
        }

        let hl = &cfg.hyperlight;
        let has_runtime = hl.runtime.as_deref().is_some_and(|s| !s.trim().is_empty());
        let has_initrd = hl.initrd.as_deref().is_some_and(|s| !s.trim().is_empty());
        let has_snapshot = hl.snapshot.as_deref().is_some_and(|s| !s.trim().is_empty());

        if let Some(initrd) = hl
            .initrd
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let expanded = expand_tilde(initrd);
            if !expanded.exists() {
                errors.push(format!(
                    "[sandbox.hyperlight] initrd path does not exist: {}",
                    expanded.display()
                ));
            }
        }
        if let Some(snapshot) = hl
            .snapshot
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let expanded = expand_tilde(snapshot);
            if !expanded.exists() {
                errors.push(format!(
                    "[sandbox.hyperlight] snapshot path does not exist: {}",
                    expanded.display()
                ));
            }
        }
        if has_snapshot && (has_runtime || has_initrd) {
            warnings.push(
                "[sandbox.hyperlight] `snapshot` takes precedence (`hluk snapshot run`); `runtime` and `initrd` are ignored.".into(),
            );
        }
        if !has_runtime && !has_initrd && !has_snapshot {
            warnings.push(
                "[sandbox.hyperlight] has no `runtime`, `initrd`, or `snapshot` set; `hluk run` will rely on a local hluk.toml or default runtime.".into(),
            );
        }
        if !hl.network && hl.net_allow.iter().all(|s| s.trim().is_empty()) {
            warnings.push(
                "[sandbox.hyperlight] network is disabled (default-deny); set `network = true` or `net_allow = [...]` if the agent needs API access.".into(),
            );
        }
    }

    SandboxDiagnosis {
        backend: cfg.backend,
        binary,
        binary_found,
        hypervisor_ok,
        errors,
        warnings,
    }
}

/// Where a harness's effective nono sandbox profile was resolved from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxProfileSource {
    /// Configured directly on the harness section (e.g. `[codex].sandbox_profile`).
    Harness,
    /// Inherited from `[sandbox].profile`.
    SandboxFallback,
    /// Neither the harness nor `[sandbox].profile` sets a profile.
    Unset,
}

impl SandboxProfileSource {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Harness => "harness",
            Self::SandboxFallback => "[sandbox].profile",
            Self::Unset => "unset",
        }
    }
}

/// Diagnostic result for a single agent harness (binary presence and effective sandbox profile).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessDiagnosis {
    pub harness: AgentBackend,
    /// Resolved harness binary name or tilde-expanded path.
    pub binary: String,
    /// Whether the harness binary exists on PATH or at the configured path.
    pub binary_found: bool,
    /// Purposes that currently resolve to this harness (e.g. `["parent", "worker"]`).
    pub active_purposes: Vec<&'static str>,
    /// Effective normalized sandbox profile (harness override -> `[sandbox].profile` fallback).
    pub sandbox_profile: Option<String>,
    /// Where `sandbox_profile` was resolved from.
    pub sandbox_profile_source: SandboxProfileSource,
    /// For path-like `sandbox_profile` values, whether the expanded path exists on disk.
    pub sandbox_profile_path_exists: Option<bool>,
    /// Hard configuration/environment problems for this harness.
    pub errors: Vec<String>,
    /// Non-fatal warnings for this harness.
    pub warnings: Vec<String>,
}

fn harness_raw_binary(cfg: &KuraConfig, harness: AgentBackend) -> &str {
    match harness {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => &cfg.claude.binary,
        AgentBackend::Antigravity => &cfg.antigravity.binary,
        AgentBackend::Codex => &cfg.codex.binary,
        AgentBackend::GrokBuild => &cfg.grok.binary,
    }
}

fn harness_raw_sandbox_profile(cfg: &KuraConfig, harness: AgentBackend) -> Option<&str> {
    match harness {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => cfg.claude.sandbox_profile.as_deref(),
        AgentBackend::Antigravity => cfg.antigravity.sandbox_profile.as_deref(),
        AgentBackend::Codex => cfg.codex.sandbox_profile.as_deref(),
        AgentBackend::GrokBuild => cfg.grok.sandbox_profile.as_deref(),
    }
}

/// Inspect all live harnesses (`claude-code`, `antigravity`, `codex`, `grok-build`) for binary
/// availability, active purposes, and effective `sandbox_profile` resolution.
pub fn diagnose_harnesses(cfg: &KuraConfig) -> Vec<HarnessDiagnosis> {
    const PURPOSES: [(HarnessPurpose, &str); 6] = [
        (HarnessPurpose::Parent, "parent"),
        (HarnessPurpose::Planner, "planner"),
        (HarnessPurpose::Worker, "worker"),
        (HarnessPurpose::Review, "review"),
        (HarnessPurpose::Conflict, "conflict"),
        (HarnessPurpose::PrDraft, "pr_draft"),
    ];

    let sandbox_fallback = cfg.sandbox.normalized_profile();

    AgentBackend::LIVE_HARNESSES
        .into_iter()
        .map(|harness| {
            let raw_binary = harness_raw_binary(cfg, harness).trim();
            let binary = if is_path_like(raw_binary) {
                expand_tilde(raw_binary).to_string_lossy().into_owned()
            } else {
                raw_binary.to_string()
            };
            let binary_found = !binary.is_empty() && sandbox_binary_exists(&binary);

            let active_purposes: Vec<&'static str> = PURPOSES
                .iter()
                .filter_map(|&(purpose, label)| {
                    (cfg.harness_for(purpose) == harness).then_some(label)
                })
                .collect();

            let (sandbox_profile, sandbox_profile_source) = if let Some(p) =
                normalize_sandbox_profile(harness_raw_sandbox_profile(cfg, harness))
            {
                (Some(p), SandboxProfileSource::Harness)
            } else if let Some(p) = sandbox_fallback.clone() {
                (Some(p), SandboxProfileSource::SandboxFallback)
            } else {
                (None, SandboxProfileSource::Unset)
            };

            let sandbox_profile_path_exists = sandbox_profile
                .as_deref()
                .filter(|p| is_path_like(p))
                .map(|p| Path::new(p).exists());

            let mut errors = Vec::new();
            let warnings = Vec::new();

            if !binary_found && !active_purposes.is_empty() {
                if binary.is_empty() {
                    errors.push(format!("Harness `{}` binary is empty.", harness.label()));
                } else if is_path_like(&binary) {
                    errors.push(format!(
                        "Harness `{}` binary `{binary}` not found.",
                        harness.label()
                    ));
                } else {
                    errors.push(format!(
                        "Harness `{}` binary `{binary}` not found in PATH.",
                        harness.label()
                    ));
                }
            }

            if cfg.sandbox.backend == SandboxBackendKind::Nono
                && sandbox_profile_path_exists == Some(false)
                && let Some(profile) = sandbox_profile.as_deref()
            {
                errors.push(format!(
                    "Harness `{}` nono profile path does not exist: {profile}",
                    harness.label()
                ));
            }

            HarnessDiagnosis {
                harness,
                binary,
                binary_found,
                active_purposes,
                sandbox_profile,
                sandbox_profile_source,
                sandbox_profile_path_exists,
                errors,
                warnings,
            }
        })
        .collect()
}

/// The sandbox every agent runner launches its CLI through.
pub struct AgentSandbox {
    config: SandboxConfig,
    backend: Box<dyn SandboxBackend>,
}

impl Default for AgentSandbox {
    fn default() -> Self {
        Self::new(SandboxConfig::default())
    }
}

impl AgentSandbox {
    pub fn new(config: SandboxConfig) -> Self {
        Self {
            backend: build_sandbox(&config),
            config,
        }
    }

    pub fn name(&self) -> &'static str {
        self.backend.name()
    }

    /// Whether launches are wrapped by a sandbox tool.
    pub fn is_active(&self) -> bool {
        self.config.backend != SandboxBackendKind::None
    }

    /// `program args` wrapped by the sandbox, run in `spec.working_dir` with piped output.
    /// `spec.add_dirs` (other repos and worktrees to read) are granted read-only. The process
    /// gets its own process group so `kill_process_group` also reaches an agent that a sandbox
    /// tool supervises as its child.
    pub fn command(&self, program: &str, args: Vec<String>, spec: &AgentLaunchSpec) -> Command {
        let mut ctx = sandbox_context(
            Path::new(&spec.working_dir),
            Path::new(&spec.repo_dir),
            &self.config,
        );
        ctx.readable_dirs
            .extend(spec.add_dirs.iter().map(PathBuf::from));
        if let Some(mcp_json) = &spec.mcp_config_json {
            for sock in mcp_socket_paths(mcp_json) {
                if sock.exists() && !ctx.unix_sockets.contains(&sock) {
                    ctx.unix_sockets.push(sock);
                }
            }
        }
        let inner = CommandLine {
            program: program.to_string(),
            args,
        };
        let wrapped = self.backend.wrap(inner, &ctx);
        let mut cmd = Command::new(&wrapped.program);
        cmd.args(&wrapped.args)
            .env(KURA_MANAGED_ENV, "1")
            .process_group(0)
            .current_dir(&spec.working_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        cmd
    }
}

/// Kills `child` and every process in the process group `AgentSandbox::command` created.
pub fn kill_process_group(child: &mut Child) {
    if let Ok(pgid) = i32::try_from(child.id()) {
        // SAFETY: plain kill(2) on the process group created at spawn.
        unsafe { libc::kill(-pgid, libc::SIGKILL) };
    }
    let _ = child.kill();
}

/// Build the sandbox context for an agent working in `working_dir` of the repository at
/// `repo_dir`. Adds the configured `allow_dirs` and, for a linked git worktree, the shared git
/// dir: read-only as a whole, read-write only for the parts a commit writes. `hooks/` and
/// `config` stay read-only so the agent cannot plant code that git run outside the sandbox
/// would execute.
pub fn sandbox_context(working_dir: &Path, repo_dir: &Path, cfg: &SandboxConfig) -> SandboxContext {
    let (mut writable_dirs, readable_dirs) = match linked_worktree_git_dirs(working_dir, repo_dir) {
        Some(dirs) => (dirs.writable, vec![dirs.common]),
        None => (Vec::new(), Vec::new()),
    };
    for dir in &cfg.allow_dirs {
        let path = expand_tilde(dir);
        if !writable_dirs.contains(&path) {
            writable_dirs.push(path);
        }
    }
    SandboxContext {
        working_dir: working_dir.to_path_buf(),
        writable_dirs,
        readable_dirs,
        unix_sockets: Vec::new(),
    }
}

/// Extracts `--socket <path>` arguments from an `mcpServers` JSON payload so sandboxes can
/// grant connect access to kura's daemon socket for `kura mcp`.
fn mcp_socket_paths(mcp_config_json: &str) -> Vec<PathBuf> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(mcp_config_json) else {
        return Vec::new();
    };
    let Some(servers) = val.get("mcpServers").and_then(serde_json::Value::as_object) else {
        return Vec::new();
    };
    let mut sockets = Vec::new();
    for server in servers.values() {
        let Some(args) = server.get("args").and_then(serde_json::Value::as_array) else {
            continue;
        };
        for pair in args.windows(2) {
            if pair[0].as_str() == Some("--socket")
                && let Some(path) = pair[1].as_str()
                && !path.is_empty()
            {
                let pb = PathBuf::from(path);
                if !sockets.contains(&pb) {
                    sockets.push(pb);
                }
            }
        }
    }
    sockets
}

struct LinkedWorktreeGitDirs {
    common: PathBuf,
    writable: Vec<PathBuf>,
}

/// `None` unless `working_dir` is a linked worktree whose shared git dir lives outside it.
/// The shared git dir comes from `repo_dir` because the worktree's own `.git` file is
/// agent-writable; the worktree's git dir is granted only if it sits under `<common>/worktrees/`
/// and its `gitdir` file points back to this worktree.
fn linked_worktree_git_dirs(working_dir: &Path, repo_dir: &Path) -> Option<LinkedWorktreeGitDirs> {
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let common = git_rev_parse_path(repo_dir, "--git-common-dir")?;
    let canonical_common = canonical(&common);
    let canonical_wd = canonical(working_dir);
    if canonical_common.starts_with(&canonical_wd) {
        return None;
    }
    // `<git_dir>/gitdir` is written by git when the worktree is added and lives outside this
    // worktree, so it tells whether `git_dir` really belongs to `working_dir`.
    let worktree_git_dir = git_rev_parse_path(working_dir, "--git-dir").filter(|d| {
        canonical(d).parent() == Some(canonical_common.join("worktrees").as_path())
            && std::fs::read_to_string(d.join("gitdir"))
                .is_ok_and(|back| canonical(Path::new(back.trim())) == canonical_wd.join(".git"))
    });
    let writable = worktree_git_dir
        .into_iter()
        .chain(["objects", "refs", "logs"].map(|d| common.join(d)))
        .filter(|d| d.is_dir())
        .collect();
    Some(LinkedWorktreeGitDirs { common, writable })
}

fn git_rev_parse_path(working_dir: &Path, flag: &str) -> Option<PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(working_dir)
        .args(["rev-parse", "--path-format=absolute", flag])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!raw.is_empty()).then(|| PathBuf::from(raw))
}

/// Test helpers for runners that launch agents through a sandbox.
#[cfg(test)]
pub(crate) mod test_support {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    /// A fake sandbox tool in `dir` that records its arguments to `args`, then supervises a
    /// long-running grandchild whose pid it writes to `grandchild.pid`.
    pub fn fake_sandbox(dir: &Path) -> PathBuf {
        let path = dir.join("fake-nono");
        std::fs::write(
            &path,
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > args\nsleep 300 &\necho $! > grandchild.pid\nwait\n",
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Waits for the fake sandbox to start its grandchild and returns `(args, grandchild pid)`.
    pub fn wait_for_launch(dir: &Path) -> (Vec<String>, i32) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(raw) = std::fs::read_to_string(dir.join("grandchild.pid"))
                && let Ok(pid) = raw.trim().parse()
            {
                let args = std::fs::read_to_string(dir.join("args")).unwrap();
                return (args.lines().map(str::to_string).collect(), pid);
            }
            assert!(Instant::now() < deadline, "fake sandbox did not start");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits up to 5s for `pid` to exit; kills it and returns false if it is still alive.
    pub fn exits(pid: i32) -> bool {
        // SAFETY: kill(2) with signal 0 only checks whether the process exists.
        let alive = || unsafe { libc::kill(pid, 0) } == 0;
        let deadline = Instant::now() + Duration::from_secs(5);
        while alive() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        if alive() {
            // SAFETY: cleanup of the test's own grandchild.
            unsafe { libc::kill(pid, libc::SIGKILL) };
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claude() -> CommandLine {
        CommandLine {
            program: "claude".into(),
            args: vec!["-p".into(), "hi".into()],
        }
    }

    fn ctx() -> SandboxContext {
        SandboxContext {
            working_dir: PathBuf::from("/wt/six-14"),
            writable_dirs: vec![PathBuf::from("/repo/.git/refs"), PathBuf::from("/tmp/x")],
            readable_dirs: vec![PathBuf::from("/repo/.git")],
            unix_sockets: vec![PathBuf::from("/home/u/.local/share/kura/kura.sock")],
        }
    }

    #[test]
    fn no_sandbox_keeps_command() {
        assert_eq!(NoSandbox.wrap(claude(), &ctx()), claude());
    }

    #[test]
    fn nono_grants_dirs_and_profile() {
        let sb = NonoSandbox {
            binary: "nono".into(),
            profile: Some("claude".into()),
            extra_args: vec!["--silent".into()],
        };
        let got = sb.wrap(claude(), &ctx());
        assert_eq!(got.program, "nono");
        assert_eq!(
            got.args,
            [
                "run",
                "--read",
                "/repo/.git",
                "--allow",
                "/wt/six-14",
                "--allow",
                "/repo/.git/refs",
                "--allow",
                "/tmp/x",
                "--allow-unix-socket",
                "/home/u/.local/share/kura/kura.sock",
                "--profile",
                "claude",
                "--silent",
                "--",
                "claude",
                "-p",
                "hi"
            ]
        );
    }

    #[test]
    fn nono_omits_blank_profile_and_expands_tilde_profile() {
        for blank in [None, Some(String::new()), Some("   \t ".into())] {
            let direct = NonoSandbox {
                binary: "nono".into(),
                profile: blank.clone(),
                extra_args: vec![],
            };
            let got = direct.wrap(claude(), &ctx());
            assert!(
                !got.args.iter().any(|a| a == "--profile"),
                "direct NonoSandbox must omit --profile for {blank:?}, got {:?}",
                got.args
            );

            let cfg = SandboxConfig {
                backend: SandboxBackendKind::Nono,
                profile: blank.clone(),
                ..SandboxConfig::default()
            };
            let built = build_sandbox(&cfg).wrap(claude(), &ctx());
            assert!(
                !built.args.iter().any(|a| a == "--profile"),
                "build_sandbox must omit --profile for {blank:?}, got {:?}",
                built.args
            );
        }

        let tilde_cfg = SandboxConfig {
            backend: SandboxBackendKind::Nono,
            profile: Some("  ~/profiles/claude.json  ".into()),
            ..SandboxConfig::default()
        };
        let expected_path = expand_tilde("~/profiles/claude.json")
            .to_string_lossy()
            .into_owned();
        let got_tilde = build_sandbox(&tilde_cfg).wrap(claude(), &ctx());
        assert!(
            got_tilde
                .args
                .windows(2)
                .any(|w| w == ["--profile", expected_path.as_str()]),
            "expected expanded --profile {expected_path}, got {:?}",
            got_tilde.args
        );

        let name_cfg = SandboxConfig {
            backend: SandboxBackendKind::Nono,
            profile: Some("  claude-code  ".into()),
            ..SandboxConfig::default()
        };
        let got_name = build_sandbox(&name_cfg).wrap(claude(), &ctx());
        assert!(
            got_name
                .args
                .windows(2)
                .any(|w| w == ["--profile", "claude-code"]),
            "expected plain profile name, got {:?}",
            got_name.args
        );
    }

    #[test]
    fn extracts_socket_paths_from_mcp_config_json() {
        let json = r#"{"mcpServers":{"kura":{"command":"/usr/bin/kura","args":["mcp","--parent-issue","p-1","--socket","/tmp/kura.sock"]}}}"#;
        assert_eq!(
            mcp_socket_paths(json),
            vec![PathBuf::from("/tmp/kura.sock")]
        );
    }

    #[test]
    fn safehouse_sets_workdir_and_add_dirs() {
        let sb = SafehouseSandbox {
            binary: "safehouse".into(),
            extra_args: vec![],
        };
        let got = sb.wrap(claude(), &ctx());
        assert_eq!(got.program, "safehouse");
        assert_eq!(
            got.args,
            [
                "--workdir=/wt/six-14",
                "--add-dirs=/repo/.git/refs:/tmp/x",
                "--add-dirs-ro=/repo/.git",
                "--",
                "claude",
                "-p",
                "hi"
            ]
        );
    }

    #[test]
    fn safehouse_omits_add_dirs_when_empty() {
        let sb = SafehouseSandbox {
            binary: "/opt/safehouse".into(),
            extra_args: vec![],
        };
        let c = SandboxContext {
            working_dir: PathBuf::from("/wt"),
            ..SandboxContext::default()
        };
        let got = sb.wrap(claude(), &c);
        assert_eq!(got.program, "/opt/safehouse");
        assert_eq!(got.args, ["--workdir=/wt", "--", "claude", "-p", "hi"]);
    }

    #[test]
    fn build_sandbox_selects_backend() {
        let mut cfg = SandboxConfig::default();
        assert_eq!(build_sandbox(&cfg).name(), "none");
        cfg.backend = SandboxBackendKind::Nono;
        assert_eq!(build_sandbox(&cfg).name(), "nono");
        cfg.backend = SandboxBackendKind::Safehouse;
        assert_eq!(build_sandbox(&cfg).name(), "safehouse");
        cfg.backend = SandboxBackendKind::Hyperlight;
        assert_eq!(build_sandbox(&cfg).name(), "hyperlight");
    }

    #[test]
    fn hyperlight_wraps_run_with_mounts_network_and_options() {
        let sb = HyperlightSandbox {
            binary: "hluk".into(),
            runtime: Some("bash".into()),
            initrd: Some(PathBuf::from("/vm/rootfs.cpio")),
            snapshot: None,
            network: true,
            net_allow: vec![],
            scratch_mb: Some("512".into()),
            guest_workdir: None,
            env_passthrough: vec![
                "ANTHROPIC_API_KEY".into(),
                "MISSING_VAR".into(),
                "EXPLICIT=1".into(),
            ],
            extra_args: vec!["--resolv-conf".into(), "/etc/resolv.conf".into()],
        };
        let got = sb.wrap_with_env(claude(), &ctx(), |k| {
            (k == "ANTHROPIC_API_KEY").then(|| "sk-test".into())
        });
        assert_eq!(got.program, "hluk");
        assert_eq!(
            got.args,
            [
                "run",
                "--runtime",
                "bash",
                "--initrd",
                "/vm/rootfs.cpio",
                "--scratch-mb",
                "512",
                "--mount",
                "/repo/.git:/repo/.git:ro",
                "--mount",
                "/wt/six-14:/wt/six-14",
                "--mount",
                "/repo/.git/refs:/repo/.git/refs",
                "--mount",
                "/tmp/x:/tmp/x",
                "--net",
                "--env",
                "ANTHROPIC_API_KEY=sk-test",
                "--env",
                "EXPLICIT=1",
                "--resolv-conf",
                "/etc/resolv.conf",
                "--",
                "claude",
                "-p",
                "hi",
            ]
        );
    }

    #[test]
    fn hyperlight_uses_snapshot_run_guest_workdir_and_net_allow() {
        let sb = HyperlightSandbox {
            binary: "/opt/hluk".into(),
            // `runtime` and `initrd` must be omitted when `snapshot` is set.
            runtime: Some("bash".into()),
            initrd: Some(PathBuf::from("/vm/rootfs.cpio")),
            snapshot: Some(PathBuf::from("/vm/warm-snap")),
            network: true,
            net_allow: vec!["api.anthropic.com".into(), "github.com".into()],
            scratch_mb: None,
            guest_workdir: Some("/workspace".into()),
            env_passthrough: vec![],
            extra_args: vec![],
        };
        let c = SandboxContext {
            working_dir: PathBuf::from("/wt/six-52"),
            writable_dirs: vec![PathBuf::from("/wt/six-52")],
            readable_dirs: vec![],
            unix_sockets: vec![],
        };
        let got = sb.wrap(claude(), &c);
        assert_eq!(got.program, "/opt/hluk");
        assert_eq!(
            got.args,
            [
                "snapshot",
                "run",
                "/vm/warm-snap",
                "--mount",
                "/wt/six-52:/workspace",
                "--net-allow",
                "api.anthropic.com",
                "--net-allow",
                "github.com",
                "--",
                "claude",
                "-p",
                "hi",
            ]
        );
    }

    #[test]
    fn build_sandbox_and_diagnose_expand_tilde_in_binary() {
        let cfg = SandboxConfig {
            backend: SandboxBackendKind::Hyperlight,
            binary: Some("~/.cargo/bin/nonexistent-hluk".into()),
            ..SandboxConfig::default()
        };
        let expected = expand_tilde("~/.cargo/bin/nonexistent-hluk")
            .to_string_lossy()
            .into_owned();
        let wrapped = build_sandbox(&cfg).wrap(claude(), &ctx());
        assert_eq!(wrapped.program, expected);

        let diag = diagnose_sandbox(&cfg);
        assert_eq!(diag.binary.as_deref(), Some(expected.as_str()));
        assert!(!diag.binary_found);
        assert!(
            diag.errors
                .iter()
                .any(|e| e.contains(&expected) && !e.contains("in PATH")),
            "expected path-style missing binary error, got: {:?}",
            diag.errors
        );
    }

    #[test]
    fn diagnose_sandbox_reports_hyperlight_missing_paths_and_warnings() {
        let mut cfg = SandboxConfig {
            backend: SandboxBackendKind::Hyperlight,
            binary: Some("/nonexistent/hluk".into()),
            ..SandboxConfig::default()
        };
        cfg.hyperlight.initrd = Some("/nonexistent/rootfs.cpio".into());
        cfg.hyperlight.snapshot = Some("/nonexistent/snap".into());
        let diag = diagnose_sandbox(&cfg);
        assert_eq!(diag.backend, SandboxBackendKind::Hyperlight);
        assert!(!diag.binary_found);
        assert!(
            diag.errors
                .iter()
                .any(|e| e.contains("/nonexistent/hluk") && !e.contains("in PATH"))
        );
        assert!(
            diag.errors
                .iter()
                .any(|e| e.contains("/nonexistent/rootfs.cpio"))
        );
        assert!(diag.errors.iter().any(|e| e.contains("/nonexistent/snap")));
        assert!(
            diag.warnings
                .iter()
                .any(|w| w.contains("snapshot") && w.contains("ignored"))
        );
        assert!(diag.warnings.iter().any(|w| w.contains("network")));

        let none_diag = diagnose_sandbox(&SandboxConfig::default());
        assert_eq!(none_diag.backend, SandboxBackendKind::None);
        assert!(none_diag.binary_found);
        assert!(none_diag.errors.is_empty());
        assert!(none_diag.warnings.is_empty());
    }

    #[test]
    fn diagnose_sandbox_reports_nono_missing_profile_path_and_allow_dirs() {
        let tmp = std::env::temp_dir().join(format!("kura-sandbox-diag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let existing_profile = tmp.join("ok-profile.json");
        std::fs::write(&existing_profile, "{}").unwrap();
        let existing_dir = tmp.join("allowed");
        std::fs::create_dir_all(&existing_dir).unwrap();
        let missing_profile = tmp.join("missing-profile.json");
        let missing_dir = tmp.join("missing-dir");

        // Missing path-like profile and missing allow_dir (plus tilde path)
        let tilde_missing_dir = "~/kura-nonexistent-allow-dir-six-77";
        let expanded_tilde_dir = expand_tilde(tilde_missing_dir)
            .to_string_lossy()
            .into_owned();
        let cfg = SandboxConfig {
            backend: SandboxBackendKind::Nono,
            binary: Some(existing_profile.to_string_lossy().into_owned()),
            profile: Some(missing_profile.to_string_lossy().into_owned()),
            allow_dirs: vec![
                existing_dir.to_string_lossy().into_owned(),
                missing_dir.to_string_lossy().into_owned(),
                tilde_missing_dir.into(),
                "   ".into(),
            ],
            ..SandboxConfig::default()
        };
        let diag = diagnose_sandbox(&cfg);
        assert!(diag.binary_found);
        assert!(
            diag.errors
                .iter()
                .any(|e| e.contains(&missing_profile.to_string_lossy().to_string())),
            "expected missing nono profile error, got: {:?}",
            diag.errors
        );
        assert!(
            diag.warnings
                .iter()
                .any(|w| w.contains(&missing_dir.to_string_lossy().to_string())),
            "expected missing allow_dir warning, got: {:?}",
            diag.warnings
        );
        assert!(
            diag.warnings
                .iter()
                .any(|w| w.contains(&expanded_tilde_dir)),
            "expected tilde-expanded missing allow_dir warning, got: {:?}",
            diag.warnings
        );
        assert!(
            !diag
                .warnings
                .iter()
                .any(|w| w.contains(&existing_dir.to_string_lossy().to_string())),
            "existing allow_dir must not warn, got: {:?}",
            diag.warnings
        );

        // Tilde-expanded missing nono profile path
        let tilde_missing_profile = "~/kura-nonexistent-profile-six-77.json";
        let expanded_tilde_profile = expand_tilde(tilde_missing_profile)
            .to_string_lossy()
            .into_owned();
        let tilde_cfg = SandboxConfig {
            backend: SandboxBackendKind::Nono,
            binary: Some(existing_profile.to_string_lossy().into_owned()),
            profile: Some(tilde_missing_profile.into()),
            ..SandboxConfig::default()
        };
        let tilde_diag = diagnose_sandbox(&tilde_cfg);
        assert!(
            tilde_diag
                .errors
                .iter()
                .any(|e| e.contains(&expanded_tilde_profile)),
            "expected tilde-expanded missing nono profile error, got: {:?}",
            tilde_diag.errors
        );

        // Builtin profile name (not path-like) and existing profile path should produce no errors
        for profile in [
            Some("claude-code".into()),
            Some(existing_profile.to_string_lossy().into_owned()),
        ] {
            let ok_cfg = SandboxConfig {
                backend: SandboxBackendKind::Nono,
                binary: Some(existing_profile.to_string_lossy().into_owned()),
                profile,
                allow_dirs: vec![existing_dir.to_string_lossy().into_owned()],
                ..SandboxConfig::default()
            };
            let ok_diag = diagnose_sandbox(&ok_cfg);
            assert!(
                ok_diag.errors.is_empty(),
                "unexpected errors: {:?}",
                ok_diag.errors
            );
            assert!(
                ok_diag.warnings.is_empty(),
                "unexpected warnings: {:?}",
                ok_diag.warnings
            );
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn diagnose_harnesses_resolves_profiles_sources_and_binaries() {
        let tmp = std::env::temp_dir().join(format!("kura-harness-diag-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let existing_bin = tmp.join("fake-claude");
        std::fs::write(&existing_bin, "#!/bin/sh\n").unwrap();
        let existing_profile = tmp.join("codex-profile.json");
        std::fs::write(&existing_profile, "{}").unwrap();
        let missing_profile = tmp.join("missing-agy-profile.json");
        let missing_codex_bin = tmp.join("missing-codex");
        let missing_grok_bin = tmp.join("missing-grok");

        let mut cfg = KuraConfig {
            harness: AgentBackend::ClaudeCode,
            ..KuraConfig::default()
        };
        cfg.harnesses.worker = Some(AgentBackend::Codex);
        cfg.sandbox.backend = SandboxBackendKind::Nono;
        cfg.sandbox.profile = Some("default-nono".into());

        cfg.claude.binary = existing_bin.to_string_lossy().into_owned();
        cfg.claude.sandbox_profile = None; // falls back to [sandbox].profile

        cfg.antigravity.binary = existing_bin.to_string_lossy().into_owned();
        cfg.antigravity.sandbox_profile = Some(missing_profile.to_string_lossy().into_owned());

        cfg.codex.binary = missing_codex_bin.to_string_lossy().into_owned();
        cfg.codex.sandbox_profile = Some(existing_profile.to_string_lossy().into_owned());

        cfg.grok.binary = missing_grok_bin.to_string_lossy().into_owned();
        cfg.grok.sandbox_profile = Some("   ".into()); // blank -> falls back to [sandbox].profile

        let results = diagnose_harnesses(&cfg);
        assert_eq!(results.len(), 4);

        let by_harness = |h: AgentBackend| {
            results
                .iter()
                .find(|r| r.harness == h)
                .unwrap_or_else(|| panic!("missing harness {h:?}"))
        };

        let claude = by_harness(AgentBackend::ClaudeCode);
        assert!(claude.binary_found);
        assert_eq!(
            claude.active_purposes,
            vec!["parent", "planner", "review", "pr_draft"]
        );
        assert_eq!(claude.sandbox_profile.as_deref(), Some("default-nono"));
        assert_eq!(
            claude.sandbox_profile_source,
            SandboxProfileSource::SandboxFallback
        );
        assert_eq!(claude.sandbox_profile_path_exists, None);
        assert!(claude.errors.is_empty());

        let agy = by_harness(AgentBackend::Antigravity);
        assert!(agy.binary_found);
        assert!(agy.active_purposes.is_empty());
        assert_eq!(
            agy.sandbox_profile.as_deref(),
            Some(missing_profile.to_string_lossy().as_ref())
        );
        assert_eq!(agy.sandbox_profile_source, SandboxProfileSource::Harness);
        assert_eq!(agy.sandbox_profile_path_exists, Some(false));
        assert!(
            agy.errors
                .iter()
                .any(|e| e.contains(&missing_profile.to_string_lossy().to_string())),
            "expected missing profile error for antigravity, got: {:?}",
            agy.errors
        );

        let codex = by_harness(AgentBackend::Codex);
        assert!(!codex.binary_found);
        assert_eq!(codex.active_purposes, vec!["worker", "conflict"]);
        assert_eq!(
            codex.sandbox_profile.as_deref(),
            Some(existing_profile.to_string_lossy().as_ref())
        );
        assert_eq!(codex.sandbox_profile_source, SandboxProfileSource::Harness);
        assert_eq!(codex.sandbox_profile_path_exists, Some(true));
        assert!(
            codex
                .errors
                .iter()
                .any(|e| e.contains(&missing_codex_bin.to_string_lossy().to_string())),
            "expected missing active binary error for codex, got: {:?}",
            codex.errors
        );

        let grok = by_harness(AgentBackend::GrokBuild);
        assert!(!grok.binary_found);
        assert!(grok.active_purposes.is_empty());
        assert_eq!(grok.sandbox_profile.as_deref(), Some("default-nono"));
        assert_eq!(
            grok.sandbox_profile_source,
            SandboxProfileSource::SandboxFallback
        );
        // Unused harness with missing binary should not produce an error
        assert!(
            grok.errors.is_empty(),
            "unexpected errors: {:?}",
            grok.errors
        );

        // When [sandbox].profile is unset and harness sandbox_profile is unset -> Unset
        cfg.sandbox.profile = None;
        cfg.claude.sandbox_profile = None;
        let unset_results = diagnose_harnesses(&cfg);
        let unset_claude = unset_results
            .iter()
            .find(|r| r.harness == AgentBackend::ClaudeCode)
            .unwrap();
        assert_eq!(unset_claude.sandbox_profile, None);
        assert_eq!(
            unset_claude.sandbox_profile_source,
            SandboxProfileSource::Unset
        );
        assert_eq!(unset_claude.sandbox_profile_path_exists, None);

        // Every harness's resolved profile must match KuraConfig::effective_sandbox_profile_for
        for diag in &unset_results {
            assert_eq!(
                diag.sandbox_profile,
                cfg.effective_sandbox_profile_for(diag.harness)
            );
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn context_adds_shared_git_dir_of_linked_worktree() {
        let tmp = std::env::temp_dir().join(format!("kura-sandbox-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let repo = tmp.join("repo");
        let wt = tmp.join("wt");
        std::fs::create_dir_all(&repo).unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let ok = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args([
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@t",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?} failed");
        };
        git(&repo, &["init", "-q"]);
        git(&repo, &["commit", "-q", "--allow-empty", "-m", "init"]);
        git(&repo, &["worktree", "add", "-q", wt.to_str().unwrap()]);
        let other = tmp.join("other");
        git(&repo, &["worktree", "add", "-q", other.to_str().unwrap()]);

        let cfg = SandboxConfig {
            allow_dirs: vec!["/tmp/extra".into()],
            ..SandboxConfig::default()
        };
        let c = sandbox_context(&wt, &repo, &cfg);
        let common = repo.join(".git").canonicalize().unwrap();
        assert_eq!(c.working_dir, wt);
        // Only what a commit writes; `hooks/` and `config` stay out of reach so the agent
        // cannot plant code that host-side git would run.
        assert_eq!(
            c.writable_dirs
                .iter()
                .map(|d| d.canonicalize().unwrap_or(d.clone()))
                .collect::<Vec<_>>(),
            vec![
                common.join("worktrees").join("wt"),
                common.join("objects"),
                common.join("refs"),
                common.join("logs"),
                PathBuf::from("/tmp/extra"),
            ]
        );
        assert_eq!(c.readable_dirs.len(), 1);
        assert_eq!(c.readable_dirs[0].canonicalize().unwrap(), common);

        // The main checkout's .git is inside its working dir, so nothing extra is added.
        let main_ctx = sandbox_context(&repo, &repo, &SandboxConfig::default());
        assert!(main_ctx.writable_dirs.is_empty());
        assert!(main_ctx.readable_dirs.is_empty());

        // An agent can rewrite the worktree's `.git` file to point at the shared git dir.
        // That must not make the shared git dir (with `hooks/` and `config`) writable.
        std::fs::write(
            wt.join(".git"),
            format!("gitdir: {}\n", common.to_string_lossy()),
        )
        .unwrap();
        let tampered = sandbox_context(&wt, &repo, &SandboxConfig::default());
        assert!(
            tampered
                .writable_dirs
                .iter()
                .all(|d| d.canonicalize().unwrap_or(d.clone()) != common),
            "shared git dir became writable: {:?}",
            tampered.writable_dirs
        );
        assert_eq!(tampered.readable_dirs[0].canonicalize().unwrap(), common);

        // Pointing it at another worker's git dir must not grant that dir either.
        let other_git_dir = common.join("worktrees").join("other");
        std::fs::write(
            wt.join(".git"),
            format!("gitdir: {}\n", other_git_dir.to_string_lossy()),
        )
        .unwrap();
        let borrowed = sandbox_context(&wt, &repo, &SandboxConfig::default());
        assert!(
            borrowed
                .writable_dirs
                .iter()
                .all(|d| d.canonicalize().unwrap_or(d.clone()) != other_git_dir),
            "another worktree's git dir became writable: {:?}",
            borrowed.writable_dirs
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
