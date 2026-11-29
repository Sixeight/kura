use super::*;
use crate::settings::SettingsSection;

#[test]
fn settings_view_renders_all_ten_reorganized_sections() {
    let mut terminal = Terminal::new(TestBackend::new(140, 42)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Settings);

    for (idx, section) in SettingsSection::ALL.iter().enumerate() {
        app.settings.select_section(idx);
        terminal.draw(|f| render(f, &app)).unwrap();
        let text = screen_text(&terminal);
        assert!(
            text.contains(section.title()),
            "missing section title `{}`",
            section.title()
        );
        assert!(
            text.contains(section.table_hint()),
            "missing table hint `{}` for {:?}",
            section.table_hint(),
            section
        );
    }

    // Agents section shows role groups & role keys
    let agents_idx = SettingsSection::ALL
        .iter()
        .position(|s| *s == SettingsSection::Agents)
        .unwrap();
    app.settings.select_section(agents_idx);
    terminal.draw(|f| render(f, &app)).unwrap();
    let agents_screen = screen_text(&terminal);
    assert!(agents_screen.contains("Parent (Orchestrator)"));
    assert!(agents_screen.contains("parent.harness"));
    assert!(agents_screen.contains("worker.model"));

    // Heartbeat section is exposed and shows status indicator when enabled
    let hb_idx = SettingsSection::ALL
        .iter()
        .position(|s| *s == SettingsSection::Heartbeat)
        .unwrap();
    app.settings.select_section(hb_idx);
    app.settings.activate_selected(); // enable heartbeat
    terminal.draw(|f| render(f, &app)).unwrap();
    let hb_screen = screen_text(&terminal);
    assert!(hb_screen.contains("Supervisor Heartbeat"));
    assert!(hb_screen.contains("auto_start_todo"));
    assert!(hb_screen.contains("Heartbeat ●"));

    // Linear section exposes auto_start_in_progress (off by default)
    let linear_idx = SettingsSection::ALL
        .iter()
        .position(|s| *s == SettingsSection::Linear)
        .unwrap();
    app.settings.select_section(linear_idx);
    terminal.draw(|f| render(f, &app)).unwrap();
    let linear_screen = screen_text(&terminal);
    assert!(linear_screen.contains("auto_start_in_progress"));
}
