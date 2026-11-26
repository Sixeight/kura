use super::*;
use crate::app::{ActionKind, ActiveModal, ViewMode};
use crate::ui::render;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

#[test]
fn agent_l_opens_linear_status_modal_and_changes_status_with_enter() {
    let mut app = App::new(KuraEngine::with_demo_data());
    select_tree_key(&mut app, "CLI-60");
    assert_eq!(issue_status(&app, "CLI-60"), IssueStatus::Backlog);
    assert!(app.available_actions().change_linear_status);

    // Open via `a l`
    handle_key(&mut app, press(KeyCode::Char('a'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('l'), KeyModifiers::NONE));

    match &app.modal {
        Some(ActiveModal::LinearStatus(m)) => {
            assert!(!m.loading);
            assert_eq!(m.issue_key, "CLI-60");
            assert_eq!(m.current_state_name, "Backlog");
            assert_eq!(m.selected, 0);
        }
        other => panic!("expected LinearStatus modal, got {other:?}"),
    }

    // Move down twice: Backlog (0) -> Todo (1) -> In Progress (2) and press Enter
    handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('j'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));

    assert!(app.modal.is_none());
    assert_eq!(issue_status(&app, "CLI-60"), IssueStatus::InProgress);
    let updated = app
        .state()
        .issues
        .iter()
        .find(|i| i.key == "CLI-60")
        .unwrap();
    assert_eq!(
        updated
            .linear_fields
            .as_ref()
            .map(|f| f.state_name.as_str()),
        Some("In Progress")
    );
    let toast = app.toast.as_ref().map(|(m, _)| m.as_str()).unwrap_or("");
    assert!(
        toast.contains("CLI-60") && toast.contains("In Progress"),
        "{toast}"
    );
}

#[test]
fn linear_status_modal_quick_number_pick_and_unchanged_toast() {
    let mut app = App::new(KuraEngine::with_demo_data());
    select_tree_key(&mut app, "CORE-101");
    assert_eq!(issue_status(&app, "CORE-101"), IssueStatus::InReview);

    app.open_linear_status_modal();
    // Selecting current state (In Review) with Enter shows unchanged toast
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.modal.is_none());
    let toast = app.toast.as_ref().map(|(m, _)| m.as_str()).unwrap_or("");
    assert!(
        toast.contains("already") && toast.contains("In Review"),
        "{toast}"
    );

    // Reopen and press '2' -> Todo (Ready)
    app.open_linear_status_modal();
    handle_key(&mut app, press(KeyCode::Char('2'), KeyModifiers::NONE));
    assert!(app.modal.is_none());
    assert_eq!(issue_status(&app, "CORE-101"), IssueStatus::Ready);
}

#[test]
fn linear_status_modal_shows_error_toast_when_archiving_active_worker() {
    let mut app = App::new(KuraEngine::with_demo_data());
    select_tree_key(&mut app, "CORE-103");

    app.open_linear_status_modal();
    // Press '5' -> Done (completed) while worker is Running
    handle_key(&mut app, press(KeyCode::Char('5'), KeyModifiers::NONE));

    assert!(app.modal.is_none());
    assert_eq!(issue_status(&app, "CORE-103"), IssueStatus::InProgress);
    let toast = app.toast.as_ref().map(|(m, _)| m.as_str()).unwrap_or("");
    assert!(toast.contains("active worker"), "{toast}");
}

#[test]
fn action_menu_and_help_include_change_linear_status_and_modal_renders_en_and_ja() {
    let mut app = App::new(KuraEngine::with_demo_data());
    select_tree_key(&mut app, "CORE-101");

    let menu_items = app.action_menu_items();
    let item = menu_items
        .iter()
        .find(|i| i.kind == ActionKind::ChangeLinearStatus)
        .expect("ActionMenu should include ChangeLinearStatus");
    assert_eq!(item.shortcut, "a l");
    assert_eq!(item.detail.as_deref(), Some("In Review"));

    let en_help = crate::i18n::Text::new(Language::En).help_bindings();
    let ja_help = crate::i18n::Text::new(Language::Ja).help_bindings();
    assert!(
        en_help
            .iter()
            .any(|(k, d)| *k == "a l" && d.contains("Linear status"))
    );
    assert!(
        ja_help
            .iter()
            .any(|(k, d)| *k == "a l" && d.contains("Linear ステータス"))
    );

    // Render modal in English and Japanese without panic
    let mut terminal = Terminal::new(TestBackend::new(120, 34)).unwrap();
    app.open_linear_status_modal();
    terminal.draw(|f| render(f, &app)).unwrap();

    app.language = Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();

    // Available in Board and Inbox views as well
    app.modal = None;
    app.set_view(ViewMode::Board);
    assert!(app.available_actions().change_linear_status);
    app.set_view(ViewMode::Inbox);
    assert!(app.available_actions().change_linear_status);
}
