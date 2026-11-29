use super::push_hit;
use crate::app::{App, FooterButton, ViewMode};
use crate::mouse::MouseTarget;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

pub(super) fn render_footer(frame: &mut Frame, app: &App, area: Rect) {
    if app.search_editing {
        render_search_input(frame, app, area);
        return;
    }

    if let Some((msg, _)) = &app.toast {
        if app.is_compact() {
            let t = app.t();
            let actions_lbl = format!("[{}]", t.action_actions());
            let actions_w = Span::raw(&actions_lbl).width() as u16;
            let cols = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Fill(1), Constraint::Length(actions_w + 1)])
                .split(area);
            let toast = Paragraph::new(Line::from(vec![
                Span::styled("● ", Style::default().fg(Color::Cyan)),
                Span::styled(msg.as_str(), Style::default().add_modifier(Modifier::BOLD)),
            ]));
            frame.render_widget(toast, cols[0]);
            let btn_rect = Rect::new(
                cols[1].x.saturating_add(1),
                cols[1].y,
                actions_w,
                1,
            );
            push_hit(app, cols[1], btn_rect, MouseTarget::FooterAction(FooterButton::Actions));
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::raw(" "),
                    Span::styled(
                        actions_lbl,
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD),
                    ),
                ])),
                cols[1],
            );
            return;
        }
        let toast = Paragraph::new(Line::from(vec![
            Span::styled("● ", Style::default().fg(Color::Cyan)),
            Span::styled(msg.as_str(), Style::default().add_modifier(Modifier::BOLD)),
        ]));
        frame.render_widget(toast, area);
        return;
    }

    if app.is_compact() {
        render_compact_footer(frame, app, area);
        return;
    }

    let t = app.t();
    let actions = app.available_actions();
    let mut pairs: Vec<(&str, &str, Option<Color>)> = Vec::new();
    let search_label = format!("/{}", app.search.value);
    if app.is_searching() {
        pairs.push((search_label.as_str(), "", Some(Color::Cyan)));
        pairs.push(("esc", t.action_clear(), None));
    } else if matches!(app.view, ViewMode::Tree | ViewMode::Board) {
        pairs.push(("/", t.action_search(), None));
    }

    let open_highlight = match app.state().heartbeat.state {
        kura_core::HeartbeatState::Running => Some(Color::Magenta),
        kura_core::HeartbeatState::Error => Some(Color::Red),
        _ if app.state().worker_settings.overridden => Some(Color::Yellow),
        _ => None,
    };

    let has_review_actions = actions.approve
        || actions.create_pr
        || actions.run_review
        || actions.request_changes
        || actions.resolve_conflicts
        || actions.toggle_mute_review;
    let review_highlight = if actions.resolve_conflicts {
        Some(Color::Yellow)
    } else if actions.approve {
        Some(Color::Green)
    } else if actions.run_review {
        Some(Color::Magenta)
    } else {
        None
    };

    match app.view {
        ViewMode::Tree => {
            pairs.push(("1-6", t.action_view(), None));
            if !app.tree_rows().is_empty() {
                pairs.push(("j/k", t.action_move(), None));
                pairs.push(("h/l", t.action_tab(), None));
            }
            if actions.resolve_attention {
                pairs.push(("⏎", t.action_resolve(), Some(Color::Yellow)));
                pairs.push(("x", t.action_dismiss(), None));
            } else if actions.open_review_menu {
                pairs.push(("⏎", t.action_review_menu(), Some(Color::Cyan)));
                if actions.toggle_mute_review {
                    pairs.push((
                        "x",
                        if actions.review_muted {
                            t.action_unmute()
                        } else {
                            t.action_mute()
                        },
                        None,
                    ));
                }
            } else if actions.toggle_mute_review {
                pairs.push((
                    "x",
                    if actions.review_muted {
                        t.action_unmute()
                    } else {
                        t.action_mute()
                    },
                    None,
                ));
            }
            if actions.start_parent {
                pairs.push(("s", t.action_start(), Some(Color::Green)));
            }
            if actions.resolve_conflicts {
                pairs.push(("r m", t.action_conflicts(), Some(Color::Yellow)));
            }
            if actions.view_diff {
                pairs.push(("d", t.action_diff(), None));
            }
            if actions.scroll_diff {
                pairs.push(("J/K", t.action_scroll(), None));
            }
            if actions.open_viewer {
                pairs.push((
                    "v",
                    if actions.has_pr {
                        t.action_open_pr()
                    } else {
                        t.action_viewer()
                    },
                    None,
                ));
            }
            if has_review_actions {
                pairs.push(("r", t.action_review(), review_highlight));
            }
            if let Some(pause_label) = actions.toggle_pause_label {
                pairs.push(("p", pause_label, None));
            }
            if actions.attach_worker {
                pairs.push(("t", t.action_attach(), None));
            }
            if actions.message_parent {
                pairs.push(("c", t.action_msg(), None));
            }
            if actions.fold_parent {
                pairs.push(("z", t.action_fold(), None));
            }
            pairs.push((
                "a",
                t.action_agent(),
                (actions.move_to_todo || actions.refine_parent).then_some(Color::Cyan),
            ));
            pairs.push(("o", t.action_open(), open_highlight));
            pairs.push(("f", t.action_filter(), None));
            pairs.push(("Space", t.action_actions(), None));
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
        ViewMode::Inbox => {
            pairs.push(("1-6", t.action_view(), None));
            if !app.inbox_items().is_empty() {
                pairs.push(("j/k", t.action_select(), None));
            }
            if actions.resolve_attention {
                pairs.push(("⏎", t.action_resolve(), Some(Color::Yellow)));
                pairs.push(("x", t.action_dismiss(), None));
            } else if actions.open_review_menu {
                pairs.push(("⏎", t.action_review_menu(), Some(Color::Cyan)));
                if actions.toggle_mute_review {
                    pairs.push((
                        "x",
                        if actions.review_muted {
                            t.action_unmute()
                        } else {
                            t.action_mute()
                        },
                        None,
                    ));
                }
            } else if actions.toggle_mute_review {
                pairs.push((
                    "x",
                    if actions.review_muted {
                        t.action_unmute()
                    } else {
                        t.action_mute()
                    },
                    None,
                ));
            }
            if actions.view_diff {
                pairs.push(("d", t.action_diff(), None));
            }
            if actions.open_viewer {
                pairs.push((
                    "v",
                    if actions.has_pr {
                        t.action_open_pr()
                    } else {
                        t.action_viewer()
                    },
                    None,
                ));
            }
            if actions.resolve_conflicts {
                pairs.push(("r m", t.action_conflicts(), Some(Color::Yellow)));
            }
            if has_review_actions {
                pairs.push(("r", t.action_review(), review_highlight));
            }
            if actions.message_parent {
                pairs.push(("c", t.action_msg(), None));
            }
            pairs.push(("f", t.action_filter(), None));
            pairs.push(("R", t.action_sync(), None));
            pairs.push(("Space", t.action_actions(), None));
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
        ViewMode::Board => {
            pairs.push(("1-6", t.action_view(), None));
            pairs.push(("h/l", t.action_column(), None));
            if app.selected_issue_id().is_some() {
                pairs.push(("j/k", t.action_card(), None));
            }
            if actions.resolve_attention {
                pairs.push(("⏎", t.action_resolve(), Some(Color::Yellow)));
                pairs.push(("x", t.action_dismiss(), None));
            } else if actions.open_review_menu {
                pairs.push(("⏎", t.action_review_menu(), Some(Color::Cyan)));
                if actions.toggle_mute_review {
                    pairs.push((
                        "x",
                        if actions.review_muted {
                            t.action_unmute()
                        } else {
                            t.action_mute()
                        },
                        None,
                    ));
                }
            } else if actions.toggle_mute_review {
                pairs.push((
                    "x",
                    if actions.review_muted {
                        t.action_unmute()
                    } else {
                        t.action_mute()
                    },
                    None,
                ));
            }
            if actions.start_parent {
                pairs.push(("s", t.action_start(), Some(Color::Green)));
            }
            if actions.resolve_conflicts {
                pairs.push(("r m", t.action_conflicts(), Some(Color::Yellow)));
            }
            if actions.open_viewer {
                pairs.push((
                    "v",
                    if actions.has_pr {
                        t.action_open_pr()
                    } else {
                        t.action_viewer()
                    },
                    None,
                ));
            }
            if has_review_actions {
                pairs.push(("r", t.action_review(), review_highlight));
            }
            if let Some(pause_label) = actions.toggle_pause_label {
                pairs.push(("p", pause_label, None));
            }
            if actions.attach_worker {
                pairs.push(("t", t.action_attach(), None));
            }
            if actions.message_parent {
                pairs.push(("c", t.action_msg(), None));
            }
            pairs.push((
                "a",
                t.action_agent(),
                (actions.move_to_todo || actions.refine_parent).then_some(Color::Cyan),
            ));
            pairs.push(("o", t.action_open(), open_highlight));
            pairs.push(("f", t.action_filter(), None));
            pairs.push(("Space", t.action_actions(), None));
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
        ViewMode::Usage => {
            pairs.push(("1-6", t.action_view(), None));
            pairs.push(("j/k", t.action_select(), None));
            pairs.push(("s", t.action_sort(), None));
            pairs.push(("f", t.action_filter(), None));
            pairs.push(("o", t.action_open(), open_highlight));
            pairs.push(("Space", t.action_actions(), None));
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
        ViewMode::Settings => {
            pairs.push(("1-6", t.action_view(), None));
            pairs.push(("h/l", "pane", None));
            pairs.push(("j/k", t.action_select(), None));
            pairs.push(("⏎/Space", "edit", Some(Color::Cyan)));
            match app.settings.current_section() {
                crate::settings::SettingsSection::Repositories => {
                    pairs.push(("n", "add repo", Some(Color::Green)));
                    if !app.settings.draft.repos.is_empty() {
                        pairs.push(("D", "del repo", Some(Color::Red)));
                    }
                }
                crate::settings::SettingsSection::Linear => {
                    pairs.push(("n", "add workspace", Some(Color::Green)));
                    if app.settings.selected_linear_workspace_index().is_some() {
                        pairs.push(("D", "del workspace", Some(Color::Red)));
                    }
                }
                _ => {}
            }
            if app.settings.is_dirty() {
                pairs.push(("S", "save", Some(Color::Yellow)));
                pairs.push(("u", "discard", None));
            } else {
                pairs.push(("S", "save", None));
            }
            if app.settings.config_path.is_some() {
                pairs.push(("e", "$EDITOR", None));
            }
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
        ViewMode::Timeline => {
            pairs.push(("1-6", t.action_view(), None));
            pairs.push(("j/k", t.action_select(), None));
            pairs.push(("h/l", t.timeline_sort_hint(), None));
            pairs.push(("⏎", t.timeline_open_hint(), Some(Color::Cyan)));
            if let Some(pause_label) = actions.toggle_pause_label {
                pairs.push(("p", pause_label, None));
            }
            if actions.attach_worker {
                pairs.push(("t", t.action_attach(), None));
            }
            pairs.push(("f", t.action_filter(), None));
            pairs.push(("o", t.action_open(), open_highlight));
            pairs.push(("Space", t.action_actions(), None));
            pairs.push(("?", t.action_help(), None));
            pairs.push(("Q", t.action_quit(), None));
        }
    }

    let mut spans = Vec::new();
    for (idx, (k, label, highlight)) in pairs.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::raw("  "));
        }
        let key_style = match highlight {
            Some(c) => Style::default().fg(*c).add_modifier(Modifier::BOLD),
            None => Style::default().add_modifier(Modifier::BOLD),
        };
        let label_style = match highlight {
            Some(c) => Style::default().fg(*c),
            None => Style::default().fg(Color::DarkGray),
        };
        spans.push(Span::styled(*k, key_style));
        if !label.is_empty() {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(*label, label_style));
        }
    }

    let mode_tag = if app.backend.is_demo() {
        t.mode_demo().to_string()
    } else if let Some(pid) = app.backend.daemon_pid() {
        t.mode_daemon(pid)
    } else {
        t.mode_live().to_string()
    };

    let right_status = if let Some(prefix) = app.pending_prefix {
        Span::styled(
            format!("{}-  |  {mode_tag}", prefix.key_char()),
            Style::default().fg(Color::Cyan),
        )
    } else {
        Span::styled(mode_tag, Style::default().fg(Color::DarkGray))
    };

    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Fill(1),
            Constraint::Length(right_status.width() as u16),
        ])
        .split(area);

    frame.render_widget(Paragraph::new(Line::from(spans)), cols[0]);
    frame.render_widget(
        Paragraph::new(right_status).alignment(Alignment::Right),
        cols[1],
    );
}

/// Touch-friendly bottom action bar for compact (mobile) screens.
fn render_compact_footer(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let actions = app.available_actions();

    let mut buttons: Vec<(String, FooterButton, Style)> = Vec::new();
    let accent_style = |c: Color| Style::default().fg(c).add_modifier(Modifier::BOLD);
    let plain_style = Style::default().fg(Color::Cyan);
    let muted_style = Style::default().fg(Color::Gray);

    if app.in_compact_subpane() {
        buttons.push((
            format!("[{}]", t.compact_back()),
            FooterButton::Back,
            accent_style(Color::Cyan),
        ));
    } else if matches!(app.view, ViewMode::Tree | ViewMode::Usage)
        && app.selected_issue_id().is_some()
    {
        buttons.push((
            format!("[{}]", t.compact_detail()),
            FooterButton::Detail,
            plain_style,
        ));
    }

    // Contextual primary action button
    match app.view {
        ViewMode::Settings => {
            buttons.push((
                "[Edit]".into(),
                FooterButton::Primary,
                accent_style(Color::Cyan),
            ));
            let save_style = if app.settings.is_dirty() {
                accent_style(Color::Yellow)
            } else {
                muted_style
            };
            buttons.push(("[Save]".into(), FooterButton::Actions, save_style));
        }
        _ => {
            if actions.resolve_attention {
                buttons.push((
                    format!("[{}]", t.action_resolve()),
                    FooterButton::Primary,
                    accent_style(Color::Yellow),
                ));
            } else if actions.open_review_menu {
                buttons.push((
                    format!("[{}]", t.action_review()),
                    FooterButton::Primary,
                    accent_style(Color::Green),
                ));
            } else if actions.start_parent {
                buttons.push((
                    format!("[{}]", t.action_start()),
                    FooterButton::Primary,
                    accent_style(Color::Green),
                ));
            }
            buttons.push((
                format!("[{}]", t.action_actions()),
                FooterButton::Actions,
                accent_style(Color::Cyan),
            ));
        }
    }

    if app.is_searching() {
        buttons.push((
            format!("[×/{}]", app.search.value),
            FooterButton::ClearSearch,
            accent_style(Color::Yellow),
        ));
    } else if matches!(app.view, ViewMode::Tree | ViewMode::Board) {
        buttons.push(("[/]".into(), FooterButton::Search, muted_style));
    } else if app.view != ViewMode::Settings {
        buttons.push((
            format!("[{}]", t.action_sync()),
            FooterButton::Sync,
            muted_style,
        ));
    }

    buttons.push(("[?]".into(), FooterButton::Help, muted_style));

    let mut spans: Vec<Span> = Vec::new();
    let mut x = area.x;
    for (idx, (label, btn, style)) in buttons.into_iter().enumerate() {
        let w = Span::raw(&label).width() as u16;
        let sep_w: u16 = if idx > 0 { 1 } else { 0 };
        if x.saturating_add(sep_w).saturating_add(w) > area.right() {
            break;
        }
        if idx > 0 {
            spans.push(Span::raw(" "));
            x = x.saturating_add(1);
        }
        push_hit(app, area, Rect::new(x, area.y, w, 1), MouseTarget::FooterAction(btn));
        spans.push(Span::styled(label, style));
        x = x.saturating_add(w);
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

/// Footer line for the `/` search input, with the hardware cursor at the insertion point so
/// IME preedit text anchors correctly.
pub(super) fn render_search_input(frame: &mut Frame, app: &App, area: Rect) {
    let (before, after) = app.search.split_at_cursor();
    let hint = app.t().search_input_hint();
    let line = Line::from(vec![
        Span::styled(
            "/",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(before),
        Span::raw(after),
        Span::styled(hint, Style::default().fg(Color::DarkGray)),
    ]);
    let hint_x = area.x.saturating_add(
        (Span::raw("/").width() + Span::raw(before).width() + Span::raw(after).width()) as u16,
    );
    let hint_w = Span::raw(hint).width() as u16;
    push_hit(
        app,
        area,
        Rect::new(hint_x, area.y, hint_w, 1),
        MouseTarget::FooterAction(FooterButton::ClearSearch),
    );
    frame.render_widget(Paragraph::new(line), area);

    let offset = Span::raw("/").width() + Span::raw(before).width();
    let cursor_x = area
        .x
        .saturating_add(offset as u16)
        .min(area.x.saturating_add(area.width.saturating_sub(1)));
    frame.set_cursor_position(ratatui::layout::Position::new(cursor_x, area.y));
}
