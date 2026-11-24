use super::*;

#[test]
fn slash_search_filters_tree_by_title_live() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    type_text(&mut app, "jwks");
    assert_eq!(tree_keys(&app), vec!["CORE-100", "CORE-101"]);
    assert_eq!(app.tree_idx, 0);
}

#[test]
fn search_matches_issue_key_case_insensitively_and_shows_children_of_matching_parent() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    type_text(&mut app, "core-120");
    assert_eq!(
        tree_keys(&app),
        vec!["CORE-120", "CORE-121", "CORE-122", "CORE-123"]
    );
}

#[test]
fn search_requires_every_word_to_match() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    type_text(&mut app, "SSO api");
    assert_eq!(tree_keys(&app), vec!["CORE-100", "CORE-102"]);
}

#[test]
fn search_filters_board_cards_by_own_or_parent_match() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(app::ViewMode::Board);
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    type_text(&mut app, "kura.toml");
    let mut keys = board_keys(&app);
    keys.sort();
    assert_eq!(keys, vec!["CLI-43", "CLI-44", "CLI-50"]);
}

#[test]
fn search_shows_matching_sub_issues_of_folded_parent() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('z'), KeyModifiers::NONE));
    assert_eq!(
        tree_keys(&app)[..2],
        ["CORE-100".to_string(), "CORE-120".into()]
    );
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    type_text(&mut app, "jwks");
    assert_eq!(tree_keys(&app), vec!["CORE-100", "CORE-101"]);
}

#[test]
fn search_input_takes_shortcut_keys_as_text() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('Q'), KeyModifiers::SHIFT));
    type_text(&mut app, "jsa");
    assert!(!app.should_quit);
    assert!(app.modal.is_none());
    assert_eq!(app.search.value, "Qjsa");
    assert_eq!(app.view, app::ViewMode::Tree);
}

#[test]
fn enter_keeps_search_and_returns_to_navigation_and_esc_clears_it() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let total = app.tree_rows().len();
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    type_text(&mut app, "kura.toml");
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.search_editing);
    assert_eq!(
        tree_keys(&app),
        vec!["CLI-42", "CLI-43", "CLI-44", "CLI-50"]
    );

    handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE));
    assert_eq!(app.tree_idx, 1);
    assert_eq!(app.search.value, "kura.toml");

    // `/` reopens the current query for editing.
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    assert!(app.search_editing);
    assert_eq!(app.search.value, "kura.toml");
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));

    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.search.value.is_empty());
    assert_eq!(app.tree_rows().len(), total);
}

#[test]
fn esc_while_typing_cancels_search() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let total = app.tree_rows().len();
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    type_text(&mut app, "jwks");
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.search_editing);
    assert!(app.search.value.is_empty());
    assert_eq!(app.tree_rows().len(), total);
}

#[test]
fn pasting_into_search_input_filters() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('/'), KeyModifiers::NONE));
    app.handle_paste("JWKS");
    assert_eq!(tree_keys(&app), vec!["CORE-100", "CORE-101"]);
}
