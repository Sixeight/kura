use crate::app::{App, DetailTab, TreeRow};
use crate::hyperlink::format_pr_label;
use crate::i18n::Text;
use crate::mouse::MouseTarget;
use crate::ui::markdown::{render_inline, render_markdown, render_markdown_indented};
use crate::ui::{
    format_tokens, format_usd, parent_state_color, progress_bar, push_hit, session_status_color,
    spinner_char, status_color, sticky_scroll,
};
use kura_core::{
    Issue, IssueStatus, LinearFields, LogLevel, ParentMessageSender, ParentState, SessionRole,
    SessionStatus,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, List, ListItem, ListState, Padding, Paragraph, Wrap,
};

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(46), Constraint::Fill(54)])
        .split(area);

    render_tree(frame, app, panes[0]);
    render_detail(frame, app, panes[1]);
}

fn render_tree(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let state = app.state();
    let rows = app.tree_rows();

    let mut items: Vec<ListItem> = Vec::new();
    // Logical row index of each visual item (`None` for the spacer between parents).
    let mut item_rows: Vec<Option<usize>> = Vec::new();
    let mut visual_selected: Option<usize> = None;

    for (logical_idx, row) in rows.iter().enumerate() {
        let is_selected = logical_idx == app.tree_idx;

        match row {
            TreeRow::Parent(id) => {
                // Breathing room between parent issue clusters.
                if logical_idx > 0 {
                    items.push(ListItem::new(Line::from("")));
                    item_rows.push(None);
                }
                item_rows.push(Some(logical_idx));
                if is_selected {
                    visual_selected = Some(items.len());
                }

                let issue = state.issue_by_id(id).expect("parent exists");
                let (done, total) = state.parent_progress(id);
                let repos = state.parent_repo_names(id).join("+");
                let parent_ctx = state.parent_context(id);
                let has_att = state.pending_attention_for_issue(id).is_some();

                let pointer = if is_selected {
                    let color = if has_att { Color::Yellow } else { Color::Cyan };
                    Span::styled("▎ ", Style::default().fg(color))
                } else {
                    Span::raw("  ")
                };

                if total == 0 {
                    // A parent without sub-issues is implemented by its own worker;
                    // render its status icon and progress indicator like a Sub Issue.
                    let sess = state.latest_worker_session_for_issue(id);
                    let (p_glyph, p_color) =
                        if parent_ctx.is_some_and(|ctx| ctx.state == ParentState::Awake) {
                            (
                                spinner_char(state.tick_count),
                                parent_state_color(ParentState::Awake),
                            )
                        } else if sess.is_some_and(|s| s.status == SessionStatus::Running) {
                            (
                                spinner_char(state.tick_count),
                                status_color(IssueStatus::InProgress),
                            )
                        } else {
                            (issue.status.icon(), status_color(issue.status))
                        };

                    let mut spans = vec![
                        pointer,
                        Span::raw("  "),
                        Span::styled(format!("{p_glyph} "), Style::default().fg(p_color)),
                        Span::styled(
                            format!("{:<9} ", issue.key),
                            Style::default().add_modifier(Modifier::BOLD),
                        ),
                    ];

                    if has_att {
                        spans.push(Span::styled(
                            t.badge_human(),
                            Style::default()
                                .fg(Color::Yellow)
                                .add_modifier(Modifier::BOLD),
                        ));
                    } else if let Some(s) = sess {
                        match s.status {
                            SessionStatus::Running => {
                                spans.push(Span::styled(
                                    format!("{:>2}%  ", s.progress_pct),
                                    Style::default().fg(Color::Cyan),
                                ));
                            }
                            SessionStatus::Paused => {
                                spans.push(Span::styled(
                                    t.badge_paused(),
                                    Style::default().fg(Color::Magenta),
                                ));
                            }
                            _ => {}
                        }
                    }

                    if let Some(badge) = linear_status_badge(issue) {
                        spans.push(badge);
                    }

                    let title_style = if !is_selected && issue.status == IssueStatus::Done {
                        Style::default().add_modifier(Modifier::DIM)
                    } else {
                        Style::default()
                    };
                    spans.push(Span::styled(issue.title.clone(), title_style));
                    spans.push(Span::styled(
                        format!("  [{repos}]"),
                        Style::default().fg(Color::DarkGray),
                    ));
                    items.push(ListItem::new(Line::from(spans)));
                } else {
                    let (p_glyph, p_color) = match parent_ctx.map(|ctx| ctx.state) {
                        Some(ParentState::Awake) => (
                            spinner_char(state.tick_count),
                            parent_state_color(ParentState::Awake),
                        ),
                        Some(parent_state) => {
                            let g = match parent_state {
                                ParentState::Sleeping => "◦",
                                ParentState::Idle => "·",
                                ParentState::WaitingHuman => "!",
                                ParentState::Completed => "✓",
                                ParentState::Awake => unreachable!(),
                            };
                            (g, parent_state_color(parent_state))
                        }
                        None => ("·", Color::DarkGray),
                    };

                    let visible_subs = state
                        .visible_sub_issues(id, app.repo_filter.as_ref())
                        .into_iter()
                        .filter(|sub| !app.is_hidden_backlog(sub))
                        .count();
                    let fold_glyph = if visible_subs == 0 {
                        "  "
                    } else if app.collapsed_parents.contains(id) {
                        "▸ "
                    } else {
                        "▾ "
                    };

                    let mut spans = vec![
                        pointer,
                        Span::styled(fold_glyph, Style::default().fg(Color::DarkGray)),
                        Span::styled(format!("{p_glyph} "), Style::default().fg(p_color)),
                        Span::styled(
                            format!("{:<9} ", issue.key),
                            Style::default().add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            format!("({done}/{total})  "),
                            Style::default().fg(Color::DarkGray),
                        ),
                    ];
                    if let Some(badge) = linear_status_badge(issue) {
                        spans.push(badge);
                    }
                    spans.push(Span::raw(issue.title.clone()));
                    spans.push(Span::styled(
                        format!("  [{repos}]"),
                        Style::default().fg(Color::DarkGray),
                    ));
                    items.push(ListItem::new(Line::from(spans)));
                }
            }
            TreeRow::Sub(id) => {
                if is_selected {
                    visual_selected = Some(items.len());
                }
                item_rows.push(Some(logical_idx));

                let issue = state.issue_by_id(id).expect("sub exists");
                let repo_name = state
                    .repo_by_id(&issue.repo_id)
                    .map(|r| r.name.as_str())
                    .unwrap_or("?");
                let sess = state.latest_session_for_issue(id);
                let has_att = state.pending_attention_for_issue(id).is_some();

                let is_last_sub = rows
                    .get(logical_idx + 1)
                    .is_none_or(|next| matches!(next, TreeRow::Parent(_)));
                let branch = if is_last_sub { "└─" } else { "├─" };

                let status_icon = if issue.status == IssueStatus::InProgress
                    && sess.is_some_and(|s| s.status == SessionStatus::Running)
                {
                    spinner_char(state.tick_count)
                } else {
                    issue.status.icon()
                };

                let pointer = if is_selected {
                    let color = if has_att { Color::Yellow } else { Color::Cyan };
                    Span::styled("▎ ", Style::default().fg(color))
                } else {
                    Span::raw("  ")
                };

                let mut spans = vec![
                    pointer,
                    Span::styled(format!("  {branch} "), Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        format!("{status_icon} "),
                        Style::default().fg(status_color(issue.status)),
                    ),
                    Span::styled(
                        format!("{:<9} ", issue.key),
                        if is_selected {
                            Style::default().add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::DarkGray)
                        },
                    ),
                ];

                if has_att {
                    spans.push(Span::styled(
                        t.badge_human(),
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ));
                } else if state.has_running_review(&issue.id) {
                    spans.push(Span::styled(
                        format!("{} reviewing  ", spinner_char(state.tick_count)),
                        Style::default()
                            .fg(Color::Magenta)
                            .add_modifier(Modifier::BOLD),
                    ));
                } else if issue.status == IssueStatus::InReview
                    && let Some(review) = &issue.agent_review
                {
                    let (badge, color) = match review.verdict {
                        kura_core::ReviewVerdict::Approved => ("AI ✓  ", Color::Green),
                        kura_core::ReviewVerdict::ChangesRequested => ("AI !  ", Color::Yellow),
                    };
                    spans.push(Span::styled(
                        badge,
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    ));
                } else if let Some(s) = sess {
                    match s.status {
                        SessionStatus::Running => {
                            spans.push(Span::styled(
                                format!("{:>2}%  ", s.progress_pct),
                                Style::default().fg(Color::Cyan),
                            ));
                        }
                        SessionStatus::Paused => {
                            spans.push(Span::styled(
                                t.badge_paused(),
                                Style::default().fg(Color::Magenta),
                            ));
                        }
                        _ => {}
                    }
                }

                if let Some(badge) = linear_status_badge(issue) {
                    spans.push(badge);
                }

                let title_style = if !is_selected && issue.status == IssueStatus::Done {
                    Style::default().add_modifier(Modifier::DIM)
                } else {
                    Style::default()
                };
                spans.push(Span::styled(issue.title.clone(), title_style));
                spans.push(Span::styled(
                    format!("  {repo_name}"),
                    Style::default().fg(Color::DarkGray),
                ));

                items.push(ListItem::new(Line::from(spans)));
            }
        }
    }

    let block = Block::default()
        .title(Line::from(vec![
            Span::raw(" "),
            Span::styled(
                t.tasks_title(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::raw(" "),
        ]))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .padding(Padding::new(1, 1, 1, 1));

    let inner = block.inner(area);
    // Every item is one line tall, so the inner height is the number of visible items.
    let visible_items = usize::from(inner.height);
    let offset = sticky_scroll(
        app.tree_scroll.get(),
        visual_selected.unwrap_or(0),
        visible_items,
        items.len(),
    );
    let mut list_state = ListState::default()
        .with_offset(offset)
        .with_selected(visual_selected);

    let selected_has_att = app
        .selected_issue_id()
        .and_then(|id| state.pending_attention_for_issue(&id))
        .is_some();

    // Subtle tinted selection bar that preserves semantic foreground colors
    let highlight_bg = if selected_has_att {
        Color::Rgb(56, 48, 34)
    } else {
        Color::Rgb(44, 48, 62)
    };

    let list = List::new(items)
        .block(block)
        .highlight_style(Style::default().bg(highlight_bg));
    frame.render_stateful_widget(list, area, &mut list_state);
    app.tree_scroll.set(list_state.offset());

    push_hit(app, area, area, MouseTarget::TreeList);
    let visible_rows = item_rows.iter().skip(list_state.offset());
    for (y, logical) in (inner.y..inner.bottom()).zip(visible_rows) {
        if let Some(idx) = logical {
            let row = Rect::new(inner.x, y, inner.width, 1);
            push_hit(app, inner, row, MouseTarget::TreeRow(*idx));
        }
    }
}

fn linear_status_badge(issue: &Issue) -> Option<Span<'static>> {
    let state_name = issue
        .linear_fields
        .as_ref()
        .map(|f| f.state_name.trim())
        .filter(|s| !s.is_empty())?;
    Some(Span::styled(
        format!("[{state_name}]  "),
        Style::default().fg(Color::DarkGray),
    ))
}

fn render_detail(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let state = app.state();

    // lazygit-style inline tabs in the panel title border — removes redundant nested boxes
    let (tab_title, span_tabs) = build_detail_tab_title(app.detail_tab, t);
    let block = Block::default()
        .title(tab_title.clone())
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .padding(Padding::new(2, 2, 1, 1));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    push_hit(app, area, area, MouseTarget::DetailPane);
    let mut tab_x = area.x + 1; // titles start after the left border
    for (span, tab) in tab_title.spans.iter().zip(span_tabs) {
        let width = span.width() as u16;
        if let Some(tab) = tab {
            let label = Rect::new(tab_x, area.y, width, 1);
            push_hit(app, area, label, MouseTarget::DetailTab(tab));
        }
        tab_x += width;
    }

    let Some(issue_id) = app.selected_issue_id() else {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.no_matching_tasks(),
                Style::default().fg(Color::DarkGray),
            )),
            inner,
        );
        return;
    };

    let Some(issue) = state.issue_by_id(&issue_id) else {
        return;
    };

    if let Some(pr) = &issue.pr_url {
        app.link_map
            .push_scoped(inner, format_pr_label(pr), pr.clone());
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(if issue.linear_fields.is_some() { 5 } else { 4 }),
            Constraint::Length(2), // clean divider + breathing room
            Constraint::Min(4),
        ])
        .split(inner);

    render_issue_header(frame, app, issue, chunks[0]);

    let divider = Block::default()
        .borders(Borders::TOP)
        .border_style(Style::default().fg(Color::DarkGray));
    frame.render_widget(divider, chunks[1]);

    match app.detail_tab {
        DetailTab::Overview => render_overview_tab(frame, app, issue, chunks[2]),
        DetailTab::Logs => render_logs_tab(frame, app, issue, chunks[2]),
        DetailTab::ParentMemo => render_parent_memo_tab(frame, app, issue, chunks[2]),
        DetailTab::Diff => render_diff_tab(frame, app, issue, chunks[2]),
    }
}

/// The title line, and the tab each of its spans selects (`None` for padding and separators).
fn build_detail_tab_title(active: DetailTab, t: Text) -> (Line<'static>, Vec<Option<DetailTab>>) {
    let tabs = [
        (
            DetailTab::Overview,
            "o",
            t.detail_tab_label(DetailTab::Overview),
        ),
        (DetailTab::Logs, "L", t.detail_tab_label(DetailTab::Logs)),
        (
            DetailTab::ParentMemo,
            "m",
            t.detail_tab_label(DetailTab::ParentMemo),
        ),
        (DetailTab::Diff, "d", t.detail_tab_label(DetailTab::Diff)),
    ];

    let mut spans = vec![Span::raw(" ")];
    let mut span_tabs = vec![None];
    for (idx, (tab, key, label)) in tabs.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
            span_tabs.push(None);
        }
        span_tabs.push(Some(*tab));
        if active == *tab {
            spans.push(Span::styled(
                format!("{key} {label}"),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                format!("{key} {label}"),
                Style::default().fg(Color::DarkGray),
            ));
        }
    }
    spans.push(Span::raw(" "));
    span_tabs.push(None);
    (Line::from(spans), span_tabs)
}

fn render_issue_header(frame: &mut Frame, app: &App, issue: &Issue, area: Rect) {
    let t = app.t();
    let state = app.state();
    let repo_name = state
        .repo_by_id(&issue.repo_id)
        .map(|r| r.name.as_str())
        .unwrap_or("?");
    let kind_label = if issue.is_parent() {
        t.issue_kind_parent()
    } else {
        t.issue_kind_sub()
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{} ", issue.status.icon()),
                Style::default().fg(status_color(issue.status)),
            ),
            Span::styled(
                format!("{}  ", issue.key),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                t.issue_status(issue.status),
                Style::default()
                    .fg(status_color(issue.status))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::styled(kind_label, Style::default().fg(Color::DarkGray)),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::styled(repo_name, Style::default().fg(Color::Cyan)),
        ]),
        Line::from(Span::styled(
            issue.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
    ];

    if let Some(fields) = &issue.linear_fields {
        lines.push(linear_fields_line(fields, t));
    }

    let mut meta = vec![Span::styled(
        issue.linear_url.clone(),
        Style::default().fg(Color::DarkGray),
    )];
    if let Some(branch) = &issue.branch_name {
        meta.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        meta.push(Span::styled(
            branch.clone(),
            Style::default().fg(Color::Green),
        ));
    }
    if let Some(pr) = &issue.pr_url {
        meta.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        meta.push(Span::styled(
            format_pr_label(pr),
            Style::default().fg(Color::Cyan),
        ));
    }
    lines.push(Line::from(meta));

    if issue.is_parent()
        && (matches!(issue.status, IssueStatus::Ready | IssueStatus::Backlog)
            || state
                .parent_context(&issue.id)
                .is_none_or(|c| c.state == ParentState::Idle))
    {
        lines.push(Line::from(Span::styled(
            t.press_s_to_start_parent(),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )));
    } else if !issue.is_parent()
        && !issue.is_archived()
        && matches!(
            issue.status,
            IssueStatus::Ready | IssueStatus::Backlog | IssueStatus::InProgress
        )
        && !state.sessions.iter().any(|s| {
            s.issue_id == issue.id
                && s.role == SessionRole::SubWorker
                && matches!(
                    s.status,
                    SessionStatus::Queued
                        | SessionStatus::Running
                        | SessionStatus::WaitingHuman
                        | SessionStatus::Paused
                )
        })
    {
        lines.push(Line::from(Span::styled(
            "→ Press s to start Sub Issue (moves to In Progress & wakes parent)",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

/// kura の状態とは別に、Linear 上の state・priority・担当者・ラベルを 1 行で見せる。
fn linear_fields_line(fields: &LinearFields, t: Text) -> Line<'static> {
    let sep = || Span::styled("  ·  ", Style::default().fg(Color::DarkGray));
    let mut spans = vec![
        Span::styled("Linear: ", Style::default().fg(Color::DarkGray)),
        Span::styled(
            fields.state_name.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        ),
    ];
    if let Some(priority) = t.linear_priority(fields.priority) {
        spans.push(sep());
        spans.push(Span::styled(priority, Style::default().fg(Color::Yellow)));
    }
    if let Some(assignee) = &fields.assignee {
        spans.push(sep());
        spans.push(Span::raw(assignee.clone()));
    }
    if !fields.labels.is_empty() {
        spans.push(sep());
        spans.push(Span::styled(
            fields.labels.join(", "),
            Style::default().fg(Color::Magenta),
        ));
    }
    Line::from(spans)
}

fn render_overview_tab(frame: &mut Frame, app: &App, issue: &Issue, area: Rect) {
    let t = app.t();
    let state = app.state();
    let mut lines: Vec<Line> = Vec::new();

    if let Some(att) = state.pending_attention_for_issue(&issue.id) {
        lines.push(Line::from(vec![
            Span::styled("│ ", Style::default().fg(Color::Yellow)),
            Span::styled(
                format!("! {}  ", t.attention_severity(att.severity)),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                att.title.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("│ ", Style::default().fg(Color::Yellow)),
            Span::raw(att.question.clone()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("│ ", Style::default().fg(Color::Yellow)),
            Span::styled(
                t.press_enter_to_answer(),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::from(""));
    } else if !state.has_sub_issues(&issue.id) && issue.status == IssueStatus::InReview {
        let conflicts = app.conflicts_for_issue(&issue.id);
        let actions = app.available_actions();
        let reviewing = state.has_running_review(&issue.id);
        let accent = if !conflicts.is_empty() {
            Color::Red
        } else if reviewing {
            Color::Magenta
        } else {
            Color::Green
        };
        let mut header = vec![
            Span::styled("│ ", Style::default().fg(accent)),
            Span::styled(
                if !conflicts.is_empty() {
                    t.merge_conflict_banner()
                } else if reviewing {
                    "◈ AI REVIEWING"
                } else {
                    t.ready_for_review()
                },
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
        ];
        if let Some(summary) = &issue.review_summary {
            header.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
            header.push(Span::raw(
                t.commits_and_files(summary.commits_ahead, summary.files_changed),
            ));
            header.push(Span::styled(
                format!("+{}", summary.insertions),
                Style::default().fg(Color::Green),
            ));
            header.push(Span::raw(" "));
            header.push(Span::styled(
                format!("-{}", summary.deletions),
                Style::default().fg(Color::Red),
            ));
        }
        lines.push(Line::from(header));
        if !conflicts.is_empty() {
            let preview = if conflicts.len() <= 3 {
                conflicts.join(", ")
            } else {
                format!(
                    "{} {}",
                    conflicts[..3].join(", "),
                    t.more_items(conflicts.len() - 3)
                )
            };
            lines.push(Line::from(vec![
                Span::styled("│ ", Style::default().fg(Color::Red)),
                Span::styled(
                    t.conflicting_files_overview(&preview),
                    Style::default().fg(Color::Yellow),
                ),
            ]));
        }

        let mut action_items: Vec<(&str, &str, Color)> = Vec::new();
        if actions.view_diff {
            action_items.push(("d", t.btn_diff(), Color::Cyan));
        }
        if actions.open_viewer {
            action_items.push((
                "v",
                if actions.has_pr {
                    t.btn_open_pr()
                } else {
                    t.btn_viewer()
                },
                Color::Cyan,
            ));
        }
        if actions.resolve_conflicts {
            action_items.push(("M", t.btn_resolve_conflicts(), Color::Yellow));
        }
        if actions.create_pr {
            action_items.push(("P", t.btn_create_pr(), Color::Cyan));
        }
        if actions.run_review {
            action_items.push(("V", "AI Review", Color::Magenta));
        }
        if actions.request_changes {
            action_items.push(("C", t.btn_changes(), Color::Cyan));
        }
        if actions.approve {
            action_items.push((
                "A",
                if actions.has_pr {
                    t.btn_approve_merge()
                } else {
                    t.btn_approve()
                },
                Color::Green,
            ));
        }
        if !action_items.is_empty() {
            let mut action_spans = vec![Span::styled("│ ", Style::default().fg(accent))];
            for (idx, (key, label, color)) in action_items.iter().enumerate() {
                if idx > 0 {
                    action_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
                }
                action_spans.push(Span::styled(
                    format!("{key} "),
                    Style::default().fg(*color).add_modifier(Modifier::BOLD),
                ));
                action_spans.push(Span::styled(*label, Style::default().fg(*color)));
            }
            lines.push(Line::from(action_spans));
        }
        lines.push(Line::from(""));
    }

    if !state.has_sub_issues(&issue.id) {
        if let Some(review_sess) = state
            .latest_review_session_for_issue(&issue.id)
            .filter(|s| s.status == SessionStatus::Running)
        {
            lines.push(Line::from(vec![
                Span::styled("AI Review  ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    format!(
                        "{} Reviewing ({} · {}%)",
                        spinner_char(state.tick_count),
                        review_sess.display_model(),
                        review_sess.progress_pct
                    ),
                    Style::default()
                        .fg(Color::Magenta)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
            lines.push(Line::from(""));
        } else if let Some(review) = &issue.agent_review {
            let (verdict_label, verdict_color) = match review.verdict {
                kura_core::ReviewVerdict::Approved => ("✓ Approved", Color::Green),
                kura_core::ReviewVerdict::ChangesRequested => {
                    if review.auto_fix_limit_reached {
                        ("! Changes Requested (auto-fix limit reached)", Color::Yellow)
                    } else if review.auto_fix_dispatched {
                        ("! Changes Requested (auto-fix dispatched)", Color::Yellow)
                    } else {
                        ("! Changes Requested", Color::Yellow)
                    }
                }
            };
            lines.push(Line::from(vec![
                Span::styled("AI Review  ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    verdict_label,
                    Style::default()
                        .fg(verdict_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  ·  round {}", review.round),
                    Style::default().fg(Color::DarkGray),
                ),
            ]));
            lines.extend(render_markdown(&review.summary, area.width));
            for f in &review.findings {
                let sev_color = match f.severity.as_str() {
                    "critical" => Color::Red,
                    "warning" => Color::Yellow,
                    _ => Color::Cyan,
                };
                let mut fspans = vec![
                    Span::styled("  - ", Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        format!("[{}] ", f.severity),
                        Style::default().fg(sev_color).add_modifier(Modifier::BOLD),
                    ),
                ];
                if let Some(file) = f.file.as_deref().filter(|p| !p.trim().is_empty()) {
                    fspans.push(Span::styled(
                        format!("{file}: "),
                        Style::default().fg(Color::DarkGray),
                    ));
                }
                fspans.push(Span::raw(f.message.clone()));
                lines.push(Line::from(fspans));
            }
            lines.push(Line::from(""));
        }
    }

    if !state.has_sub_issues(&issue.id)
        && let Some(report) = state
            .latest_worker_session_for_issue(&issue.id)
            .filter(|s| s.status == SessionStatus::Completed)
            .and_then(|s| s.final_report.as_deref())
    {
        lines.push(Line::from(Span::styled(
            t.worker_report(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.extend(render_markdown(report, area.width));
        lines.push(Line::from(""));
    }

    lines.push(Line::from(Span::styled(
        t.description(),
        Style::default().fg(Color::DarkGray),
    )));
    lines.extend(render_markdown(&issue.description, area.width));
    lines.push(Line::from(""));

    if issue.is_parent()
        && let Some(ctx) = state.parent_context(&issue.id)
    {
        lines.push(Line::from(Span::styled(
            t.parent_orchestrator(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(vec![
            Span::styled(
                t.parent_state(ctx.state),
                Style::default()
                    .fg(parent_state_color(ctx.state))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::raw(t.wakes_count(ctx.wake_count)),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::raw(t.tok_total(ctx.total_tokens)),
        ]));
        if let Some(reason) = &ctx.last_woke_reason {
            lines.push(Line::from(vec![
                Span::styled(t.last_wake(), Style::default().fg(Color::DarkGray)),
                Span::raw(reason.clone()),
            ]));
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.latest_summary(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.extend(render_markdown(&ctx.summary, area.width));
        if let Some(last_msg) = ctx.messages.last() {
            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled(t.latest_message(), Style::default().fg(Color::DarkGray)),
                Span::styled(
                    t.press_c_to_chat_parent(),
                    Style::default().add_modifier(Modifier::DIM),
                ),
            ]));
            let sender_color = match last_msg.sender {
                ParentMessageSender::Operator => Color::Cyan,
                ParentMessageSender::Parent => Color::Magenta,
            };
            lines.push(Line::from(vec![
                Span::styled(
                    t.sender_label(last_msg.sender),
                    Style::default()
                        .fg(sender_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {}", last_msg.timestamp.format("%H:%M")),
                    Style::default().fg(Color::DarkGray),
                ),
            ]));
            lines.extend(render_markdown_indented(
                &last_msg.content,
                "  ",
                area.width,
            ));
        } else {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                t.press_c_to_send_parent_msg(),
                Style::default().fg(Color::DarkGray),
            )));
        }
        lines.push(Line::from(""));
    }

    // Sub-issues run their own workers; a parent without sub-issues is implemented by one.
    if !state.has_sub_issues(&issue.id) {
        if let Some(sess) = state.latest_worker_session_for_issue(&issue.id) {
            let s_color = session_status_color(sess.status);
            let (filled, track) = progress_bar(sess.progress_pct, 16);

            lines.push(Line::from(Span::styled(
                t.worker_session(),
                Style::default().fg(Color::DarkGray),
            )));
            lines.push(Line::from(vec![
                Span::styled(
                    t.session_status(sess.status),
                    Style::default().fg(s_color).add_modifier(Modifier::BOLD),
                ),
                Span::raw("   "),
                Span::styled(filled, Style::default().fg(s_color)),
                Span::styled(track, Style::default().fg(Color::DarkGray)),
                Span::raw(format!(" {:>3}%", sess.progress_pct)),
                Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
                Span::raw(format!(
                    "{} tok",
                    format_tokens(sess.effective_total_tokens())
                )),
            ]));
            if !sess.token_usage.is_zero() {
                lines.push(Line::from(vec![
                    Span::styled(t.label_usage(), Style::default().fg(Color::DarkGray)),
                    Span::styled("cr ", Style::default().fg(Color::Cyan)),
                    Span::raw(format!(
                        "{}  ",
                        format_tokens(sess.token_usage.cache_read_input_tokens)
                    )),
                    Span::styled("cw ", Style::default().fg(Color::Yellow)),
                    Span::raw(format!(
                        "{}  ",
                        format_tokens(sess.token_usage.cache_creation_input_tokens)
                    )),
                    Span::styled("out ", Style::default().fg(Color::Green)),
                    Span::raw(format!(
                        "{}  ",
                        format_tokens(sess.token_usage.output_tokens)
                    )),
                    Span::styled(
                        format_usd(sess.effective_cost_usd()),
                        Style::default().fg(Color::Yellow),
                    ),
                ]));
            }
            let model_summary = match sess.display_effort() {
                "-" => format!("{} ({})", sess.display_model(), sess.backend.label()),
                effort => format!(
                    "{} [{}] ({})",
                    sess.display_model(),
                    effort,
                    sess.backend.label()
                ),
            };
            lines.push(Line::from(vec![
                Span::styled(t.label_model(), Style::default().fg(Color::DarkGray)),
                Span::raw(model_summary),
            ]));
            if let Some(wt) = &sess.worktree_path {
                lines.push(Line::from(vec![
                    Span::styled(t.label_worktree(), Style::default().fg(Color::DarkGray)),
                    Span::styled(wt.clone(), Style::default().fg(Color::Green)),
                ]));
            }
            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled(t.recent_logs(), Style::default().fg(Color::DarkGray)),
                Span::styled(
                    t.press_l_for_full_stream(),
                    Style::default().add_modifier(Modifier::DIM),
                ),
            ]));
            for entry in sess.logs.iter().rev().take(4).rev() {
                lines.push(format_log_line(entry));
            }
        } else {
            let waiting = if issue.is_parent() {
                t.waiting_parent_worker()
            } else {
                t.waiting_sub_worker()
            };
            lines.push(Line::from(Span::styled(
                t.worker_session(),
                Style::default().fg(Color::DarkGray),
            )));
            lines.push(Line::from(Span::styled(
                waiting,
                Style::default().fg(Color::DarkGray),
            )));
        }
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn render_logs_tab(frame: &mut Frame, app: &App, issue: &Issue, area: Rect) {
    let t = app.t();
    let state = app.state();
    let mut lines: Vec<Line> = Vec::new();

    let worker_session = state.latest_worker_session_for_issue(&issue.id);
    let review_session = state.latest_review_session_for_issue(&issue.id);
    let has_sub_issues = state.has_sub_issues(&issue.id);
    if has_sub_issues || (issue.is_parent() && worker_session.is_none() && review_session.is_none()) {
        let sub_ids: Vec<_> = state
            .sub_issues(&issue.id, None)
            .into_iter()
            .map(|s| s.id.clone())
            .collect();
        let stream_title = if has_sub_issues {
            t.related_sub_event_stream()
        } else {
            t.event_stream()
        };
        lines.push(Line::from(Span::styled(
            stream_title,
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(""));
        for ev in state.events.iter().rev().take(20).rev() {
            let match_key = ev.issue_key.as_deref() == Some(issue.key.as_str())
                || sub_ids.iter().any(|sid| {
                    state
                        .issue_by_id(sid)
                        .is_some_and(|si| ev.issue_key.as_deref() == Some(si.key.as_str()))
                });
            if match_key {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{}  ", ev.timestamp.format("%H:%M:%S")),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        format!("{:<9} ", ev.issue_key.as_deref().unwrap_or("-")),
                        Style::default().fg(Color::Cyan),
                    ),
                    Span::raw(ev.message.clone()),
                ]));
            }
        }
    } else if worker_session.is_some() || review_session.is_some() {
        let mut sessions_to_show: Vec<&kura_core::AgentSession> = Vec::new();
        // If a review session is running or newer, show it first so live review logs are immediately visible.
        match (review_session, worker_session) {
            (Some(rev), Some(wrk))
                if rev.status == SessionStatus::Running || rev.started_at >= wrk.started_at =>
            {
                sessions_to_show.push(rev);
                sessions_to_show.push(wrk);
            }
            (Some(rev), Some(wrk)) => {
                sessions_to_show.push(wrk);
                sessions_to_show.push(rev);
            }
            (Some(rev), None) => sessions_to_show.push(rev),
            (None, Some(wrk)) => sessions_to_show.push(wrk),
            (None, None) => {}
        }
        for (idx, sess) in sessions_to_show.into_iter().enumerate() {
            if idx > 0 {
                lines.push(Line::from(""));
            }
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{} {}", sess.role.label(), t.session_prefix()),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(
                    sess.id.0.clone(),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    match sess.display_effort() {
                        "-" => format!(
                            "  ·  {} ({})",
                            sess.display_model(),
                            sess.backend.short_label()
                        ),
                        effort => format!(
                            "  ·  {} [{}] ({})",
                            sess.display_model(),
                            effort,
                            sess.backend.short_label()
                        ),
                    },
                    Style::default().fg(Color::DarkGray),
                ),
            ]));
            lines.push(Line::from(""));
            for entry in &sess.logs {
                lines.push(format_log_line(entry));
            }
        }
    } else {
        let matching_events: Vec<_> = state
            .events
            .iter()
            .rev()
            .filter(|ev| ev.issue_key.as_deref() == Some(issue.key.as_str()))
            .take(20)
            .collect();
        if matching_events.is_empty() {
            lines.push(Line::from(Span::styled(
                t.no_logs_yet(),
                Style::default().fg(Color::DarkGray),
            )));
        } else {
            lines.push(Line::from(Span::styled(
                t.issue_events(),
                Style::default().fg(Color::DarkGray),
            )));
            lines.push(Line::from(""));
            for ev in matching_events.into_iter().rev() {
                lines.push(Line::from(vec![
                    Span::styled(
                        format!("{}  ", ev.timestamp.format("%H:%M:%S")),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::raw(ev.message.clone()),
                ]));
            }
        }
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn render_parent_memo_tab(frame: &mut Frame, app: &App, issue: &Issue, area: Rect) {
    let t = app.t();
    let state = app.state();
    let parent_id = if issue.is_parent() {
        &issue.id
    } else {
        match issue.parent_id() {
            Some(pid) => pid,
            None => return,
        }
    };

    let mut lines: Vec<Line> = Vec::new();
    if let Some(ctx) = state.parent_context(parent_id) {
        let parent_key = state
            .issue_by_id(parent_id)
            .map(|i| i.key.as_str())
            .unwrap_or("?");
        lines.push(Line::from(vec![
            Span::styled(
                t.parent_handoff_memo(parent_key),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                t.parent_state(ctx.state),
                Style::default().fg(parent_state_color(ctx.state)),
            ),
        ]));
        lines.push(Line::from(Span::styled(
            t.stateless_checkpoint_hint(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.summary(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.extend(render_markdown(&ctx.summary, area.width));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.execution_plan(),
            Style::default().fg(Color::DarkGray),
        )));
        for step in &ctx.plan {
            let (badge, badge_style, rest, text_style) =
                if let Some(rest) = step.strip_prefix("[x]") {
                    (
                        "✓ ",
                        Style::default().fg(Color::Green),
                        rest.trim_start(),
                        Style::default().add_modifier(Modifier::DIM),
                    )
                } else if let Some(rest) = step.strip_prefix("[!]") {
                    (
                        "! ",
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                        rest.trim_start(),
                        Style::default().fg(Color::Yellow),
                    )
                } else if let Some(rest) = step.strip_prefix("[ ]") {
                    (
                        "☐ ",
                        Style::default().fg(Color::DarkGray),
                        rest.trim_start(),
                        Style::default(),
                    )
                } else {
                    (
                        "• ",
                        Style::default().fg(Color::Cyan),
                        step.as_str(),
                        Style::default(),
                    )
                };
            let mut step_lines = rest.lines();
            let first = step_lines.next().unwrap_or("");
            let mut first_spans = vec![Span::raw("  "), Span::styled(badge, badge_style)];
            first_spans.extend(render_inline(first, text_style));
            lines.push(Line::from(first_spans));
            for cont in step_lines {
                let mut cont_spans = vec![Span::raw("    ")];
                cont_spans.extend(render_inline(cont, text_style));
                lines.push(Line::from(cont_spans));
            }
        }
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            t.recorded_decisions(),
            Style::default().fg(Color::DarkGray),
        )));
        if ctx.decisions.is_empty() {
            lines.push(Line::from(Span::styled(
                t.no_decisions_yet(),
                Style::default().fg(Color::DarkGray),
            )));
        } else {
            let decision_width = area.width.saturating_sub(4).max(1);
            for d in &ctx.decisions {
                let rendered = render_markdown(d, decision_width);
                if let Some((first, rest)) = rendered.split_first() {
                    let mut first_spans =
                        vec![Span::styled("  · ", Style::default().fg(Color::Cyan))];
                    first_spans.extend(first.spans.iter().cloned());
                    lines.push(Line::from(first_spans));
                    for line in rest {
                        let mut spans = vec![Span::raw("    ")];
                        spans.extend(line.spans.iter().cloned());
                        lines.push(Line::from(spans));
                    }
                }
            }
        }
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled(t.messages_heading(), Style::default().fg(Color::DarkGray)),
            Span::styled(
                t.press_c_to_message_parent(),
                Style::default().add_modifier(Modifier::DIM),
            ),
        ]));
        if ctx.messages.is_empty() {
            lines.push(Line::from(Span::styled(
                t.no_messages_yet_indented(),
                Style::default().fg(Color::DarkGray),
            )));
        } else {
            for (idx, msg) in ctx.messages.iter().rev().take(6).rev().enumerate() {
                if idx > 0 {
                    lines.push(Line::from(""));
                }
                let sender_color = match msg.sender {
                    ParentMessageSender::Operator => Color::Cyan,
                    ParentMessageSender::Parent => Color::Magenta,
                };
                let mut meta_spans = vec![
                    Span::styled(
                        format!("  {}  ", msg.timestamp.format("%H:%M")),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(
                        t.sender_label(msg.sender),
                        Style::default()
                            .fg(sender_color)
                            .add_modifier(Modifier::BOLD),
                    ),
                ];
                if msg.sender == ParentMessageSender::Operator && !msg.delivered {
                    meta_spans.push(Span::styled(
                        t.queued_tag(),
                        Style::default().fg(Color::Yellow),
                    ));
                }
                lines.push(Line::from(meta_spans));
                lines.extend(render_markdown_indented(&msg.content, "    ", area.width));
            }
        }
    } else {
        lines.push(Line::from(Span::styled(
            t.no_parent_context(),
            Style::default().fg(Color::DarkGray),
        )));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}

fn render_diff_tab(frame: &mut Frame, app: &App, issue: &Issue, area: Rect) {
    let t = app.t();
    let mut lines: Vec<Line> = Vec::new();

    if app.state().has_sub_issues(&issue.id) {
        lines.push(Line::from(Span::styled(
            t.select_sub_for_diff(),
            Style::default().fg(Color::DarkGray),
        )));
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
        return;
    }

    let Some(diff) = app.cached_diff.as_ref().filter(|d| d.issue_id == issue.id) else {
        if let Some((_, err)) = app.diff_error.as_ref().filter(|(id, _)| id == &issue.id) {
            lines.push(Line::from(Span::styled(
                t.failed_to_load_diff(err),
                Style::default().fg(Color::Red),
            )));
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                t.older_daemon_tip(),
                Style::default().fg(Color::DarkGray),
            )));
        } else {
            lines.push(Line::from(Span::styled(
                t.loading_diff(),
                Style::default().fg(Color::DarkGray),
            )));
        }
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
        return;
    };

    if app.diff_daemon_fallback {
        lines.push(Line::from(vec![
            Span::styled("│ ", Style::default().fg(Color::Yellow)),
            Span::styled(
                t.older_daemon_fallback(),
                Style::default().fg(Color::Yellow),
            ),
        ]));
        lines.push(Line::from(""));
    }

    // Review action header
    let mut meta = vec![
        Span::styled(
            diff.branch_name.as_deref().unwrap_or_else(|| t.no_branch()),
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            format!(" → {}", diff.base_branch),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::raw(t.commits_count(diff.commits.len())),
        Span::styled(
            format!("+{}", diff.total_insertions),
            Style::default().fg(Color::Green),
        ),
        Span::raw(" "),
        Span::styled(
            format!("-{}", diff.total_deletions),
            Style::default().fg(Color::Red),
        ),
    ];
    if diff.has_uncommitted_changes {
        meta.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        meta.push(Span::styled(
            t.uncommitted(),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if let Some(pr) = &diff.pr_url {
        let pr_label = format_pr_label(pr);
        app.link_map.push_scoped(area, pr_label.clone(), pr.clone());
        meta.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        meta.push(Span::styled(pr_label, Style::default().fg(Color::Cyan)));
    } else if diff.github_pr_available {
        meta.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        meta.push(Span::styled(
            t.github_ready_hint(),
            Style::default().fg(Color::DarkGray),
        ));
    } else {
        meta.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        meta.push(Span::styled(
            t.local_review(),
            Style::default().fg(Color::DarkGray),
        ));
    }
    lines.push(Line::from(meta));

    let actions = app.available_actions();
    let conflicts = app.conflicts_for_issue(&issue.id);

    let mut action_pairs: Vec<(&str, &str, Option<Color>)> = Vec::new();
    if actions.open_viewer {
        action_pairs.push((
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
        action_pairs.push(("M", t.action_resolve_conflicts_lower(), Some(Color::Yellow)));
    }
    if actions.create_pr {
        action_pairs.push(("P", t.action_create_pr_lower(), None));
    }
    if actions.request_changes {
        action_pairs.push(("C", t.action_changes(), None));
    }
    if actions.approve {
        action_pairs.push((
            "A",
            if actions.has_pr {
                t.action_approve_merge_lower()
            } else {
                t.action_approve()
            },
            Some(Color::Green),
        ));
    }
    if actions.scroll_diff {
        action_pairs.push(("J/K", t.action_scroll(), None));
    }
    if !action_pairs.is_empty() {
        let mut bar = Vec::new();
        for (idx, (k, label, highlight)) in action_pairs.iter().enumerate() {
            if idx > 0 {
                bar.push(Span::raw("   "));
            }
            let key_style = match highlight {
                Some(c) => Style::default().fg(*c).add_modifier(Modifier::BOLD),
                None => Style::default().add_modifier(Modifier::BOLD),
            };
            let label_style = match highlight {
                Some(c) => Style::default().fg(*c),
                None => Style::default().fg(Color::DarkGray),
            };
            bar.push(Span::styled(*k, key_style));
            bar.push(Span::raw(" "));
            bar.push(Span::styled(*label, label_style));
        }
        lines.push(Line::from(bar));
    }
    if !conflicts.is_empty() {
        let preview = if conflicts.len() <= 3 {
            conflicts.join(", ")
        } else {
            format!(
                "{} {}",
                conflicts[..3].join(", "),
                t.more_items(conflicts.len() - 3)
            )
        };
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("│ ", Style::default().fg(Color::Red)),
            Span::styled(
                t.merge_conflict_with_base(&diff.base_branch, &preview),
                Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("│ ", Style::default().fg(Color::Red)),
            Span::styled(
                t.approve_disabled_conflict_hint(),
                Style::default().fg(Color::Yellow),
            ),
        ]));
    }
    lines.push(Line::from(""));

    if diff.worktree_path.is_none() && diff.commits.is_empty() && diff.files.is_empty() {
        let msg = if issue.status == IssueStatus::Done {
            t.worktree_cleaned_up()
        } else {
            t.no_worktree_diff_yet()
        };
        lines.push(Line::from(Span::styled(
            msg,
            Style::default().fg(Color::DarkGray),
        )));
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
        return;
    }

    if !diff.commits.is_empty() {
        lines.push(Line::from(Span::styled(
            t.commits(),
            Style::default().fg(Color::DarkGray),
        )));
        for c in &diff.commits {
            lines.push(Line::from(vec![
                Span::styled("  · ", Style::default().fg(Color::Cyan)),
                Span::raw(c.clone()),
            ]));
        }
        lines.push(Line::from(""));
    }

    if !diff.files.is_empty() {
        lines.push(Line::from(Span::styled(
            t.changed_files(diff.files.len()),
            Style::default().fg(Color::DarkGray),
        )));
        for f in &diff.files {
            let st_color = match f.status.as_str() {
                "A" => Color::Green,
                "D" => Color::Red,
                _ => Color::Yellow,
            };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {} ", f.status),
                    Style::default().fg(st_color).add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("{}  ", f.path)),
                Span::styled(
                    format!("+{}", f.insertions),
                    Style::default().fg(Color::Green),
                ),
                Span::raw(" "),
                Span::styled(format!("-{}", f.deletions), Style::default().fg(Color::Red)),
            ]));
        }
        lines.push(Line::from(""));
    }

    if !diff.unified_diff.is_empty() {
        lines.push(Line::from(Span::styled(
            t.diff_heading(),
            Style::default().fg(Color::DarkGray),
        )));
        for raw_line in diff.unified_diff.lines() {
            let styled = if raw_line.starts_with("diff --git") {
                Line::from(Span::styled(
                    raw_line.to_string(),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ))
            } else if raw_line.starts_with("@@") {
                Line::from(Span::styled(
                    raw_line.to_string(),
                    Style::default().fg(Color::Magenta),
                ))
            } else if raw_line.starts_with("+++") || raw_line.starts_with("---") {
                Line::from(Span::styled(
                    raw_line.to_string(),
                    Style::default().add_modifier(Modifier::BOLD),
                ))
            } else if raw_line.starts_with('+') {
                Line::from(Span::styled(
                    raw_line.to_string(),
                    Style::default().fg(Color::Green),
                ))
            } else if raw_line.starts_with('-') {
                Line::from(Span::styled(
                    raw_line.to_string(),
                    Style::default().fg(Color::Red),
                ))
            } else {
                Line::from(Span::styled(
                    raw_line.to_string(),
                    Style::default().add_modifier(Modifier::DIM),
                ))
            };
            lines.push(styled);
        }
        if diff.truncated {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                t.diff_truncated_hint(),
                Style::default().fg(Color::Yellow),
            )));
        }
    }

    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((app.diff_scroll, 0)),
        area,
    );
}

fn format_log_line(entry: &kura_core::LogEntry) -> Line<'static> {
    let (tag, color) = match entry.level {
        LogLevel::Info => ("info", Color::DarkGray),
        LogLevel::Tool => ("tool", Color::Cyan),
        LogLevel::Warn => ("warn", Color::Yellow),
        LogLevel::Decision => ("user", Color::Magenta),
        LogLevel::Success => ("done", Color::Green),
    };
    Line::from(vec![
        Span::styled(
            format!("{}  ", entry.timestamp.format("%H:%M:%S")),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(format!("{tag:<4}  "), Style::default().fg(color)),
        Span::raw(entry.message.clone()),
    ])
}
