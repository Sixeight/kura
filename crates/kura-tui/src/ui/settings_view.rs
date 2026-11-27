use crate::app::App;
use crate::mouse::MouseTarget;
use crate::settings::{SettingsField, SettingsPaneFocus, SettingsSection};
use crate::ui::helpers::render_model_picker_list;
use crate::ui::modal::render_single_line_input;
use crate::ui::{push_hit, sticky_scroll};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph, Wrap};

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    if app.is_compact() {
        let vertical = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(6)])
            .split(area);
        render_compact_status_bar(frame, app, vertical[0]);
        if app.settings.focus == SettingsPaneFocus::Sections && !app.settings.is_editing() {
            render_sections_pane(frame, app, vertical[1]);
        } else {
            render_fields_pane(frame, app, vertical[1]);
        }
        return;
    }

    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .spacing(1)
        .constraints([Constraint::Length(3), Constraint::Min(8)])
        .split(area);

    render_status_bar(frame, app, vertical[0]);

    let body = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([Constraint::Length(26), Constraint::Min(30)])
        .split(vertical[1]);

    render_sections_pane(frame, app, body[0]);
    render_fields_pane(frame, app, body[1]);
}

fn render_compact_status_bar(frame: &mut Frame, app: &App, area: Rect) {
    let s = &app.settings;
    let status = if s.is_dirty() {
        Span::styled(
            "● unsaved (S save)",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )
    } else if s.config_path.is_some() {
        Span::styled("✓ config.toml", Style::default().fg(Color::Green))
    } else {
        Span::styled("demo", Style::default().fg(Color::DarkGray))
    };
    let line = Line::from(vec![
        Span::styled("Settings  ", Style::default().add_modifier(Modifier::BOLD)),
        status,
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn render_status_bar(frame: &mut Frame, app: &App, area: Rect) {
    let s = &app.settings;
    let path_label = s
        .config_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "(demo mode — changes stay in memory)".into());

    let left = Line::from(vec![
        Span::styled("config  ", Style::default().fg(Color::DarkGray)),
        Span::styled(path_label, Style::default().fg(Color::Cyan)),
    ]);

    let restart_notes = s.restart_required_changes();
    let mut right_spans = Vec::new();
    if s.is_dirty() {
        right_spans.push(Span::styled(
            "● unsaved changes",
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
        if !restart_notes.is_empty() {
            right_spans.push(Span::styled("  ·  ", Style::default().fg(Color::DarkGray)));
            right_spans.push(Span::styled(
                format!("restart needed: {}", restart_notes.join(", ")),
                Style::default().fg(Color::Red),
            ));
        }
    } else if s.config_path.is_some() {
        right_spans.push(Span::styled(
            "✓ synced with config.toml",
            Style::default().fg(Color::Green),
        ));
    } else {
        right_spans.push(Span::styled("demo", Style::default().fg(Color::DarkGray)));
    }

    let block = Block::default()
        .title(" Settings ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(if s.is_dirty() {
            Color::Yellow
        } else {
            Color::DarkGray
        }))
        .padding(Padding::horizontal(2));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let right_line = Line::from(right_spans);
    let right_w = (right_line.width() as u16).min(inner.width);
    let cols = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Fill(1), Constraint::Length(right_w)])
        .split(inner);

    frame.render_widget(Paragraph::new(left), cols[0]);
    frame.render_widget(
        Paragraph::new(right_line).alignment(Alignment::Right),
        cols[1],
    );
}

fn render_sections_pane(frame: &mut Frame, app: &App, area: Rect) {
    let s = &app.settings;
    let focused = s.focus == SettingsPaneFocus::Sections && !s.is_editing();
    let border_color = if focused {
        Color::Cyan
    } else {
        Color::DarkGray
    };

    let block = Block::default()
        .title(" Sections ")
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(Padding::new(1, 1, 1, 0));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut lines = Vec::new();
    for (idx, section) in SettingsSection::ALL.iter().enumerate() {
        let selected = idx == s.section_idx;
        let dirty = s.section_is_dirty(*section);

        let prefix = if selected { "❯ " } else { "  " };
        let mut spans = vec![
            Span::styled(
                prefix,
                if selected {
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::DarkGray)
                },
            ),
            Span::styled(
                section.title(),
                if selected {
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                },
            ),
        ];

        match section {
            SettingsSection::Repositories => {
                spans.push(Span::styled(
                    format!(" ({})", s.draft.repos.len()),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            SettingsSection::Linear if !s.draft.linear.workspaces.is_empty() => {
                spans.push(Span::styled(
                    format!(" (+{})", s.draft.linear.workspaces.len()),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            SettingsSection::Heartbeat if s.draft.heartbeat.enabled => {
                spans.push(Span::styled(" ●", Style::default().fg(Color::Green)));
            }
            SettingsSection::Knowledge if s.draft.knowledge.enabled => {
                spans.push(Span::styled(" ●", Style::default().fg(Color::Green)));
            }
            SettingsSection::Sandbox
                if s.draft.sandbox.backend != kura_core::SandboxBackendKind::None =>
            {
                spans.push(Span::styled(" ●", Style::default().fg(Color::Green)));
            }
            _ => {}
        }

        if dirty {
            spans.push(Span::styled(
                " *",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ));
        }

        let row_y = inner.y + idx as u16;
        if row_y < inner.bottom() {
            push_hit(
                app,
                inner,
                Rect::new(inner.x, row_y, inner.width, 1),
                MouseTarget::SettingsSection(idx),
            );
        }
        lines.push(Line::from(spans));
    }

    frame.render_widget(Paragraph::new(lines), inner);
}

fn render_fields_pane(frame: &mut Frame, app: &App, area: Rect) {
    let s = &app.settings;
    let section = s.current_section();
    let fields = s.current_fields();
    let focused = s.focus == SettingsPaneFocus::Fields || s.is_editing();
    let border_color = if s.is_editing() {
        Color::Yellow
    } else if focused {
        Color::Cyan
    } else {
        Color::DarkGray
    };

    let compact = app.is_compact();
    let back_label = format!(" {} ", app.t().compact_back());
    let title = if compact {
        Line::from(vec![
            Span::styled(
                back_label.clone(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("· ", Style::default().fg(Color::DarkGray)),
            Span::styled(section.title(), Style::default().add_modifier(Modifier::BOLD)),
            Span::raw(" "),
        ])
    } else {
        Line::from(format!(" {}  {} ", section.title(), section.table_hint()))
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(if compact {
            Padding::new(1, 1, 0, 0)
        } else {
            Padding::new(2, 2, 1, 1)
        });
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if compact {
        let back_w = Span::raw(&back_label).width() as u16;
        push_hit(
            app,
            area,
            Rect::new(area.x + 1, area.y, back_w, 1),
            MouseTarget::CompactSettingsBack,
        );
    }

    if inner.width < 10 || inner.height < 4 {
        return;
    }

    let is_model_picker = s.editing.as_ref().is_some_and(|e| e.picker.is_some());
    let detail_height = if is_model_picker {
        13.min(inner.height.saturating_sub(4)).max(7)
    } else if s.is_editing() {
        7
    } else {
        4
    };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(3),
            Constraint::Length(1),
            Constraint::Length(detail_height),
        ])
        .split(inner);

    push_hit(app, inner, chunks[0], MouseTarget::SettingsFieldList);

    if fields.is_empty() {
        let empty = Paragraph::new(vec![
            Line::from(Span::styled(
                "No repositories configured.",
                Style::default().fg(Color::DarkGray),
            )),
            Line::from(vec![
                Span::styled("Press ", Style::default().fg(Color::DarkGray)),
                Span::styled("n", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(
                    " to add a repository block.",
                    Style::default().fg(Color::DarkGray),
                ),
            ]),
        ]);
        frame.render_widget(empty, chunks[0]);
    } else {
        render_field_rows(frame, app, &fields, chunks[0]);
    }

    // Divider
    frame.render_widget(
        Block::default()
            .borders(Borders::TOP)
            .border_style(Style::default().fg(Color::DarkGray)),
        chunks[1],
    );

    render_field_inspector(frame, app, fields.get(s.field_idx), chunks[2]);
}

fn render_field_rows(frame: &mut Frame, app: &App, fields: &[SettingsField], area: Rect) {
    let s = &app.settings;
    // Build visual lines, tracking which visual line corresponds to each field index.
    enum RowEntry<'a> {
        GroupHeader(&'a str),
        Field(usize, &'a SettingsField),
    }

    let mut entries: Vec<RowEntry<'_>> = Vec::with_capacity(fields.len() + 8);
    let mut selected_visual_row = 0usize;
    for (idx, field) in fields.iter().enumerate() {
        if let Some(group) = &field.group {
            entries.push(RowEntry::GroupHeader(group.as_str()));
        }
        if idx == s.field_idx {
            selected_visual_row = entries.len();
        }
        entries.push(RowEntry::Field(idx, field));
    }

    let visible = usize::from(area.height).max(1);
    let first = sticky_scroll(
        s.field_scroll.get(),
        selected_visual_row,
        visible,
        entries.len(),
    );
    s.field_scroll.set(first);

    let key_col_w = if area.width < 46 {
        16usize.min(usize::from(area.width).saturating_sub(12).max(8))
    } else {
        28usize.min(usize::from(area.width).saturating_sub(14).max(12))
    };
    let mut lines = Vec::new();
    for (offset, entry) in entries.iter().skip(first).take(visible).enumerate() {
        match entry {
            RowEntry::GroupHeader(title) => {
                lines.push(Line::from(Span::styled(
                    format!("── {title} ──"),
                    Style::default()
                        .fg(Color::DarkGray)
                        .add_modifier(Modifier::BOLD),
                )));
            }
            RowEntry::Field(idx, field) => {
                let selected = *idx == s.field_idx;
                let prefix = if selected { "❯ " } else { "  " };
                let key_padded = format!("{:<width$}", field.key, width = key_col_w);
                let mut spans = vec![
                    Span::styled(
                        prefix,
                        if selected {
                            Style::default()
                                .fg(Color::Cyan)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::DarkGray)
                        },
                    ),
                    Span::styled(
                        key_padded,
                        if selected {
                            Style::default()
                                .fg(Color::Cyan)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::DarkGray)
                        },
                    ),
                    Span::raw(" "),
                    Span::styled(
                        field.value_display.clone(),
                        if field.modified {
                            Style::default()
                                .fg(Color::Yellow)
                                .add_modifier(Modifier::BOLD)
                        } else if selected {
                            Style::default().add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        },
                    ),
                ];

                if field.modified {
                    spans.push(Span::styled(
                        " *",
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    ));
                }
                if field.restart_required {
                    spans.push(Span::styled(
                        "  [restart]",
                        Style::default().fg(Color::DarkGray),
                    ));
                }

                let row_y = area.y + offset as u16;
                if row_y < area.bottom() {
                    push_hit(
                        app,
                        area,
                        Rect::new(area.x, row_y, area.width, 1),
                        MouseTarget::SettingsField(*idx),
                    );
                }
                lines.push(Line::from(spans));
            }
        }
    }

    frame.render_widget(Paragraph::new(lines), area);
}

fn render_field_inspector(frame: &mut Frame, app: &App, field: Option<&SettingsField>, area: Rect) {
    let s = &app.settings;
    if let Some(edit) = &s.editing {
        if let Some(picker) = &edit.picker {
            let catalog = app.model_catalogs.get(picker.backend);
            let loading = app.model_catalogs.is_loading(picker.backend);
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(1),
                    Constraint::Length(3),
                    Constraint::Min(2),
                    Constraint::Length(1),
                ])
                .split(area);

            let source_label = if loading {
                format!("[{} · loading...]", picker.backend.label())
            } else if let Some(cat) = catalog {
                format!(
                    "[{} · {} ({})]",
                    picker.backend.label(),
                    cat.source.label(),
                    cat.models.len()
                )
            } else {
                format!("[{}]", picker.backend.label())
            };

            let header = Line::from(vec![
                Span::styled(
                    format!("Editing `{}`  ", edit.key),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(source_label, Style::default().fg(Color::Cyan)),
            ]);
            frame.render_widget(Paragraph::new(header), chunks[0]);

            render_single_line_input(frame, chunks[1], &edit.input, Color::Yellow);

            render_model_picker_list(
                frame,
                chunks[2],
                picker,
                &edit.input.value,
                catalog,
                loading,
                true,
                Color::Yellow,
            );

            let footer = if let Some(err) = &edit.error {
                Line::from(Span::styled(
                    format!("! {err}"),
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                ))
            } else {
                Line::from(vec![
                    Span::styled("↑/↓", Style::default().add_modifier(Modifier::BOLD)),
                    Span::styled(" select   ", Style::default().fg(Color::DarkGray)),
                    Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
                    Span::styled(" apply   ", Style::default().fg(Color::DarkGray)),
                    Span::styled("Tab", Style::default().add_modifier(Modifier::BOLD)),
                    Span::styled(" fill   ", Style::default().fg(Color::DarkGray)),
                    Span::styled("ctrl+r", Style::default().add_modifier(Modifier::BOLD)),
                    Span::styled(" refresh   ", Style::default().fg(Color::DarkGray)),
                    Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                    Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
                ])
            };
            frame.render_widget(Paragraph::new(footer), chunks[3]);
            return;
        }

        let chunks = Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Length(1),
                Constraint::Length(3),
                Constraint::Length(1),
                Constraint::Min(1),
            ])
            .split(area);

        let header = Line::from(vec![
            Span::styled(
                format!("Editing `{}`  ", edit.key),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(edit.kind.hint(), Style::default().fg(Color::DarkGray)),
        ]);
        frame.render_widget(Paragraph::new(header), chunks[0]);

        render_single_line_input(frame, chunks[1], &edit.input, Color::Yellow);

        if let Some(err) = &edit.error {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    format!("! {err}"),
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                ))),
                chunks[2],
            );
        } else if let Some(f) = field {
            frame.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    f.description,
                    Style::default().fg(Color::DarkGray),
                ))),
                chunks[2],
            );
        }

        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("⏎", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" apply   ", Style::default().fg(Color::DarkGray)),
                Span::styled("ctrl+u", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" clear   ", Style::default().fg(Color::DarkGray)),
                Span::styled("esc", Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(" cancel", Style::default().fg(Color::DarkGray)),
            ])),
            chunks[3],
        );
        return;
    }

    let Some(field) = field else {
        return;
    };

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                field.key.clone(),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled("  ·  ", Style::default().fg(Color::DarkGray)),
            Span::styled(field.kind.hint(), Style::default().fg(Color::DarkGray)),
        ]),
        Line::from(field.description),
    ];

    if field.restart_required {
        lines.push(Line::from(Span::styled(
            "Note: changing this field requires `kura daemon restart` to take effect.",
            Style::default().fg(Color::Yellow),
        )));
    } else if s.current_section() == SettingsSection::Repositories {
        lines.push(Line::from(vec![
            Span::styled("n", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" add repo   ", Style::default().fg(Color::DarkGray)),
            Span::styled("D", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(
                " delete selected repo",
                Style::default().fg(Color::DarkGray),
            ),
        ]));
    } else if s.current_section() == SettingsSection::Linear {
        let mut hints = vec![
            Span::styled("n", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(" add workspace", Style::default().fg(Color::DarkGray)),
        ];
        if s.selected_linear_workspace_index().is_some() {
            hints.push(Span::styled("   ", Style::default().fg(Color::DarkGray)));
            hints.push(Span::styled(
                "D",
                Style::default().add_modifier(Modifier::BOLD),
            ));
            hints.push(Span::styled(
                " delete selected workspace",
                Style::default().fg(Color::DarkGray),
            ));
        }
        lines.push(Line::from(hints));
    }

    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
}
