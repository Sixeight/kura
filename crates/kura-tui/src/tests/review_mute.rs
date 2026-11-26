use super::*;
use crate::ui::render;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::text::Span;

fn screen_text(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let area = buf.area;
    (0..area.height)
        .map(|y| {
            let mut row = String::new();
            let mut x = 0u16;
            while x < area.width {
                let sym = buf[(x, y)].symbol();
                row.push_str(sym);
                let step = Span::raw(sym).width().max(1) as u16;
                x = x.saturating_add(step);
            }
            row
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn inbox_x_mutes_selected_review_and_updates_header_count_while_still_dismissing_attentions() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(app::ViewMode::Inbox);

    let initial_reviews = app.state().pending_reviews(None).len();
    assert!(initial_reviews >= 1, "demo data should have pending review");

    // Select a Review item in Inbox
    let review_pos = app
        .inbox_items()
        .iter()
        .position(|item| matches!(item, app::InboxItem::Review(_)))
        .expect("inbox should contain a Review item");
    let app::InboxItem::Review(review_id) = app.inbox_items()[review_pos].clone() else {
        unreachable!()
    };
    app.inbox_idx = review_pos;

    handle_key(&mut app, press(KeyCode::Char('x'), KeyModifiers::NONE));

    assert!(app.state().issue_by_id(&review_id).unwrap().review_muted);
    assert_eq!(app.state().pending_reviews(None).len(), initial_reviews - 1);
    assert!(
        !app.inbox_items()
            .iter()
            .any(|item| matches!(item, app::InboxItem::Review(id) if id == &review_id))
    );

    // Header review count should reflect the reduced pending_reviews count
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let rendered = screen_text(&terminal);
    if initial_reviews - 1 == 0 {
        assert!(
            !rendered.contains("◈ 1 review"),
            "header should not show muted review:\n{rendered}"
        );
    } else {
        let expected = format!("◈ {} review", initial_reviews - 1);
        assert!(
            rendered.contains(&expected),
            "header should show {expected}:\n{rendered}"
        );
    }

    // Pressing `x` on an Attention item in Inbox still dismisses that attention
    let att_pos = app
        .inbox_items()
        .iter()
        .position(|item| matches!(item, app::InboxItem::Attention(_)))
        .expect("inbox should contain an Attention item");
    let app::InboxItem::Attention(att_id) = app.inbox_items()[att_pos].clone() else {
        unreachable!()
    };
    app.inbox_idx = att_pos;

    handle_key(&mut app, press(KeyCode::Char('x'), KeyModifiers::NONE));
    assert!(
        !app.state()
            .pending_attentions(None)
            .iter()
            .any(|a| a.id == att_id),
        "x on Attention item should still dismiss it"
    );
}

#[test]
fn tree_and_action_menu_toggle_review_mute_and_show_muted_indicator() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(app::ViewMode::Tree);

    let review_id = app
        .state()
        .pending_reviews(None)
        .first()
        .expect("demo data should have a pending review")
        .id
        .clone();

    let pos = app
        .tree_rows()
        .iter()
        .position(|row| row.issue_id() == &review_id)
        .expect("review issue should be in tree");
    app.tree_idx = pos;

    // Mute via `r x` prefix shortcut
    handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('x'), KeyModifiers::NONE));
    assert!(app.state().issue_by_id(&review_id).unwrap().review_muted);

    // Re-locate selection (tree auto-sort moves muted issue down) and verify UI shows muted state
    let muted_pos = app
        .tree_rows()
        .iter()
        .position(|row| row.issue_id() == &review_id)
        .expect("muted review issue should still be in tree");
    app.tree_idx = muted_pos;

    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let en = screen_text(&terminal);
    assert!(
        en.contains("muted") && en.contains("REVIEW MUTED"),
        "EN tree view should show muted badge and banner:\n{en}"
    );

    app.language = Language::Ja;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let ja = screen_text(&terminal);
    assert!(
        ja.contains("ミュート") && ja.contains("レビューミュート中"),
        "JA tree view should show Japanese muted badge and banner:\n{ja}"
    );

    // Unmute via ActionMenu (`Space`)
    app.open_action_menu();
    let items = app.action_menu_items();
    let mute_idx = items
        .iter()
        .position(|item| item.kind == app::ActionKind::ToggleMuteReview)
        .expect("ActionMenu should include ToggleMuteReview");
    if let Some(app::ActiveModal::ActionMenu(modal)) = &mut app.modal {
        modal.selected = mute_idx;
    }
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));

    assert!(
        !app.state().issue_by_id(&review_id).unwrap().review_muted,
        "ActionMenu ToggleMuteReview should unmute the issue"
    );
}

#[test]
fn muted_in_review_issue_is_not_prioritized_in_tree_sort() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(app::ViewMode::Tree);

    // Find a parent that has both an InReview sub and an InProgress/Ready sub, or compare ranks directly.
    let review_id = app
        .state()
        .pending_reviews(None)
        .first()
        .expect("demo data should have a pending review")
        .id
        .clone();
    let parent_id = app
        .state()
        .issue_by_id(&review_id)
        .unwrap()
        .parent_id()
        .cloned()
        .expect("demo review should be a sub-issue");

    let sub_ids_before: Vec<IssueId> = app
        .tree_rows()
        .into_iter()
        .filter_map(|row| match row {
            app::TreeRow::Sub(id)
                if app.state().issue_by_id(&id).and_then(|i| i.parent_id()) == Some(&parent_id) =>
            {
                Some(id)
            }
            _ => None,
        })
        .collect();
    let pos_before = sub_ids_before
        .iter()
        .position(|id| id == &review_id)
        .unwrap();

    // Mute the InReview sub-issue
    let row_idx = app
        .tree_rows()
        .iter()
        .position(|row| row.issue_id() == &review_id)
        .unwrap();
    app.tree_idx = row_idx;
    handle_key(&mut app, press(KeyCode::Char('x'), KeyModifiers::NONE));
    assert!(app.state().issue_by_id(&review_id).unwrap().review_muted);

    let sub_ids_after: Vec<IssueId> = app
        .tree_rows()
        .into_iter()
        .filter_map(|row| match row {
            app::TreeRow::Sub(id)
                if app.state().issue_by_id(&id).and_then(|i| i.parent_id()) == Some(&parent_id) =>
            {
                Some(id)
            }
            _ => None,
        })
        .collect();
    let pos_after = sub_ids_after
        .iter()
        .position(|id| id == &review_id)
        .unwrap();

    assert!(
        pos_after > pos_before,
        "muted InReview sub-issue should drop below InProgress/Ready siblings (before={pos_before}, after={pos_after})"
    );
}
