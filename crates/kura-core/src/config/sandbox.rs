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
}

impl SandboxBackendKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Nono => "nono",
            Self::Safehouse => "safehouse",
        }
    }
}

/// Sandbox tool that wraps every agent process kura launches.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxConfig {
    #[serde(default)]
    pub backend: SandboxBackendKind,
    /// Sandbox tool binary (default: `nono` / `safehouse`).
    pub binary: Option<String>,
    /// nono profile name or path passed to `--profile`.
    pub profile: Option<String>,
    /// Extra read-write directories besides the agent's working directory.
    #[serde(default)]
    pub allow_dirs: Vec<String>,
    /// Extra arguments inserted before `--` in the sandbox command.
    #[serde(default)]
    pub extra_args: Vec<String>,
}
