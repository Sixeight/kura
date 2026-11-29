use super::*;
use crate::app::{KeyPrefix, ViewMode};

#[test]
fn which_key_popup_renders_for_every_prefix_in_en_and_ja() {
    for lang in ["en", "ja"] {
        let mut app = App::with_backend_and_config(
            crate::backend::KuraBackend::local(KuraEngine::with_demo_data()),
            kura_core::ReviewConfig::default(),
            std::collections::HashMap::new(),
            kura_core::UiConfig {
                show_backlog: true,
                language: lang.into(),
            },
        );
        let core101 = issue_id_by_key(&app, "CORE-101");
        app.select_issue_in_tree(&core101);

        let mut terminal = Terminal::new(TestBackend::new(140, 38)).unwrap();
        for prefix in [
            KeyPrefix::Go,
            KeyPrefix::Review,
            KeyPrefix::Agent,
            KeyPrefix::Open,
            KeyPrefix::Filter,
        ] {
            app.pending_prefix = Some(prefix);
            terminal.clear().unwrap();
            terminal.draw(|f| render(f, &app)).unwrap();
            let text = screen_text(&terminal);
            assert!(
                text.contains(&format!("{}-", prefix.key_char())),
                "footer should display active prefix `{}` (lang={lang}):\n{text}",
                prefix.key_char()
            );
            assert!(
                text.contains("esc / q"),
                "which-key popup should display cancel hint (lang={lang}):\n{text}"
            );
        }
    }
}

#[test]
fn action_menu_modal_renders_contextual_actions_with_shortcuts() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let core101 = issue_id_by_key(&app, "CORE-101");
    app.select_issue_in_tree(&core101);
    app.open_action_menu();

    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let text = screen_text(&terminal);

    assert!(text.contains("Actions"), "{text}");
    assert!(text.contains("CORE-101"), "{text}");
    assert!(text.contains("Approve & merge"), "{text}");
    assert!(text.contains("r a"), "{text}");
    assert!(text.contains("Request changes"), "{text}");
    assert!(text.contains("r c"), "{text}");
}

#[test]
fn footer_stays_minimal_with_help_anchor_on_every_view() {
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());

    for view in [
        ViewMode::Tree,
        ViewMode::Inbox,
        ViewMode::Board,
        ViewMode::Usage,
        ViewMode::Settings,
        ViewMode::Timeline,
    ] {
        app.set_view(view);
        terminal.clear().unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
        let footer = buffer_rows(&terminal)
            .into_iter()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap();
        assert!(
            footer.contains("? help"),
            "view={view:?} footer should show `? help`: {footer}"
        );
        if view != ViewMode::Settings {
            assert!(
                footer.contains("Space actions"),
                "view={view:?} footer should show `Space actions`: {footer}"
            );
        }
    }
}

#[test]
fn help_modal_scrolls_cleanly_in_narrow_short_terminal() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.show_help = true;

    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let top_screen = screen_text(&terminal);
    assert!(top_screen.contains("Views & Navigation"), "{top_screen}");

    app.help_scroll = usize::MAX / 2;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let bottom_screen = screen_text(&terminal);
    assert!(bottom_screen.contains("Q / Ctrl+C"), "{bottom_screen}");
}
