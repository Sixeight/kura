use super::*;
use crate::settings::{SettingsFieldId, SettingsSection};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kura_core::{AgentBackend, HarnessPurpose, ModelCatalog, ModelCatalogSource, ModelOption};

fn sample_claude_catalog() -> ModelCatalog {
    ModelCatalog {
        backend: AgentBackend::ClaudeCode,
        source: ModelCatalogSource::LocalCache,
        models: vec![
            ModelOption {
                id: "claude-opus-5-5".into(),
                display_name: Some("Opus 5.5".into()),
                description: Some("For complex work".into()),
                is_default: false,
            },
            ModelOption {
                id: "claude-sonnet-5-5".into(),
                display_name: Some("Sonnet 5.5".into()),
                description: Some("Fast everyday coding".into()),
                is_default: true,
            },
        ],
    }
}

fn sample_codex_catalog() -> ModelCatalog {
    ModelCatalog {
        backend: AgentBackend::Codex,
        source: ModelCatalogSource::LocalCache,
        models: vec![
            ModelOption {
                id: "gpt-6.2-sol".into(),
                display_name: Some("GPT-6.2-Sol".into()),
                description: Some("Fast coding model".into()),
                is_default: false,
            },
            ModelOption {
                id: "gpt-6.2-astra".into(),
                display_name: Some("GPT-6.2-Astra".into()),
                description: Some("Deep reasoning".into()),
                is_default: false,
            },
        ],
    }
}

#[test]
fn settings_model_picker_lists_and_selects_latest_models() {
    let mut terminal = Terminal::new(TestBackend::new(140, 42)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.model_catalogs.insert_for_test(sample_claude_catalog());
    app.set_view(ViewMode::Settings);

    let agents_idx = SettingsSection::ALL
        .iter()
        .position(|s| *s == SettingsSection::Agents)
        .unwrap();
    app.settings.select_section(agents_idx);

    let worker_model_pos = app
        .settings
        .current_fields()
        .iter()
        .position(|f| f.id == SettingsFieldId::AgentModel(HarnessPurpose::Worker))
        .unwrap();
    app.settings.field_idx = worker_model_pos;
    app.activate_settings_selected();
    assert!(app.settings.is_editing());

    terminal.draw(|f| render(f, &app)).unwrap();
    let text = screen_text(&terminal);
    assert!(
        text.contains("claude-opus-5-5"),
        "missing opus option:\n{text}"
    );
    assert!(
        text.contains("claude-sonnet-5-5"),
        "missing sonnet option:\n{text}"
    );
    assert!(text.contains("CLI cache"), "missing source badge:\n{text}");

    // Index 0 is (default), index 1 is claude-opus-5-5
    app.handle_settings_edit_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    app.handle_settings_edit_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.settings.is_editing());
    assert_eq!(
        app.settings.draft.agents.worker.model.as_deref(),
        Some("claude-opus-5-5")
    );
}

#[test]
fn settings_model_picker_filters_by_typing_and_accepts_custom_model() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.model_catalogs.insert_for_test(sample_claude_catalog());
    app.set_view(ViewMode::Settings);

    let agents_idx = SettingsSection::ALL
        .iter()
        .position(|s| *s == SettingsSection::Agents)
        .unwrap();
    app.settings.select_section(agents_idx);
    let worker_model_pos = app
        .settings
        .current_fields()
        .iter()
        .position(|f| f.id == SettingsFieldId::AgentModel(HarnessPurpose::Worker))
        .unwrap();
    app.settings.field_idx = worker_model_pos;
    app.activate_settings_selected();

    // Type "sonnet" to filter and press Enter -> selects claude-sonnet-5-5
    for ch in "sonnet".chars() {
        app.handle_settings_edit_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    app.handle_settings_edit_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        app.settings.draft.agents.worker.model.as_deref(),
        Some("claude-sonnet-5-5")
    );

    // Re-open, clear, type a custom unknown model, and press Enter
    app.activate_settings_selected();
    app.handle_settings_edit_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    for ch in "claude-custom-preview".chars() {
        app.handle_settings_edit_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    app.handle_settings_edit_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(
        app.settings.draft.agents.worker.model.as_deref(),
        Some("claude-custom-preview")
    );
}

#[test]
fn worker_config_modal_selects_model_from_harness_catalog() {
    let mut terminal = Terminal::new(TestBackend::new(120, 36)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.model_catalogs.insert_for_test(sample_claude_catalog());
    app.model_catalogs.insert_for_test(sample_codex_catalog());

    app.open_worker_config_modal();
    // Switch harness: claude-code -> antigravity -> codex
    app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    // Focus Model field
    app.handle_modal_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));

    terminal.draw(|f| render(f, &app)).unwrap();
    let modal_text = screen_text(&terminal);
    assert!(
        modal_text.contains("gpt-6.2-sol"),
        "missing codex model:\n{modal_text}"
    );
    assert!(
        modal_text.contains("gpt-6.2-astra"),
        "missing codex model:\n{modal_text}"
    );

    // Index 0 is (default), Down -> gpt-6.2-sol, Down -> gpt-6.2-astra
    app.handle_modal_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    app.handle_modal_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    app.handle_modal_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));

    let ws = &app.state().worker_settings;
    assert_eq!(ws.harness, AgentBackend::Codex);
    assert_eq!(ws.model, "gpt-6.2-astra");
}
