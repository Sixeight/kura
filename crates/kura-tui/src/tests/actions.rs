use super::*;

#[test]
fn f_b_toggles_backlog_issues_in_tree_and_board() {
    let mut app = App::new(KuraEngine::with_demo_data());
    assert!(tree_keys(&app).contains(&"CORE-123".to_string()));
    app.set_view(app::ViewMode::Board);
    assert!(board_keys(&app).contains(&"CORE-123".to_string()));

    handle_key(&mut app, press(KeyCode::Char('f'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('b'), KeyModifiers::NONE));
    assert!(!board_keys(&app).contains(&"CORE-123".to_string()));
    app.set_view(app::ViewMode::Tree);
    let keys = tree_keys(&app);
    assert!(!keys.contains(&"CORE-123".to_string()));
    assert!(keys.contains(&"CORE-122".to_string()));

    handle_key(&mut app, press(KeyCode::Char('f'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('b'), KeyModifiers::NONE));
    assert!(tree_keys(&app).contains(&"CORE-123".to_string()));
}

#[test]
fn hidden_backlog_parent_stays_while_it_has_a_non_backlog_sub_issue() {
    let mut app = App::new(KuraEngine::with_demo_data());
    handle_key(&mut app, press(KeyCode::Char('f'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('b'), KeyModifiers::NONE));

    let keys = tree_keys(&app);
    assert!(keys.contains(&"CLI-60".to_string()));
    assert!(keys.contains(&"CLI-61".to_string()));
    app.set_view(app::ViewMode::Board);
    assert!(board_keys(&app).contains(&"CLI-61".to_string()));
}

#[test]
fn agent_t_moves_selected_backlog_issue_to_todo() {
    let mut app = App::new(KuraEngine::with_demo_data());
    select_tree_key(&mut app, "CLI-60");
    assert!(app.available_actions().move_to_todo);

    handle_key(&mut app, press(KeyCode::Char('a'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('t'), KeyModifiers::NONE));

    assert_eq!(issue_status(&app, "CLI-60"), kura_core::IssueStatus::Ready);
    assert!(!app.available_actions().move_to_todo);
}

#[test]
fn agent_t_ignores_non_backlog_issue() {
    let mut app = App::new(KuraEngine::with_demo_data());
    select_tree_key(&mut app, "CLI-50");
    assert!(!app.available_actions().move_to_todo);

    handle_key(&mut app, press(KeyCode::Char('a'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('t'), KeyModifiers::NONE));

    assert_eq!(issue_status(&app, "CLI-50"), kura_core::IssueStatus::Ready);
}

#[test]
fn parent_message_modal_sends_utf8_message_and_receives_reply() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let parent_id = app.selected_parent_id().unwrap();
    let before = app
        .state()
        .parent_context(&parent_id)
        .unwrap()
        .messages
        .len();

    handle_key(&mut app, press(KeyCode::Char('c'), KeyModifiers::NONE));
    assert!(matches!(
        app.modal,
        Some(app::ActiveModal::ParentMessage(_))
    ));

    for ch in "進捗教えて！".chars() {
        handle_key(&mut app, press(KeyCode::Char(ch), KeyModifiers::NONE));
    }
    // Test cursor movement & backspace/delete with multi-byte UTF-8 characters:
    // "進捗教えて！" -> Backspace -> "進捗教えて"
    // -> Home, Right x2 -> "進捗|教えて" -> insert 'を' -> "進捗を教えて"
    // -> insert 'X', Left, Delete -> "進捗を教えて"
    handle_key(&mut app, press(KeyCode::Backspace, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Home, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Right, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Right, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('を'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('X'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Left, KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Delete, KeyModifiers::NONE));

    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));

    // Modal stays open so operator can watch live reply, input cleared
    match &app.modal {
        Some(app::ActiveModal::ParentMessage(m)) => {
            assert!(m.input.value.is_empty());
            assert_eq!(m.input.cursor, 0);
        }
        _ => panic!("Expected ParentMessage modal to stay open"),
    }

    // Verify bracketed paste / multi-char IME paste inserts cleanly with newlines normalized
    app.handle_paste("日本語\nペースト");
    match &app.modal {
        Some(app::ActiveModal::ParentMessage(m)) => {
            assert_eq!(m.input.value, "日本語 ペースト");
            assert_eq!(m.input.cursor, 8);
        }
        _ => panic!("Expected ParentMessage modal"),
    }

    let ctx = app.state().parent_context(&parent_id).unwrap();
    assert_eq!(ctx.messages.len(), before + 1);
    assert_eq!(ctx.messages.last().unwrap().content, "進捗を教えて");

    for _ in 0..40 {
        app.on_tick();
    }
    let ctx = app.state().parent_context(&parent_id).unwrap();
    assert_eq!(ctx.messages.len(), before + 2);
    assert_eq!(
        ctx.messages.last().unwrap().sender,
        kura_core::ParentMessageSender::Parent
    );

    handle_key(&mut app, press(KeyCode::Esc, KeyModifiers::NONE));
    assert!(app.modal.is_none());
}

#[test]
fn t_key_on_running_worker_in_demo_only_explains_attach() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let idx = app
        .tree_rows()
        .iter()
        .position(|row| match row {
            app::TreeRow::Sub(id) => app
                .state()
                .latest_worker_session_for_issue(id)
                .is_some_and(|s| s.status == SessionStatus::Running),
            _ => false,
        })
        .expect("demo data has a running worker");
    app.tree_idx = idx;

    handle_key(&mut app, press(KeyCode::Char('t'), KeyModifiers::NONE));

    assert!(app.pending_viewer.is_none());
    let (toast, _) = app.toast.clone().unwrap();
    assert!(toast.contains("--resume"), "{toast}");
}

#[test]
fn open_l_opens_selected_issue_in_linear() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.tree_idx = 0;
    let issue_id = app.selected_issue_id().unwrap();
    let url = app
        .state()
        .issue_by_id(&issue_id)
        .unwrap()
        .linear_url
        .clone();
    assert!(!url.is_empty());

    handle_key(&mut app, press(KeyCode::Char('o'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('l'), KeyModifiers::NONE));

    assert!(app.pending_viewer.is_none());
    let (toast, _) = app.toast.clone().unwrap();
    assert!(toast.contains(&url), "{toast}");
}

#[test]
fn daemon_restart_guards_running_workers_and_force_auto_resumes() {
    use std::sync::{Arc, Mutex};
    use std::thread;

    let sock = std::env::temp_dir().join(format!("kr-{}.sock", std::process::id()));
    let _ = std::fs::remove_file(&sock);

    // Start first daemon with demo data (has Running workers CORE-103 and CORE-122)
    let sock1 = sock.clone();
    let h1 = thread::spawn(move || {
        let engine = KuraEngine::with_demo_data();
        kura_core::daemon::run_daemon_with_engine(engine, &sock1).unwrap();
    });

    let client = IpcClient::new(&sock);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline && !client.ping() {
        thread::sleep(Duration::from_millis(20));
    }

    // Snapshot running worker IDs before force-restart
    let initial_status = client.fetch_status().unwrap();
    let running_worker_ids: Vec<SessionId> = initial_status
        .state
        .sessions
        .iter()
        .filter(|s| s.role == SessionRole::SubWorker && s.status == SessionStatus::Running)
        .map(|s| s.id.clone())
        .collect();
    assert!(!running_worker_ids.is_empty());

    // 1) Without --force: refuses to restart and leaves daemon untouched
    let refused = restart_daemon(&client, &sock, false, || Ok(99999));
    let err_msg = refused.err().expect("expected refusal").to_string();
    assert!(err_msg.contains("Refusing to restart"));
    assert!(err_msg.contains("--force"));
    assert!(
        client.ping(),
        "daemon should still be running after refusal"
    );

    // 2) With --force: stops old daemon, spawns new daemon, and auto-resumes interrupted workers
    let h2_slot: Arc<Mutex<Option<thread::JoinHandle<()>>>> = Arc::new(Mutex::new(None));
    let h2_ref = Arc::clone(&h2_slot);
    let sock2 = sock.clone();

    let report = restart_daemon(&client, &sock, true, move || {
        // Simulate new daemon loading previously-running sessions as Paused from SQLite
        let mut engine2 = KuraEngine::with_demo_data();
        engine2.shutdown_all_running();

        let s = sock2.clone();
        let handle = thread::spawn(move || {
            kura_core::daemon::run_daemon_with_engine(engine2, &s).unwrap();
        });
        let c = IpcClient::new(&sock2);
        let dl = Instant::now() + Duration::from_secs(2);
        while Instant::now() < dl && !c.ping() {
            thread::sleep(Duration::from_millis(20));
        }
        *h2_ref.lock().unwrap() = Some(handle);
        Ok(c.fetch_status()?.pid)
    })
    .unwrap();

    h1.join().unwrap();

    assert!(report.stopped_previous);
    assert_eq!(report.resumed_workers.len(), running_worker_ids.len());
    assert!(report.resume_errors.is_empty());

    let after_status = client.fetch_status().unwrap();
    for sid in &running_worker_ids {
        let sess = after_status
            .state
            .sessions
            .iter()
            .find(|s| &s.id == sid)
            .unwrap();
        assert_eq!(sess.status, SessionStatus::Running);
    }

    client.shutdown().unwrap();
    if let Some(h2) = h2_slot.lock().unwrap().take() {
        h2.join().unwrap();
    }
    let _ = std::fs::remove_file(&sock);
}

#[test]
fn review_r_runs_demo_review_agent_on_in_review_issue() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(app::ViewMode::Tree);
    let core101 = app
        .state()
        .issues
        .iter()
        .find(|i| i.key == "CORE-101")
        .unwrap()
        .id
        .clone();
    app.tree_idx = app
        .tree_rows()
        .iter()
        .position(|r| r.issue_id() == &core101)
        .unwrap();
    assert!(app.available_actions().run_review);

    handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));
    assert!(app.state().has_running_review(&core101));
    assert!(!app.available_actions().run_review);

    for _ in 0..40 {
        app.on_tick();
    }
    assert!(!app.state().has_running_review(&core101));
    let review = app
        .state()
        .issue_by_id(&core101)
        .unwrap()
        .agent_review
        .as_ref()
        .expect("demo review completed");
    assert_eq!(review.verdict, kura_core::ReviewVerdict::Approved);
}

#[test]
fn x_dismisses_pending_attention_in_inbox_and_in_attention_modal() {
    let mut app = App::new(KuraEngine::with_demo_data());
    app.set_view(app::ViewMode::Inbox);
    let initial_att_count = app.state().pending_attentions(None).len();
    assert!(initial_att_count >= 2);

    // Pressing `x` directly in Inbox dismisses the selected pending attention
    handle_key(&mut app, press(KeyCode::Char('x'), KeyModifiers::NONE));
    assert_eq!(
        app.state().pending_attentions(None).len(),
        initial_att_count - 1
    );

    // Opening AttentionModal and pressing `x` dismisses it and closes the modal
    handle_key(&mut app, press(KeyCode::Enter, KeyModifiers::NONE));
    assert!(matches!(app.modal, Some(app::ActiveModal::Attention(_))));
    handle_key(&mut app, press(KeyCode::Char('x'), KeyModifiers::NONE));
    assert!(app.modal.is_none());
    assert_eq!(
        app.state().pending_attentions(None).len(),
        initial_att_count - 2
    );
}

#[test]
fn agent_d_decomposes_selected_parent_issue() {
    let mut app = App::new(KuraEngine::with_demo_data());
    let parent_id = app
        .selected_parent_id()
        .expect("demo selects a parent or sub under a parent");
    let subs_before = app.state().sub_issues(&parent_id, None).len();

    handle_key(&mut app, press(KeyCode::Char('a'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('d'), KeyModifiers::NONE));

    let subs_after = app.state().sub_issues(&parent_id, None).len();
    assert_eq!(subs_after, subs_before + 2);
}

#[test]
fn agent_r_refines_selected_backlog_or_ready_parent_without_starting_worker() {
    let mut app = App::new(KuraEngine::with_demo_data());
    // Select a Backlog or Ready parent in the tree.
    let target_idx = app
        .tree_rows()
        .iter()
        .position(|row| {
            app.state().issue_by_id(row.issue_id()).is_some_and(|i| {
                i.is_parent()
                    && matches!(
                        i.status,
                        kura_core::IssueStatus::Backlog | kura_core::IssueStatus::Ready
                    )
            })
        })
        .expect("demo has a Backlog or Ready parent row");
    app.tree_idx = target_idx;
    let parent_id = app.selected_issue_id().unwrap();
    let initial_status = app.state().issue_by_id(&parent_id).unwrap().status;

    assert!(app.available_actions().refine_parent);

    handle_key(&mut app, press(KeyCode::Char('a'), KeyModifiers::NONE));
    handle_key(&mut app, press(KeyCode::Char('r'), KeyModifiers::NONE));

    assert_eq!(
        app.state().issue_by_id(&parent_id).unwrap().status,
        initial_status
    );
    assert!(
        app.state()
            .latest_worker_session_for_issue(&parent_id)
            .is_none()
    );
    assert!(
        app.state()
            .pending_attention_for_issue(&parent_id)
            .is_some()
    );
    assert!(app.toast.is_some());
}

#[test]
fn help_bindings_include_refine_key_in_english_and_japanese() {
    let en = crate::i18n::Text::new(kura_core::Language::En).help_bindings();
    let ja = crate::i18n::Text::new(kura_core::Language::Ja).help_bindings();
    assert!(en.iter().any(|(k, d)| *k == "a r" && d.contains("Refine")));
    assert!(
        ja.iter()
            .any(|(k, d)| *k == "a r" && d.contains("仕様検討"))
    );
}
