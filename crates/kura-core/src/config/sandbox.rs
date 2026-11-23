use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxBackendKind {
    /// Run Claude Code directly.
    #[default]
    None,
    /// Wrap with `nono run` (Linux / macOS).
    Nono,
    /// Wrap with Agent Safehouse `safehouse` (macOS only).
    Safehouse,
    /// Wrap with `hluk` (hyperlight-unikraft micro-VM).
    Hyperlight,
}

impl SandboxBackendKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Nono => "nono",
            Self::Safehouse => "safehouse",
            Self::Hyperlight => "hyperlight",
        }
    }
}

/// hyperlight-unikraft (`hluk`) micro-VM sandbox options (`[sandbox.hyperlight]`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HyperlightConfig {
    /// Guest runtime name passed to `--runtime` (e.g. `"bash"`, `"node"`, `"python"`).
    #[serde(default)]
    pub runtime: Option<String>,
    /// Custom rootfs initrd CPIO path passed to `--initrd` (supports `~/`).
    #[serde(default)]
    pub initrd: Option<String>,
    /// Pre-warmed snapshot path; when set, runs via `hluk snapshot run <snapshot>` (supports `~/`).
    #[serde(default)]
    pub snapshot: Option<String>,
    /// Enable outbound guest network (`--net`). Implied automatically when `net_allow` is non-empty.
    #[serde(default)]
    pub network: bool,
    /// Outbound network allow-list entries passed to `--net-allow`.
    #[serde(default)]
    pub net_allow: Vec<String>,
    /// Guest scratch memory size passed to `--scratch-mb` (e.g. `"512"` or `"max"`).
    #[serde(default)]
    pub scratch_mb: Option<String>,
    /// Optional guest mount point for `working_dir` (defaults to the same path as the host `working_dir`).
    #[serde(default)]
    pub guest_workdir: Option<String>,
    /// Host environment variable names (or `KEY=VALUE` entries) forwarded into the guest via `--env`.
    #[serde(default)]
    pub env_passthrough: Vec<String>,
}

/// Sandbox tool that wraps every agent process kura launches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxConfig {
    #[serde(default)]
    pub backend: SandboxBackendKind,
    /// Sandbox tool binary (default: `nono` / `safehouse` / `hluk`).
    pub binary: Option<String>,
    /// nono profile name or path passed to `--profile`.
    pub profile: Option<String>,
    /// Extra read-write directories besides the agent's working directory.
    #[serde(default)]
    pub allow_dirs: Vec<String>,
    /// Extra arguments inserted before `--` in the sandbox command.
    #[serde(default)]
    pub extra_args: Vec<String>,
    /// hyperlight-unikraft (`hluk`) micro-VM options (`[sandbox.hyperlight]`).
    #[serde(default)]
    pub hyperlight: HyperlightConfig,
}

impl SandboxConfig {
    /// Returns `profile` trimmed and tilde-expanded (when path-like), or `None` if unset/blank.
    pub fn normalized_profile(&self) -> Option<String> {
        super::normalize_sandbox_profile(self.profile.as_deref())
    }
}
