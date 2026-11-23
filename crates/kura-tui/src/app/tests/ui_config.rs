use super::*;

#[test]
fn ticking_shows_a_notification_for_a_status_change_and_expires_it() {
    let mut app = App::new(kura_core::KuraEngine::with_demo_data());
    let mut shown = None;
    for _ in 0..200 {
        app.on_tick();
        if let Some(n) = app.notifications.first() {
            shown = Some(n.issue_key.clone());
            break;
        }
    }
    let key = shown.expect("demo engine produces a status change within 200 ticks");
    for _ in 0..crate::notification::NOTIFICATION_TTL {
        app.on_tick();
    }
    assert!(app.notifications.iter().all(|n| n.issue_key != key));
}

#[test]
fn backlog_visibility_follows_ui_config_and_can_still_be_toggled() {
    let make_app = |show_backlog: bool| {
        App::with_backend_and_config(
            KuraBackend::local(kura_core::KuraEngine::with_demo_data()),
            ReviewConfig::default(),
            HashMap::new(),
            kura_core::UiConfig {
                show_backlog,
                ..UiConfig::default()
            },
        )
    };

    let shown = make_app(true);
    assert!(shown.backlog_visible);
    assert!(shown.tree_rows().iter().any(|r| {
        shown.state().issue_by_id(r.issue_id()).unwrap().status == IssueStatus::Backlog
    }));

    let mut hidden = make_app(false);
    assert!(!hidden.backlog_visible);
    // Backlog-only sub-issues are hidden while backlog_visible is false.
    assert!(hidden.tree_rows().iter().all(|r| {
        let issue = hidden.state().issue_by_id(r.issue_id()).unwrap();
        issue.status != IssueStatus::Backlog
            || hidden
                .state()
                .sub_issues(&issue.id, None)
                .iter()
                .any(|s| s.status != IssueStatus::Backlog)
    }));

    // Pressing `b` still toggles Backlog visibility back on at runtime.
    hidden.toggle_backlog_visible();
    assert!(hidden.backlog_visible);
    assert!(hidden.tree_rows().iter().any(|r| {
        let issue = hidden.state().issue_by_id(r.issue_id()).unwrap();
        issue.status == IssueStatus::Backlog && !issue.is_parent()
    }));
}

#[test]
fn ui_language_config_sets_app_language_and_localizes_toasts() {
    let mut app = App::with_backend_and_config(
        KuraBackend::local(kura_core::KuraEngine::with_demo_data()),
        ReviewConfig::default(),
        HashMap::new(),
        kura_core::UiConfig {
            show_backlog: true,
            language: "ja".into(),
        },
    );
    assert_eq!(app.language, Language::Ja);
    assert_eq!(app.active_repo_filter_label(), "全リポジトリ");

    app.toggle_backlog_visible();
    assert_eq!(app.toast.as_ref().unwrap().0, "Backlog: 非表示");

    app.cycle_usage_sort();
    assert_eq!(app.toast.as_ref().unwrap().0, "使用量の並び順: コスト");
}
