use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::backend::Backend;

fn logical_screen(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    (0..buf.area.height)
        .map(|y| {
            let mut row = String::new();
            let mut x = 0;
            while x < buf.area.width {
                let sym = buf[(x, y)].symbol();
                row.push_str(sym);
                x += Span::raw(sym).width().max(1) as u16;
            }
            row
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn help_search_filters_by_description_key_and_section_and_highlights_matches() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.open_help();
    app.start_help_search();
    app.help_search.insert_str("conflict");

    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    let screen = screen_text(&terminal);
    assert!(screen.contains("r · Review Prefix"), "{screen}");
    assert!(screen.contains("Resolve merge conflicts"), "{screen}");
    assert!(screen.contains("(1/"), "{screen}");
    assert!(!screen.contains("Views & Navigation"), "{screen}");
    assert!(!screen.contains("Settings & System"), "{screen}");

    // Verify the matched substring is highlighted in yellow + bold.
    let buf = terminal.backend().buffer();
    let has_yellow_highlight = (0..buf.area.height).any(|y| {
        (0..buf.area.width).any(|x| {
            let cell = &buf[(x, y)];
            cell.fg == Color::Yellow && cell.modifier.contains(Modifier::BOLD)
        })
    });
    assert!(has_yellow_highlight, "expected yellow highlight on match");

    // Multi-word AND query spanning section title + description.
    app.help_search.clear();
    app.help_search.insert_str("review approve");
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let multi = screen_text(&terminal);
    assert!(multi.contains("Approve & merge"), "{multi}");
    assert!(!multi.contains("Resolve merge conflicts"), "{multi}");
}

#[test]
fn help_search_supports_japanese_queries_and_empty_state() {
    let mut app = App::with_backend_and_config(
        crate::backend::KuraBackend::local(KuraEngine::with_demo_data()),
        kura_core::ReviewConfig::default(),
        std::collections::HashMap::new(),
        kura_core::UiConfig {
            language: "ja".into(),
            ..Default::default()
        },
    );
    app.open_help();
    app.start_help_search();
    app.help_search.insert_str("コンフリクト");

    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = logical_screen(&terminal);
    assert!(screen.contains("マージコンフリクト解消"), "{screen}");
    assert!(screen.contains("(1/"), "{screen}");
    assert!(!screen.contains("画面切替・移動"), "{screen}");

    // Empty state when nothing matches.
    app.help_search.clear();
    app.help_search.insert_str("存在しない操作");
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let empty = logical_screen(&terminal);
    assert!(
        empty.contains("「存在しない操作」に一致するキー操作はありません"),
        "{empty}"
    );
    assert!(empty.contains("(0/"), "{empty}");
}

#[test]
fn help_search_positions_hardware_cursor_accurately_for_ime() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.open_help();
    app.start_help_search();

    let mut terminal = Terminal::new(TestBackend::new(120, 36)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let empty_pos = terminal.backend_mut().get_cursor_position().unwrap();

    // Two wide CJK chars ("検索", width 4) + 1 ASCII ('a', width 1) => +5 cells.
    for ch in ['検', '索', 'a'] {
        crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    terminal.draw(|f| render(f, &app)).unwrap();
    let typed_pos = terminal.backend_mut().get_cursor_position().unwrap();
    assert_eq!(typed_pos.y, empty_pos.y);
    assert_eq!(typed_pos.x, empty_pos.x + 5);

    // Move left over 'a' (-1) and '索' (-2) => +2 cells from start.
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    terminal.draw(|f| render(f, &app)).unwrap();
    let moved_pos = terminal.backend_mut().get_cursor_position().unwrap();
    assert_eq!(moved_pos.y, empty_pos.y);
    assert_eq!(moved_pos.x, empty_pos.x + 2);

    // Very long CJK query stays safely inside terminal width without panic.
    app.handle_paste(&"日本語テスト検索".repeat(12));
    terminal.draw(|f| render(f, &app)).unwrap();
    let long_pos = terminal.backend_mut().get_cursor_position().unwrap();
    assert_eq!(long_pos.y, empty_pos.y);
    assert!(long_pos.x < 120);
}

#[test]
fn help_search_renders_cleanly_in_compact_and_narrow_viewports() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.open_help();
    app.start_help_search();
    app.help_search.insert_str("r");

    for (w, h) in [(32, 12), (44, 24), (80, 24), (150, 44)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| render(f, &app)).unwrap();
    }
}
