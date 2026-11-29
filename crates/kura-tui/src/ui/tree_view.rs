use crate::app::{App, DetailTab, TreeRow};
use crate::hyperlink::format_pr_label;
use crate::i18n::Text;
use crate::mouse::MouseTarget;
use crate::ui::markdown::{
    add_modifier_to_lines, prefix_lines, prefixed_content_width,
    render_markdown_indented_nonblocking as render_markdown_indented,
    render_markdown_nonblocking as render_markdown,
    render_markdown_prefixed_nonblocking as render_markdown_prefixed, tint_plain_spans,
};
use crate::ui::{
    fit_display_width, format_activity_age, format_elapsed, format_local_hm, format_local_hms,
    format_tokens, format_usd, human_summary_text, latest_activity_text, parent_state_color,
    phase_color, phase_stepper_spans, progress_bar, push_hit, session_status_color, sparkline_str,
    spinner_char, status_color, sticky_scroll, tool_call_count, truncate_chars,
};
use chrono::Utc;
use kura_core::{
    AgentSession, Issue, IssueStatus, LinearFields, LogLevel, ParentMessageSender, ParentState,
    ReviewSummary, SessionRole, SessionStatus, StateSnapshot, TodoStatus,
};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, List, ListItem, ListState, Padding, Paragraph, Wrap,
};

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    if app.is_compact() {
        if app.compact_tree_detail {
            render_detail(frame, app, area);
        } else {
            render_tree(frame, app, area);
        }
        return;
    }

    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Fill(44), Constraint::Fill(56)])
        .split(area);

    render_tree(frame, app, panes[0]);
    render_detail(frame, app, panes[1]);
}

/// Builds a single scannable tree row with an aligned title and an optional right-aligned status tag.
fn build_tree_row_line(
    mut left: Vec<Span<'static>>,
    title: &str,
    title_style: Style,
    right_tag: Option<Span<'static>>,
    row_width: usize,
) -> Line<'static> {
    let left_w: usize = left.iter().map(Span::width).sum();
    let tag_w = right_tag.as_ref().map_or(0, Span::width);
    let reserved_right = if tag_w > 0 && row_width > left_w + tag_w + 6 {
        tag_w + 2
    } else {
        0
    };
    let title_budget = row_width.saturating_sub(left_w + reserved_right);
    let fitted_title = if title_budget > 0 {
        fit_display_width(title, title_budget)
    } else {
        String::new()
    };
    let fitted_w = Span::raw(&fitted_title).width();
    left.push(Span::styled(fitted_title, title_style));

    if reserved_right > 0
        && let Some(tag) = right_tag
    {
        let used = left_w + fitted_w;
        let pad = row_width.saturating_sub(used + tag_w).max(2);
        left.push(Span::raw(" ".repeat(pad)));
        left.push(tag);
    }

    Line::from(left)
}

fn render_tree(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let state = app.state();
    let rows = app.tree_rows();
    let compact = app.is_compact();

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
        .padding(if compact {
            Padding::new(0, 0, 0, 0)
        } else {
            Padding::new(1, 1, 1, 1)
        });

    let inner = block.inner(area);
    let row_width = usize::from(inner.width);

    let mut items: Vec<ListItem> = Vec::new();
    // Logical row index of each visual item (`None` for the spacer between parents).
    let mut item_rows: Vec<Option<usize>> = Vec::new();
    // Whether the logical row at each visual slot has a clickable fold toggle at left.
    let mut item_foldable: Vec<bool> = Vec::new();
    let mut visual_selected: Option<usize> = None;

    for (logical_idx, row) in rows.iter().enumerate() {
        let is_selected = logical_idx == app.tree_idx;

        match row {
            TreeRow::Parent(id) => {
                // Breathing room between parent issue clusters.
                if logical_idx > 0 {
                    items.push(ListItem::new(Line::from("")));
                    item_rows.push(None);
                    item_foldable.push(false);
                }
                item_rows.push(Some(logical_idx));
                if is_selected {
                    visual_selected = Some(items.len());
                }

                let issue = state.issue_by_id(id).expect("parent exists");
                let (done, total) = state.parent_progress(id);
                let parent_ctx = state.parent_context(id);
                let needs_human = needs_human_attention(state, issue);

                let pointer = if is_selected {
                    let color = if needs_human {
                        Color::Yellow
                    } else {
                        Color::Cyan
                    };
                    Span::styled(if compact { "▎" } else { "▎ " }, Style::default().fg(color))
                } else {
                    Span::raw(if compact { " " } else { "  " })
                };

                if total == 0 {
                    item_foldable.push(false);
                    // A parent without sub-issues is implemented by its own worker.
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

                    let mut left = vec![pointer];
                    if !compact {
                        left.push(Span::raw("  "));
                    }
                    left.extend([
                        Span::styled(format!("{p_glyph} "), Style::default().fg(p_color)),
                        Span::styled(
                            if compact {
                                format!("{} ", issue.key)
                            } else {
                                format!("{:<9} ", issue.key)
                            },
                            Style::default().add_modifier(Modifier::BOLD),
                        ),
                    ]);

                    let title_style = if !is_selected && issue.status == IssueStatus::Done {
                        Style::default().add_modifier(Modifier::DIM)
                    } else {
                        Style::default()
                    };
                    let right_tag = primary_issue_tag(state, issue, sess, t, compact);
                    items.push(ListItem::new(build_tree_row_line(
                        left,
                        &issue.title,
                        title_style,
                        right_tag,
                        row_width,
                    )));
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
                    item_foldable.push(visible_subs > 0);
                    let fold_glyph = if visible_subs == 0 {
                        if compact { " " } else { "  " }
                    } else if app.collapsed_parents.contains(id) {
                        if compact { "▸" } else { "▸ " }
                    } else if compact {
                        "▾"
                    } else {
                        "▾ "
                    };

                    let left = vec![
                        pointer,
                        Span::styled(fold_glyph, Style::default().fg(Color::DarkGray)),
                        Span::styled(format!("{p_glyph} "), Style::default().fg(p_color)),
                        Span::styled(
                            if compact {
                                format!("{} ", issue.key)
                            } else {
                                format!("{:<9} ", issue.key)
                            },
                            Style::default().add_modifier(Modifier::BOLD),
                        ),
                    ];

                    let right_tag =
                        if let Some(ext) = state.active_external_session_for_issue(&issue.id) {
                            if ext.status == SessionStatus::WaitingHuman {
                                Some(Span::styled(
                                    t.badge_external_waiting().trim().to_string(),
                                    Style::default()
                                        .fg(Color::Yellow)
                                        .add_modifier(Modifier::BOLD),
                                ))
                            } else {
                                Some(Span::styled(
                                    t.badge_external().trim().to_string(),
                                    Style::default()
                                        .fg(Color::Magenta)
                                        .add_modifier(Modifier::BOLD),
                                ))
                            }
                        } else {
                            Some(Span::styled(
                                format!("{done}/{total}"),
                                Style::default().fg(Color::DarkGray),
                            ))
                        };

                    items.push(ListItem::new(build_tree_row_line(
                        left,
                        &issue.title,
                        Style::default(),
                        right_tag,
                        row_width,
                    )));
                }
            }
            TreeRow::Sub(id) => {
                if is_selected {
                    visual_selected = Some(items.len());
                }
                item_rows.push(Some(logical_idx));
                item_foldable.push(false);

                let issue = state.issue_by_id(id).expect("sub exists");
                let sess = state.latest_session_for_issue(id);
                let needs_human = needs_human_attention(state, issue);

                let is_last_sub = rows
                    .get(logical_idx + 1)
                    .is_none_or(|next| matches!(next, TreeRow::Parent(_)));
                let branch = if compact {
                    if is_last_sub { "└ " } else { "├ " }
                } else if is_last_sub {
                    "  └─ "
                } else {
                    "  ├─ "
                };

                let status_icon = if issue.status == IssueStatus::InProgress
                    && sess.is_some_and(|s| s.status == SessionStatus::Running)
                {
                    spinner_char(state.tick_count)
                } else {
                    issue.status.icon()
                };

                let pointer = if is_selected {
                    let color = if needs_human {
                        Color::Yellow
                    } else {
                        Color::Cyan
                    };
                    Span::styled(if compact { "▎" } else { "▎ " }, Style::default().fg(color))
                } else {
                    Span::raw(if compact { " " } else { "  " })
                };

                let left = vec![
                    pointer,
                    Span::styled(branch, Style::default().fg(Color::DarkGray)),
                    Span::styled(
                        format!("{status_icon} "),
                        Style::default().fg(status_color(issue.status)),
                    ),
                    Span::styled(
                        if compact {
                            format!("{} ", issue.key)
                        } else {
                            format!("{:<9} ", issue.key)
                        },
                        if is_selected {
                            Style::default().add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::DarkGray)
                        },
                    ),
                ];

                let title_style = if !is_selected && issue.status == IssueStatus::Done {
                    Style::default().add_modifier(Modifier::DIM)
                } else {
                    Style::default()
                };
                let right_tag = primary_issue_tag(state, issue, sess, t, compact);

                items.push(ListItem::new(build_tree_row_line(
                    left,
                    &issue.title,
                    title_style,
                    right_tag,
                    row_width,
                )));
            }
        }
    }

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

    let selected_needs_human = app
        .selected_issue_id()
        .and_then(|id| state.issue_by_id(&id))
        .is_some_and(|issue| needs_human_attention(state, issue));

    // Subtle tinted selection bar that preserves semantic foreground colors
    let highlight_bg = if selected_needs_human {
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
    let visible_rows = item_rows
        .iter()
        .zip(item_foldable.iter())
        .skip(list_state.offset());
    for (y, (logical, &foldable)) in (inner.y..inner.bottom()).zip(visible_rows) {
        if let Some(idx) = logical {
            let row = Rect::new(inner.x, y, inner.width, 1);
            push_hit(app, inner, row, MouseTarget::TreeRow(*idx));
            if foldable && inner.width >= 4 {
                let fold_w = if compact { 3 } else { 4 };
                push_hit(
                    app,
                    inner,
                    Rect::new(inner.x, y, fold_w, 1),
                    MouseTarget::TreeFold(*idx),
                );
            }
        }
    }
}

fn is_waiting_human_review(state: &StateSnapshot, issue: &Issue) -> bool {
    !state.has_sub_issues(&issue.id)
        && issue.status == IssueStatus::InReview
        && !issue.review_muted
        && !state.is_awaiting_team_review(issue)
        && !state.has_running_review(&issue.id)
}

fn needs_human_attention(state: &StateSnapshot, issue: &Issue) -> bool {
    state.pending_attention_for_issue(&issue.id).is_some() || is_waiting_human_review(state, issue)
}

/// Returns the single highest-priority status tag for a tree row so each line stays scannable.
fn primary_issue_tag(
    state: &StateSnapshot,
    issue: &Issue,
    sess: Option<&AgentSession>,
    t: Text,
    compact: bool,
) -> Option<Span<'static>> {
    if let Some(ext) = state.active_external_session_for_issue(&issue.id)
        && ext.status == SessionStatus::WaitingHuman
    {
        return Some(Span::styled(
            t.badge_external_waiting().trim().to_string(),
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if state.pending_attention_for_issue(&issue.id).is_some() {
        return Some(Span::styled(
            if compact {
                "!".into()
            } else {
                t.badge_human().trim().to_string()
            },
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if state.has_running_review(&issue.id) {
        return Some(Span::styled(
            if compact {
                spinner_char(state.tick_count).into()
            } else {
                format!("{} rev", spinner_char(state.tick_count))
            },
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if issue.status == IssueStatus::InReview {
        if state.is_awaiting_team_review(issue) {
            return Some(Span::styled(
                if compact {
                    "⇢".into()
                } else {
                    t.badge_team_review().trim().to_string()
                },
                Style::default().fg(Color::Cyan),
            ));
        }
        if issue.review_muted {
            return Some(Span::styled(
                if compact {
                    "×".into()
                } else {
                    t.badge_muted().trim().to_string()
                },
                Style::default().fg(Color::DarkGray),
            ));
        }
        if state.is_awaiting_pr_for_team_review(issue) {
            return Some(Span::styled(
                if compact {
                    "PR".into()
                } else {
                    t.badge_open_pr().trim().to_string()
                },
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if let Some(review) = &issue.agent_review {
            let (label, color) = match review.verdict {
                kura_core::ReviewVerdict::Approved => ("AI✓", Color::Green),
                kura_core::ReviewVerdict::ChangesRequested => ("AI!", Color::Yellow),
            };
            return Some(Span::styled(
                label.to_string(),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ));
        }
        return Some(Span::styled(
            if compact {
                "◈".into()
            } else {
                t.badge_review_short().to_string()
            },
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if state.active_external_session_for_issue(&issue.id).is_some() {
        return Some(Span::styled(
            t.badge_external().trim().to_string(),
            Style::default()
                .fg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ));
    }

    if let Some(s) = sess {
        match s.status {
            SessionStatus::Running => {
                return Some(Span::styled(
                    format!("{}%", s.progress_pct),
                    Style::default().fg(Color::Cyan),
                ));
            }
            SessionStatus::Paused => {
                return Some(Span::styled(
                    if compact {
                        "⏸".into()
                    } else {
                        t.badge_paused().trim().to_string()
                    },
                    Style::default().fg(Color::Magenta),
                ));
            }
            _ => {}
        }
    }

    None
}

fn render_detail(frame: &mut Frame, app: &App, area: Rect) {
    let t = app.t();
    let state = app.state();
    let compact = app.is_compact();

    let (tab_title, span_targets) = build_detail_tab_title(app.detail_tab, t, compact);
    let block = Block::default()
        .title(tab_title.clone())
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(if compact {
            Color::Cyan
        } else {
            Color::DarkGray
        }))
        .padding(if compact {
            Padding::new(1, 1, 0, 0)
        } else {
            Padding::new(2, 2, 1, 1)
        });

    let inner = block.inner(area);
    frame.render_widget(block, area);

    push_hit(app, area, area, MouseTarget::DetailPane);
    let mut tab_x = area.x + 1; // titles start after the left border
    for (span, target) in tab_title.spans.iter().zip(span_targets) {
        let width = span.width() as u16;
        if let Some(target) = target {
            let label = Rect::new(tab_x, area.y, width, 1);
            push_hit(app, area, label, target);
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

    // Minimal 2-line issue header (key/status/repo/PR + bold title) + subtle divider.
    let header_len: u16 = 2;
    let divider_len: u16 = if compact { 1 } else { 2 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_len),
            Constraint::Length(divider_len),
            Constraint::Min(3),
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

/// The title line, and the mouse target each of its spans activates (`None` for padding/separators).
fn build_detail_tab_title(
    active: DetailTab,
    t: Text,
    compact: bool,
) -> (Line<'static>, Vec<Option<MouseTarget>>) {
    if compact {
        let tabs = [
            (
                DetailTab::Overview,
                t.detail_tab_short_label(DetailTab::Overview),
            ),
            (DetailTab::Logs, t.detail_tab_short_label(DetailTab::Logs)),
            (
                DetailTab::ParentMemo,
                t.detail_tab_short_label(DetailTab::ParentMemo),
            ),
            (DetailTab::Diff, t.detail_tab_short_label(DetailTab::Diff)),
        ];
        let mut spans = vec![
            Span::styled(
                " ← ",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("│ ", Style::default().fg(Color::DarkGray)),
        ];
        let mut targets = vec![Some(MouseTarget::CompactTreeBack), None];
        for (idx, (tab, label)) in tabs.iter().enumerate() {
            if idx > 0 {
                spans.push(Span::styled("·", Style::default().fg(Color::DarkGray)));
                targets.push(None);
            }
            targets.push(Some(MouseTarget::DetailTab(*tab)));
            if active == *tab {
                spans.push(Span::styled(
                    format!(" {label} "),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
                ));
            } else {
                spans.push(Span::styled(
                    format!(" {label} "),
                    Style::default().fg(Color::DarkGray),
                ));
            }
        }
        return (Line::from(spans), targets);
    }

    let tabs = [
        (DetailTab::Overview, t.detail_tab_label(DetailTab::Overview)),
        (DetailTab::Logs, t.detail_tab_label(DetailTab::Logs)),
        (
            DetailTab::ParentMemo,
            t.detail_tab_label(DetailTab::ParentMemo),
        ),
        (DetailTab::Diff, t.detail_tab_label(DetailTab::Diff)),
    ];

    let mut spans = vec![Span::raw(" ")];
    let mut span_tabs = vec![None];
    for (idx, (tab, label)) in tabs.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
            span_tabs.push(None);
        }
        span_tabs.push(Some(MouseTarget::DetailTab(*tab)));
        if active == *tab {
            spans.push(Span::styled(
                (*label).to_string(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            spans.push(Span::styled(
                (*label).to_string(),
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

    let mut header_spans = vec![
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
    ];
    if state.is_awaiting_team_review(issue) {
        header_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        header_spans.push(Span::styled(
            t.status_team_review(),
            Style::default().fg(Color::Cyan),
        ));
    } else if issue.review_muted {
        header_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        header_spans.push(Span::styled(
            t.status_review_muted(),
            Style::default().fg(Color::DarkGray),
        ));
    } else if state.is_awaiting_pr_for_team_review(issue) {
        header_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        header_spans.push(Span::styled(
            t.status_open_pr(),
            Style::default().fg(Color::Cyan),
        ));
    }
    header_spans.extend([
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::styled(repo_name, Style::default().fg(Color::DarkGray)),
    ]);
    if let Some(pr) = &issue.pr_url {
        header_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
        header_spans.push(Span::styled(
            format_pr_label(pr),
            Style::default().fg(Color::Cyan),
        ));
    }

    let lines = vec![
        Line::from(header_spans),
        Line::from(Span::styled(
            fit_display_width(&issue.title, usize::from(area.width)),
            Style::default().add_modifier(Modifier::BOLD),
        )),
    ];

    frame.render_widget(Paragraph::new(lines), area);
}

fn linear_fields_line(fields: &LinearFields, t: Text) -> Line<'static> {
    let sep = || Span::styled("  ·  ", Style::default().fg(Color::DarkGray));
    let mut spans = vec![
        Span::styled("Linear    ", Style::default().fg(Color::DarkGray)),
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

    // 1) Actionable callout: pending attention or review/conflict status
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
        lines.extend(render_markdown_prefixed(
            &att.question,
            vec![Span::styled("│ ", Style::default().fg(Color::Yellow))],
            vec![Span::styled("│ ", Style::default().fg(Color::Yellow))],
            area.width,
        ));
        lines.push(Line::from(""));
    } else if !state.has_sub_issues(&issue.id) && issue.status == IssueStatus::InReview {
        let conflicts = app.conflicts_for_issue(&issue.id);
        let reviewing = state.has_running_review(&issue.id);
        let awaiting_team = state.is_awaiting_team_review(issue);
        let awaiting_pr = state.is_awaiting_pr_for_team_review(issue);
        let accent = if !conflicts.is_empty() {
            Color::Red
        } else if reviewing {
            Color::Magenta
        } else if awaiting_team || awaiting_pr {
            Color::Cyan
        } else if issue.review_muted {
            Color::DarkGray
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
                } else if awaiting_team {
                    t.team_review_banner()
                } else if issue.review_muted {
                    t.review_muted_banner()
                } else if awaiting_pr {
                    t.open_pr_for_team_review_banner()
                } else {
                    t.ready_for_review()
                },
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
        ];
        if let Some(summary) = &issue.review_summary {
            header.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
            header.push(Span::raw(t.monitor_files_count(summary.files_changed)));
            header.push(Span::raw("  "));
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
        lines.push(Line::from(""));
    }

    // 2) Active worker or awake parent — concise live progress
    let now = Utc::now();
    let worker_sess = if !state.has_sub_issues(&issue.id) {
        state.latest_worker_session_for_issue(&issue.id)
    } else {
        None
    };
    let worker_is_active = worker_sess.is_some_and(|s| {
        matches!(
            s.status,
            SessionStatus::Running
                | SessionStatus::Paused
                | SessionStatus::WaitingHuman
                | SessionStatus::Queued
        )
    });
    if worker_is_active && let Some(sess) = worker_sess {
        push_compact_worker_status(
            &mut lines,
            sess,
            issue.review_summary.as_ref(),
            state.tick_count,
            t,
            now,
            app.show_detail_meta,
        );
        lines.push(Line::from(""));
    }

    if issue.is_parent()
        && let Some(ctx) = state.parent_context(&issue.id)
        && ctx.state == ParentState::Awake
    {
        let parent_sess = state.sessions.iter().rev().find(|s| {
            s.issue_id == issue.id
                && s.role == SessionRole::ParentOrchestrator
                && s.status == SessionStatus::Running
        });
        let elapsed = parent_sess
            .map(|s| format_elapsed(s.started_at, now))
            .or_else(|| ctx.last_woke_at.map(|at| format_elapsed(at, now)))
            .unwrap_or_else(|| "0s".into());
        lines.push(Line::from(vec![
            Span::styled("│ ", Style::default().fg(Color::Magenta)),
            Span::styled(
                format!(
                    "{} {}  ",
                    spinner_char(state.tick_count),
                    t.parent_state(ctx.state)
                ),
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(elapsed, Style::default().fg(Color::DarkGray)),
        ]));
        let note = parent_sess
            .and_then(latest_activity_text)
            .or(ctx.last_woke_reason.as_deref());
        if let Some(text) = note {
            lines.push(Line::from(vec![
                Span::styled("│ ", Style::default().fg(Color::Magenta)),
                Span::styled("▸ ", Style::default().fg(Color::Magenta)),
                Span::raw(truncate_chars(text, area.width.saturating_sub(6) as usize)),
            ]));
        }
        lines.push(Line::from(""));
    }

    // 3) Substance: AI review, worker report, description, parent summary
    if !state.has_sub_issues(&issue.id) {
        if let Some(review_sess) = state
            .latest_review_session_for_issue(&issue.id)
            .filter(|s| s.status == SessionStatus::Running)
        {
            lines.push(Line::from(vec![
                Span::styled("AI Review  ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    format!(
                        "{} {}% · {}",
                        spinner_char(state.tick_count),
                        review_sess.progress_pct,
                        format_elapsed(review_sess.started_at, now),
                    ),
                    Style::default()
                        .fg(Color::Magenta)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
            if let Some(latest) = latest_activity_text(review_sess) {
                lines.push(Line::from(vec![
                    Span::styled("  ▸ ", Style::default().fg(Color::Magenta)),
                    Span::raw(truncate_chars(
                        latest,
                        area.width.saturating_sub(6) as usize,
                    )),
                ]));
            }
            lines.push(Line::from(""));
        } else if let Some(review) = &issue.agent_review {
            let (verdict_label, verdict_color) = match review.verdict {
                kura_core::ReviewVerdict::Approved => ("✓ Approved", Color::Green),
                kura_core::ReviewVerdict::ChangesRequested => {
                    if review.auto_fix_limit_reached {
                        (
                            "! Changes Requested (auto-fix limit reached)",
                            Color::Yellow,
                        )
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
                lines.extend(render_markdown_prefixed(
                    &f.message,
                    fspans,
                    vec![Span::raw("    ")],
                    area.width,
                ));
            }
            lines.push(Line::from(""));
        }
    }

    if !state.has_sub_issues(&issue.id)
        && let Some(report) = worker_sess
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

    if !issue.description.trim().is_empty() {
        lines.push(Line::from(Span::styled(
            t.description(),
            Style::default().fg(Color::DarkGray),
        )));
        lines.extend(render_markdown(&issue.description, area.width));
        lines.push(Line::from(""));
    }

    if issue.is_parent()
        && let Some(ctx) = state.parent_context(&issue.id)
    {
        if !ctx.summary.trim().is_empty() {
            lines.push(Line::from(Span::styled(
                t.latest_summary(),
                Style::default().fg(Color::DarkGray),
            )));
            lines.extend(render_markdown(&ctx.summary, area.width));
            lines.push(Line::from(""));
        }
        if let Some(last_msg) = ctx.messages.last() {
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
                    format!("  {}", format_local_hm(last_msg.timestamp)),
                    Style::default().fg(Color::DarkGray),
                ),
            ]));
            lines.extend(render_markdown_indented(
                &last_msg.content,
                "  ",
                area.width,
            ));
            lines.push(Line::from(""));
        }
    }

    // 4) Progressive disclosure: diagnostic metadata tucked behind `i`
    push_detail_meta_drawer(&mut lines, app, issue, worker_sess, now);

    let para = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total_wrapped = para.line_count(area.width).min(u16::MAX as usize) as u16;
    let max_scroll = total_wrapped.saturating_sub(area.height);
    app.overview_max_scroll.set(max_scroll);
    let scroll_y = app.overview_scroll.get().min(max_scroll);
    app.overview_scroll.set(scroll_y);
    frame.render_widget(para.scroll((scroll_y, 0)), area);
}

fn push_compact_worker_status(
    lines: &mut Vec<Line<'static>>,
    sess: &AgentSession,
    review_summary: Option<&ReviewSummary>,
    tick_count: u64,
    t: Text,
    now: chrono::DateTime<Utc>,
    expanded: bool,
) {
    let s_color = session_status_color(sess.status);
    let (filled, track) = progress_bar(sess.progress_pct, 12);
    let elapsed = if sess.status == SessionStatus::Running {
        format_elapsed(sess.started_at, now)
    } else {
        format_elapsed(sess.started_at, sess.updated_at)
    };

    let mut status_spans = Vec::new();
    if sess.status == SessionStatus::Running {
        status_spans.push(Span::styled(
            format!("{} ", spinner_char(tick_count)),
            Style::default().fg(s_color),
        ));
    }
    let stage_label = if sess.status == SessionStatus::Running {
        t.session_phase(sess.progress.phase)
    } else {
        t.session_status(sess.status)
    };
    status_spans.extend([
        Span::styled(
            stage_label,
            Style::default().fg(s_color).add_modifier(Modifier::BOLD),
        ),
        Span::raw("  "),
        Span::styled(filled, Style::default().fg(s_color)),
        Span::styled(track, Style::default().fg(Color::DarkGray)),
        Span::raw(format!(" {:>3}%", sess.progress_pct)),
        Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
        Span::styled(elapsed, Style::default().fg(Color::DarkGray)),
    ]);

    if let Some(summary) = review_summary
        && (summary.files_changed > 0 || summary.insertions > 0 || summary.deletions > 0)
    {
        status_spans.extend([
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("+{}", summary.insertions),
                Style::default().fg(Color::Green),
            ),
            Span::raw(" "),
            Span::styled(
                format!("-{}", summary.deletions),
                Style::default().fg(Color::Red),
            ),
        ]);
    }
    lines.push(Line::from(status_spans));

    if let Some(blocker) = sess.progress.blocker_note.as_deref() {
        lines.push(Line::from(vec![
            Span::styled(
                "  ! ",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(blocker.to_string(), Style::default().fg(Color::Yellow)),
        ]));
    } else if let Some(summary) = human_summary_text(sess) {
        lines.push(Line::from(vec![
            Span::styled("  ▸ ", Style::default().fg(Color::Cyan)),
            Span::styled(
                summary.to_string(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]));
    }

    if !sess.progress.todos.is_empty() {
        let (done, total) = sess.progress.todo_counts();
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("{} ({done}/{total})", t.checklist_heading()),
            Style::default().fg(Color::DarkGray),
        )));
        if !expanded && done > 0 {
            lines.push(Line::from(Span::styled(
                format!("  {}", t.done_items_summary(done)),
                Style::default().fg(Color::Green).add_modifier(Modifier::DIM),
            )));
        }
        for item in &sess.progress.todos {
            if !expanded && item.status == TodoStatus::Completed {
                continue;
            }
            let (glyph, g_style, text_style) = match item.status {
                TodoStatus::Completed => (
                    "  ✓ ",
                    Style::default().fg(Color::Green),
                    Style::default().add_modifier(Modifier::DIM),
                ),
                TodoStatus::InProgress => (
                    "  ● ",
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                TodoStatus::Pending => (
                    "  ☐ ",
                    Style::default().fg(Color::DarkGray),
                    Style::default(),
                ),
            };
            let label = item
                .active_form
                .as_deref()
                .filter(|_| item.status == TodoStatus::InProgress)
                .unwrap_or(item.content.as_str());
            lines.push(Line::from(vec![
                Span::styled(glyph, g_style),
                Span::styled(label.to_string(), text_style),
            ]));
        }
    }
}

fn push_detail_meta_drawer(
    lines: &mut Vec<Line<'static>>,
    app: &App,
    issue: &Issue,
    worker_sess: Option<&AgentSession>,
    now: chrono::DateTime<Utc>,
) {
    let t = app.t();
    let state = app.state();

    if !app.show_detail_meta {
        lines.push(Line::from(Span::styled(
            t.details_collapsed_hint(),
            Style::default().fg(Color::DarkGray),
        )));
        return;
    }

    lines.push(Line::from(Span::styled(
        t.details_expanded_heading(),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));

    if let Some(fields) = &issue.linear_fields {
        lines.push(linear_fields_line(fields, t));
    }

    if !issue.linear_url.trim().is_empty() {
        lines.push(Line::from(vec![
            Span::styled("URL       ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                issue.linear_url.clone(),
                Style::default().fg(Color::DarkGray),
            ),
        ]));
    }

    if let Some(branch) = &issue.branch_name {
        lines.push(Line::from(vec![
            Span::styled("Branch    ", Style::default().fg(Color::DarkGray)),
            Span::styled(branch.clone(), Style::default().fg(Color::Green)),
        ]));
    }

    if issue.is_parent()
        && let Some(ctx) = state.parent_context(&issue.id)
    {
        lines.push(Line::from(vec![
            Span::styled("Parent    ", Style::default().fg(Color::DarkGray)),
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
    }

    if let Some(sess) = worker_sess {
        lines.push(Line::from(phase_stepper_spans(
            sess.progress.phase,
            sess.status,
            t,
        )));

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

        let tools = tool_call_count(sess);
        let mut usage_spans = vec![
            Span::styled(t.label_usage(), Style::default().fg(Color::DarkGray)),
            Span::raw(format!("{} tok", format_tokens(sess.effective_total_tokens()))),
        ];
        if !sess.token_usage.is_zero() {
            usage_spans.extend([
                Span::styled("  cr ", Style::default().fg(Color::Cyan)),
                Span::raw(format_tokens(sess.token_usage.cache_read_input_tokens)),
                Span::styled("  cw ", Style::default().fg(Color::Yellow)),
                Span::raw(format_tokens(sess.token_usage.cache_creation_input_tokens)),
                Span::styled("  out ", Style::default().fg(Color::Green)),
                Span::raw(format_tokens(sess.token_usage.output_tokens)),
                Span::raw("  "),
                Span::styled(
                    format_usd(sess.effective_cost_usd()),
                    Style::default().fg(Color::Yellow),
                ),
            ]);
        }
        if tools > 0 {
            usage_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
            usage_spans.push(Span::raw(t.tools_count(tools)));
        }
        if sess.status == SessionStatus::Running {
            let age = format_activity_age(sess.updated_at, now, t);
            usage_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
            usage_spans.push(Span::styled(age, Style::default().fg(Color::Green)));
        }
        lines.push(Line::from(usage_spans));

        if let Some(wt) = &sess.worktree_path {
            lines.push(Line::from(vec![
                Span::styled(t.label_worktree(), Style::default().fg(Color::DarkGray)),
                Span::styled(wt.clone(), Style::default().fg(Color::Green)),
            ]));
        }

        if !sess.progress.activity_history.is_empty() {
            lines.push(Line::from(vec![
                Span::styled("Velocity  ", Style::default().fg(Color::DarkGray)),
                Span::styled(
                    sparkline_str(&sess.progress.activity_history),
                    Style::default().fg(Color::Cyan),
                ),
            ]));
        }

        if !sess.progress.milestones.is_empty() {
            let mut trail = vec![Span::styled(
                format!("{}  ", t.milestones_title()),
                Style::default().fg(Color::DarkGray),
            )];
            for (idx, ms) in sess
                .progress
                .milestones
                .iter()
                .rev()
                .take(4)
                .rev()
                .enumerate()
            {
                if idx > 0 {
                    trail.push(Span::styled(" → ", Style::default().fg(Color::DarkGray)));
                }
                trail.push(Span::styled(
                    format!("{} ", format_local_hm(ms.timestamp)),
                    Style::default().fg(Color::DarkGray),
                ));
                trail.push(Span::styled(
                    t.session_phase(ms.phase),
                    Style::default().fg(phase_color(ms.phase)),
                ));
            }
            lines.push(Line::from(trail));
        }
    }
}

fn render_logs_tab(frame: &mut Frame, app: &App, issue: &Issue, area: Rect) {
    let t = app.t();
    let state = app.state();
    let now = Utc::now();

    let worker_session = state.latest_worker_session_for_issue(&issue.id);
    let review_session = state.latest_review_session_for_issue(&issue.id);
    let running_parent_session = if issue.is_parent() {
        state.sessions.iter().rev().find(|s| {
            s.issue_id == issue.id
                && s.role == SessionRole::ParentOrchestrator
                && s.status == SessionStatus::Running
        })
    } else {
        None
    };
    let has_sub_issues = state.has_sub_issues(&issue.id);

    // Order sessions chronologically so the newest/running session sits at the bottom where auto-tail lands.
    let active_stream_session = if let Some(ps) = running_parent_session {
        Some((ps, true))
    } else if !has_sub_issues {
        match (review_session, worker_session) {
            (Some(rev), Some(wrk))
                if rev.status == SessionStatus::Running || rev.started_at >= wrk.started_at =>
            {
                Some((rev, false))
            }
            (Some(_), Some(wrk)) => Some((wrk, false)),
            (Some(rev), None) => Some((rev, false)),
            (None, Some(wrk)) => Some((wrk, false)),
            (None, None) => None,
        }
    } else {
        None
    };

    let mut header_lines: Vec<Line> = Vec::new();
    let mut body_lines: Vec<Line> = Vec::new();

    if let Some((sess, is_parent_stream)) = active_stream_session {
        let s_color = session_status_color(sess.status);
        let elapsed = if sess.status == SessionStatus::Running {
            format_elapsed(sess.started_at, now)
        } else {
            format_elapsed(sess.started_at, sess.updated_at)
        };
        let mut status_spans = Vec::new();
        if sess.status == SessionStatus::Running {
            status_spans.push(Span::styled(
                format!("{} ", spinner_char(state.tick_count)),
                Style::default().fg(s_color),
            ));
        }
        if is_parent_stream {
            status_spans.push(Span::styled(
                format!("{}  ", t.parent_running_stream()),
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            status_spans.push(Span::styled(
                t.session_status(sess.status),
                Style::default().fg(s_color).add_modifier(Modifier::BOLD),
            ));
            status_spans.push(Span::raw(format!("  {}%", sess.progress_pct)));
        }
        status_spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
        status_spans.push(Span::raw(elapsed));
        status_spans.push(Span::styled(" · ", Style::default().fg(Color::DarkGray)));
        status_spans.push(Span::styled(
            format!("{} ({})", sess.display_model(), sess.backend.short_label()),
            Style::default().fg(Color::DarkGray),
        ));

        header_lines.push(Line::from(status_spans));

        let secondary = if !is_parent_stream {
            match (review_session, worker_session) {
                (Some(rev), Some(wrk)) if std::ptr::eq(sess, rev) => Some(wrk),
                (Some(rev), Some(wrk)) if std::ptr::eq(sess, wrk) => Some(rev),
                _ => None,
            }
        } else {
            None
        };
        if let Some(prev) = secondary {
            body_lines.push(Line::from(Span::styled(
                format!("{} {}", prev.role.label(), prev.id.0),
                Style::default().fg(Color::DarkGray),
            )));
            for entry in &prev.logs {
                body_lines.push(format_log_line(entry));
            }
            body_lines.push(Line::from(""));
        }
        for entry in &sess.logs {
            body_lines.push(format_log_line(entry));
        }
    } else if has_sub_issues
        || (issue.is_parent() && worker_session.is_none() && review_session.is_none())
    {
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
        header_lines.push(Line::from(Span::styled(
            stream_title,
            Style::default().fg(Color::DarkGray),
        )));
        for ev in state.events.iter().rev().take(60).rev() {
            let match_key = ev.issue_key.as_deref() == Some(issue.key.as_str())
                || sub_ids.iter().any(|sid| {
                    state
                        .issue_by_id(sid)
                        .is_some_and(|si| ev.issue_key.as_deref() == Some(si.key.as_str()))
                });
            if match_key {
                let ev_key = ev.issue_key.as_deref().unwrap_or("-");
                let sub_title = ev
                    .issue_key
                    .as_deref()
                    .filter(|k| *k != issue.key.as_str())
                    .and_then(|k| state.issues.iter().find(|i| i.key == k))
                    .map(|i| i.title.trim())
                    .filter(|s| !s.is_empty());
                let mut spans = vec![
                    Span::styled(
                        format!("{}  ", format_local_hms(ev.timestamp)),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled(format!("{ev_key:<9} "), Style::default().fg(Color::Cyan)),
                ];
                if let Some(title) = sub_title {
                    spans.push(Span::styled(
                        format!("({})  ", fit_display_width(title, 26)),
                        Style::default().fg(Color::DarkGray),
                    ));
                }
                spans.push(Span::raw(ev.message.clone()));
                body_lines.push(Line::from(spans));
            }
        }
    } else {
        let matching_events: Vec<_> = state
            .events
            .iter()
            .rev()
            .filter(|ev| ev.issue_key.as_deref() == Some(issue.key.as_str()))
            .take(60)
            .collect();
        if matching_events.is_empty() {
            body_lines.push(Line::from(Span::styled(
                t.no_logs_yet(),
                Style::default().fg(Color::DarkGray),
            )));
        } else {
            header_lines.push(Line::from(Span::styled(
                t.issue_events(),
                Style::default().fg(Color::DarkGray),
            )));
            for ev in matching_events.into_iter().rev() {
                body_lines.push(Line::from(vec![
                    Span::styled(
                        format!("{}  ", format_local_hms(ev.timestamp)),
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::raw(ev.message.clone()),
                ]));
            }
        }
    }

    let header_height = if header_lines.is_empty() {
        0
    } else {
        (header_lines.len() as u16) + 1
    };
    let (header_area, body_area) = if header_height > 0 && area.height > header_height + 1 {
        let split = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(header_height), Constraint::Min(1)])
            .split(area);
        (Some(split[0]), split[1])
    } else {
        (None, area)
    };

    let body_para = Paragraph::new(body_lines).wrap(Wrap { trim: false });
    let total_wrapped = body_para.line_count(body_area.width) as u16;
    let max_scroll = total_wrapped.saturating_sub(body_area.height);
    app.logs_max_scroll.set(max_scroll);
    let from_bottom = app.logs_scroll_from_bottom.get().min(max_scroll);
    app.logs_scroll_from_bottom.set(from_bottom);
    let scroll_y = max_scroll.saturating_sub(from_bottom);

    if let Some(h_area) = header_area {
        if let Some(first_header) = header_lines.first_mut()
            && (max_scroll > 0
                || active_stream_session.is_some_and(|(s, _)| s.status == SessionStatus::Running))
        {
            first_header.spans.push(Span::raw("  "));
            if from_bottom > 0 {
                first_header.spans.push(Span::styled(
                    t.scrolled_badge(from_bottom),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ));
            } else if active_stream_session.is_some_and(|(s, _)| s.status == SessionStatus::Running)
            {
                first_header.spans.push(Span::styled(
                    t.live_badge(),
                    Style::default()
                        .fg(Color::Green)
                        .add_modifier(Modifier::BOLD),
                ));
            }
        }
        frame.render_widget(Paragraph::new(header_lines), h_area);
    }

    frame.render_widget(body_para.scroll((scroll_y, 0)), body_area);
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
        let parent_issue = state.issue_by_id(parent_id);
        let parent_key = parent_issue.map(|i| i.key.as_str()).unwrap_or("?");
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
        if let Some(parent_title) = parent_issue
            .filter(|p| p.id != issue.id)
            .map(|p| p.title.trim())
            .filter(|s| !s.is_empty())
        {
            lines.push(Line::from(Span::styled(
                parent_title.to_string(),
                Style::default().fg(Color::Gray),
            )));
        }
        lines.push(Line::from(""));
        if !ctx.summary.trim().is_empty() {
            lines.push(Line::from(Span::styled(
                t.summary(),
                Style::default().fg(Color::DarkGray),
            )));
            lines.extend(render_markdown(&ctx.summary, area.width));
            lines.push(Line::from(""));
        }
        if !ctx.plan.is_empty() {
            lines.push(Line::from(Span::styled(
                t.execution_plan(),
                Style::default().fg(Color::DarkGray),
            )));
            for step in &ctx.plan {
                let (badge, badge_style, rest, completed, warning) =
                    if let Some(rest) = step.strip_prefix("[x]") {
                        (
                            "✓ ",
                            Style::default().fg(Color::Green),
                            rest.trim_start(),
                            true,
                            false,
                        )
                    } else if let Some(rest) = step.strip_prefix("[!]") {
                        (
                            "! ",
                            Style::default()
                                .fg(Color::Yellow)
                                .add_modifier(Modifier::BOLD),
                            rest.trim_start(),
                            false,
                            true,
                        )
                    } else if let Some(rest) = step.strip_prefix("[ ]") {
                        (
                            "☐ ",
                            Style::default().fg(Color::DarkGray),
                            rest.trim_start(),
                            false,
                            false,
                        )
                    } else {
                        (
                            "• ",
                            Style::default().fg(Color::Cyan),
                            step.as_str(),
                            false,
                            false,
                        )
                    };
                let first_prefix = vec![Span::raw("  "), Span::styled(badge, badge_style)];
                let cont_prefix = vec![Span::raw("    ")];
                let step_width = prefixed_content_width(&first_prefix, &cont_prefix, area.width);
                let mut rendered = render_markdown(rest, step_width);
                if completed {
                    rendered = add_modifier_to_lines(rendered, Modifier::DIM);
                } else if warning {
                    rendered = tint_plain_spans(rendered, Color::Yellow, Modifier::empty());
                }
                lines.extend(prefix_lines(rendered, first_prefix, cont_prefix));
            }
            lines.push(Line::from(""));
        }
        if !ctx.decisions.is_empty() {
            lines.push(Line::from(Span::styled(
                t.recorded_decisions(),
                Style::default().fg(Color::DarkGray),
            )));
            for d in &ctx.decisions {
                lines.extend(render_markdown_prefixed(
                    d,
                    vec![Span::styled("  · ", Style::default().fg(Color::Cyan))],
                    vec![Span::raw("    ")],
                    area.width,
                ));
            }
            lines.push(Line::from(""));
        }
        if !ctx.messages.is_empty() {
            lines.push(Line::from(Span::styled(
                t.messages_heading(),
                Style::default().fg(Color::DarkGray),
            )));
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
                        format!("  {}  ", format_local_hm(msg.timestamp)),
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

    let para = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total_wrapped = para.line_count(area.width).min(u16::MAX as usize) as u16;
    let max_scroll = total_wrapped.saturating_sub(area.height);
    app.memo_max_scroll.set(max_scroll);
    let scroll_y = app.memo_scroll.get().min(max_scroll);
    app.memo_scroll.set(scroll_y);
    frame.render_widget(para.scroll((scroll_y, 0)), area);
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

    // Concise 1-line diff summary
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
    }
    lines.push(Line::from(meta));

    let conflicts = app.conflicts_for_issue(&issue.id);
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

    let para = Paragraph::new(lines).wrap(Wrap { trim: false });
    let total_wrapped = para.line_count(area.width).min(u16::MAX as usize) as u16;
    let max_scroll = total_wrapped.saturating_sub(area.height);
    app.diff_max_scroll.set(max_scroll);
    let scroll_y = app.diff_scroll.min(max_scroll);
    frame.render_widget(para.scroll((scroll_y, 0)), area);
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
            format!("{}  ", format_local_hms(entry.timestamp)),
            Style::default().fg(Color::DarkGray),
        ),
        Span::styled(format!("{tag:<4}  "), Style::default().fg(color)),
        Span::raw(entry.message.clone()),
    ])
}
