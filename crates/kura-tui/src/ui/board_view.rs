use crate::app::App;
use crate::hyperlink::format_pr_label;
use crate::mouse::MouseTarget;
use crate::ui::{
    format_elapsed, human_summary_text, push_hit, spinner_char, sticky_scroll, truncate_chars,
};
use chrono::Utc;
use kura_core::{IssueStatus, ParentState, SessionStatus};
use ratatui::Frame;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Padding, Paragraph};

pub fn render(frame: &mut Frame, app: &App, area: Rect) {
    let cols = app.board_columns();
    let state = app.state();
    let t = app.t();
    let meta = [
        ("!", t.board_col_needs_human(), Color::Yellow),
        ("○", t.board_col_queued(), Color::Reset),
        ("●", t.board_col_running(), Color::Cyan),
        ("✓", t.board_col_done_review(), Color::Green),
    ];

    if app.is_compact() {
        let vertical = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(4)])
            .split(area);

        // Tappable 4-column tab strip
        let tab_bar = vertical[0];
        let mut tab_spans: Vec<Span> = Vec::new();
        let mut x = tab_bar.x;
        let show_names = tab_bar.width >= 38;
        for (col_idx, (icon, _, color)) in meta.iter().enumerate() {
            if col_idx > 0 {
                tab_spans.push(Span::raw(" "));
                x = x.saturating_add(1);
            }
            let count = cols[col_idx].len();
            let label = if show_names {
                format!("{icon}{}({count})", t.board_col_short(col_idx))
            } else {
                format!("{icon}{count}")
            };
            let w = Span::raw(&label).width() as u16;
            push_hit(
                app,
                tab_bar,
                Rect::new(x, tab_bar.y, w, 1),
                MouseTarget::BoardColumnTab(col_idx),
            );
            let is_active = app.board_col == col_idx;
            let style = if is_active {
                Style::default()
                    .fg(if *color == Color::Reset {
                        Color::Cyan
                    } else {
                        *color
                    })
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            tab_spans.push(Span::styled(label, style));
            x = x.saturating_add(w);
        }
        frame.render_widget(Paragraph::new(Line::from(tab_spans)), tab_bar);

        let col_idx = app.board_col.min(3);
        let (icon, title, color) = meta[col_idx];
        render_board_column(
            frame,
            app,
            state,
            &cols[col_idx],
            col_idx,
            icon,
            title,
            color,
            vertical[1],
            true,
        );
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Horizontal)
        .spacing(1)
        .constraints([
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Fill(1),
            Constraint::Fill(1),
        ])
        .split(area);

    for (col_idx, (icon, title, color)) in meta.iter().enumerate() {
        render_board_column(
            frame,
            app,
            state,
            &cols[col_idx],
            col_idx,
            icon,
            title,
            *color,
            chunks[col_idx],
            false,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_board_column(
    frame: &mut Frame,
    app: &App,
    state: &kura_core::StateSnapshot,
    col_issues: &[kura_core::IssueId],
    col_idx: usize,
    icon: &str,
    title: &str,
    color: Color,
    area: Rect,
    compact: bool,
) {
    let t = app.t();
    // Crisp rounded cards (2 border lines + 3 concise content lines)
    const CARD_HEIGHT: u16 = 5;
    let now = Utc::now();
    let multi_repo_unfiltered = state.repos.len() > 1 && app.repo_filter.is_none();

    let is_active_col = app.board_col == col_idx;
    let border_color = if is_active_col {
        color
    } else {
        Color::DarkGray
    };

    let title_line = Line::from(vec![
        Span::raw(" "),
        Span::styled(format!("{icon} "), Style::default().fg(color)),
        Span::styled(
            title,
            if is_active_col {
                Style::default().add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            },
        ),
        Span::styled(
            format!(" ({}) ", col_issues.len()),
            Style::default().fg(Color::DarkGray),
        ),
    ]);

    let col_block = Block::default()
        .title(title_line)
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(border_color))
        .padding(if compact {
            Padding::new(0, 0, 0, 0)
        } else {
            Padding::new(1, 1, 1, 0)
        });

    let col_inner = col_block.inner(area);
    frame.render_widget(col_block, area);
    push_hit(app, area, area, MouseTarget::BoardColumn(col_idx));

    let issues: Vec<_> = col_issues
        .iter()
        .filter_map(|id| state.issue_by_id(id))
        .collect();

    if issues.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled(
                t.board_empty(),
                Style::default().fg(Color::DarkGray),
            )),
            col_inner,
        );
        return;
    }

    let visible_slots = (col_inner.height / CARD_HEIGHT).max(1) as usize;
    let selected_row = app.board_row.min(issues.len().saturating_sub(1));
    let scroll_start = if is_active_col {
        let (scroll_col, prev) = app.board_scroll.get();
        let prev = if scroll_col == col_idx { prev } else { 0 };
        let start = sticky_scroll(prev, selected_row, visible_slots, issues.len());
        app.board_scroll.set((col_idx, start));
        start
    } else {
        0
    };

    for (slot_idx, (row_idx, issue)) in issues
        .iter()
        .enumerate()
        .skip(scroll_start)
        .take(visible_slots)
        .enumerate()
    {
        let y = col_inner.y + (slot_idx as u16) * CARD_HEIGHT;
        if y + CARD_HEIGHT > col_inner.y + col_inner.height {
            break;
        }
        let card_area = Rect {
            x: col_inner.x,
            y,
            width: col_inner.width,
            height: CARD_HEIGHT,
        };
        push_hit(
            app,
            col_inner,
            card_area,
            MouseTarget::BoardCard {
                col: col_idx,
                row: row_idx,
            },
        );

        let is_selected = is_active_col && selected_row == row_idx;
        let sess = state.latest_worker_session_for_issue(&issue.id);
        let has_conflicts = !app.conflicts_for_issue(&issue.id).is_empty();
        let (progress_badge, badge_color) = if issue.status == IssueStatus::Done {
            (t.board_badge_done().into(), color)
        } else if state.has_running_review(&issue.id) {
            (
                format!("{} rev", spinner_char(state.tick_count)),
                Color::Magenta,
            )
        } else if issue.status == IssueStatus::InReview {
            if state.is_awaiting_team_review(issue) {
                if has_conflicts {
                    (t.board_badge_conflict().trim().into(), Color::Red)
                } else if let Some(pr) = &issue.pr_url {
                    let pr_label = format_pr_label(pr);
                    app.link_map
                        .push_scoped(card_area, pr_label.clone(), pr.clone());
                    (pr_label, Color::Cyan)
                } else {
                    (t.board_badge_team_review().trim().into(), Color::Cyan)
                }
            } else if issue.review_muted {
                (t.board_badge_muted().trim().into(), Color::DarkGray)
            } else if has_conflicts {
                (t.board_badge_conflict().trim().into(), Color::Red)
            } else if state.is_awaiting_pr_for_team_review(issue) {
                (t.board_badge_open_pr().trim().into(), Color::Cyan)
            } else if let Some(pr) = &issue.pr_url {
                let pr_label = format_pr_label(pr);
                app.link_map
                    .push_scoped(card_area, pr_label.clone(), pr.clone());
                (pr_label, color)
            } else if let Some(s) = &issue.review_summary {
                (format!("+{} -{}", s.insertions, s.deletions), color)
            } else {
                (t.board_badge_review().trim().into(), color)
            }
        } else {
            let text = match sess {
                Some(s) if s.status == SessionStatus::Running => {
                    format!(
                        "{} {}% · {}",
                        spinner_char(state.tick_count),
                        s.progress_pct,
                        format_elapsed(s.started_at, now)
                    )
                }
                Some(s) if s.status == SessionStatus::Paused => {
                    t.board_badge_paused().trim().into()
                }
                Some(s) if s.status == SessionStatus::WaitingHuman => {
                    t.board_badge_waiting().trim().into()
                }
                _ if issue.is_parent()
                    && state
                        .parent_context(&issue.id)
                        .is_some_and(|c| c.state == ParentState::Awake) =>
                {
                    let elapsed = state
                        .parent_context(&issue.id)
                        .and_then(|c| c.last_woke_at)
                        .map(|at| format!(" {}", format_elapsed(at, now)))
                        .unwrap_or_default();
                    format!("{}{elapsed}", spinner_char(state.tick_count))
                }
                _ => String::new(),
            };
            (text, color)
        };

        let card_border_color = if is_selected {
            if has_conflicts {
                Color::Red
            } else if color == Color::Reset {
                Color::Cyan
            } else {
                color
            }
        } else {
            Color::DarkGray
        };

        let pointer = if is_selected {
            Span::styled(
                "❯ ",
                Style::default()
                    .fg(if badge_color == Color::Reset {
                        Color::Cyan
                    } else {
                        badge_color
                    })
                    .add_modifier(Modifier::BOLD),
            )
        } else {
            Span::raw("  ")
        };

        let inner_w = usize::from(card_area.width).saturating_sub(6).max(8);

        let mut line1_spans = vec![
            pointer,
            Span::styled(
                issue.key.clone(),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ];
        if !progress_badge.is_empty() {
            line1_spans.push(Span::raw("  "));
            line1_spans.push(Span::styled(
                progress_badge,
                Style::default().fg(badge_color),
            ));
        }

        let line2 = Line::from(vec![
            Span::raw("  "),
            Span::styled(
                truncate_chars(&issue.title, inner_w),
                if is_selected {
                    Style::default().add_modifier(Modifier::BOLD)
                } else if issue.status == IssueStatus::Done {
                    Style::default().add_modifier(Modifier::DIM)
                } else {
                    Style::default()
                },
            ),
        ]);

        let active_note = sess
            .filter(|s| s.status == SessionStatus::Running)
            .and_then(human_summary_text)
            .or_else(|| {
                issue
                    .is_parent()
                    .then(|| state.parent_context(&issue.id))
                    .flatten()
                    .filter(|c| c.state == ParentState::Awake)
                    .and_then(|c| c.last_woke_reason.as_deref())
            });
        let line3 = if let Some(note) = active_note {
            Line::from(vec![
                Span::styled("  ▸ ", Style::default().fg(Color::Cyan)),
                Span::styled(
                    truncate_chars(note, inner_w.saturating_sub(2)),
                    Style::default().add_modifier(Modifier::DIM),
                ),
            ])
        } else if multi_repo_unfiltered {
            let repo = state
                .repo_by_id(&issue.repo_id)
                .map(|r| r.name.as_str())
                .unwrap_or("?");
            Line::from(vec![
                Span::raw("  "),
                Span::styled(repo, Style::default().fg(Color::DarkGray)),
            ])
        } else {
            Line::from("")
        };

        let card = Paragraph::new(vec![Line::from(line1_spans), line2, line3]).block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(Style::default().fg(card_border_color))
                .padding(Padding::horizontal(1)),
        );

        frame.render_widget(card, card_area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::ViewMode;
    use kura_core::{IssueStatus, KuraEngine};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    #[test]
    fn board_columns_order_is_needs_human_queued_running_done() {
        let mut app = App::new(KuraEngine::with_demo_data());
        app.set_view(ViewMode::Board);

        let cols = app.board_columns();
        let state = app.state();

        for id in &cols[0] {
            let status = state.issue_by_id(id).unwrap().status;
            assert!(matches!(
                status,
                IssueStatus::WaitingHuman | IssueStatus::Failed
            ));
        }
        for id in &cols[1] {
            let status = state.issue_by_id(id).unwrap().status;
            assert!(matches!(status, IssueStatus::Ready | IssueStatus::Backlog));
        }
        for id in &cols[2] {
            let status = state.issue_by_id(id).unwrap().status;
            assert_eq!(status, IssueStatus::InProgress);
        }
        for id in &cols[3] {
            let status = state.issue_by_id(id).unwrap().status;
            assert!(matches!(status, IssueStatus::Done | IssueStatus::InReview));
        }

        let backend = TestBackend::new(140, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| render(f, &app, f.area())).unwrap();

        let buf = terminal.backend().buffer();
        let header_row: String = (0..140).map(|x| buf[(x, 0)].symbol()).collect();
        let pos_needs_human = header_row.find("Needs Human").unwrap();
        let pos_queued = header_row.find("Queued").unwrap();
        let pos_running = header_row.find("Running").unwrap();
        let pos_done = header_row.find("Done / Review").unwrap();
        assert!(pos_needs_human < pos_queued);
        assert!(pos_queued < pos_running);
        assert!(pos_running < pos_done);
    }
}
