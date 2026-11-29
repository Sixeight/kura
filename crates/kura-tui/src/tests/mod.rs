mod actions;
mod close_completed;
mod conflict_actions;
mod heartbeat;
mod help_search;
mod keybindings;
mod knowledge;
mod linear_status;
mod review_menu;
mod review_mute;
mod search;
mod shortcuts;
mod team_review;
mod version;

use crate::app::{self, App};
use crate::cli::*;
use crate::input::handle_key;
use clap::Parser;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kura_core::*;
use std::path::Path;
use std::time::{Duration, Instant};

pub(super) fn press(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, modifiers)
}

pub(super) fn press_shift_q(app: &mut App) {
    handle_key(app, press(KeyCode::Char('Q'), KeyModifiers::SHIFT));
}

pub(super) fn press_q(app: &mut App) {
    handle_key(app, press(KeyCode::Char('q'), KeyModifiers::NONE));
}

/// One app per screen where letter keys act as shortcuts: each view, help, and the selection modals.
pub(super) fn shortcut_screens() -> Vec<(&'static str, App)> {
    let mut screens = Vec::new();
    for (name, view) in [
        ("tree", app::ViewMode::Tree),
        ("inbox", app::ViewMode::Inbox),
        ("board", app::ViewMode::Board),
        ("usage", app::ViewMode::Usage),
        ("settings", app::ViewMode::Settings),
        ("timeline", app::ViewMode::Timeline),
    ] {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(view);
        screens.push((name, app));
    }

    let mut app = App::new(KuraEngine::with_demo_data());
    app.pending_prefix = Some(app::KeyPrefix::Review);
    screens.push(("which-key prefix", app));

    let mut app = App::new(KuraEngine::with_demo_data());
    app.open_action_menu();
    screens.push(("action menu", app));

    let mut app = App::new(KuraEngine::with_demo_data());
    app.show_help = true;
    screens.push(("help", app));

    let mut app = App::new(KuraEngine::with_demo_data());
    let issue_id = app.selected_issue_id().unwrap();
    app.review_modal = Some(app::ReviewModal::Menu {
        issue_id: issue_id.clone(),
        actions: vec![
            app::ReviewMenuAction::ViewDiff,
            app::ReviewMenuAction::Approve,
        ],
        selected_option: 0,
    });
    screens.push(("review menu modal", app));

    let mut app = App::new(KuraEngine::with_demo_data());
    app.review_modal = Some(app::ReviewModal::CreatePr {
        issue_id: issue_id.clone(),
        selected_option: 0,
    });
    screens.push(("create pr modal", app));

    let mut app = App::new(KuraEngine::with_demo_data());
    app.review_modal = Some(app::ReviewModal::Approve {
        issue_id,
        selected_option: 0,
        warn_no_pr_on_github: true,
    });
    screens.push(("approve modal", app));

    let mut app = App::new(KuraEngine::with_demo_data());
    app.modal = Some(app::ActiveModal::Attention(app::AttentionModal {
        attention_id: kura_core::AttentionId("att".into()),
        selected_option: 0,
        custom_mode: false,
        custom_input: app::TextInput::new(),
    }));
    screens.push(("decision modal", app));

    let mut app = App::new(KuraEngine::with_demo_data());
    app.open_linear_status_modal();
    screens.push(("linear status modal", app));

    screens
}

pub(super) fn type_text(app: &mut App, text: &str) {
    for ch in text.chars() {
        handle_key(app, press(KeyCode::Char(ch), KeyModifiers::NONE));
    }
}

pub(super) fn tree_keys(app: &App) -> Vec<String> {
    app.tree_rows()
        .iter()
        .map(|r| app.state().issue_by_id(r.issue_id()).unwrap().key.clone())
        .collect()
}

pub(super) fn board_keys(app: &App) -> Vec<String> {
    app.board_columns()
        .iter()
        .flatten()
        .map(|id| app.state().issue_by_id(id).unwrap().key.clone())
        .collect()
}

pub(super) fn select_tree_key(app: &mut App, key: &str) {
    app.tree_idx = tree_keys(app).iter().position(|k| k == key).unwrap();
}

pub(super) fn issue_status(app: &App, key: &str) -> kura_core::IssueStatus {
    app.state()
        .issues
        .iter()
        .find(|i| i.key == key)
        .unwrap()
        .status
}
