use crate::app::{self, App};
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
        match key.code {
            KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => app.show_help = false,
            _ => {}
        }
        return;
    }

    if app.modal.is_some() {
        app.pending_g_ttl = 0;
        app.handle_modal_key(key);
        return;
    }

    if app.review_modal.is_some() {
        app.pending_g_ttl = 0;
        app.handle_review_modal_key(key);
        return;
    }

    if app.search_editing {
        app.pending_g_ttl = 0;
        app.handle_search_key(key);
        return;
    }

    if app.settings.is_editing() {
        app.pending_g_ttl = 0;
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('s') {
            app.save_settings();
        } else {
            app.handle_settings_edit_key(key);
        }
        return;
    }

    // Vim `gg` chord (jump to top)
    if key.code == KeyCode::Char('g') && !key.modifiers.contains(KeyModifiers::CONTROL) {
        if app.pending_g_ttl > 0 {
            app.pending_g_ttl = 0;
            app.move_top();
        } else {
            app.pending_g_ttl = 4;
        }
        return;
    }
    app.pending_g_ttl = 0;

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
        KeyCode::Char('?') => app.show_help = true,
        KeyCode::Char('/') if matches!(app.view, app::ViewMode::Tree | app::ViewMode::Board) => {
            app.start_search()
        }
        KeyCode::Esc if app.is_searching() => app.clear_search(),
        KeyCode::Char('1') => app.set_view(app::ViewMode::Tree),
        KeyCode::Char('2') => app.set_view(app::ViewMode::Inbox),
        KeyCode::Char('3') => app.set_view(app::ViewMode::Board),
        KeyCode::Char('4') => app.set_view(app::ViewMode::Usage),
        KeyCode::Char('5') | KeyCode::Char(',') => app.set_view(app::ViewMode::Settings),
        KeyCode::Char('6') => app.set_view(app::ViewMode::Monitor),
        KeyCode::Tab if key.modifiers.contains(KeyModifiers::SHIFT) => app.cycle_view_prev(),
        KeyCode::BackTab => app.cycle_view_prev(),
        KeyCode::Tab => app.cycle_view(),
        KeyCode::Char('r') if app.view != app::ViewMode::Settings => app.cycle_repo_filter(),
        KeyCode::Char('R') => app.sync_linear(),
        KeyCode::Char('b') if app.view != app::ViewMode::Settings => app.toggle_backlog_visible(),
        KeyCode::Char('T') if app.view != app::ViewMode::Settings => {
            app.move_selected_issue_to_todo()
        }
        KeyCode::Char(' ') => {
            if app.view == app::ViewMode::Settings {
                app.settings.activate_selected();
            } else {
                app.toggle_fold_selected_parent();
            }
        }
        KeyCode::Char('j') | KeyCode::Down => app.move_down(),
        KeyCode::Char('k') | KeyCode::Up => app.move_up(),
        KeyCode::Char('G') => app.move_bottom(),
        KeyCode::Char('}') => app.move_next_parent(),
        KeyCode::Char('{') => app.move_prev_parent(),
        KeyCode::Char('h') | KeyCode::Left => app.move_left(),
        KeyCode::Char('l') | KeyCode::Right => app.move_right(),
        KeyCode::Char('S') if app.view == app::ViewMode::Settings => app.save_settings(),
        KeyCode::Char('u') if app.view == app::ViewMode::Settings => app.discard_settings(),
        KeyCode::Char('e') if app.view == app::ViewMode::Settings => app.open_config_in_editor(),
        KeyCode::Char('n') if app.view == app::ViewMode::Settings => app.add_settings_repo(),
        KeyCode::Char('D') if app.view == app::ViewMode::Settings => {
            app.delete_selected_settings_repo()
        }
        KeyCode::Char('o') if app.view != app::ViewMode::Settings => {
            app.diff_scroll = 0;
            app.detail_tab = app::DetailTab::Overview;
        }
        KeyCode::Char('L') if app.view != app::ViewMode::Settings => {
            app.diff_scroll = 0;
            app.detail_tab = app::DetailTab::Logs;
        }
        KeyCode::Char('m') if app.view != app::ViewMode::Settings => {
            app.diff_scroll = 0;
            app.detail_tab = app::DetailTab::ParentMemo;
        }
        KeyCode::Char('d') if app.view != app::ViewMode::Settings => app.open_diff_for_selection(),
        KeyCode::Char('J') if app.view != app::ViewMode::Settings => app.scroll_diff_down(),
        KeyCode::Char('K') if app.view != app::ViewMode::Settings => app.scroll_diff_up(),
        KeyCode::Char('v') if app.view != app::ViewMode::Settings => app.open_external_viewer(),
        KeyCode::Char('V') if app.view != app::ViewMode::Settings => app.run_review_for_selection(),
        KeyCode::Char('O') if app.view != app::ViewMode::Settings => app.open_selected_in_linear(),
        KeyCode::Char('P') if app.view != app::ViewMode::Settings => app.open_create_pr_modal(),
        KeyCode::Char('A') if app.view != app::ViewMode::Settings => app.open_approve_modal(),
        KeyCode::Char('C') if app.view != app::ViewMode::Settings => {
            app.open_request_changes_modal()
        }
        KeyCode::Char('M') if app.view != app::ViewMode::Settings => {
            app.open_resolve_conflicts_modal()
        }
        KeyCode::Char('s') if app.view != app::ViewMode::Settings => {
            if app.view == app::ViewMode::Usage {
                app.cycle_usage_sort();
            } else {
                app.start_selected_parent();
            }
        }
        KeyCode::Char('S')
            if !matches!(app.view, app::ViewMode::Usage | app::ViewMode::Settings) =>
        {
            app.decompose_selected_parent();
        }
        KeyCode::Char('f')
            if !matches!(app.view, app::ViewMode::Usage | app::ViewMode::Settings) =>
        {
            app.refine_selected_parent();
        }
        KeyCode::Char('w') if app.view != app::ViewMode::Settings => app.wake_selected_parent(),
        KeyCode::Char('W') if app.view != app::ViewMode::Settings => app.open_worker_config_modal(),
        KeyCode::Char('H') if app.view != app::ViewMode::Settings => app.open_heartbeat_modal(),
        KeyCode::Char('n') if app.view != app::ViewMode::Settings => app.open_notifications_modal(),
        KeyCode::Char('c') if app.view != app::ViewMode::Settings => {
            app.open_parent_message_modal()
        }
        KeyCode::Char('p') if app.view != app::ViewMode::Settings => {
            app.toggle_pause_selected_session()
        }
        KeyCode::Char('t') if app.view != app::ViewMode::Settings => app.attach_selected_worker(),
        KeyCode::Char('a') if app.view != app::ViewMode::Settings => {
            if app.view == app::ViewMode::Usage {
                app.toggle_usage_archived();
            } else {
                app.open_attention_for_selection();
            }
        }
        KeyCode::Char('x') if app.view != app::ViewMode::Settings => {
            app.dismiss_attention_for_selection()
        }
        KeyCode::Enter => {
            if app.view == app::ViewMode::Settings {
                app.settings.activate_selected();
            } else if app.view == app::ViewMode::Monitor {
                app.open_selected_monitor_issue();
            } else {
                app.open_attention_for_selection();
            }
        }
        _ => {}
    }
}
