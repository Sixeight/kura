use super::*;

/// Configured CLI binary paths for each supported agent backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentBinaries {
    pub claude: String,
    pub antigravity: String,
    pub codex: String,
    pub grok: String,
}

impl Default for AgentBinaries {
    fn default() -> Self {
        Self {
            claude: "claude".into(),
            antigravity: "antigravity".into(),
            codex: "codex".into(),
            grok: "grok".into(),
        }
    }
}

impl AgentBinaries {
    pub fn from_config(cfg: &KuraConfig) -> Self {
        Self {
            claude: cfg.claude.binary.clone(),
            antigravity: cfg.antigravity.binary.clone(),
            codex: cfg.codex.binary.clone(),
            grok: cfg.grok.binary.clone(),
        }
    }

    pub fn binary_for(&self, backend: AgentBackend) -> &str {
        match backend {
            AgentBackend::ClaudeCode | AgentBackend::Simulated => &self.claude,
            AgentBackend::Antigravity => &self.antigravity,
            AgentBackend::Codex => &self.codex,
            AgentBackend::GrokBuild => &self.grok,
        }
    }
}

fn backend_display_name(backend: AgentBackend) -> &'static str {
    match backend {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => "Claude Code",
        AgentBackend::Antigravity => "Antigravity",
        AgentBackend::Codex => "Codex",
        AgentBackend::GrokBuild => "Grok Build",
    }
}

/// Interactive agent session launch for a worker session, plus whether the
/// headless worker must be paused first so two processes never drive one session.
#[derive(Debug)]
pub struct AttachPlan {
    pub pause_first: bool,
    pub launch: ExternalViewerLaunch,
}

#[cfg(test)]
#[cfg(test)]
pub fn plan_attach(
    session: &AgentSession,
    issue_key: &str,
    binaries: &AgentBinaries,
) -> Result<AttachPlan, String> {
    plan_attach_with_text(session, issue_key, binaries, Text::new(Language::En))
}

pub fn plan_attach_with_text(
    session: &AgentSession,
    issue_key: &str,
    binaries: &AgentBinaries,
    t: Text,
) -> Result<AttachPlan, String> {
    if session.backend == AgentBackend::Simulated {
        return Err(t.toast_cannot_attach_simulated(issue_key));
    }
    let backend_name = backend_display_name(session.backend);
    let Some(external_id) = session.external_session_id.clone() else {
        return Err(t.toast_no_agent_session_yet(issue_key, backend_name));
    };
    let Some(working_dir) = session
        .worktree_path
        .clone()
        .filter(|p| Path::new(p).exists())
    else {
        return Err(t.toast_worktree_missing(issue_key));
    };
    let program = binaries.binary_for(session.backend).to_string();
    let args = match session.backend {
        AgentBackend::ClaudeCode | AgentBackend::GrokBuild => vec!["--resume".into(), external_id],
        AgentBackend::Antigravity => vec!["--conversation".into(), external_id],
        AgentBackend::Codex => vec!["resume".into(), external_id],
        AgentBackend::Simulated => unreachable!("handled above"),
    };
    let is_external = session.is_external();
    let pause_first = !is_external && session.status == SessionStatus::Running;
    let resume_session_on_exit = pause_first.then(|| session.id.clone());
    let exit_note = (!is_external && session.status == SessionStatus::Paused)
        .then(|| t.attach_exit_note_paused().to_string());
    Ok(AttachPlan {
        pause_first,
        launch: ExternalViewerLaunch {
            working_dir,
            program,
            args,
            label: format!("{backend_name} session ({issue_key})"),
            interactive: true,
            prefer_rex_floating_pane: true,
            exit_note,
            resume_session_on_exit,
        },
    })
}
