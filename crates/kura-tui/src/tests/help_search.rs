use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

#[test]
fn help_search_enter_commits_and_esc_clears_before_closing() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('?'), KeyModifiers::NONE));
    assert!(app.show_help);
    assert!(!app.help_search_editing);

    // `/` starts help search editing.
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    assert!(app.help_search_editing);
    assert!(app.is_text_input_active());

    type_text(&mut app, "conflict");
    assert_eq!(app.help_search.value, "conflict");

    // Enter keeps the query and exits editing mode.
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.show_help);
    assert!(!app.help_search_editing);
    assert!(!app.is_text_input_active());
    assert_eq!(app.help_search.value, "conflict");

    // Navigation keys work while filtered.
    handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE));
    assert_eq!(app.help_scroll, 1);

    // `/` reopens editing with the existing query intact.
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    assert!(app.help_search_editing);
    assert_eq!(app.help_search.value, "conflict");
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));

    // First Esc clears the active filter without closing help.
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.show_help);
    assert!(app.help_search.value.is_empty());
    assert_eq!(app.help_scroll, 0);

    // Second Esc closes help.
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.show_help);
}

#[test]
fn help_search_esc_while_typing_clears_query_and_stays_in_help() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('?'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    type_text(&mut app, "merge");
    app.help_scroll = 3;

    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.show_help);
    assert!(!app.help_search_editing);
    assert!(app.help_search.value.is_empty());
    assert_eq!(app.help_scroll, 0);
}

#[test]
fn help_search_editing_captures_shortcut_keys_and_paste() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('?'), KeyModifiers::NONE));
    app.help_scroll = 5;
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));

    // Uppercase Q, ?, q, j, k must be inserted as text rather than quitting or closing help.
    handle_key(&mut app, press(KeyCode::Char('Q'), KeyModifiers::SHIFT));
    type_text(&mut app, "?qjk");
    assert!(!app.should_quit);
    assert!(app.show_help);
    assert!(app.help_search_editing);
    assert_eq!(app.help_search.value, "Q?qjk");
    assert_eq!(app.help_scroll, 0);

    // Ctrl+U clears the input; pasting replaces/inserts and resets scroll.
    handle_key(&mut app, press(KeyCode::Char('u'), KeyModifiers::CONTROL));
    assert!(app.help_search.value.is_empty());
    app.help_scroll = 4;
    app.handle_paste("review");
    assert_eq!(app.help_search.value, "review");
    assert_eq!(app.help_scroll, 0);

    // Up/Down still scroll while typing.
    handle_key(&mut app, press(KeyCode::Down, KeyModifiers::NONE));
    assert_eq!(app.help_scroll, 1);
    handle_key(&mut app, press(KeyCode::Up, KeyModifiers::NONE));
    assert_eq!(app.help_scroll, 0);
}

#[test]
fn closing_help_with_q_or_question_mark_resets_search_state() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('?'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    type_text(&mut app, "diff");
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(app.help_search.value, "diff");

    handle_key(&mut app, press(KeyCode::Char('q'), KeyModifiers::NONE));
    assert!(!app.show_help);
    assert!(app.help_search.value.is_empty());
    assert!(!app.help_search_editing);
    assert_eq!(app.help_scroll, 0);
}

#[test]
fn mouse_click_on_help_search_and_clear_works() {
    use crate::mouse::MouseTarget;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    let mut app = App::new(KuraEngine::with_demo_data());
    app.open_help();

    let mut terminal = Terminal::new(TestBackend::new(120, 36)).unwrap();
    terminal.draw(|f| crate::ui::render(f, &app)).unwrap();

    // Clicking the search bar enters search editing mode.
    let search_rect = app
        .hit_map
        .rect_for(MouseTarget::HelpSearch)
        .expect("HelpSearch hitbox recorded");
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: search_rect.x + 1,
        row: search_rect.y,
        modifiers: KeyModifiers::NONE,
    });
    assert!(app.help_search_editing);

    type_text(&mut app, "linear");
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.help_search_editing);
    assert_eq!(app.help_search.value, "linear");

    terminal.clear().unwrap();
    terminal.draw(|f| crate::ui::render(f, &app)).unwrap();

    // Clicking the clear badge clears the active search filter.
    let clear_rect = app
        .hit_map
        .rect_for(MouseTarget::HelpClearSearch)
        .expect("HelpClearSearch hitbox recorded");
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: clear_rect.x + 1,
        row: clear_rect.y,
        modifiers: KeyModifiers::NONE,
    });
    assert!(app.show_help);
    assert!(app.help_search.value.is_empty());
    assert!(!app.help_search_editing);
}
