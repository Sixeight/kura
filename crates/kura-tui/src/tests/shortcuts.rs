use super::*;
use crate::app::{ActiveModal, DetailTab, KeyPrefix, ReviewModal, ViewMode};

fn press_char(app: &mut App, c: char) {
    let mods = if c.is_ascii_uppercase() {
        KeyModifiers::SHIFT
    } else {
        KeyModifiers::NONE
    };
    handle_key(app, press(KeyCode::Char(c), mods));
}

#[test]
fn go_prefix_switches_detail_tabs_and_jumps_to_top() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.tree_idx = 3;

    // `g` activates Go prefix without moving yet
    press_char(&mut app, 'g');
    assert_eq!(app.pending_prefix, Some(KeyPrefix::Go));
    assert_eq!(app.tree_idx, 3);

    // `g l` switches to Logs tab
    press_char(&mut app, 'l');
    assert_eq!(app.pending_prefix, None);
    assert_eq!(app.detail_tab, DetailTab::Logs);

    // `g m` switches to Parent Memo tab
    press_char(&mut app, 'g');
    press_char(&mut app, 'm');
    assert_eq!(app.detail_tab, DetailTab::ParentMemo);

    // `g d` switches to Diff tab
    press_char(&mut app, 'g');
    press_char(&mut app, 'd');
    assert_eq!(app.detail_tab, DetailTab::Diff);

    // `g o` switches back to Overview tab
    press_char(&mut app, 'g');
    press_char(&mut app, 'o');
    assert_eq!(app.detail_tab, DetailTab::Overview);

    // `g g` jumps to top
    press_char(&mut app, 'g');
    press_char(&mut app, 'g');
    assert_eq!(app.tree_idx, 0);
}

#[test]
fn review_prefix_opens_review_modals_and_cancels_cleanly() {
    let mut app = App::new(KuraEngine::with_demo_data());
    select_tree_key(&mut app, "CORE-101");

    // `r` + `Esc` cancels cleanly
    press_char(&mut app, 'r');
    assert_eq!(app.pending_prefix, Some(KeyPrefix::Review));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(app.pending_prefix, None);
    assert!(app.review_modal.is_none());

    // `r a` opens Approve modal
    press_char(&mut app, 'r');
    press_char(&mut app, 'a');
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::Approve { .. })
    ));
    // `q` closes selection review modal without quitting app
    press_char(&mut app, 'q');
    assert!(app.review_modal.is_none());
    assert!(!app.should_quit);

    // `r c` opens RequestChanges modal
    press_char(&mut app, 'r');
    press_char(&mut app, 'c');
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::RequestChanges { .. })
    ));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.review_modal.is_none());

    // `r m` opens ResolveConflicts modal
    press_char(&mut app, 'r');
    press_char(&mut app, 'm');
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::ResolveConflicts { .. })
    ));
    press_char(&mut app, 'q');
    assert!(app.review_modal.is_none());

    // Select CORE-102 (no PR yet) -> `r p` opens CreatePr modal
    select_tree_key(&mut app, "CORE-102");
    press_char(&mut app, 'r');
    press_char(&mut app, 'p');
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::CreatePr { .. })
    ));
    press_char(&mut app, 'q');
    assert!(app.review_modal.is_none());
}

#[test]
fn open_prefix_opens_modals_and_settings() {
    let mut app = App::new(KuraEngine::with_demo_data());

    // `o w` opens WorkerConfig modal
    press_char(&mut app, 'o');
    assert_eq!(app.pending_prefix, Some(KeyPrefix::Open));
    press_char(&mut app, 'w');
    assert_eq!(app.pending_prefix, None);
    assert!(matches!(app.modal, Some(ActiveModal::WorkerConfig(_))));
    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.modal.is_none());

    // `o n` opens Notifications modal
    press_char(&mut app, 'o');
    press_char(&mut app, 'n');
    assert!(matches!(app.modal, Some(ActiveModal::Notifications(_))));
    press_char(&mut app, 'q');
    assert!(app.modal.is_none());

    // `o h` opens Heartbeat modal
    press_char(&mut app, 'o');
    press_char(&mut app, 'h');
    assert!(matches!(app.modal, Some(ActiveModal::Heartbeat(_))));
    press_char(&mut app, 'q');
    assert!(app.modal.is_none());

    // `o s` switches to Settings view
    press_char(&mut app, 'o');
    press_char(&mut app, 's');
    assert_eq!(app.view, ViewMode::Settings);
}

#[test]
fn filter_prefix_cycles_repo_toggles_backlog_and_clears_filters() {
    let mut app = App::new(KuraEngine::with_demo_data());
    assert!(app.repo_filter.is_none());

    // `f r` cycles repo filter
    press_char(&mut app, 'f');
    assert_eq!(app.pending_prefix, Some(KeyPrefix::Filter));
    press_char(&mut app, 'r');
    assert!(app.repo_filter.is_some());

    // `f /` starts search
    press_char(&mut app, 'f');
    press_char(&mut app, '/');
    assert!(app.search_editing);
    type_text(&mut app, "core");
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(!app.search_editing);
    assert!(app.is_searching());

    // `f c` clears both search and repo filter
    press_char(&mut app, 'f');
    press_char(&mut app, 'c');
    assert!(!app.is_searching());
    assert!(app.repo_filter.is_none());

    // Usage view: `f s` sorts and `f a` toggles archived
    app.set_view(ViewMode::Usage);
    assert!(app.usage_include_archived);
    let initial_sort = app.usage_sort;
    press_char(&mut app, 'f');
    press_char(&mut app, 's');
    assert_ne!(app.usage_sort, initial_sort);
    press_char(&mut app, 'f');
    press_char(&mut app, 'a');
    assert!(!app.usage_include_archived);
}

#[test]
fn space_opens_contextual_action_menu_and_executes_selected_action() {
    let mut app = App::new(KuraEngine::with_demo_data());
    select_tree_key(&mut app, "CORE-101");

    // Space opens ActionMenu
    handle_key(&mut app, press(KeyCode::Char(' '), KeyModifiers::NONE));
    assert!(matches!(app.modal, Some(ActiveModal::ActionMenu(_))));

    // CORE-101 is InReview with PR and no conflicts -> Approve & merge is the first contextual item
    let items = app.action_menu_items();
    assert!(!items.is_empty());
    assert_eq!(items[0].kind, app::ActionKind::ApproveMerge);

    // Navigate down and wrap back up
    handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE));
    if let Some(ActiveModal::ActionMenu(m)) = &app.modal {
        assert_eq!(m.selected, 1);
    } else {
        panic!("expected ActionMenu");
    }
    handle_key(&mut app, press(KeyCode::Char('k'), KeyModifiers::NONE));
    if let Some(ActiveModal::ActionMenu(m)) = &app.modal {
        assert_eq!(m.selected, 0);
    }

    // Pressing Enter closes ActionMenu and opens the Approve modal
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.modal.is_none());
    assert!(matches!(
        app.review_modal,
        Some(ReviewModal::Approve { .. })
    ));
}

#[test]
fn prefix_question_mark_opens_help_and_help_scrolls() {
    let mut app = App::new(KuraEngine::with_demo_data());

    press_char(&mut app, 'r');
    assert_eq!(app.pending_prefix, Some(KeyPrefix::Review));
    press_char(&mut app, '?');
    assert_eq!(app.pending_prefix, None);
    assert!(app.show_help);
    assert_eq!(app.help_scroll, 0);

    press_char(&mut app, 'j');
    assert_eq!(app.help_scroll, 1);
    handle_key(&mut app, press(KeyCode::Char('d'), KeyModifiers::CONTROL));
    assert_eq!(app.help_scroll, 7);
    handle_key(&mut app, press(KeyCode::Char('u'), KeyModifiers::CONTROL));
    assert_eq!(app.help_scroll, 1);
    press_char(&mut app, 'g');
    assert_eq!(app.help_scroll, 0);
    press_char(&mut app, 'G');
    assert!(app.help_scroll > 10);

    press_char(&mut app, 'q');
    assert!(!app.show_help);
    assert_eq!(app.help_scroll, 0);
}

#[test]
fn page_down_and_page_up_scroll_diff_tab() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.detail_tab = DetailTab::Diff;
    assert_eq!(app.diff_scroll, 0);

    handle_key(&mut app, press(KeyCode::PageDown, KeyModifiers::NONE));
    assert_eq!(app.diff_scroll, 4);
    handle_key(&mut app, press(KeyCode::PageUp, KeyModifiers::NONE));
    assert_eq!(app.diff_scroll, 0);
}
