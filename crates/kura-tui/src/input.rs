use crate::app::{self, App, KeyPrefix};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub(crate) fn handle_key(app: &mut App, key: KeyEvent) {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.should_quit = true;
        return;
    }

    if key.code == KeyCode::Char('Q')
        && !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        && !app.is_text_input_active()
    {
        app.should_quit = true;
        return;
    }

    if app.show_help {
        handle_help_key(app, key);
        return;
    }

    if app.modal.is_some() {
        app.pending_prefix = None;
        app.handle_modal_key(key);
        return;
    }

    if app.review_modal.is_some() {
        app.pending_prefix = None;
        app.handle_review_modal_key(key);
        return;
    }

    if app.search_editing {
        app.pending_prefix = None;
        app.handle_search_key(key);
        return;
    }

    if app.settings.is_editing() {
        app.pending_prefix = None;
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
            app.save_settings();
        } else {
            app.handle_settings_edit_key(key);
        }
        return;
    }

    if let Some(prefix) = app.pending_prefix {
        app.handle_prefix_key(prefix, key);
        return;
    }

    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('d') => {
                app.move_half_page_down();
                return;
            }
            KeyCode::Char('u') => {
                app.move_half_page_up();
                return;
            }
            KeyCode::Char('s') if app.view == app::ViewMode::Settings => {
                app.save_settings();
                return;
            }
            KeyCode::Char('k') if app.view != app::ViewMode::Settings => {
                app.trigger_knowledge_consolidation();
                return;
            }
            _ => {}
        }
    }

    if key.modifiers.contains(KeyModifiers::ALT)
        && key.code == KeyCode::Char('k')
        && app.view != app::ViewMode::Settings
    {
        app.toggle_knowledge_consolidation_enabled();
        return;
    }

    match key.code {
        KeyCode::Char('?') => {
            app.open_help();
        }
        KeyCode::Char('/') if matches!(app.view, app::ViewMode::Tree | app::ViewMode::Board) => {
            app.start_search();
        }
        KeyCode::Esc if app.is_searching() => app.clear_search(),
        KeyCode::Esc | KeyCode::Backspace if app.compact_go_back() => {}
        KeyCode::Char('1') => app.set_view(app::ViewMode::Tree),
        KeyCode::Char('2') => app.set_view(app::ViewMode::Inbox),
        KeyCode::Char('3') => app.set_view(app::ViewMode::Board),
        KeyCode::Char('4') => app.set_view(app::ViewMode::Timeline),
        KeyCode::Char('5') => app.set_view(app::ViewMode::Usage),
        KeyCode::Char('6') | KeyCode::Char(',') => app.set_view(app::ViewMode::Settings),
        KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => app.cycle_view_prev(),
        KeyCode::BackTab => app.cycle_view_prev(),
        KeyCode::Tab => app.cycle_view(),
        KeyCode::Char('R') => app.sync_linear(),
        KeyCode::Char('g') => app.pending_prefix = Some(KeyPrefix::Go),
        KeyCode::Char('j') | KeyCode::Down => app.move_down(),
        KeyCode::Char('k') | KeyCode::Up => app.move_up(),
        KeyCode::Char('G') => app.move_bottom(),
        KeyCode::Char('}') => app.move_next_parent(),
        KeyCode::Char('{') => app.move_prev_parent(),
        KeyCode::Char('h') | KeyCode::Left => app.move_left(),
        KeyCode::Char('l') | KeyCode::Right => app.move_right(),
        KeyCode::Char(' ') => {
            if app.view == app::ViewMode::Settings {
                app.activate_settings_selected();
            } else {
                app.open_action_menu();
            }
        }
        KeyCode::Enter => {
            if app.view == app::ViewMode::Settings {
                app.activate_settings_selected();
            } else if app.view == app::ViewMode::Timeline {
                app.open_selected_timeline_issue();
            } else {
                app.open_attention_for_selection();
            }
        }
        // Settings-specific shortcuts
        KeyCode::Char('S') if app.view == app::ViewMode::Settings => app.save_settings(),
        KeyCode::Char('u') if app.view == app::ViewMode::Settings => app.discard_settings(),
        KeyCode::Char('e') if app.view == app::ViewMode::Settings => app.open_config_in_editor(),
        KeyCode::Char('n') if app.view == app::ViewMode::Settings => app.add_settings_item(),
        KeyCode::Char('D') if app.view == app::ViewMode::Settings => {
            app.delete_selected_settings_item()
        }
        // Two-stroke prefix groups (with which-key popup)
        KeyCode::Char('r') if app.view != app::ViewMode::Settings => {
            app.pending_prefix = Some(KeyPrefix::Review);
        }
        KeyCode::Char('a') if app.view != app::ViewMode::Settings => {
            app.pending_prefix = Some(KeyPrefix::Agent);
        }
        KeyCode::Char('o') if app.view != app::ViewMode::Settings => {
            app.pending_prefix = Some(KeyPrefix::Open);
        }
        KeyCode::Char('f') if app.view != app::ViewMode::Settings => {
            app.pending_prefix = Some(KeyPrefix::Filter);
        }
        // High-frequency single-key shortcuts
        KeyCode::Char('z') if app.view == app::ViewMode::Tree => app.toggle_fold_selected_parent(),
        KeyCode::Char('i') if app.view == app::ViewMode::Tree => app.toggle_detail_meta(),
        KeyCode::Char('J') | KeyCode::PageDown if app.view != app::ViewMode::Settings => {
            app.scroll_diff_down();
        }
        KeyCode::Char('K') | KeyCode::PageUp if app.view != app::ViewMode::Settings => {
            app.scroll_diff_up();
        }
        KeyCode::Char('d') if app.view != app::ViewMode::Settings => app.open_diff_for_selection(),
        KeyCode::Char('v') if app.view != app::ViewMode::Settings => app.open_external_viewer(),
        KeyCode::Char('s') if app.view != app::ViewMode::Settings => {
            if app.view == app::ViewMode::Usage {
                app.cycle_usage_sort();
            } else {
                app.start_selected_parent();
            }
        }
        KeyCode::Char('c') if app.view != app::ViewMode::Settings => {
            app.open_parent_message_modal()
        }
        KeyCode::Char('p') if app.view != app::ViewMode::Settings => {
            app.toggle_pause_selected_session()
        }
        KeyCode::Char('t') if app.view != app::ViewMode::Settings => app.attach_selected_worker(),
        KeyCode::Char('x') if app.view != app::ViewMode::Settings => {
            app.dismiss_or_toggle_mute_for_selection()
        }
        _ => {}
    }
}

fn handle_help_key(app: &mut App, key: KeyEvent) {
    if app.help_search_editing {
        match key.code {
            KeyCode::Esc => app.clear_help_search(),
            KeyCode::Enter => app.help_search_editing = false,
            KeyCode::Down => app.help_scroll = app.help_scroll.saturating_add(1),
            KeyCode::Up => app.help_scroll = app.help_scroll.saturating_sub(1),
            KeyCode::PageDown => app.help_scroll = app.help_scroll.saturating_add(8),
            KeyCode::PageUp => app.help_scroll = app.help_scroll.saturating_sub(8),
            _ => {
                if app.help_search.handle_edit_key(key) {
                    app.help_scroll = 0;
                }
            }
        }
        return;
    }

    if key.modifiers.contains(KeyModifiers::CONTROL) {
        match key.code {
            KeyCode::Char('d') => app.help_scroll = app.help_scroll.saturating_add(6),
            KeyCode::Char('u') => app.help_scroll = app.help_scroll.saturating_sub(6),
            _ => {}
        }
        return;
    }
    match key.code {
        KeyCode::Char('/') => app.start_help_search(),
        KeyCode::Esc => {
            if app.is_help_searching() {
                app.clear_help_search();
            } else {
                app.close_help();
            }
        }
        KeyCode::Char('?') | KeyCode::Char('q') => {
            app.close_help();
        }
        KeyCode::Char('j') | KeyCode::Down => app.help_scroll = app.help_scroll.saturating_add(1),
        KeyCode::Char('k') | KeyCode::Up => app.help_scroll = app.help_scroll.saturating_sub(1),
        KeyCode::PageDown => app.help_scroll = app.help_scroll.saturating_add(8),
        KeyCode::PageUp => app.help_scroll = app.help_scroll.saturating_sub(8),
        KeyCode::Char('g') | KeyCode::Home => app.help_scroll = 0,
        KeyCode::Char('G') | KeyCode::End => app.help_scroll = usize::MAX / 2,
        _ => {}
    }
}
