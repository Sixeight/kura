use super::*;
use crate::app::KeyPrefix;
use crate::notification::Notification;

fn screen_text_wide_aware(terminal: &Terminal<TestBackend>) -> String {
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
fn inbox_attention_card_details_and_modal_show_linear_issue_title() {
    let mut terminal = Terminal::new(TestBackend::new(160, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Inbox);

    // First pending attention in demo data belongs to an issue with a distinct Linear title.
    let first_att_id = match app.inbox_items().first().cloned() {
        Some(crate::app::InboxItem::Attention(id)) => id,
        other => panic!("expected attention item first, got {other:?}"),
    };
    let att_issue = {
        let state = app.state();
        let att = state.attentions.iter().find(|a| a.id == first_att_id).unwrap();
        state.issue_by_id(&att.issue_id).unwrap().clone()
    };

    terminal.draw(|f| render(f, &app)).unwrap();
    let inbox_screen = screen_text_wide_aware(&terminal);
    // Both the left card and right detail pane should show the Linear ticket title (not only the key).
    let title_prefix: String = att_issue.title.chars().take(12).collect();
    assert!(
        inbox_screen.contains(&att_issue.key) && inbox_screen.contains(&title_prefix),
        "Inbox should display Linear ticket title `{}` for {}:\n{inbox_screen}",
        att_issue.title,
        att_issue.key
    );
    assert!(
        inbox_screen.contains(&att_issue.title),
        "Inbox decision detail pane should show full Linear ticket title `{}`:\n{inbox_screen}",
        att_issue.title
    );

    // Opening the Attention modal should also display the Linear ticket title.
    app.open_attention_for_selection();
    assert!(matches!(app.modal, Some(ActiveModal::Attention(_))));
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let modal_screen = screen_text_wide_aware(&terminal);
    assert!(
        modal_screen.contains(&att_issue.key) && modal_screen.contains(&att_issue.title),
        "Attention modal should display Linear ticket title `{}` for {}:\n{modal_screen}",
        att_issue.title,
        att_issue.key
    );
}

#[test]
fn usage_ranking_list_shows_linear_titles_for_all_rows() {
    let mut terminal = Terminal::new(TestBackend::new(150, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Usage);

    let rows = app.usage_rows();
    assert!(rows.len() >= 2, "demo data should have multiple usage rows");
    // Row 1 is NOT selected (usage_idx == 0), so its title only appears if the ranking list renders titles!
    let unselected_row = &rows[1];
    let title_prefix: String = unselected_row.title.chars().take(12).collect();

    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text_wide_aware(&terminal);
    assert!(
        screen.contains(&unselected_row.issue_key) && screen.contains(&title_prefix),
        "Usage ranking should show Linear title `{}` for unselected row {}:\n{screen}",
        unselected_row.title,
        unselected_row.issue_key
    );
}

#[test]
fn timeline_swimlanes_show_linear_titles_even_with_active_summary() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Timeline);

    let sessions = app.timeline_sessions();
    assert!(sessions.len() >= 2);
    // Pick a non-selected lane (index 1) so the inspector panel is NOT showing it.
    let second_issue = app
        .state()
        .issue_by_id(&sessions[1].issue_id)
        .unwrap()
        .clone();
    let title_prefix: String = second_issue.title.chars().take(10).collect();

    // Desktop timeline
    let mut desktop = Terminal::new(TestBackend::new(150, 38)).unwrap();
    desktop.draw(|f| render(f, &app)).unwrap();
    let desktop_screen = screen_text_wide_aware(&desktop);
    assert!(
        desktop_screen.contains(&second_issue.key) && desktop_screen.contains(&title_prefix),
        "Desktop Timeline lane should show Linear title `{}` for {}:\n{desktop_screen}",
        second_issue.title,
        second_issue.key
    );

    // Compact timeline
    let mut compact = Terminal::new(TestBackend::new(56, 36)).unwrap();
    compact.draw(|f| render(f, &app)).unwrap();
    let compact_screen = screen_text_wide_aware(&compact);
    assert!(
        compact_screen.contains(&second_issue.key) && compact_screen.contains(&title_prefix),
        "Compact Timeline lane should show Linear title `{}` for {}:\n{compact_screen}",
        second_issue.title,
        second_issue.key
    );
}

#[test]
fn tree_parent_memo_and_which_key_show_linear_titles() {
    let mut terminal = Terminal::new(TestBackend::new(150, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);

    // Select a sub-issue (CORE-101) and open Parent Memo tab -> should show parent CORE-100's title
    let parent = app
        .state()
        .issue_by_id(&issue_id_by_key(&app, "CORE-100"))
        .unwrap()
        .clone();
    let sub_id = issue_id_by_key(&app, "CORE-101");
    let sub = app.state().issue_by_id(&sub_id).unwrap().clone();
    app.select_issue_in_tree(&sub_id);
    app.detail_tab = DetailTab::ParentMemo;

    terminal.draw(|f| render(f, &app)).unwrap();
    let memo_screen = screen_text_wide_aware(&terminal);
    assert!(
        memo_screen.contains(&parent.key) && memo_screen.contains(&parent.title),
        "Parent Memo tab on sub-issue should display parent title `{}`:\n{memo_screen}",
        parent.title
    );

    // Open Which-Key for Review prefix -> border title should contain sub-issue title
    app.pending_prefix = Some(KeyPrefix::Review);
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let wk_screen = screen_text_wide_aware(&terminal);
    let sub_prefix: String = sub.title.chars().take(12).collect();
    assert!(
        wk_screen.contains(&sub.key) && wk_screen.contains(&sub_prefix),
        "Which-Key popup should include Linear title `{}` for {}:\n{wk_screen}",
        sub.title,
        sub.key
    );
}

#[test]
fn notifications_overlay_and_modal_show_issue_title_without_duplication() {
    let mut terminal = Terminal::new(TestBackend::new(150, 40)).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());

    let att_notif = Notification {
        level: NotificationLevel::Attention,
        issue_key: "ENG-77".into(),
        issue_title: Some("Fix OAuth refresh race".into()),
        message: "needs a decision: Pick retry strategy".into(),
        ttl: 10,
    };
    let status_notif = Notification {
        level: NotificationLevel::Success,
        issue_key: "ENG-88".into(),
        issue_title: Some("Add billing webhook".into()),
        message: "Done: Add billing webhook".into(),
        ttl: 10,
    };
    app.notifications.push(att_notif.clone());
    app.notifications.push(status_notif.clone());
    crate::notification::record_notifications(
        &mut app.notification_history,
        &[att_notif, status_notif],
    );

    terminal.draw(|f| render(f, &app)).unwrap();
    let overlay = screen_text_wide_aware(&terminal);
    assert!(
        overlay.contains("ENG-77") && overlay.contains("Fix OAuth refresh race"),
        "Notification overlay should show Linear issue title:\n{overlay}"
    );
    assert_eq!(
        overlay.matches("Add billing webhook").count(),
        1,
        "Status transition notification should not duplicate the issue title:\n{overlay}"
    );

    app.notifications.clear();
    app.open_notifications_modal();
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let modal = screen_text_wide_aware(&terminal);
    assert!(
        modal.contains("ENG-77") && modal.contains("Fix OAuth refresh race"),
        "Notifications modal should show Linear issue title:\n{modal}"
    );
    assert_eq!(
        modal.matches("Add billing webhook").count(),
        1,
        "Notifications modal should not duplicate the issue title:\n{modal}"
    );
}

#[test]
fn action_toasts_include_linear_issue_title() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(ViewMode::Tree);
    let cli60_id = issue_id_by_key(&app, "CLI-60");
    let cli60 = app.state().issue_by_id(&cli60_id).unwrap().clone();
    app.select_issue_in_tree(&cli60_id);

    app.move_selected_issue_to_todo();
    let toast = app.toast.as_ref().map(|(m, _)| m.as_str()).unwrap_or("");
    let prefix: String = cli60.title.chars().take(12).collect();
    assert!(
        toast.contains("CLI-60") && toast.contains(&prefix),
        "Toast should include Linear ticket title `{}`: {toast}",
        cli60.title
    );
}
