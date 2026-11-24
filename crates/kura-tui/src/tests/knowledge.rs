use super::*;

#[test]
fn cli_parses_knowledge_subcommands_and_aliases() {
    let default_cmd = Cli::try_parse_from(["kura", "knowledge"]).unwrap();
    assert!(matches!(
        default_cmd.command,
        Some(CliCommand::Knowledge { action: None })
    ));

    let status_cmd = Cli::try_parse_from(["kura", "knowledge", "status"]).unwrap();
    assert!(matches!(
        status_cmd.command,
        Some(CliCommand::Knowledge {
            action: Some(KnowledgeAction::Status)
        })
    ));

    let show_global = Cli::try_parse_from(["kura", "knowledge", "show", "--global"]).unwrap();
    assert!(matches!(
        show_global.command,
        Some(CliCommand::Knowledge {
            action: Some(KnowledgeAction::Show {
                global: true,
                repo: None,
                inbox: false,
            })
        })
    ));

    let show_repo_inbox =
        Cli::try_parse_from(["kura", "knowledge", "show", "--repo", "kura", "--inbox"]).unwrap();
    assert!(matches!(
        show_repo_inbox.command,
        Some(CliCommand::Knowledge {
            action: Some(KnowledgeAction::Show {
                global: false,
                repo: Some(ref r),
                inbox: true,
            })
        }) if r == "kura"
    ));

    // `--global` and `--repo` are mutually exclusive.
    assert!(
        Cli::try_parse_from(["kura", "knowledge", "show", "--global", "--repo", "kura"]).is_err()
    );

    let add_global =
        Cli::try_parse_from(["kura", "knowledge", "add", "Use", "atomic", "rename"]).unwrap();
    assert!(matches!(
        add_global.command,
        Some(CliCommand::Knowledge {
            action: Some(KnowledgeAction::Add {
                repo: None,
                ref text,
            })
        }) if text == &vec!["Use".to_string(), "atomic".to_string(), "rename".to_string()]
    ));

    let add_repo =
        Cli::try_parse_from(["kura", "knowledge", "add", "--repo", "kura", "Run tests"]).unwrap();
    assert!(matches!(
        add_repo.command,
        Some(CliCommand::Knowledge {
            action: Some(KnowledgeAction::Add {
                repo: Some(ref r),
                ref text,
            })
        }) if r == "kura" && text == &vec!["Run tests".to_string()]
    ));

    let consolidate = Cli::try_parse_from(["kura", "knowledge", "consolidate"]).unwrap();
    assert!(matches!(
        consolidate.command,
        Some(CliCommand::Knowledge {
            action: Some(KnowledgeAction::Consolidate)
        })
    ));

    let run_alias = Cli::try_parse_from(["kura", "knowledge", "run"]).unwrap();
    assert!(matches!(
        run_alias.command,
        Some(CliCommand::Knowledge {
            action: Some(KnowledgeAction::Consolidate)
        })
    ));

    let enable = Cli::try_parse_from(["kura", "knowledge", "enable"]).unwrap();
    assert!(matches!(
        enable.command,
        Some(CliCommand::Knowledge {
            action: Some(KnowledgeAction::Enable)
        })
    ));

    let disable = Cli::try_parse_from(["kura", "knowledge", "disable"]).unwrap();
    assert!(matches!(
        disable.command,
        Some(CliCommand::Knowledge {
            action: Some(KnowledgeAction::Disable)
        })
    ));
}

#[test]
fn cli_knowledge_add_show_and_status_operate_on_store() {
    let dir = std::env::temp_dir().join(format!(
        "kura-tui-knowledge-cli-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let store = KnowledgeStore::new(&dir);

    let scope_global = add_knowledge_entry(&store, None, "Prefer atomic writes").unwrap();
    assert_eq!(scope_global, KnowledgeScope::Global);
    let scope_repo = add_knowledge_entry(&store, Some("kura"), "Split modules by domain").unwrap();
    assert_eq!(scope_repo, KnowledgeScope::Repo("kura".into()));

    let inbox_all = format_knowledge_show(&store, false, None, true).unwrap();
    assert!(inbox_all.contains("# inbox/global.md"));
    assert!(inbox_all.contains("Prefer atomic writes"));
    assert!(inbox_all.contains("# inbox/kura.md"));
    assert!(inbox_all.contains("Split modules by domain"));

    let inbox_repo = format_knowledge_show(&store, false, Some("kura"), true).unwrap();
    assert!(inbox_repo.contains("Split modules by domain"));
    assert!(!inbox_repo.contains("Prefer atomic writes"));

    store
        .write_scope_atomic(&KnowledgeScope::Global, "- Consolidated global rule\n")
        .unwrap();
    let show_global = format_knowledge_show(&store, true, None, false).unwrap();
    assert_eq!(show_global, "- Consolidated global rule");

    let cfg = KuraConfig {
        knowledge: KnowledgeConfig {
            dir: dir.to_string_lossy().to_string(),
            ..Default::default()
        },
        ..Default::default()
    };
    let status_out = format_knowledge_status(&cfg, None).unwrap();
    assert!(status_out.contains("knowledge:       enabled"));
    assert!(status_out.contains("pending inbox:   2 entry(ies)"));
    assert!(status_out.contains("global:"));
    assert!(status_out.contains("kura:"));

    let last_run = chrono::Utc::now();
    let next_run = last_run + chrono::Duration::seconds(600);
    let kn_ctx = kura_core::KnowledgeContext {
        enabled: true,
        last_consolidated_at: Some(last_run),
        next_consolidation_at: Some(next_run),
        ..Default::default()
    };
    let status_with_daemon = format_knowledge_status(&cfg, Some(&kn_ctx)).unwrap();
    assert!(status_with_daemon.contains(&format!(
        "last run:        {}",
        crate::ui::format_local_datetime(last_run)
    )));
    assert!(status_with_daemon.contains(&format!(
        "next run:        {}",
        crate::ui::format_local_datetime(next_run)
    )));
    assert!(!status_with_daemon.contains("UTC"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn tui_keybindings_trigger_and_toggle_knowledge_consolidation_and_help_lists_them() {
    let mut app = App::new(KuraEngine::with_demo_data());
    assert!(app.state().knowledge.enabled);
    assert_eq!(app.state().knowledge.consolidation_count, 0);

    // `Ctrl+k` triggers manual knowledge consolidation.
    handle_key(&mut app, press(KeyCode::Char('k'), KeyModifiers::CONTROL));
    assert_eq!(app.state().knowledge.consolidation_count, 1);
    assert_eq!(app.state().knowledge.pending_inbox_count, 0);

    // `Alt+k` toggles automatic knowledge consolidation off and back on.
    handle_key(&mut app, press(KeyCode::Char('k'), KeyModifiers::ALT));
    assert!(!app.state().knowledge.enabled);
    handle_key(&mut app, press(KeyCode::Char('k'), KeyModifiers::ALT));
    assert!(app.state().knowledge.enabled);

    // Help bindings document the shortcut in both English and Japanese.
    let en = crate::i18n::Text::new(Language::En).help_bindings();
    let ja = crate::i18n::Text::new(Language::Ja).help_bindings();
    assert!(en.iter().any(|(k, _)| *k == "Ctrl+k / Alt+k"));
    assert!(ja.iter().any(|(k, _)| *k == "Ctrl+k / Alt+k"));
}
