#![allow(unused_imports)]
mod external;
mod heartbeat;
mod help_search;
mod inbox;
mod issue_titles;
mod layout;
mod markdown;
mod mobile;
mod modals;
mod model_picker;
mod settings;
mod shortcuts;
mod timeline;
mod tree;
mod views;

use super::*;
use crate::app::{ActiveModal, App, DetailTab, ViewMode};
use crate::mouse::MouseTarget;
use crate::notification::NotificationLevel;
use kura_core::{IssueStatus, ParentState, SessionStatus};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph};

use kura_core::KuraEngine;

pub(super) fn buffer_rows(terminal: &Terminal<TestBackend>) -> Vec<String> {
    let buf = terminal.backend().buffer();
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

pub(super) fn screen_text(terminal: &Terminal<TestBackend>) -> String {
    let buf = terminal.backend().buffer();
    let area = buf.area;
    (0..area.height)
        .map(|y| {
            (0..area.width)
                .map(|x| buf[(x, y)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn issue_id_by_key(app: &App, key: &str) -> kura_core::IssueId {
    app.state()
        .issues
        .iter()
        .find(|i| i.key == key)
        .map(|i| i.id.clone())
        .unwrap()
}

pub(super) fn wait_for_worker(app: &mut App, issue_id: &kura_core::IssueId) {
    for _ in 0..30 {
        if app
            .state()
            .sessions
            .iter()
            .any(|s| &s.issue_id == issue_id && s.role == kura_core::SessionRole::SubWorker)
        {
            return;
        }
        app.on_tick();
    }
    panic!("no worker session was dispatched for the issue");
}
