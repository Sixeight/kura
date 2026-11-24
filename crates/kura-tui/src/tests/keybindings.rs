use super::*;

#[test]
fn shift_q_quits_from_every_screen() {
    for (name, mut app) in shortcut_screens() {
        press_shift_q(&mut app);
        assert!(app.should_quit, "Q should quit from {name}");
    }

    // Some terminals report Shift+q as an uppercase char without the SHIFT modifier.
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('Q'), KeyModifiers::NONE));
    assert!(app.should_quit);
}

#[test]
fn settings_view_edits_and_saves_config_and_protects_text_input() {
    let dir = std::env::temp_dir().join(format!(
        "kura-tui-settings-e2e-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg_path = dir.join("config.toml");
    KuraConfig::write_starter_config(&cfg_path, Path::new("/tmp/demo-repo")).unwrap();
    let initial = KuraConfig::load(&cfg_path).unwrap();

    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_config_context(Some(cfg_path.clone()), initial);

    // Comma key opens Settings view
    handle_key(&mut app, press(KeyCode::Char(','), KeyModifiers::NONE));
    assert_eq!(app.view, app::ViewMode::Settings);

    // Move to Linear section -> edit `label` with text containing uppercase 'Q'
    handle_key(&mut app, press(KeyCode::Char('h'), KeyModifiers::NONE));
    let linear_idx = crate::settings::SettingsSection::ALL
        .iter()
        .position(|s| *s == crate::settings::SettingsSection::Linear)
        .unwrap();
    for _ in 0..linear_idx {
        handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE));
    }
    assert_eq!(
        app.settings.current_section(),
        crate::settings::SettingsSection::Linear
    );
    handle_key(&mut app, press(KeyCode::Char('l'), KeyModifiers::NONE)); // Fields
    handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE)); // label
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.settings.is_editing());

    handle_key(&mut app, press(KeyCode::Char('Q'), KeyModifiers::SHIFT));
    handle_key(&mut app, press(KeyCode::Char('A'), KeyModifiers::SHIFT));
    assert!(!app.should_quit, "Q while editing must not quit");
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.settings.is_editing());
    assert_eq!(app.settings.draft.linear.label.as_deref(), Some("QA"));

    // Opening $EDITOR while dirty is blocked
    handle_key(&mut app, press(KeyCode::Char('e'), KeyModifiers::NONE));
    assert!(app.pending_config_editor.is_none());

    // Save with Shift+S
    handle_key(&mut app, press(KeyCode::Char('S'), KeyModifiers::SHIFT));
    assert!(!app.settings.is_dirty());
    let persisted = KuraConfig::load(&cfg_path).unwrap();
    assert_eq!(persisted.linear.label.as_deref(), Some("QA"));

    // Now `e` queues external editor launch
    handle_key(&mut app, press(KeyCode::Char('e'), KeyModifiers::NONE));
    assert_eq!(
        app.pending_config_editor.as_deref(),
        Some(cfg_path.as_path())
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lowercase_q_does_not_quit() {
    for (name, mut app) in shortcut_screens() {
        press_q(&mut app);
        assert!(!app.should_quit, "q should not quit from {name}");
    }
}

#[test]
fn lowercase_q_closes_help() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.show_help = true;
    press_q(&mut app);
    assert!(!app.show_help);
}

#[test]
fn shift_q_is_typed_into_text_inputs() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let issue_id = app.selected_issue_id().unwrap();
    app.review_modal = Some(app::ReviewModal::RequestChanges {
        issue_id,
        feedback: String::new(),
    });
    press_shift_q(&mut app);
    assert!(!app.should_quit);
    assert!(matches!(
        &app.review_modal,
        Some(app::ReviewModal::RequestChanges { feedback, .. }) if feedback == "Q"
    ));

    let mut app = App::new(KuraEngine::with_demo_data());
    app.open_parent_message_modal();
    press_shift_q(&mut app);
    assert!(!app.should_quit);
    assert!(matches!(
        &app.modal,
        Some(app::ActiveModal::ParentMessage(m)) if m.input.value == "Q"
    ));

    let mut app = App::new(KuraEngine::with_demo_data());
    app.modal = Some(app::ActiveModal::Attention(app::AttentionModal {
        attention_id: kura_core::AttentionId("att".into()),
        selected_option: 0,
        custom_mode: true,
        custom_input: app::TextInput::new(),
    }));
    press_shift_q(&mut app);
    assert!(!app.should_quit);
    assert!(matches!(
        &app.modal,
        Some(app::ActiveModal::Attention(m)) if m.custom_input.value == "Q"
    ));
}

#[test]
fn vim_motions_work_in_tree() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let total = app.tree_rows().len();
    assert!(total > 5);

    handle_key(&mut app, press(KeyCode::Char('G'), KeyModifiers::SHIFT));
    assert_eq!(app.tree_idx, total - 1);

    handle_key(&mut app, press(KeyCode::Char('g'), KeyModifiers::NONE));
    assert_eq!(app.tree_idx, total - 1);
    handle_key(&mut app, press(KeyCode::Char('g'), KeyModifiers::NONE));
    assert_eq!(app.tree_idx, 0);

    handle_key(&mut app, press(KeyCode::Char('}'), KeyModifiers::SHIFT));
    assert!(app.tree_idx > 0);
    assert!(matches!(
        app.tree_rows()[app.tree_idx],
        app::TreeRow::Parent(_)
    ));

    handle_key(&mut app, press(KeyCode::Char('{'), KeyModifiers::SHIFT));
    assert_eq!(app.tree_idx, 0);

    handle_key(&mut app, press(KeyCode::Char('d'), KeyModifiers::CONTROL));
    assert_eq!(app.tree_idx, 5);
    handle_key(&mut app, press(KeyCode::Char('u'), KeyModifiers::CONTROL));
    assert_eq!(app.tree_idx, 0);

    handle_key(&mut app, press(KeyCode::Char('z'), KeyModifiers::NONE));
    assert!(app.tree_rows().len() < total);
    handle_key(&mut app, press(KeyCode::Char('z'), KeyModifiers::NONE));
    assert_eq!(app.tree_rows().len(), total);
}

#[test]
fn cli_lang_flag_parses_en_and_ja() {
    let ja = Cli::try_parse_from(["kura", "--demo", "--lang", "ja"]).unwrap();
    assert!(ja.demo);
    assert_eq!(ja.lang, Some(Language::Ja));

    let en = Cli::try_parse_from(["kura", "--lang", "en"]).unwrap();
    assert_eq!(en.lang, Some(Language::En));

    assert!(Cli::try_parse_from(["kura", "--lang", "fr"]).is_err());
}
