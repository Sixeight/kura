use super::*;
use crate::app::{CompactInboxPane, CompactTimelineTab, FooterButton, KeyPrefix, TreeRow};
use crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

fn tap(app: &mut App, rect: Rect) {
    app.handle_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: rect.x,
        row: rect.y,
        modifiers: KeyModifiers::NONE,
    });
}

fn scroll(app: &mut App, rect: Rect, down: bool) {
    app.handle_mouse(MouseEvent {
        kind: if down {
            MouseEventKind::ScrollDown
        } else {
            MouseEventKind::ScrollUp
        },
        column: rect.x,
        row: rect.y,
        modifiers: KeyModifiers::NONE,
    });
}

#[test]
fn mobile_iphone_viewports_render_all_views_and_modals_in_en_and_ja() {
    let viewports = [(44u16, 36u16), (52, 38), (44, 18), (78, 16)];

    for lang in [kura_core::Language::En, kura_core::Language::Ja] {
        for &(w, h) in &viewports {
            let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
            let mut app = App::new(KuraEngine::with_demo_data());
            app.language = lang;

            for view in [
                ViewMode::Tree,
                ViewMode::Inbox,
                ViewMode::Board,
                ViewMode::Usage,
                ViewMode::Settings,
                ViewMode::Timeline,
            ] {
                app.set_view(view);
                terminal.draw(|f| render(f, &app)).unwrap();
                assert!(app.is_compact(), "w={w} should activate compact layout");
            }

            // Tree detail tabs
            app.set_view(ViewMode::Tree);
            app.compact_tree_detail = true;
            for tab in [
                DetailTab::Overview,
                DetailTab::Logs,
                DetailTab::ParentMemo,
                DetailTab::Diff,
            ] {
                app.detail_tab = tab;
                app.ensure_diff_loaded();
                terminal.draw(|f| render(f, &app)).unwrap();
            }

            // Action Menu modal must render content (never blank)
            app.open_action_menu();
            terminal.draw(|f| render(f, &app)).unwrap();
            let menu_screen = screen_text(&terminal);
            assert!(
                app.hit_map.rect_for(MouseTarget::ActionMenuItem(0)).is_some(),
                "ActionMenu item 0 should be tappable at {w}x{h} ({lang:?}):\n{menu_screen}"
            );
            app.modal = None;

            // Attention modal + custom reply mode
            app.set_view(ViewMode::Inbox);
            app.open_attention_for_selection();
            terminal.draw(|f| render(f, &app)).unwrap();
            assert!(
                app.hit_map.rect_for(MouseTarget::AttentionOption(0)).is_some(),
                "Attention option 0 should be tappable at {w}x{h} ({lang:?})"
            );
            app.enter_attention_custom_reply();
            terminal.draw(|f| render(f, &app)).unwrap();
            app.modal = None;

            // Review menu + Approve + RequestChanges + ResolveConflicts modals
            let core101 = issue_id_by_key(&app, "CORE-101");
            app.select_issue_in_tree(&core101);
            app.open_attention_for_selection();
            terminal.draw(|f| render(f, &app)).unwrap();
            assert!(
                app.hit_map.rect_for(MouseTarget::ReviewModalOption(0)).is_some(),
                "Review menu option 0 should be tappable at {w}x{h} ({lang:?})"
            );
            app.review_modal = None;

            app.open_approve_modal();
            terminal.draw(|f| render(f, &app)).unwrap();
            assert!(app.hit_map.rect_for(MouseTarget::ReviewModalOption(0)).is_some());
            app.review_modal = None;

            app.open_request_changes_modal();
            app.handle_paste("モバイルから修正依頼");
            terminal.draw(|f| render(f, &app)).unwrap();
            app.review_modal = None;

            app.open_resolve_conflicts_modal();
            terminal.draw(|f| render(f, &app)).unwrap();
            app.review_modal = None;

            // Parent Message, Worker Config, Heartbeat, Notifications, Linear Status, Which-Key, Help
            app.open_parent_message_modal();
            terminal.draw(|f| render(f, &app)).unwrap();
            app.modal = None;

            app.open_worker_config_modal();
            terminal.draw(|f| render(f, &app)).unwrap();
            assert!(app.hit_map.rect_for(MouseTarget::WorkerConfigHarness(0)).is_some());
            app.modal = None;

            app.open_heartbeat_modal();
            terminal.draw(|f| render(f, &app)).unwrap();
            app.modal = None;

            app.open_notifications_modal();
            terminal.draw(|f| render(f, &app)).unwrap();
            app.modal = None;

            app.open_linear_status_modal();
            terminal.draw(|f| render(f, &app)).unwrap();
            app.modal = None;

            app.pending_prefix = Some(KeyPrefix::Review);
            terminal.draw(|f| render(f, &app)).unwrap();
            app.pending_prefix = None;

            app.show_help = true;
            terminal.draw(|f| render(f, &app)).unwrap();
            assert!(app.hit_map.rect_for(MouseTarget::ModalClose).is_some());
            app.show_help = false;
        }
    }
}

#[test]
fn mobile_header_keeps_all_six_view_tabs_visible_and_tappable() {
    for lang in [kura_core::Language::En, kura_core::Language::Ja] {
        let mut terminal = Terminal::new(TestBackend::new(44, 36)).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());
        app.language = lang;
        terminal.draw(|f| render(f, &app)).unwrap();

        for view in [
            ViewMode::Inbox,
            ViewMode::Board,
            ViewMode::Usage,
            ViewMode::Settings,
            ViewMode::Timeline,
            ViewMode::Tree,
        ] {
            let rect = app
                .hit_map
                .rect_for(MouseTarget::View(view))
                .unwrap_or_else(|| panic!("view tab {view:?} should have hitbox ({lang:?})"));
            assert_eq!(rect.y, 1, "compact view tabs sit on row 1");
            tap(&mut app, rect);
            assert_eq!(app.view, view);
            terminal.draw(|f| render(f, &app)).unwrap();
        }

        // Tapping the pending inbox badge in row 0 jumps directly to Inbox
        app.set_view(ViewMode::Tree);
        terminal.draw(|f| render(f, &app)).unwrap();
        let badge = app
            .hit_map
            .rect_for(MouseTarget::HeaderInboxJump)
            .expect("pending inbox badge hitbox exists");
        tap(&mut app, badge);
        assert_eq!(app.view, ViewMode::Inbox);

        // Tapping the repo filter chip cycles repo filter
        let before_filter = app.repo_filter.clone();
        let repo_chip = app
            .hit_map
            .rect_for(MouseTarget::HeaderRepoFilter)
            .expect("repo filter chip hitbox exists");
        tap(&mut app, repo_chip);
        assert_ne!(app.repo_filter, before_filter);
    }
}

#[test]
fn mobile_tree_master_detail_touch_and_keyboard_navigation() {
    let mut terminal = Terminal::new(TestBackend::new(48, 34)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    terminal.draw(|f| render(f, &app)).unwrap();

    assert!(!app.compact_tree_detail);
    // Tap fold glyph on row 0 (parent CORE-100) collapses without entering Detail
    let fold_hit = app
        .hit_map
        .rect_for(MouseTarget::TreeFold(0))
        .expect("fold toggle hitbox recorded for expandable parent");
    tap(&mut app, fold_hit);
    assert!(!app.compact_tree_detail);
    assert!(!app.collapsed_parents.is_empty());

    // Tap again to expand
    terminal.draw(|f| render(f, &app)).unwrap();
    let fold_hit = app.hit_map.rect_for(MouseTarget::TreeFold(0)).unwrap();
    tap(&mut app, fold_hit);
    assert!(app.collapsed_parents.is_empty());

    // Tap a sub-issue row -> selects it and drills into full-width Detail
    terminal.draw(|f| render(f, &app)).unwrap();
    let sub_idx = app
        .tree_rows()
        .iter()
        .position(|r| matches!(r, TreeRow::Sub(_)))
        .unwrap();
    let row_rect = app.hit_map.rect_for(MouseTarget::TreeRow(sub_idx)).unwrap();
    tap(&mut app, row_rect);
    assert_eq!(app.tree_idx, sub_idx);
    assert!(app.compact_tree_detail);

    // Detail pane shows tappable back button and all 4 compact detail tabs
    terminal.draw(|f| render(f, &app)).unwrap();
    for tab in [DetailTab::Logs, DetailTab::ParentMemo, DetailTab::Diff, DetailTab::Overview] {
        let tab_rect = app
            .hit_map
            .rect_for(MouseTarget::DetailTab(tab))
            .unwrap_or_else(|| panic!("compact detail tab {tab:?} should be tappable"));
        tap(&mut app, tab_rect);
        assert_eq!(app.detail_tab, tab);
        terminal.draw(|f| render(f, &app)).unwrap();
    }

    // Swiping/scrolling over DetailPane scrolls Overview tab
    let pane_rect = app.hit_map.rect_for(MouseTarget::DetailPane).unwrap();
    scroll(&mut app, pane_rect, true);
    if app.overview_max_scroll.get() > 0 {
        assert!(app.overview_scroll.get() > 0);
    }

    // Tap back button returns to Tasks list
    let back_rect = app
        .hit_map
        .rect_for(MouseTarget::CompactTreeBack)
        .expect("back button hitbox exists in compact Detail");
    tap(&mut app, back_rect);
    assert!(!app.compact_tree_detail);

    // Keyboard `l` opens detail and `Esc` returns to list
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Char('l'), KeyModifiers::NONE));
    assert!(app.compact_tree_detail);
    crate::input::handle_key(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!app.compact_tree_detail);
}

#[test]
fn mobile_inbox_touch_only_workflow_resolves_attention_and_closes_modals() {
    let mut terminal = Terminal::new(TestBackend::new(48, 34)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Inbox);
    terminal.draw(|f| render(f, &app)).unwrap();

    let initial_inbox = app.inbox_items().len();
    assert!(initial_inbox >= 2);

    // Switch sub-tabs via tap: Sessions -> Activity -> Inbox
    let sess_tab = app
        .hit_map
        .rect_for(MouseTarget::CompactInboxTab(CompactInboxPane::Sessions))
        .unwrap();
    tap(&mut app, sess_tab);
    assert_eq!(app.compact_inbox_pane, CompactInboxPane::Sessions);
    terminal.draw(|f| render(f, &app)).unwrap();

    let act_tab = app
        .hit_map
        .rect_for(MouseTarget::CompactInboxTab(CompactInboxPane::Activity))
        .unwrap();
    tap(&mut app, act_tab);
    assert_eq!(app.compact_inbox_pane, CompactInboxPane::Activity);
    terminal.draw(|f| render(f, &app)).unwrap();

    let list_tab = app
        .hit_map
        .rect_for(MouseTarget::CompactInboxTab(CompactInboxPane::List))
        .unwrap();
    tap(&mut app, list_tab);
    assert_eq!(app.compact_inbox_pane, CompactInboxPane::List);
    terminal.draw(|f| render(f, &app)).unwrap();

    // Tap first attention card -> drills into full-width Detail
    let card0 = app.hit_map.rect_for(MouseTarget::InboxCard(0)).unwrap();
    tap(&mut app, card0);
    assert_eq!(app.compact_inbox_pane, CompactInboxPane::Detail);
    terminal.draw(|f| render(f, &app)).unwrap();

    // Tap primary Resolve button in compact footer -> opens Attention modal
    let resolve_btn = app
        .hit_map
        .rect_for(MouseTarget::FooterAction(FooterButton::Primary))
        .expect("compact footer shows primary Resolve button");
    tap(&mut app, resolve_btn);
    assert!(matches!(app.modal, Some(ActiveModal::Attention(_))));
    terminal.draw(|f| render(f, &app)).unwrap();

    // Tap option 0 directly -> submits decision without keyboard!
    let opt0 = app
        .hit_map
        .rect_for(MouseTarget::AttentionOption(0))
        .expect("attention option 0 hitbox exists");
    tap(&mut app, opt0);
    assert!(app.modal.is_none());
    assert_eq!(app.inbox_items().len(), initial_inbox - 1);

    // Tap Actions button in footer -> opens ActionMenu, tap outside backdrop -> closes it
    terminal.draw(|f| render(f, &app)).unwrap();
    let actions_btn = app
        .hit_map
        .rect_for(MouseTarget::FooterAction(FooterButton::Actions))
        .expect("compact footer shows Actions button");
    tap(&mut app, actions_btn);
    assert!(matches!(app.modal, Some(ActiveModal::ActionMenu(_))));
    terminal.draw(|f| render(f, &app)).unwrap();

    // Tap top-left corner (0, 0) outside modal -> dismisses via ModalBackdrop
    tap(&mut app, Rect::new(0, 0, 1, 1));
    assert!(app.modal.is_none());
}

#[test]
fn mobile_board_monitor_usage_settings_and_resize_back_to_desktop() {
    let mut terminal = Terminal::new(TestBackend::new(48, 34)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());

    // Board: tap column tab 2 (Running)
    app.set_view(ViewMode::Board);
    terminal.draw(|f| render(f, &app)).unwrap();
    let col2 = app.hit_map.rect_for(MouseTarget::BoardColumnTab(2)).unwrap();
    tap(&mut app, col2);
    assert_eq!(app.board_col, 2);

    // Timeline: tap Detail tab
    app.set_view(ViewMode::Timeline);
    terminal.draw(|f| render(f, &app)).unwrap();
    let detail_tab = app
        .hit_map
        .rect_for(MouseTarget::CompactTimelineTab(CompactTimelineTab::Detail))
        .unwrap();
    tap(&mut app, detail_tab);
    assert_eq!(app.compact_timeline_tab, CompactTimelineTab::Detail);

    // Usage: tap row 0 -> opens detail -> tap back -> returns to ranking
    app.set_view(ViewMode::Usage);
    terminal.draw(|f| render(f, &app)).unwrap();
    if let Some(row0) = app.hit_map.rect_for(MouseTarget::UsageRow(0)) {
        tap(&mut app, row0);
        assert!(app.compact_usage_detail);
        terminal.draw(|f| render(f, &app)).unwrap();
        let back = app.hit_map.rect_for(MouseTarget::CompactUsageBack).unwrap();
        tap(&mut app, back);
        assert!(!app.compact_usage_detail);
    }

    // Settings: tap section -> switches to Fields -> tap back -> returns to Sections
    app.set_view(ViewMode::Settings);
    terminal.draw(|f| render(f, &app)).unwrap();
    let sec1 = app.hit_map.rect_for(MouseTarget::SettingsSection(1)).unwrap();
    tap(&mut app, sec1);
    assert_eq!(
        app.settings.focus,
        crate::settings::SettingsPaneFocus::Fields
    );
    terminal.draw(|f| render(f, &app)).unwrap();
    let back = app
        .hit_map
        .rect_for(MouseTarget::CompactSettingsBack)
        .unwrap();
    tap(&mut app, back);
    assert_eq!(
        app.settings.focus,
        crate::settings::SettingsPaneFocus::Sections
    );

    // Resize back to desktop (Rex iPhone -> Rex macOS continuity)
    let mut desktop = Terminal::new(TestBackend::new(140, 40)).unwrap();
    app.set_view(ViewMode::Tree);
    desktop.draw(|f| render(f, &app)).unwrap();
    assert!(!app.is_compact());
}
