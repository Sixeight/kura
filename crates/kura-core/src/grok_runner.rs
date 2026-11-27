use crate::config::{format_generic_skill_prompt, normalize_skill_name};
use crate::runner::AgentLaunchSpec;
use std::process::Command;

/// Builds a headless Grok Build CLI invocation.
///
/// `streaming-messages-json` emits the same wire format as Claude Code's `stream-json`,
/// so the output is parsed by the shared stream reader.
///
/// The Claude-only fields `mcp_config_json`, `builtin_tools`, `allowed_tools`,
/// `permission_prompts`, and `add_dirs` are not passed: Grok has no per-run MCP config flag,
/// names its tools differently, and fails the whole run on `--add-dir` when a session may
/// only work in its cwd.
pub fn grok_build_command(binary: &str, spec: &AgentLaunchSpec) -> Command {
    let mut cmd = Command::new(binary);
    cmd.current_dir(&spec.working_dir)
        .arg("--output-format")
        .arg("streaming-messages-json")
        .arg("--model")
        .arg(&spec.model);

    if spec.one_shot {
        // Grok has no `--restricted`; plan mode refuses every tool call that would change state.
        cmd.arg("--permission-mode").arg("plan");
        if let Some(schema) = &spec.json_schema {
            cmd.arg("--json-schema").arg(schema);
        }
    } else {
        cmd.arg("--permission-mode").arg(&spec.permission_mode);
    }

    if let Some(sys) = &spec.append_system_prompt {
        cmd.arg("--rules").arg(sys);
    }

    if let Some(resume_id) = &spec.resume_session_id {
        cmd.arg("--resume").arg(resume_id);
    }

    if let Some(effort) = &spec.effort {
        let trimmed = effort.trim();
        if !trimmed.is_empty() {
            cmd.arg("--effort").arg(trimmed);
        }
    }

    // `-p` joins every word after it into the prompt, flags included, so the prompt goes last.
    let effective_prompt = match (
        spec.skill.as_deref().and_then(normalize_skill_name),
        &spec.resume_session_id,
    ) {
        (Some(name), None) => format_generic_skill_prompt(&spec.prompt, &name),
        _ => spec.prompt.clone(),
    };
    cmd.arg("-p").arg("--").arg(&effective_prompt);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{IssueId, RepoId, SessionId, SessionRole};

    fn spec() -> AgentLaunchSpec {
        AgentLaunchSpec {
            session_id: SessionId("s-1".into()),
            issue_id: IssueId("i-1".into()),
            repo_id: RepoId("r-1".into()),
            role: SessionRole::SubWorker,
            working_dir: "/tmp/wt".into(),
            repo_dir: "/tmp/wt".into(),
            prompt: "Implement SIX-12".into(),
            append_system_prompt: Some("worker rules".into()),
            model: "grok-4.7".into(),
            permission_mode: "acceptEdits".into(),
            one_shot: false,
            json_schema: None,
            resume_session_id: None,
            mcp_config_json: None,
            builtin_tools: None,
            allowed_tools: vec![],
            add_dirs: vec![],
            permission_prompts: None,
            effort: None,
            max_budget_usd: None,
            skill: None,
        }
    }

    fn args(cmd: &Command) -> Vec<String> {
        cmd.get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn worker_command_streams_messages_with_configured_permission_mode() {
        let cmd = grok_build_command("grok", &spec());
        assert_eq!(cmd.get_program(), "grok");
        assert_eq!(
            cmd.get_current_dir().unwrap(),
            std::path::Path::new("/tmp/wt")
        );
        assert_eq!(
            args(&cmd),
            vec![
                "--output-format",
                "streaming-messages-json",
                "--model",
                "grok-4.7",
                "--permission-mode",
                "acceptEdits",
                "--rules",
                "worker rules",
                "-p",
                "--",
                "Implement SIX-12",
            ]
        );
    }

    #[test]
    fn prompt_is_last_so_later_flags_are_not_read_as_prompt_words() {
        let mut s = spec();
        s.prompt = "--model is part of the prompt".into();
        s.resume_session_id = Some("ext-42".into());
        let a = args(&grok_build_command("grok", &s));
        assert_eq!(
            &a[a.len() - 3..],
            ["-p", "--", "--model is part of the prompt"]
        );
    }

    #[test]
    fn effort_flag_is_passed_before_prompt() {
        let mut s = spec();
        s.effort = Some("high".into());
        let a = args(&grok_build_command("grok", &s));
        assert!(a.windows(2).any(|w| w == ["--effort", "high"]));
        assert_eq!(&a[a.len() - 3..], ["-p", "--", "Implement SIX-12"]);
    }

    #[test]
    fn one_shot_parent_runs_in_plan_mode_with_json_schema() {
        let mut s = spec();
        s.one_shot = true;
        s.json_schema = Some(r#"{"type":"object"}"#.into());
        s.permission_mode = "bypassPermissions".into();
        let a = args(&grok_build_command("grok", &s));
        assert!(a.windows(2).any(|w| w == ["--permission-mode", "plan"]));
        assert!(
            a.windows(2)
                .any(|w| w == ["--json-schema", r#"{"type":"object"}"#])
        );
        assert!(!a.contains(&"bypassPermissions".to_string()));
    }

    #[test]
    fn claude_only_parent_fields_are_not_passed() {
        let mut s = spec();
        s.one_shot = true;
        s.mcp_config_json = Some(r#"{"mcpServers":{}}"#.into());
        s.builtin_tools = Some("Read,Grep,Glob".into());
        s.allowed_tools = vec!["mcp__kura__*".into()];
        s.permission_prompts = Some("none".into());
        s.add_dirs = vec!["/tmp/other-repo".into()];
        let a = args(&grok_build_command("grok", &s));
        for flag in [
            "--mcp-config",
            "--tools",
            "--allowedTools",
            "--allow",
            "--permission-prompts",
            "--add-dir",
        ] {
            assert!(!a.contains(&flag.to_string()), "{flag} in {a:?}");
        }
    }

    #[test]
    fn resume_passes_external_session_id() {
        let mut s = spec();
        s.resume_session_id = Some("ext-42".into());
        let a = args(&grok_build_command("grok", &s));
        assert!(a.windows(2).any(|w| w == ["--resume", "ext-42"]));
    }

    /// Calls the real, signed-in `grok` CLI and spends tokens: `cargo test -- --ignored grok_cli`
    #[test]
    #[ignore]
    fn grok_cli_one_shot_returns_structured_output() {
        use crate::claude_runner::{
            ClaudeCodeRunner, PARENT_DECISION_SCHEMA, ParentDecisionOutput,
        };
        use crate::runner::{AgentRunner, RunnerEvent};

        let runner = ClaudeCodeRunner::grok_build("grok");
        let mut s = spec();
        s.working_dir = std::env::temp_dir().to_string_lossy().into_owned();
        s.prompt =
            "There are no sub-issues left. Report all_done = true and dispatch nothing.".into();
        s.model = "grok-4.7-build-fast".into();
        s.one_shot = true;
        s.json_schema = Some(PARENT_DECISION_SCHEMA.into());
        runner.launch(&s).unwrap();

        let started = std::time::Instant::now();
        while started.elapsed() < std::time::Duration::from_secs(120) {
            for ev in runner.drain_events() {
                if let RunnerEvent::Finished {
                    success,
                    structured_output,
                    error,
                    ..
                } = ev
                {
                    assert!(success, "grok failed: {error:?}");
                    let decision: ParentDecisionOutput =
                        serde_json::from_value(structured_output.expect("structured_output"))
                            .unwrap();
                    assert!(decision.all_done);
                    return;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        panic!("grok did not finish within 120s");
    }

    #[test]
    fn grok_command_injects_skill_instruction_only_on_fresh_runs() {
        let mut fresh = spec();
        fresh.skill = Some("repo-dev".into());
        let fresh_args = args(&grok_build_command("grok", &fresh));
        assert!(
            fresh_args
                .last()
                .unwrap()
                .contains("Use the `repo-dev` skill")
        );

        let mut resumed = spec();
        resumed.resume_session_id = Some("ext-1".into());
        resumed.skill = Some("repo-dev".into());
        let resumed_args = args(&grok_build_command("grok", &resumed));
        assert!(
            !resumed_args
                .last()
                .unwrap()
                .contains("Use the `repo-dev` skill")
        );
    }
}
