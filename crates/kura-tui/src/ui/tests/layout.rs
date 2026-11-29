use super::*;

#[test]
fn sticky_scroll_keeps_position_while_selection_is_visible() {
    assert_eq!(sticky_scroll(2, 3, 3, 10), 2);
    assert_eq!(
        sticky_scroll(2, 1, 3, 10),
        1,
        "scrolls up to a selection above"
    );
    assert_eq!(
        sticky_scroll(2, 6, 3, 10),
        4,
        "scrolls down to a selection below"
    );
}

#[test]
fn sticky_scroll_refills_viewport_after_list_shrinks() {
    assert_eq!(sticky_scroll(5, 5, 3, 6), 3);
    assert_eq!(sticky_scroll(5, 1, 3, 2), 0);
}

#[test]
fn footer_shows_search_input_while_typing_and_query_after_enter() {
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.start_search();
    app.handle_paste("jwks");
    terminal.draw(|f| render(f, &app)).unwrap();
    let rows = buffer_rows(&terminal);
    let footer = &rows[38];
    assert!(footer.contains("/jwks"), "{footer}");
    assert!(footer.contains("esc"), "{footer}");
    // Hardware cursor sits right after the query for IME input.
    let cursor = terminal.get_cursor_position().unwrap();
    assert_eq!(cursor.y, 38);
    let slash_x = footer.find("/jwks").unwrap() as u16;
    assert_eq!(cursor.x, slash_x + 5);

    app.handle_search_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    ));
    terminal.draw(|f| render(f, &app)).unwrap();
    let footer = &buffer_rows(&terminal)[38];
    assert!(footer.contains("/jwks"), "{footer}");
    assert!(footer.contains("esc clear"), "{footer}");
    assert!(!footer.contains("fold"), "{footer}");

    // No hits leaves Tree and Board empty without panicking.
    app.search.clear();
    app.start_search();
    app.handle_paste("zzz-no-such-task");
    for view in [ViewMode::Tree, ViewMode::Board] {
        app.set_view(view);
        assert!(app.selected_issue_id().is_none());
        terminal.draw(|f| render(f, &app)).unwrap();
    }
}

#[test]
fn right_edges_align_across_terminal_widths() {
    for width in [90u16, 101, 127, 140, 155, 193] {
        let backend = TestBackend::new(width, 36);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(KuraEngine::with_demo_data());

        for view in [
            ViewMode::Tree,
            ViewMode::Inbox,
            ViewMode::Board,
            ViewMode::Usage,
        ] {
            app.set_view(view);
            terminal.draw(|f| render(f, &app)).unwrap();

            let buf = terminal.backend().buffer();
            // Outer margin is horizontal=2, vertical=1:
            // Header is at y=1, top border of main panels is at y=3.
            let expected_right_x = width - 3;
            let top_right_cell = buf[(expected_right_x, 3)].symbol();
            assert_eq!(
                top_right_cell, "╮",
                "width={width}, view={view:?}: panel right border misaligned"
            );
            // Header is inset by 1 cell inside the panel border so text never overhangs ╮
            assert_eq!(
                buf[(expected_right_x, 1)].symbol(),
                " ",
                "width={width}, view={view:?}: header should not overhang right border"
            );
            assert_ne!(
                buf[(expected_right_x - 1, 1)].symbol(),
                " ",
                "width={width}, view={view:?}: header right edge should align inside border"
            );
        }
    }
}

#[test]
fn header_shows_utility_tabs_with_separator_and_tab_cycles_all_six_views() {
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

    let mut app = App::new(KuraEngine::with_demo_data());
    let mut terminal = Terminal::new(TestBackend::new(140, 36)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let header_row = &buffer_rows(&terminal)[1];
    assert!(
        header_row.contains("4 Timeline  ·  5 Usage  6 Settings"),
        "desktop header should group utility tabs behind `·`:\n{header_row}"
    );

    // Clicking 5 Usage and 6 Settings opens each view
    for target in [ViewMode::Usage, ViewMode::Settings] {
        let rect = app
            .hit_map
            .rect_for(crate::mouse::MouseTarget::View(target))
            .unwrap_or_else(|| panic!("{target:?} tab should have a hitbox"));
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x,
            row: rect.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.view, target);
    }

    // Tab / Shift+Tab cycles all 6 views in order
    app.set_view(ViewMode::Tree);
    let forward = [
        ViewMode::Inbox,
        ViewMode::Board,
        ViewMode::Timeline,
        ViewMode::Usage,
        ViewMode::Settings,
        ViewMode::Tree,
    ];
    for expected in forward {
        app.cycle_view();
        assert_eq!(app.view, expected);
    }
    app.cycle_view_prev();
    assert_eq!(app.view, ViewMode::Settings);
    app.cycle_view_prev();
    assert_eq!(app.view, ViewMode::Usage);
}
