use crate::app::{
    App, AttentionModal, ParentMessageModal, ReviewModal, TextInput, WorkerConfigField,
    WorkerConfigModal,
};
use crate::ui::markdown::render_markdown_indented;
use crate::ui::{parent_state_color, spinner_char};
use kura_core::{AgentBackend, ParentMessageSender, ParentState};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, Padding, Paragraph, Scrollbar, ScrollbarOrientation,
    ScrollbarState, Wrap,
};

pub fn render_attention_modal(frame: &mut Frame, app: &App, modal: &AttentionModal) {
    let area = centered_rect(68, 66, frame.area());
    frame.render_widget(Clear, area);

    let state = app.state();
    let Some(att) = state.attentions.iter().find(|a| a.id == modal.attention_id) else {
        return;
    };
    let issue_key = state
        .issue_by_id(&att.issue_id)
        .map(|i| i.key.as_str())
        .unwrap_or("?");
    let repo_name = state
        .repo_by_id(&att.repo_id)
        .map(|r| r.name.as_str())
        .unwrap_or("?");

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("! {}  ", att.severity.label()),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{issue_key}  ·  {repo_name}"),
                Style::default().fg(Color::DarkGray),
            ),
        ]),
        Line::from(Span::styled(
            att.title.clone(),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(att.question.clone()),
        Line::from(""),
        Line::from(Span::styled(
            att.context.clone(),
            Style::default().add_modifier(Modifier::DIM),
        )),
        Line::from(""),
        Line::from(Span::styled(
            "Options",
            Style::default().fg(Color::DarkGray),
        )),
    ];

    for (idx, opt) in att.options.iter().enumerate() {
        let selected = !modal.custom_mode && modal.selected_option == idx;
        if selected {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("❯ {}. ", idx + 1),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    opt.clone(),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
            ]));
        } else {
            lines.push(Line::from(vec![
                Span::styled(
                    format!("  {}. ", idx + 1),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::raw(opt.clone()),
            ]));
        }
    }

    let outer = Block::default()
        .title(" Human Decision / Approval ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Yellow))
        .padding(Padding::new(3, 3, 1, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    if modal.custom_mode && inner.height >= 6 {
        let sections = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Min(1),    // details + options
                Constraint::Length(1), // "Custom Reply" label
                Constraint::Length(3), // input box
                Constraint::Length(1), // hints
            ])
            .split(inner);

        frame.render_widget(
            Paragraph::new(lines).wrap(Wrap { trim: false }),
            sections[0],
        );
        frame.render_widget(
            Paragraph::new(Line::from(Span::styled(
                "Custom Reply",
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ))),
            sections[1],
        );
        render_single_line_input(frame, sections[2], &modal.custom_input, Color::Cyan);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" send   ", Style::default().fg(Color::DarkGray)),
                Span::styled("ctrl+u", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" clear   ", Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" back to options", Style::default().fg(Color::DarkGray)),
            ])),
            sections[3],
        );
    } else {
        lines.push(Line::from(""));
        lines.push(Line::from(vec![
            Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" select   ", Style::default().fg(Color::DarkGray)),
            Span::styled("1-9 / ⏎", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" submit   ", Style::default().fg(Color::DarkGray)),
            Span::styled("i", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" custom reply   ", Style::default().fg(Color::DarkGray)),
            Span::styled("x", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" dismiss   ", Style::default().fg(Color::DarkGray)),
            Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
        ]));
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    }
}

pub fn render_parent_message_modal(frame: &mut Frame, app: &App, modal: &ParentMessageModal) {
    let area = centered_rect(72, 74, frame.area());
    frame.render_widget(Clear, area);

    let state = app.state();
    let Some(parent) = state.issue_by_id(&modal.parent_id) else {
        return;
    };
    let ctx = state.parent_context(&modal.parent_id);
    let parent_state = ctx.map(|c| c.state).unwrap_or(ParentState::Idle);
    let is_awake = parent_state == ParentState::Awake;
    let border_color = if is_awake {
        Color::Magenta
    } else {
        Color::Cyan
    };

    let outer = Block::default()
        .title(format!(" Message Parent Agent — {} ", parent.key))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(Padding::new(2, 2, 1, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    if inner.width < 10 || inner.height < 8 {
        return;
    }

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // header + divider
            Constraint::Min(4),    // conversation history
            Constraint::Length(3), // input box
            Constraint::Length(1), // keybinding hints
        ])
        .split(inner);

    // 1) Header
    let state_glyph = if is_awake {
        format!("{} ", spinner_char(state.tick_count))
    } else {
        String::new()
    };
    let header_lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{}  ", parent.key),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("{state_glyph}{}", parent_state.label()),
                Style::default()
                    .fg(parent_state_color(parent_state))
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            parent.title.clone(),
            Style::default().fg(Color::DarkGray),
        )),
    ];
    let header_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Length(1)])
        .split(sections[0]);
    frame.render_widget(
        Paragraph::new(header_lines).wrap(Wrap { trim: true }),
        header_chunks[0],
    );
    frame.render_widget(
        Block::default()
            .borders(Borders::TOP)
            .border_style(Style::default().fg(Color::DarkGray)),
        header_chunks[1],
    );

    // 2) Conversation history
    let history_area = sections[1];
    let history_md_width = history_area.width.saturating_sub(2).max(1);
    let mut history_lines: Vec<Line> = Vec::new();
    let messages = ctx.map(|c| c.messages.as_slice()).unwrap_or(&[]);
    if messages.is_empty() && !is_awake {
        history_lines.push(Line::from(Span::styled(
            "No messages yet.",
            Style::default().fg(Color::DarkGray),
        )));
        history_lines.push(Line::from(Span::styled(
            "Send instructions, priority changes, or questions to the Parent Orchestrator.",
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for (idx, msg) in messages.iter().enumerate() {
            if idx > 0 {
                history_lines.push(Line::from(""));
            }
            let (label_color, prefix) = match msg.sender {
                ParentMessageSender::Operator => (Color::Cyan, "You"),
                ParentMessageSender::Parent => (Color::Magenta, "Parent"),
            };
            let mut meta_spans = vec![
                Span::styled(
                    prefix,
                    Style::default()
                        .fg(label_color)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("  {}", msg.timestamp.format("%H:%M")),
                    Style::default().fg(Color::DarkGray),
                ),
            ];
            if msg.sender == ParentMessageSender::Operator && !msg.delivered {
                meta_spans.push(Span::styled(
                    "  (queued)",
                    Style::default().fg(Color::Yellow),
                ));
            }
            history_lines.push(Line::from(meta_spans));
            history_lines.extend(render_markdown_indented(
                &msg.content,
                "  ",
                history_md_width,
            ));
        }
        if is_awake {
            if !messages.is_empty() {
                history_lines.push(Line::from(""));
            }
            history_lines.push(Line::from(vec![
                Span::styled(
                    format!("{} ", spinner_char(state.tick_count)),
                    Style::default()
                        .fg(Color::Magenta)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "Parent orchestrator is evaluating...",
                    Style::default().fg(Color::Magenta),
                ),
            ]));
        }
    }

    let history_paragraph = Paragraph::new(history_lines).wrap(Wrap { trim: false });
    let visible_height = history_area.height;
    let initial_lines = history_paragraph
        .line_count(history_area.width)
        .min(u16::MAX as usize) as u16;
    let show_scrollbar = initial_lines > visible_height && history_area.width > 3;
    let text_area = if show_scrollbar {
        Rect {
            width: history_area.width.saturating_sub(2),
            ..history_area
        }
    } else {
        history_area
    };
    let total_wrapped_lines = if show_scrollbar {
        history_paragraph
            .line_count(text_area.width)
            .min(u16::MAX as usize) as u16
    } else {
        initial_lines
    };
    let max_scroll = total_wrapped_lines.saturating_sub(visible_height);
    modal.sync_scroll_metrics(max_scroll, visible_height);
    let scroll_y = max_scroll.saturating_sub(modal.scroll_offset());
    frame.render_widget(history_paragraph.scroll((scroll_y, 0)), text_area);

    if show_scrollbar {
        let scrollbar_area = Rect {
            x: history_area.x.saturating_add(history_area.width - 1),
            width: 1,
            ..history_area
        };
        let mut scrollbar_state = ScrollbarState::new(usize::from(max_scroll).saturating_add(1))
            .position(usize::from(scroll_y))
            .viewport_content_length(usize::from(visible_height));
        let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .begin_symbol(None)
            .end_symbol(None)
            .track_symbol(Some("│"))
            .track_style(Style::default().fg(Color::DarkGray))
            .thumb_symbol("█")
            .thumb_style(Style::default().fg(border_color));
        frame.render_stateful_widget(scrollbar, scrollbar_area, &mut scrollbar_state);
    }

    // 3) Input box with exact hardware cursor positioning for IME preedit & candidate windows
    render_single_line_input(frame, sections[2], &modal.input, Color::Cyan);

    // 4) Hints bar
    let hints = Line::from(vec![
        Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" send   ", Style::default().fg(Color::DarkGray)),
        Span::styled("↑/↓", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" scroll   ", Style::default().fg(Color::DarkGray)),
        Span::styled("ctrl+u", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" clear   ", Style::default().fg(Color::DarkGray)),
        Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" close", Style::default().fg(Color::DarkGray)),
    ]);
    frame.render_widget(Paragraph::new(hints), sections[3]);
}

pub fn render_review_modal(frame: &mut Frame, app: &App, modal: &ReviewModal) {
    let area = centered_rect(64, 52, frame.area());
    frame.render_widget(Clear, area);

    let state = app.state();
    match modal {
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
            let branch = issue.branch_name.as_deref().unwrap_or("(worktree branch)");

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
                    Span::raw(format!(
                        "{} commit(s) · {} file(s)  ",
                        s.commits_ahead, s.files_changed
                    )),
                    Span::styled(
                        format!("+{}", s.insertions),
                        Style::default().fg(Color::Green),
                    ),
                    Span::raw(" "),
                    Span::styled(format!("-{}", s.deletions), Style::default().fg(Color::Red)),
                ]));
                lines.push(Line::from(""));
            }

            lines.push(Line::from(
                "Ask the Parent Agent to draft the PR title & body (following repo conventions), push the branch, and open a GitHub PR?",
            ));
            lines.push(Line::from(""));

            let options = ["Create Draft PR (recommended)", "Create Ready PR"];
            for (idx, opt) in options.iter().enumerate() {
                if *selected_option == idx {
                    lines.push(Line::from(vec![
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
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {}. ", idx + 1),
                            Style::default().fg(Color::DarkGray),
                        ),
                        Span::raw(*opt),
                    ]));
                }
            }

            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" select   ", Style::default().fg(Color::DarkGray)),
                Span::styled("1-2 / ⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" confirm   ", Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
            ]));

            let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
                Block::default()
                    .title(" Create GitHub Pull Request ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(Color::Cyan))
                    .padding(Padding::new(3, 3, 1, 1)),
            );
            frame.render_widget(p, area);
        }
        ReviewModal::Approve {
            issue_id,
            selected_option,
            warn_no_pr_on_github,
        } => {
            let area = centered_rect(
                66,
                if *warn_no_pr_on_github { 60 } else { 52 },
                frame.area(),
            );
            frame.render_widget(Clear, area);

            let Some(issue) = state.issue_by_id(issue_id) else {
                return;
            };
            let repo = state.repo_by_id(&issue.repo_id);
            let repo_name = repo.map(|r| r.name.as_str()).unwrap_or("?");
            let base = repo.map(|r| r.default_branch.as_str()).unwrap_or("main");
            let branch = issue.branch_name.as_deref().unwrap_or("(branch)");

            let action_desc = if let Some(pr) = &issue.pr_url {
                format!(
                    "Merge GitHub PR ({pr}) via `gh pr merge` (or finish if already merged), \
                     clean up worktree, and mark {} Done.",
                    issue.key
                )
            } else {
                format!(
                    "Merge local branch `{branch}` into `{base}` (strategy: {}), \
                     clean up worktree, and mark {} Done.",
                    app.review_config.local_merge_strategy.label(),
                    issue.key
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
                        "! WARNING: GitHub remote detected, but no PR exists yet.",
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ),
                ]));
                lines.push(Line::from(vec![
                    Span::styled("│ ", Style::default().fg(Color::Yellow)),
                    Span::styled(
                        format!(
                            "Approving now merges directly into local `{base}` without a PR or CI checks."
                        ),
                        Style::default().fg(Color::Yellow),
                    ),
                ]));
                lines.push(Line::from(""));
            }

            lines.push(Line::from(action_desc));
            lines.push(Line::from(""));

            let options: Vec<String> = if *warn_no_pr_on_github {
                vec![
                    format!("Merge locally into `{base}` without PR"),
                    "Create Draft PR instead".into(),
                    "Cancel".into(),
                ]
            } else {
                vec!["Approve & Merge".into(), "Cancel".into()]
            };

            for (idx, opt) in options.iter().enumerate() {
                if *selected_option == idx {
                    let color = match (*warn_no_pr_on_github, idx) {
                        (true, 0) => Color::Yellow,
                        (true, 1) => Color::Cyan,
                        (false, 0) => Color::Green,
                        _ => Color::Cyan,
                    };
                    lines.push(Line::from(vec![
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
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {}. ", idx + 1),
                            Style::default().fg(Color::DarkGray),
                        ),
                        Span::raw(opt.clone()),
                    ]));
                }
            }

            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" select   ", Style::default().fg(Color::DarkGray)),
                Span::styled("1-3 / ⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" confirm   ", Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
            ]));

            let (title, border_color) = if *warn_no_pr_on_github {
                (" Approve Without PR? ", Color::Yellow)
            } else {
                (" Approve & Merge Task ", Color::Green)
            };

            let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
                Block::default()
                    .title(title)
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(border_color))
                    .padding(Padding::new(3, 3, 1, 1)),
            );
            frame.render_widget(p, area);
        }
        ReviewModal::RequestChanges { issue_id, feedback } => {
            let Some(issue) = state.issue_by_id(issue_id) else {
                return;
            };
            let lines = vec![
                Line::from(vec![
                    Span::styled(
                        format!("{}  ", issue.key),
                        Style::default().add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(issue.title.clone(), Style::default().fg(Color::DarkGray)),
                ]),
                Line::from(""),
                Line::from(
                    "Enter review feedback to send back to the worker (resumes via claude --resume):",
                ),
                Line::from(""),
                Line::from(vec![
                    Span::styled("❯ ", Style::default().fg(Color::Yellow)),
                    Span::raw(feedback.clone()),
                    Span::styled("▍", Style::default().fg(Color::Yellow)),
                ]),
                Line::from(""),
                Line::from(vec![
                    Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
                    Span::styled(
                        " send & resume worker   ",
                        Style::default().fg(Color::DarkGray),
                    ),
                    Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                    Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
                ]),
            ];

            let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
                Block::default()
                    .title(" Request Changes ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(Color::Yellow))
                    .padding(Padding::new(3, 3, 1, 1)),
            );
            frame.render_widget(p, area);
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
            let branch = issue.branch_name.as_deref().unwrap_or("(worktree branch)");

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
                        format!(
                            "! Merge conflict with `{base_branch}` in {} file(s):",
                            conflict_files.len()
                        ),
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
                            format!("  … (+{} more)", conflict_files.len() - 6),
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
                    format!(
                        "No local conflict detected against `{base_branch}` right now (useful if the remote PR has conflicts with `origin/{base_branch}`)."
                    ),
                    Style::default().fg(Color::DarkGray),
                )));
                lines.push(Line::from(""));
            }

            let target_ref = if issue.pr_url.is_some() {
                format!("origin/{base_branch}")
            } else {
                base_branch.clone()
            };
            lines.push(Line::from(format!(
                "Resume the worker (`claude --resume`) to merge `{target_ref}` into `{branch}`, resolve conflicts cleanly, run tests, and commit?"
            )));
            lines.push(Line::from(""));

            let options = [
                format!("Ask worker to resolve conflicts against `{target_ref}`"),
                "Cancel".into(),
            ];
            for (idx, opt) in options.iter().enumerate() {
                if *selected_option == idx {
                    let color = if idx == 0 { Color::Yellow } else { Color::Cyan };
                    lines.push(Line::from(vec![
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
                    lines.push(Line::from(vec![
                        Span::styled(
                            format!("  {}. ", idx + 1),
                            Style::default().fg(Color::DarkGray),
                        ),
                        Span::raw(opt.clone()),
                    ]));
                }
            }

            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                Span::styled("j/k", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" select   ", Style::default().fg(Color::DarkGray)),
                Span::styled("1-2 / ⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" confirm   ", Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
            ]));

            let (title, border_color) = if has_conflicts {
                (" Merge Conflict — Ask Worker to Resolve ", Color::Red)
            } else {
                (" Sync Base / Resolve Conflicts ", Color::Yellow)
            };

            let p = Paragraph::new(lines).wrap(Wrap { trim: false }).block(
                Block::default()
                    .title(title)
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(Style::default().fg(border_color))
                    .padding(Padding::new(3, 3, 1, 1)),
            );
            frame.render_widget(p, area);
        }
    }
}

pub fn render_help_modal(frame: &mut Frame) {
    let area = centered_rect(64, 92, frame.area());
    frame.render_widget(Clear, area);

    let bindings = [
        (
            "1-4 / Tab / S-Tab",
            "Switch view (Tree / Inbox / Board / Usage)",
        ),
        ("r / R", "Cycle repo filter / Sync Linear issues"),
        ("b", "Show / hide Backlog issues"),
        ("j / k  (↑ / ↓)", "Move selection"),
        ("gg / G", "Jump to top / bottom"),
        ("Ctrl+d / Ctrl+u", "Move half-page down / up"),
        ("{ / }", "Jump to previous / next parent group"),
        ("Space", "Fold / unfold parent issue group"),
        ("/  (esc)", "Search tasks by key or title (clear)"),
        ("h / l  (← / →)", "Switch detail tab / Board column"),
        ("o / L / m / d", "Jump to Overview / Logs / Memo / Diff"),
        ("J / K", "Scroll Diff tab down / up"),
        (
            "Click / Wheel",
            "Select row, view, or tab / Move or scroll Diff",
        ),
        ("v", "Open external review viewer"),
        ("O", "Open issue in Linear (browser)"),
        ("P", "Create GitHub PR for Sub Issue (manual)"),
        ("C", "Request changes (resume worker with feedback)"),
        ("M", "Ask worker to resolve merge conflicts"),
        ("A", "Approve & merge Sub Issue (PR or local)"),
        ("Enter / a", "Resolve decision (or start Ready parent)"),
        ("x", "Dismiss pending attention notification"),
        ("T", "Move Backlog issue to Todo"),
        ("s", "Start selected issue (parent or sub-issue)"),
        ("w", "Wake parent orchestrator (one-shot)"),
        ("c", "Message parent orchestrator agent"),
        ("p", "Pause / resume selected worker"),
        ("t", "Attach to worker's agent session"),
        ("W", "Switch worker harness, model, and effort"),
        ("Q / Ctrl+C", "Quit"),
    ];

    let mut lines = vec![
        Line::from(vec![
            Span::styled("◈ ", Style::default().fg(Color::Cyan)),
            Span::styled(
                "kura — Keybindings",
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(""),
    ];

    for (key, desc) in bindings {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{key:<18}"),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(desc, Style::default().fg(Color::DarkGray)),
        ]));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" or ", Style::default().fg(Color::DarkGray)),
        Span::styled("?", Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(" to close", Style::default().fg(Color::DarkGray)),
    ]));

    let p = Paragraph::new(lines).block(
        Block::default()
            .title(" Help ")
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(Style::default().fg(Color::Cyan))
            .padding(Padding::new(3, 3, 1, 1)),
    );
    frame.render_widget(p, area);
}

pub fn render_worker_config_modal(frame: &mut Frame, app: &App, modal: &WorkerConfigModal) {
    let area = centered_rect(68, 60, frame.area());
    frame.render_widget(Clear, area);

    let settings = &app.state().worker_settings;
    let border_color = if settings.overridden {
        Color::Yellow
    } else {
        Color::Cyan
    };

    let outer = Block::default()
        .title(" Worker Settings (Runtime Override) ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(Padding::new(3, 3, 1, 1));
    let inner = outer.inner(area);
    frame.render_widget(outer, area);

    if inner.width < 20 || inner.height < 11 {
        return;
    }

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2), // description
            Constraint::Length(2), // harness row
            Constraint::Length(1), // gap
            Constraint::Length(1), // model label
            Constraint::Length(3), // model input box
            Constraint::Length(1), // gap
            Constraint::Length(2), // effort row
            Constraint::Min(0),    // spacer
            Constraint::Length(1), // hints
        ])
        .split(inner);

    // Description / current status
    let status_badge = if settings.overridden {
        Span::styled(
            format!("Active override: {}", settings.compact_label()),
            Style::default().fg(Color::Yellow),
        )
    } else {
        Span::styled(
            format!("Using config.toml defaults ({})", settings.compact_label()),
            Style::default().fg(Color::DarkGray),
        )
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(Span::styled(
                "Applies to newly dispatched workers without editing config.toml.",
                Style::default().fg(Color::DarkGray),
            )),
            Line::from(status_badge),
        ]),
        sections[0],
    );

    // 1) Harness selector
    let harness_focused = modal.field == WorkerConfigField::Harness;
    let mut harness_spans = vec![Span::styled(
        if harness_focused {
            "❯ Harness  "
        } else {
            "  Harness  "
        },
        if harness_focused {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::DarkGray)
        },
    )];
    for (idx, backend) in AgentBackend::LIVE_HARNESSES.iter().enumerate() {
        if idx > 0 {
            harness_spans.push(Span::raw("  "));
        }
        let selected = idx == modal.harness_idx;
        if selected {
            let color = if harness_focused {
                Color::Cyan
            } else {
                Color::White
            };
            harness_spans.push(Span::styled(
                format!("[{}]", backend.label()),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ));
        } else {
            harness_spans.push(Span::styled(
                backend.label(),
                Style::default().fg(Color::DarkGray),
            ));
        }
    }
    frame.render_widget(
        Paragraph::new(vec![Line::from(""), Line::from(harness_spans)]),
        sections[1],
    );

    // 2) Model input
    let model_focused = modal.field == WorkerConfigField::Model;
    let model_label = Line::from(vec![
        Span::styled(
            if model_focused {
                "❯ Model  "
            } else {
                "  Model  "
            },
            if model_focused {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::DarkGray)
            },
        ),
        Span::styled(
            "(empty = CLI default)",
            Style::default().fg(Color::DarkGray),
        ),
    ]);
    frame.render_widget(Paragraph::new(model_label), sections[3]);

    if model_focused {
        render_single_line_input(frame, sections[4], &modal.model_input, Color::Cyan);
    } else {
        let shown = if modal.model_input.value.trim().is_empty() {
            Span::styled("(CLI default)", Style::default().fg(Color::DarkGray))
        } else {
            Span::raw(modal.model_input.value.clone())
        };
        let box_widget = Paragraph::new(Line::from(vec![Span::raw("  "), shown])).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(Color::DarkGray))
                .padding(Padding::horizontal(1)),
        );
        frame.render_widget(box_widget, sections[4]);
    }

    // 3) Effort selector
    let effort_focused = modal.field == WorkerConfigField::Effort;
    let mut effort_spans = vec![Span::styled(
        if effort_focused {
            "❯ Effort   "
        } else {
            "  Effort   "
        },
        if effort_focused {
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::DarkGray)
        },
    )];
    for (idx, opt) in modal.effort_options.iter().enumerate() {
        if idx > 0 {
            effort_spans.push(Span::raw("  "));
        }
        let label = opt.as_deref().unwrap_or("default");
        let selected = idx == modal.effort_idx;
        if selected {
            let color = if effort_focused {
                Color::Cyan
            } else {
                Color::White
            };
            effort_spans.push(Span::styled(
                format!("[{label}]"),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            ));
        } else {
            effort_spans.push(Span::styled(label, Style::default().fg(Color::DarkGray)));
        }
    }
    frame.render_widget(Paragraph::new(Line::from(effort_spans)), sections[6]);

    // Hints
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("↑/↓/Tab", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" field   ", Style::default().fg(Color::DarkGray)),
            Span::styled("←/→", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" select   ", Style::default().fg(Color::DarkGray)),
            Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" apply   ", Style::default().fg(Color::DarkGray)),
            Span::styled("ctrl+r", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" reset   ", Style::default().fg(Color::DarkGray)),
            Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
        ])),
        sections[8],
    );
}

/// Renders a single-line text input box with CJK-safe char-boundary horizontal windowing
/// and positions the real terminal hardware cursor at the exact insertion point so OS/terminal
/// IME preedit text and conversion candidate popups anchor accurately inside the box.
fn render_single_line_input(frame: &mut Frame, area: Rect, input: &TextInput, border_color: Color) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.width < 3 || inner.height == 0 {
        return;
    }

    const PROMPT: &str = "❯ ";
    let prompt_width = Span::raw(PROMPT).width();
    let avail_width = usize::from(inner.width).saturating_sub(prompt_width);
    // Reserve 1 cell so the hardware cursor always stays strictly inside `inner`.
    let max_before_width = avail_width.saturating_sub(1);

    let (before, after) = input.split_at_cursor();

    // Advance on whole char boundaries so double-width CJK chars are never split in half.
    let mut visible_before = before;
    while Span::raw(visible_before).width() > max_before_width {
        let mut chars = visible_before.chars();
        if chars.next().is_none() {
            break;
        }
        visible_before = chars.as_str();
    }
    let visible_before_width = Span::raw(visible_before).width();

    // Truncate `after` on whole char boundaries to fit the remaining width cleanly.
    let remaining = avail_width.saturating_sub(visible_before_width);
    let mut after_end = 0;
    let mut after_width = 0;
    for (idx, ch) in after.char_indices() {
        let mut buf = [0u8; 4];
        let ch_str: &str = ch.encode_utf8(&mut buf);
        let ch_w = Span::raw(ch_str).width();
        if after_width + ch_w > remaining {
            break;
        }
        after_width += ch_w;
        after_end = idx + ch.len_utf8();
    }
    let visible_after = &after[..after_end];

    let line = Line::from(vec![
        Span::styled(
            PROMPT,
            Style::default()
                .fg(border_color)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(visible_before.to_string()),
        Span::raw(visible_after.to_string()),
    ]);
    frame.render_widget(Paragraph::new(line), inner);

    let cursor_x = inner
        .x
        .saturating_add((prompt_width + visible_before_width) as u16)
        .min(inner.x.saturating_add(inner.width.saturating_sub(1)));
    frame.set_cursor_position(Position::new(cursor_x, inner.y));
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}
