#![allow(unused_imports)]
use super::{centered_rect, modal_padding, register_modal_chrome, render_single_line_input};
use crate::app::{
    App, AttentionModal, NotificationsModal, ParentMessageModal, ReviewMenuAction, ReviewModal,
    TextInput, WorkerConfigField, WorkerConfigModal,
};
use crate::mouse::MouseTarget;
use crate::notification::NotificationLevel;
use crate::ui::markdown::render_markdown_indented;
use crate::ui::{parent_state_color, push_hit, spinner_char};
use kura_core::{AgentBackend, ParentMessageSender, ParentState};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation,
    ScrollbarState, Wrap,
};

#[allow(clippy::too_many_arguments)]
fn render_option_modal<'a>(
    frame: &mut Frame,
    app: &App,
    area: Rect,
    title: &str,
    border_color: Color,
    header_lines: Vec<Line<'a>>,
    option_lines: Vec<Line<'a>>,
    hint_line: Line<'a>,
) {
    let outer = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(modal_padding(area, 3, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);
    register_modal_chrome(frame, app, area);

    if inner.width < 8 || inner.height < 3 {
        return;
    }

    let opt_count = option_lines.len() as u16;
    let opt_h = opt_count.min(inner.height.saturating_sub(2).max(1));
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(1),
            Constraint::Length(opt_h),
            Constraint::Length(1),
        ])
        .split(inner);

    let header_para = Paragraph::new(header_lines).wrap(Wrap { trim: false });
    let total = header_para
        .line_count(sections[0].width)
        .min(u16::MAX as usize) as u16;
    let max_scroll = total.saturating_sub(sections[0].height);
    app.modal_max_scroll.set(max_scroll);
    let scroll_y = app.modal_scroll.get().min(max_scroll);
    app.modal_scroll.set(scroll_y);
    frame.render_widget(header_para.scroll((scroll_y, 0)), sections[0]);

    for idx in 0..option_lines.len() {
        let y = sections[1].y.saturating_add(idx as u16);
        if y >= sections[1].bottom() {
            break;
        }
        push_hit(
            app,
            sections[1],
            Rect::new(sections[1].x, y, sections[1].width, 1),
            MouseTarget::ReviewModalOption(idx),
        );
    }
    frame.render_widget(Paragraph::new(option_lines), sections[1]);
    frame.render_widget(Paragraph::new(hint_line), sections[2]);
}

pub fn render_review_modal(frame: &mut Frame, app: &App, modal: &ReviewModal) {
    let area = centered_rect(64, 52, frame.area());
    frame.render_widget(Clear, area);

    let state = app.state();
    let t = app.t();
    match modal {
        ReviewModal::Menu {
            issue_id,
            actions,
            selected_option,
        } => {
            let Some(issue) = state.issue_by_id(issue_id) else {
                return;
            };
            let conflicts = app.conflicts_for_issue(issue_id);
            let has_conflicts = !conflicts.is_empty();
            let area = centered_rect(66, if has_conflicts { 62 } else { 54 }, frame.area());
            frame.render_widget(Clear, area);

            let repo = state.repo_by_id(&issue.repo_id);
            let repo_name = repo.map(|r| r.name.as_str()).unwrap_or("?");
            let base = repo.map(|r| r.default_branch.as_str()).unwrap_or("main");
            let branch = issue
                .branch_name
                .as_deref()
                .unwrap_or_else(|| t.worktree_branch_placeholder());

            let mut lines = vec![
                Line::from(vec![
                    Span::styled(
                        format!("{}  ", issue.key),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{repo_name}  ·  {branch} → {base}"),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]),
                Line::from(Span::styled(
                    issue.title.clone(),
                    Style::default().add_modifier(Modifier::BOLD),
                )),
            ];

            if let Some(pr) = &issue.pr_url {
                lines.push(Line::from(Span::styled(
                    pr.clone(),
                    Style::default().fg(Color::Cyan),
                )));
            }

            if let Some(s) = &issue.review_summary {
                lines.push(Line::from(vec![
                    Span::raw(t.commits_and_files(s.commits_ahead, s.files_changed)),
                    Span::styled(
                        format!("+{}", s.insertions),
                        Style::default().fg(Color::Green),
                    ),
                    Span::raw(" "),
                    Span::styled(format!("-{}", s.deletions), Style::default().fg(Color::Red)),
                ]));
            }

            lines.push(Line::from(""));

            if has_conflicts {
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(Color::Red)),
                    Span::styled(
                        t.modal_conflict_files_header(base, conflicts.len()),
                        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                    ),
                ]));
                for file in conflicts.iter().take(3) {
                    lines.push(Line::from(vec![
                        Span::styled("│ ", Style::default().fg(Color::Red)),
                        Span::styled(format!("  · {file}"), Style::default().fg(Color::Yellow)),
                    ]));
                }
                if conflicts.len() > 3 {
                    lines.push(Line::from(vec![
                        Span::styled("│ ", Style::default().fg(Color::Red)),
                        Span::styled(
                            format!("  … {}", t.more_items(conflicts.len() - 3)),
                            Style::default().fg(Color::DarkGray),
                        ),
                    ]));
                }
                lines.push(Line::from(""));
            }

            lines.push(Line::from(Span::styled(
                t.modal_review_menu_prompt(),
                Style::default().fg(Color::DarkGray),
            )));

            let mut option_lines = Vec::with_capacity(actions.len());
            for (idx, action) in actions.iter().enumerate() {
                let (label, accent) = match action {
                    ReviewMenuAction::ViewDiff => (t.review_menu_view_diff(), Color::Cyan),
                    ReviewMenuAction::OpenViewer => (
                        if issue.pr_url.is_some() {
                            t.review_menu_open_pr()
                        } else {
                            t.review_menu_open_viewer()
                        },
                        Color::Cyan,
                    ),
                    ReviewMenuAction::ResolveConflicts => {
                        (t.review_menu_resolve_conflicts(), Color::Yellow)
                    }
                    ReviewMenuAction::CreatePr => (t.review_menu_create_pr(), Color::Cyan),
                    ReviewMenuAction::RunReview => (t.review_menu_run_review(), Color::Magenta),
                    ReviewMenuAction::RequestChanges => {
                        (t.review_menu_request_changes(), Color::Yellow)
                    }
                    ReviewMenuAction::Approve => (t.review_menu_approve(), Color::Green),
                };
                let shortcut = action.shortcut_key();

                if *selected_option == idx {
                    option_lines.push(Line::from(vec![
                        Span::styled(
                            format!("❯ {}. ", idx + 1),
                            Style::default().fg(accent).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            label,
                            Style::default().fg(accent).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            format!("  [{shortcut}]"),
                            Style::default().fg(Color::DarkGray),
                        ),
                    ]));
                } else {
                    option_lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {}. ", idx + 1),
                            Style::default().fg(Color::DarkGray),
                        ),
                        Span::raw(label),
                        Span::styled(
                            format!("  [{shortcut}]"),
                            Style::default().fg(Color::DarkGray),
                        ),
                    ]));
                }
            }

            let num_hint = if actions.len() <= 1 {
                "1 / ⏎".to_string()
            } else {
                format!("1-{} / ⏎", actions.len())
            };
            let hint_line = Line::from(vec![
                Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_select(), Style::default().fg(Color::DarkGray)),
                Span::styled(num_hint, Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_run(), Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_cancel(), Style::default().fg(Color::DarkGray)),
            ]);

            let border_color = if has_conflicts {
                Color::Red
            } else {
                Color::Cyan
            };
            render_option_modal(
                frame,
                app,
                area,
                t.modal_review_menu_title(),
                border_color,
                lines,
                option_lines,
                hint_line,
            );
        }
        ReviewModal::CreatePr {
            issue_id,
            selected_option,
        } => {
            let Some(issue) = state.issue_by_id(issue_id) else {
                return;
            };
            let repo = state.repo_by_id(&issue.repo_id);
            let repo_name = repo.map(|r| r.name.as_str()).unwrap_or("?");
            let base = repo.map(|r| r.default_branch.as_str()).unwrap_or("main");
            let branch = issue
                .branch_name
                .as_deref()
                .unwrap_or_else(|| t.worktree_branch_placeholder());

            let mut lines = vec![
                Line::from(vec![
                    Span::styled(
                        format!("{}  ", issue.key),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{repo_name}  ·  {branch} → {base}"),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]),
                Line::from(Span::styled(
                    issue.title.clone(),
                    Style::default().add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
            ];

            if let Some(s) = &issue.review_summary {
                lines.push(Line::from(vec![
                    Span::raw(t.commits_and_files(s.commits_ahead, s.files_changed)),
                    Span::styled(
                        format!("+{}", s.insertions),
                        Style::default().fg(Color::Green),
                    ),
                    Span::raw(" "),
                    Span::styled(format!("-{}", s.deletions), Style::default().fg(Color::Red)),
                ]));
                lines.push(Line::from(""));
            }

            lines.push(Line::from(t.modal_create_pr_prompt()));

            let options = t.modal_create_pr_options();
            let mut option_lines = Vec::with_capacity(options.len());
            for (idx, opt) in options.iter().enumerate() {
                if *selected_option == idx {
                    option_lines.push(Line::from(vec![
                        Span::styled(
                            format!("❯ {}. ", idx + 1),
                            Style::default()
                                .fg(Color::Cyan)
                                .add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            *opt,
                            Style::default()
                                .fg(Color::Cyan)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ]));
                } else {
                    option_lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {}. ", idx + 1),
                            Style::default().fg(Color::DarkGray),
                        ),
                        Span::raw(*opt),
                    ]));
                }
            }

            let hint_line = Line::from(vec![
                Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_select(), Style::default().fg(Color::DarkGray)),
                Span::styled("1-2 / ⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_confirm(), Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_cancel(), Style::default().fg(Color::DarkGray)),
            ]);

            render_option_modal(
                frame,
                app,
                area,
                t.modal_create_pr_title(),
                Color::Cyan,
                lines,
                option_lines,
                hint_line,
            );
        }
        ReviewModal::Approve {
            issue_id,
            selected_option,
            warn_no_pr_on_github,
        } => {
            let Some(issue) = state.issue_by_id(issue_id) else {
                return;
            };
            let has_no_changes = issue.has_no_changes_for_pr();
            let is_team_review = !has_no_changes
                && state.repo_review_owner(&issue.repo_id) == kura_core::ReviewOwner::Team;
            let area = centered_rect(
                66,
                if *warn_no_pr_on_github || is_team_review {
                    60
                } else {
                    52
                },
                frame.area(),
            );
            frame.render_widget(Clear, area);

            let repo = state.repo_by_id(&issue.repo_id);
            let repo_name = repo.map(|r| r.name.as_str()).unwrap_or("?");
            let base = repo.map(|r| r.default_branch.as_str()).unwrap_or("main");
            let branch = issue
                .branch_name
                .as_deref()
                .unwrap_or_else(|| t.branch_placeholder());

            let action_desc = if let Some(pr) = &issue.pr_url {
                t.modal_approve_pr_desc(pr, &issue.key)
            } else if has_no_changes {
                t.modal_approve_no_changes_desc(&issue.key)
            } else {
                t.modal_approve_local_desc(
                    branch,
                    base,
                    app.review_config.local_merge_strategy.label(),
                    &issue.key,
                )
            };

            let mut lines = vec![
                Line::from(vec![
                    Span::styled(
                        format!("{}  ", issue.key),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(repo_name, Style::default().fg(Color::DarkGray)),
                ]),
                Line::from(Span::styled(
                    issue.title.clone(),
                    Style::default().add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
            ];

            if *warn_no_pr_on_github {
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(Color::Yellow)),
                    Span::styled(
                        t.modal_approve_no_pr_warn_title(),
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]));
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(Color::Yellow)),
                    Span::styled(
                        t.modal_approve_no_pr_warn_body(base),
                        Style::default().fg(Color::Yellow),
                    ),
                ]));
                lines.push(Line::from(""));
            }

            if is_team_review {
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(Color::Cyan)),
                    Span::styled(
                        t.modal_approve_team_review_note(),
                        Style::default().fg(Color::Cyan),
                    ),
                ]));
                lines.push(Line::from(""));
            }

            lines.push(Line::from(action_desc));

            let options = t.modal_approve_options(*warn_no_pr_on_github, base);
            let mut option_lines = Vec::with_capacity(options.len());
            for (idx, opt) in options.iter().enumerate() {
                if *selected_option == idx {
                    let color = match (*warn_no_pr_on_github, idx) {
                        (true, 0) => Color::Yellow,
                        (true, 1) => Color::Cyan,
                        (false, 0) => Color::Green,
                        _ => Color::Cyan,
                    };
                    option_lines.push(Line::from(vec![
                        Span::styled(
                            format!("❯ {}. ", idx + 1),
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            opt.clone(),
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                } else {
                    option_lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {}. ", idx + 1),
                            Style::default().fg(Color::DarkGray),
                        ),
                        Span::raw(opt.clone()),
                    ]));
                }
            }

            let hint_line = Line::from(vec![
                Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_select(), Style::default().fg(Color::DarkGray)),
                Span::styled("1-3 / ⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_confirm(), Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_cancel(), Style::default().fg(Color::DarkGray)),
            ]);

            let (title, border_color) = if *warn_no_pr_on_github {
                (t.modal_approve_without_pr_title(), Color::Yellow)
            } else {
                (t.modal_approve_title(), Color::Green)
            };

            render_option_modal(
                frame,
                app,
                area,
                title,
                border_color,
                lines,
                option_lines,
                hint_line,
            );
        }
        ReviewModal::RequestChanges { issue_id, feedback } => {
            let Some(issue) = state.issue_by_id(issue_id) else {
                return;
            };
            let outer = Block::default()
                .title(t.modal_request_changes_title())
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::Yellow))
                .padding(modal_padding(area, 3, 1));
            let inner = outer.inner(area);
            frame.render_widget(outer, area);
            register_modal_chrome(frame, app, area);

            if inner.width < 8 || inner.height < 5 {
                return;
            }

            let sections = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Min(2),
                    Constraint::Length(3),
                    Constraint::Length(1),
                ])
                .split(inner);

            let header = vec![
                Line::from(vec![
                    Span::styled(
                        format!("{}  ", issue.key),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(issue.title.clone(), Style::default().fg(Color::DarkGray)),
                ]),
                Line::from(""),
                Line::from(t.modal_request_changes_prompt()),
            ];
            frame.render_widget(
                Paragraph::new(header).wrap(Wrap { trim: false }),
                sections[0],
            );

            let mut input = TextInput::new();
            input.insert_str(feedback);
            render_single_line_input(frame, sections[1], &input, Color::Yellow);

            let hints = Line::from(vec![
                Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(
                    t.hint_send_resume_worker(),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_cancel(), Style::default().fg(Color::DarkGray)),
            ]);
            frame.render_widget(Paragraph::new(hints), sections[2]);
        }
        ReviewModal::ResolveConflicts {
            issue_id,
            base_branch,
            conflict_files,
            trigger_error,
            selected_option,
        } => {
            let has_conflicts = !conflict_files.is_empty() || trigger_error.is_some();
            let area = centered_rect(68, if has_conflicts { 62 } else { 52 }, frame.area());
            frame.render_widget(Clear, area);

            let Some(issue) = state.issue_by_id(issue_id) else {
                return;
            };
            let repo = state.repo_by_id(&issue.repo_id);
            let repo_name = repo.map(|r| r.name.as_str()).unwrap_or("?");
            let branch = issue
                .branch_name
                .as_deref()
                .unwrap_or_else(|| t.worktree_branch_placeholder());

            let mut lines = vec![
                Line::from(vec![
                    Span::styled(
                        format!("{}  ", issue.key),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(
                        format!("{repo_name}  ·  {branch} ← {base_branch}"),
                        Style::default().fg(Color::DarkGray),
                    ),
                ]),
                Line::from(Span::styled(
                    issue.title.clone(),
                    Style::default().add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
            ];

            if !conflict_files.is_empty() {
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(Color::Red)),
                    Span::styled(
                        t.modal_conflict_files_header(base_branch, conflict_files.len()),
                        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                    ),
                ]));
                for file in conflict_files.iter().take(6) {
                    lines.push(Line::from(vec![
                        Span::styled("│ ", Style::default().fg(Color::Red)),
                        Span::styled(format!("  · {file}"), Style::default().fg(Color::Yellow)),
                    ]));
                }
                if conflict_files.len() > 6 {
                    lines.push(Line::from(vec![
                        Span::styled("│ ", Style::default().fg(Color::Red)),
                        Span::styled(
                            format!("  … {}", t.more_items(conflict_files.len() - 6)),
                            Style::default().fg(Color::DarkGray),
                        ),
                    ]));
                }
                lines.push(Line::from(""));
            } else if let Some(err) = trigger_error {
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(Color::Red)),
                    Span::styled(
                        err.clone(),
                        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                    ),
                ]));
                lines.push(Line::from(""));
            } else {
                lines.push(Line::from(Span::styled(
                    t.modal_no_local_conflict(base_branch),
                    Style::default().fg(Color::DarkGray),
                )));
                lines.push(Line::from(""));
            }

            let target_ref = if issue.pr_url.is_some() {
                format!("origin/{base_branch}")
            } else {
                base_branch.clone()
            };
            lines.push(Line::from(
                t.modal_resolve_conflicts_prompt(&target_ref, branch),
            ));

            let options = t.modal_resolve_conflicts_options(&target_ref);
            let mut option_lines = Vec::with_capacity(options.len());
            for (idx, opt) in options.iter().enumerate() {
                if *selected_option == idx {
                    let color = if idx == 0 { Color::Yellow } else { Color::Cyan };
                    option_lines.push(Line::from(vec![
                        Span::styled(
                            format!("❯ {}. ", idx + 1),
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        ),
                        Span::styled(
                            opt.clone(),
                            Style::default().fg(color).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                } else {
                    option_lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {}. ", idx + 1),
                            Style::default().fg(Color::DarkGray),
                        ),
                        Span::raw(opt.clone()),
                    ]));
                }
            }

            let hint_line = Line::from(vec![
                Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_select(), Style::default().fg(Color::DarkGray)),
                Span::styled("1-2 / ⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_confirm(), Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(t.hint_cancel(), Style::default().fg(Color::DarkGray)),
            ]);

            let border_color = if has_conflicts {
                Color::Red
            } else {
                Color::Yellow
            };

            render_option_modal(
                frame,
                app,
                area,
                t.modal_conflict_title(has_conflicts),
                border_color,
                lines,
                option_lines,
                hint_line,
            );
        }
    }
}
