use super::*;

#[test]
fn help_modal_shows_every_binding() {
    let backend = TestBackend::new(150, 44);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.show_help = true;
    terminal.draw(|f| render(f, &app)).unwrap();

    let rows = buffer_rows(&terminal);
    assert!(rows.iter().any(|r| r.contains("Views & Navigation")));
    assert!(rows.iter().any(|r| r.contains("Quick Actions")));
    assert!(rows.iter().any(|r| r.contains("r · Review Prefix")));
    assert!(rows.iter().any(|r| r.contains("Click / Wheel")));

    // Scroll to bottom to ensure Settings & System (including Q / Ctrl+C) is reachable.
    app.help_scroll = usize::MAX / 2;
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let bottom_rows = buffer_rows(&terminal);
    assert!(bottom_rows.iter().any(|r| r.contains("Q / Ctrl+C")));
}
#[test]
fn notification_renders_in_bottom_right_of_body() {
    let backend = TestBackend::new(140, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    app.notifications.push(crate::notification::Notification {
        level: NotificationLevel::Success,
        issue_key: "ENG-42".into(),
        issue_title: None,
        message: "Done: 通知のテスト".into(),
        ttl: 10,
    });
    terminal.draw(|f| render(f, &app)).unwrap();

    let rows = buffer_rows(&terminal);
    let (y, row) = rows
        .iter()
        .enumerate()
        .find(|(_, r)| r.contains("ENG-42"))
        .expect("notification is drawn");
    // Below the body: outer margin, footer, gap (3 rows), the inset row, and the box border.
    assert_eq!(y, 40 - 3 - 1 - 2, "{row}");
    let col = row[..row.find("ENG-42").unwrap()].chars().count();
    assert!(col > 70, "{row}");
}

#[test]
fn notification_with_long_wide_text_fits_small_terminal() {
    let backend = TestBackend::new(30, 12);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());
    for i in 0..3 {
        app.notifications.push(crate::notification::Notification {
            level: NotificationLevel::Error,
            issue_key: format!("ENG-{i}"),
            issue_title: None,
            message: "とても長い日本語のタイトルが入ると幅を超える".repeat(4),
            ttl: 10,
        });
    }
    terminal.draw(|f| render(f, &app)).unwrap();
}

#[test]
fn renders_all_views_and_modals_without_panic() {
    let backend = TestBackend::new(140, 40);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());

    for view in [
        ViewMode::Tree,
        ViewMode::Inbox,
        ViewMode::Board,
        ViewMode::Usage,
        ViewMode::Settings,
    ] {
        app.set_view(view);
        terminal.draw(|f| render(f, &app)).unwrap();
    }

    // Settings view while editing a text field should also render cleanly.
    app.set_view(ViewMode::Settings);
    app.move_down();
    app.settings.activate_selected();
    assert!(app.settings.is_editing());
    terminal.draw(|f| render(f, &app)).unwrap();
    app.settings.cancel_edit();

    app.set_view(ViewMode::Tree);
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

    // Select CORE-101 (Sub Issue InReview with existing PR) and test Diff tab & review modals
    let core101 = issue_id_by_key(&app, "CORE-101");
    app.select_issue_in_tree(&core101);
    app.detail_tab = DetailTab::Diff;
    app.ensure_diff_loaded();
    terminal.draw(|f| render(f, &app)).unwrap();

    // CORE-101 already has a PR -> P refuses cleanly instead of opening CreatePr modal
    app.open_create_pr_modal();
    assert!(app.review_modal.is_none());

    app.open_approve_modal();
    assert!(matches!(
        app.review_modal,
        Some(crate::app::ReviewModal::Approve {
            warn_no_pr_on_github: false,
            selected_option: 0,
            ..
        })
    ));
    terminal.draw(|f| render(f, &app)).unwrap();

    // Select CORE-102 (no PR yet) -> CreatePr opens, and Approve warns & defaults safely to Cancel (index 2)
    let core102 = issue_id_by_key(&app, "CORE-102");
    app.select_issue_in_tree(&core102);
    app.open_create_pr_modal();
    assert!(matches!(
        app.review_modal,
        Some(crate::app::ReviewModal::CreatePr { .. })
    ));
    terminal.draw(|f| render(f, &app)).unwrap();

    app.open_approve_modal();
    assert!(matches!(
        app.review_modal,
        Some(crate::app::ReviewModal::Approve {
            warn_no_pr_on_github: true,
            selected_option: 2,
            ..
        })
    ));
    terminal.draw(|f| render(f, &app)).unwrap();
    app.select_issue_in_tree(&core101);

    app.open_request_changes_modal();
    assert!(app.review_modal.is_some());
    terminal.draw(|f| render(f, &app)).unwrap();
    app.review_modal = None;

    app.open_resolve_conflicts_modal();
    assert!(matches!(
        app.review_modal,
        Some(crate::app::ReviewModal::ResolveConflicts {
            selected_option: 0,
            ..
        })
    ));
    terminal.draw(|f| render(f, &app)).unwrap();
    // Confirming option 0 dispatches ResolveConflicts and resumes the demo worker
    app.handle_review_modal_key(crossterm::event::KeyEvent::new(
        crossterm::event::KeyCode::Enter,
        crossterm::event::KeyModifiers::NONE,
    ));
    assert!(app.review_modal.is_none());
    assert_eq!(
        app.state()
            .issue_by_id(&issue_id_by_key(&app, "CORE-101"))
            .unwrap()
            .status,
        kura_core::IssueStatus::InProgress
    );

    app.set_view(ViewMode::Inbox);
    app.open_attention_for_selection();
    assert!(app.modal.is_some());
    terminal.draw(|f| render(f, &app)).unwrap();

    app.modal = None;
    app.set_view(ViewMode::Tree);
    app.open_parent_message_modal();
    assert!(matches!(app.modal, Some(ActiveModal::ParentMessage(_))));
    terminal.draw(|f| render(f, &app)).unwrap();

    app.modal = None;
    app.show_help = true;
    terminal.draw(|f| render(f, &app)).unwrap();
}

#[test]
fn text_input_modals_position_hardware_cursor_accurately_for_ime() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::backend::Backend;

    let backend = TestBackend::new(120, 36);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(KuraEngine::with_demo_data());

    // 1) ParentMessageModal: empty input -> hardware cursor at prompt end
    app.set_view(ViewMode::Tree);
    app.open_parent_message_modal();
    terminal.draw(|f| render(f, &app)).unwrap();
    let empty_pos = terminal.backend_mut().get_cursor_position().unwrap();

    // Insert 2 Japanese wide chars ("進捗", display width = 4) + 1 ASCII char ('a', width = 1)
    for ch in ['進', '捗', 'a'] {
        app.handle_modal_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    terminal.draw(|f| render(f, &app)).unwrap();
    let typed_pos = terminal.backend_mut().get_cursor_position().unwrap();
    assert_eq!(typed_pos.y, empty_pos.y);
    assert_eq!(typed_pos.x, empty_pos.x + 5);

    // Move left across 'a' (-1) and '捗' (-2)
    app.handle_modal_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    app.handle_modal_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE));
    terminal.draw(|f| render(f, &app)).unwrap();
    let moved_pos = terminal.backend_mut().get_cursor_position().unwrap();
    assert_eq!(moved_pos.y, empty_pos.y);
    assert_eq!(moved_pos.x, empty_pos.x + 2);

    // Long CJK text exceeding input width still keeps cursor strictly inside terminal width
    app.handle_paste(&"日本語テスト入力".repeat(12));
    terminal.draw(|f| render(f, &app)).unwrap();
    let long_pos = terminal.backend_mut().get_cursor_position().unwrap();
    assert_eq!(long_pos.y, empty_pos.y);
    assert!(long_pos.x < 120);

    // 2) AttentionModal in custom_mode also sets hardware cursor accurately
    app.modal = None;
    app.set_view(ViewMode::Inbox);
    app.open_attention_for_selection();
    app.handle_modal_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE));
    terminal.draw(|f| render(f, &app)).unwrap();
    let att_empty = terminal.backend_mut().get_cursor_position().unwrap();

    app.handle_paste("承認します");
    terminal.draw(|f| render(f, &app)).unwrap();
    let att_typed = terminal.backend_mut().get_cursor_position().unwrap();
    assert_eq!(att_typed.y, att_empty.y);
    assert_eq!(att_typed.x, att_empty.x + 10);
}

#[test]
fn parent_message_modal_scrolls_accurately_with_wrapped_cjk_and_long_tokens() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use kura_core::Command;

    let mut engine = KuraEngine::with_demo_data();
    let parent_id = engine.state().parent_issues(None)[0].id.clone();

    // Send messages with CJK text mixed with long non-breaking paths/identifiers so
    // word wrapping produces significantly more visual lines than naive width / cols.
    let messages = [
        "FIRST_MSG_TOP_MARKER main の作業ツリーに `crates/kura-tui/src/app.rs` の `attach_selected_worker` (927行目) と `plan_attach` (1772行目) があります。確認をお願いします。",
        "2番目のメッセージ: `kura/six-27` の4コミットと main の差分は空です。`worktree_path_and_very_long_identifier_name_without_spaces` も null なので片付け済みです。",
        "3番目のメッセージ:\n1. 別のチェックアウトや古いビルドを見ている可能性 `cargo build --workspace --all-targets`\n2. 手元の main が古い可能性 `git log --oneline`\n3. LAST_MSG_BOTTOM_MARKER_END",
    ];
    for msg in messages {
        engine
            .dispatch(Command::SendParentMessage {
                issue_id: parent_id.clone(),
                message: msg.to_string(),
            })
            .unwrap();
    }
    // Clear any trailing demo reply? No, let's check the very last line of the last message!
    let last_msg_tail = engine
        .state()
        .parent_context(&parent_id)
        .unwrap()
        .messages
        .last()
        .unwrap()
        .content
        .lines()
        .last()
        .unwrap()
        .trim()
        .to_string();
    let last_tail_marker: String = last_msg_tail
        .chars()
        .rev()
        .take(12)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();

    let backend = TestBackend::new(96, 26);
    let mut terminal = Terminal::new(backend).unwrap();
    let mut app = App::new(engine);
    app.set_view(ViewMode::Tree);
    app.open_parent_message_modal();

    // 1) Initial render is pinned to bottom: the very bottom of the last message must be visible.
    terminal.draw(|f| render(f, &app)).unwrap();
    let bottom_screen = screen_text(&terminal);
    assert!(
        bottom_screen.contains("LAST_MSG_BOTTOM_MARKER_END")
            || bottom_screen.contains(&last_tail_marker),
        "bottom of message log should not be clipped:\n{bottom_screen}"
    );
    assert!(
        bottom_screen.contains(&last_tail_marker),
        "tail of the latest message (`{last_tail_marker}`) must be visible at bottom:\n{bottom_screen}"
    );
    assert!(
        bottom_screen.contains('█'),
        "scrollbar thumb should render when message history overflows"
    );

    // 2) Scroll up to the very top (the seeded first message of CORE-100).
    for _ in 0..40 {
        app.handle_modal_key(KeyEvent::new(KeyCode::PageUp, KeyModifiers::NONE));
    }
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let top_screen = screen_text(&terminal);
    assert!(
        top_screen.contains("CORE-104"),
        "scrolling up should reach the top of the message log:\n{top_screen}"
    );

    // 3) Pressing Up many extra times at top must be clamped (no deadzone on next Down).
    let offset_at_top = match app.modal.as_ref().unwrap() {
        ActiveModal::ParentMessage(m) => m.scroll_offset(),
        _ => unreachable!(),
    };
    assert!(offset_at_top > 0);
    for _ in 0..50 {
        app.handle_modal_key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
    }
    let offset_after_extra_up = match app.modal.as_ref().unwrap() {
        ActiveModal::ParentMessage(m) => m.scroll_offset(),
        _ => unreachable!(),
    };
    assert_eq!(offset_after_extra_up, offset_at_top);

    app.handle_modal_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    let offset_after_one_down = match app.modal.as_ref().unwrap() {
        ActiveModal::ParentMessage(m) => m.scroll_offset(),
        _ => unreachable!(),
    };
    assert_eq!(offset_after_one_down, offset_at_top - 1);

    // 4) PageDown back to the bottom restores the tail marker.
    for _ in 0..40 {
        app.handle_modal_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
    }
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let back_to_bottom = screen_text(&terminal);
    assert!(
        back_to_bottom.contains(&last_tail_marker),
        "scrolling back down should show the bottom of the message log:\n{back_to_bottom}"
    );
}

#[test]
fn japanese_ui_renders_all_views_and_modals_and_keeps_hitboxes() {
    let logical_screen = |terminal: &Terminal<TestBackend>| -> String {
        let buf = terminal.backend().buffer();
        (0..buf.area.height)
            .map(|y| {
                let mut row = String::new();
                let mut x = 0;
                while x < buf.area.width {
                    let sym = buf[(x, y)].symbol();
                    row.push_str(sym);
                    x += Span::raw(sym).width().max(1) as u16;
                }
                row
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let mut app = App::with_backend_and_config(
        crate::backend::KuraBackend::local(KuraEngine::with_demo_data()),
        kura_core::ReviewConfig::default(),
        std::collections::HashMap::new(),
        kura_core::UiConfig {
            show_backlog: true,
            language: "ja".into(),
        },
    );
    let backend = TestBackend::new(140, 40);
    let mut terminal = Terminal::new(backend).unwrap();

    // Tree view & detail tabs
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
    app.detail_tab = DetailTab::Overview;
    terminal.draw(|f| render(f, &app)).unwrap();
    let tree_screen = logical_screen(&terminal);
    assert!(tree_screen.contains("ツリー"), "{tree_screen}");
    assert!(tree_screen.contains("タスク"), "{tree_screen}");
    assert!(tree_screen.contains("概要"), "{tree_screen}");
    assert!(tree_screen.contains("親メモ"), "{tree_screen}");
    assert!(!tree_screen.contains("全リポジトリ"), "{tree_screen}");

    // Verify CJK mouse hitbox for "2 受信箱" switches view to Inbox
    let header_y = 1u16;
    let inbox_hit = app
        .hit_map
        .rect_for(MouseTarget::View(ViewMode::Inbox))
        .expect("Inbox view tab hitbox recorded");
    assert_eq!(inbox_hit.y, header_y);
    // "2 受信箱" = '2'(1) + ' '(1) + 3 CJK chars(6) = 8 display cells (not 11 UTF-8 bytes)
    assert_eq!(inbox_hit.width, 8);

    // Inbox view (focused 2-pane layout without noisy Sessions/Activity sub-panes)
    app.set_view(ViewMode::Inbox);
    terminal.draw(|f| render(f, &app)).unwrap();
    let inbox_screen = logical_screen(&terminal);
    assert!(inbox_screen.contains("確認待ち受信箱"), "{inbox_screen}");
    assert!(inbox_screen.contains("判断の詳細"), "{inbox_screen}");

    // Board view
    app.set_view(ViewMode::Board);
    terminal.draw(|f| render(f, &app)).unwrap();
    let board_screen = logical_screen(&terminal);
    assert!(board_screen.contains("要確認"), "{board_screen}");
    assert!(board_screen.contains("実行中"), "{board_screen}");

    // Usage view
    app.set_view(ViewMode::Usage);
    terminal.draw(|f| render(f, &app)).unwrap();
    let usage_screen = logical_screen(&terminal);
    assert!(usage_screen.contains("総消費量"), "{usage_screen}");
    assert!(usage_screen.contains("イシュー別使用量"), "{usage_screen}");

    // Help modal
    app.show_help = true;
    terminal.draw(|f| render(f, &app)).unwrap();
    let help_screen = logical_screen(&terminal);
    assert!(help_screen.contains("ヘルプ"), "{help_screen}");
    assert!(help_screen.contains("キー操作一覧"), "{help_screen}");
}

#[test]
fn notifications_modal_lists_history_newest_first_and_closes_on_esc() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    let mut app = App::new(KuraEngine::with_demo_data());
    app.record_notification_history_for_test(&[
        ("SIX-1", "first finished"),
        ("SIX-2", "second needs decision"),
    ]);
    app.open_notifications_modal();
    assert!(matches!(app.modal, Some(ActiveModal::Notifications(_))));

    let backend = TestBackend::new(120, 32);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let screen = screen_text(&terminal);
    let newest = screen.find("second needs decision").expect(&screen);
    let oldest = screen.find("first finished").expect(&screen);
    assert!(newest < oldest, "newest first:\n{screen}");

    app.handle_modal_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.modal.is_none());
}

#[test]
fn notifications_modal_shows_placeholder_when_history_is_empty() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.open_notifications_modal();
    let backend = TestBackend::new(120, 32);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    assert!(screen_text(&terminal).contains("No notifications yet"));
}

#[test]
fn worker_config_modal_switches_harness_model_effort_and_updates_header() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    let mut app = App::new(KuraEngine::with_demo_data());
    app.open_worker_config_modal();
    assert!(matches!(app.modal, Some(ActiveModal::WorkerConfig(_))));

    // Render modal before applying
    let backend = TestBackend::new(120, 32);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let modal_text = buffer_rows(&terminal).join("\n");
    assert!(modal_text.contains("Worker Settings (Runtime Override)"));
    assert!(modal_text.contains("[claude-code]"));

    // Cycle harness twice: claude-code -> antigravity -> codex
    app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    // Move to Model field, clear and type custom model
    app.handle_modal_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert!(app.is_text_input_active());
    app.handle_modal_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
    for ch in "gpt-6.2-custom".chars() {
        app.handle_modal_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    // Move to Effort field and select "high" (default -> low -> medium -> high)
    app.handle_modal_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
    assert!(!app.is_text_input_active());
    app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    app.handle_modal_key(KeyEvent::new(KeyCode::Right, KeyModifiers::NONE));
    // Apply with Enter
    app.handle_modal_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(app.modal.is_none());

    let ws = &app.state().worker_settings;
    assert!(ws.overridden);
    assert_eq!(ws.harness, kura_core::AgentBackend::Codex);
    assert_eq!(ws.model, "gpt-6.2-custom");
    assert_eq!(ws.effort.as_deref(), Some("high"));

    // Header shows the active runtime worker override
    terminal.clear().unwrap();
    terminal.draw(|f| render(f, &app)).unwrap();
    let header = &buffer_rows(&terminal)[1];
    assert!(
        header.contains("worker codex/gpt-6.2-custom (high)"),
        "expected worker override in header, got: {header}"
    );

    // Re-open modal and Ctrl+R resets back to config defaults
    app.open_worker_config_modal();
    app.handle_modal_key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
    assert!(app.modal.is_none());
    assert!(!app.state().worker_settings.overridden);
    assert_eq!(
        app.state().worker_settings.harness,
        kura_core::AgentBackend::ClaudeCode
    );
}
