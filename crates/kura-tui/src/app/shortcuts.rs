use super::*;

impl App {
    /// Returns true if a search query or repository filter is currently active.
    pub fn has_active_filters(&self) -> bool {
        self.is_searching() || self.repo_filter.is_some()
    }

    /// Clears active search query and repository filter.
    pub fn clear_filters(&mut self) {
        let had_any = self.has_active_filters();
        self.search.clear();
        self.search_editing = false;
        self.repo_filter = None;
        self.clamp_selections();
        let t = self.t();
        if had_any {
            self.set_toast(t.toast_filters_cleared());
        } else {
            self.set_toast(t.toast_no_active_filters());
        }
    }

    pub fn open_action_menu(&mut self) {
        self.pending_prefix = None;
        self.modal = Some(ActiveModal::ActionMenu(ActionMenuModal::default()));
    }

    /// Context-aware entries for a two-stroke prefix popup.
    /// The same list drives both the which-key overlay and second-key dispatch.
    pub fn which_key_entries(&self, prefix: KeyPrefix) -> Vec<WhichKeyEntry> {
        let t = self.t();
        let actions = self.available_actions();

        match prefix {
            KeyPrefix::Go => {
                let mut entries = vec![WhichKeyEntry {
                    key: 'g',
                    label: t.wk_jump_top().into(),
                    detail: None,
                    enabled: true,
                    accent: ActionAccent::Primary,
                    action: ActionKind::JumpTop,
                }];
                if self.view == ViewMode::Tree {
                    entries.extend([
                        WhichKeyEntry {
                            key: 'o',
                            label: t.wk_tab_overview().into(),
                            detail: (self.detail_tab == DetailTab::Overview)
                                .then(|| t.wk_active_tag().into()),
                            enabled: true,
                            accent: ActionAccent::Primary,
                            action: ActionKind::TabOverview,
                        },
                        WhichKeyEntry {
                            key: 'l',
                            label: t.wk_tab_logs().into(),
                            detail: (self.detail_tab == DetailTab::Logs)
                                .then(|| t.wk_active_tag().into()),
                            enabled: true,
                            accent: ActionAccent::Primary,
                            action: ActionKind::TabLogs,
                        },
                        WhichKeyEntry {
                            key: 'm',
                            label: t.wk_tab_memo().into(),
                            detail: (self.detail_tab == DetailTab::ParentMemo)
                                .then(|| t.wk_active_tag().into()),
                            enabled: true,
                            accent: ActionAccent::Primary,
                            action: ActionKind::TabParentMemo,
                        },
                        WhichKeyEntry {
                            key: 'd',
                            label: t.wk_tab_diff().into(),
                            detail: (self.detail_tab == DetailTab::Diff)
                                .then(|| t.wk_active_tag().into()),
                            enabled: true,
                            accent: ActionAccent::Primary,
                            action: ActionKind::TabDiff,
                        },
                    ]);
                } else if self.view == ViewMode::Inbox && actions.view_diff {
                    entries.push(WhichKeyEntry {
                        key: 'd',
                        label: t.wk_tab_diff().into(),
                        detail: None,
                        enabled: true,
                        accent: ActionAccent::Primary,
                        action: ActionKind::ViewDiff,
                    });
                }
                entries
            }
            KeyPrefix::Review => {
                let viewer_label = if actions.has_pr {
                    t.btn_open_pr()
                } else {
                    t.btn_viewer()
                };
                let approve_label = if actions.has_pr {
                    t.btn_approve_merge()
                } else {
                    t.btn_approve()
                };
                vec![
                    WhichKeyEntry {
                        key: 'a',
                        label: approve_label.into(),
                        detail: None,
                        enabled: actions.approve,
                        accent: ActionAccent::Positive,
                        action: ActionKind::ApproveMerge,
                    },
                    WhichKeyEntry {
                        key: 'c',
                        label: t.btn_request_changes().into(),
                        detail: None,
                        enabled: actions.request_changes,
                        accent: ActionAccent::Warning,
                        action: ActionKind::RequestChanges,
                    },
                    WhichKeyEntry {
                        key: 'p',
                        label: t.btn_create_pr().into(),
                        detail: None,
                        enabled: actions.create_pr,
                        accent: ActionAccent::Primary,
                        action: ActionKind::CreatePr,
                    },
                    WhichKeyEntry {
                        key: 'r',
                        label: t.wk_run_ai_review().into(),
                        detail: None,
                        enabled: actions.run_review,
                        accent: ActionAccent::Accent,
                        action: ActionKind::RunAiReview,
                    },
                    WhichKeyEntry {
                        key: 'm',
                        label: t.btn_resolve_conflicts().into(),
                        detail: None,
                        enabled: actions.resolve_conflicts,
                        accent: ActionAccent::Warning,
                        action: ActionKind::ResolveConflicts,
                    },
                    WhichKeyEntry {
                        key: 'v',
                        label: viewer_label.into(),
                        detail: None,
                        enabled: actions.open_viewer,
                        accent: ActionAccent::Primary,
                        action: ActionKind::OpenViewer,
                    },
                    WhichKeyEntry {
                        key: 'd',
                        label: t.wk_inspect_diff().into(),
                        detail: None,
                        enabled: actions.view_diff
                            || (self.view == ViewMode::Tree && self.detail_tab == DetailTab::Diff),
                        accent: ActionAccent::Primary,
                        action: ActionKind::ViewDiff,
                    },
                    WhichKeyEntry {
                        key: 'x',
                        label: if actions.review_muted {
                            t.wk_unmute_review()
                        } else {
                            t.wk_mute_review()
                        }
                        .into(),
                        detail: None,
                        enabled: actions.toggle_mute_review,
                        accent: ActionAccent::Default,
                        action: ActionKind::ToggleMuteReview,
                    },
                ]
            }
            KeyPrefix::Agent => {
                let pause_label = actions
                    .toggle_pause_label
                    .unwrap_or_else(|| t.wk_pause_resume());
                let linear_state_detail = self
                    .selected_issue_id()
                    .and_then(|id| self.state().issue_by_id(&id))
                    .and_then(|i| i.linear_fields.as_ref())
                    .map(|f| f.state_name.trim())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                vec![
                    WhichKeyEntry {
                        key: 's',
                        label: t.wk_start_issue().into(),
                        detail: None,
                        enabled: actions.start_parent,
                        accent: ActionAccent::Positive,
                        action: ActionKind::StartIssue,
                    },
                    WhichKeyEntry {
                        key: 'r',
                        label: t.wk_refine_spec().into(),
                        detail: None,
                        enabled: actions.refine_parent,
                        accent: ActionAccent::Primary,
                        action: ActionKind::RefineParent,
                    },
                    WhichKeyEntry {
                        key: 'd',
                        label: t.wk_decompose_parent().into(),
                        detail: None,
                        enabled: actions.decompose_parent,
                        accent: ActionAccent::Primary,
                        action: ActionKind::DecomposeParent,
                    },
                    WhichKeyEntry {
                        key: 'w',
                        label: t.wk_wake_parent().into(),
                        detail: None,
                        enabled: self.selected_parent_id().is_some(),
                        accent: ActionAccent::Default,
                        action: ActionKind::WakeParent,
                    },
                    WhichKeyEntry {
                        key: 'c',
                        label: t.wk_message_parent().into(),
                        detail: None,
                        enabled: actions.message_parent,
                        accent: ActionAccent::Primary,
                        action: ActionKind::MessageParent,
                    },
                    WhichKeyEntry {
                        key: 'p',
                        label: pause_label.into(),
                        detail: None,
                        enabled: actions.toggle_pause_label.is_some(),
                        accent: ActionAccent::Default,
                        action: ActionKind::TogglePause,
                    },
                    WhichKeyEntry {
                        key: 'a',
                        label: t.wk_attach_worker().into(),
                        detail: None,
                        enabled: actions.attach_worker,
                        accent: ActionAccent::Primary,
                        action: ActionKind::AttachWorker,
                    },
                    WhichKeyEntry {
                        key: 't',
                        label: t.wk_move_to_todo().into(),
                        detail: None,
                        enabled: actions.move_to_todo,
                        accent: ActionAccent::Warning,
                        action: ActionKind::MoveToTodo,
                    },
                    WhichKeyEntry {
                        key: 'l',
                        label: t.wk_change_linear_status().into(),
                        detail: linear_state_detail,
                        enabled: actions.change_linear_status,
                        accent: ActionAccent::Primary,
                        action: ActionKind::ChangeLinearStatus,
                    },
                ]
            }
            KeyPrefix::Open => {
                let viewer_label = if actions.has_pr {
                    t.btn_open_pr()
                } else {
                    t.btn_viewer()
                };
                let ws = &self.state().worker_settings;
                let hb = &self.state().heartbeat;
                let hb_detail = match hb.state {
                    kura_core::HeartbeatState::Running => t.header_hb_run(),
                    kura_core::HeartbeatState::Error => t.header_hb_err(),
                    _ if hb.enabled => t.modal_heartbeat_enabled(),
                    _ => t.modal_heartbeat_disabled(),
                };
                let hb_accent = match hb.state {
                    kura_core::HeartbeatState::Running => ActionAccent::Accent,
                    kura_core::HeartbeatState::Error => ActionAccent::Warning,
                    _ if hb.enabled => ActionAccent::Positive,
                    _ => ActionAccent::Default,
                };
                let notif_count = self.notification_history.len();
                vec![
                    WhichKeyEntry {
                        key: 'l',
                        label: t.wk_open_linear().into(),
                        detail: None,
                        enabled: actions.has_linear_url,
                        accent: ActionAccent::Primary,
                        action: ActionKind::OpenInLinear,
                    },
                    WhichKeyEntry {
                        key: 'v',
                        label: viewer_label.into(),
                        detail: None,
                        enabled: actions.open_viewer,
                        accent: ActionAccent::Primary,
                        action: ActionKind::OpenViewer,
                    },
                    WhichKeyEntry {
                        key: 't',
                        label: t.wk_attach_worker().into(),
                        detail: None,
                        enabled: actions.attach_worker,
                        accent: ActionAccent::Primary,
                        action: ActionKind::AttachWorker,
                    },
                    WhichKeyEntry {
                        key: 'w',
                        label: t.wk_worker_settings().into(),
                        detail: Some(ws.compact_label()),
                        enabled: true,
                        accent: if ws.overridden {
                            ActionAccent::Warning
                        } else {
                            ActionAccent::Default
                        },
                        action: ActionKind::OpenWorkerConfig,
                    },
                    WhichKeyEntry {
                        key: 'h',
                        label: t.wk_heartbeat().into(),
                        detail: Some(hb_detail.into()),
                        enabled: true,
                        accent: hb_accent,
                        action: ActionKind::OpenHeartbeat,
                    },
                    WhichKeyEntry {
                        key: 'n',
                        label: t.wk_notifications().into(),
                        detail: (notif_count > 0).then(|| notif_count.to_string()),
                        enabled: true,
                        accent: ActionAccent::Default,
                        action: ActionKind::OpenNotifications,
                    },
                    WhichKeyEntry {
                        key: 'u',
                        label: t.wk_open_usage().into(),
                        detail: None,
                        enabled: true,
                        accent: ActionAccent::Default,
                        action: ActionKind::OpenUsage,
                    },
                    WhichKeyEntry {
                        key: 's',
                        label: t.wk_open_settings().into(),
                        detail: None,
                        enabled: true,
                        accent: ActionAccent::Default,
                        action: ActionKind::OpenSettings,
                    },
                ]
            }
            KeyPrefix::Filter => {
                let repo_detail = self.active_repo_filter_label();
                let backlog_detail = if self.backlog_visible {
                    t.wk_shown()
                } else {
                    t.wk_hidden()
                };
                let mut entries = vec![
                    WhichKeyEntry {
                        key: 'r',
                        label: t.wk_repo_filter().into(),
                        detail: Some(repo_detail),
                        enabled: true,
                        accent: if self.repo_filter.is_some() {
                            ActionAccent::Primary
                        } else {
                            ActionAccent::Default
                        },
                        action: ActionKind::CycleRepoFilter,
                    },
                    WhichKeyEntry {
                        key: 'b',
                        label: t.wk_toggle_backlog().into(),
                        detail: Some(backlog_detail.into()),
                        enabled: matches!(self.view, ViewMode::Tree | ViewMode::Board),
                        accent: if !self.backlog_visible {
                            ActionAccent::Warning
                        } else {
                            ActionAccent::Default
                        },
                        action: ActionKind::ToggleBacklog,
                    },
                    WhichKeyEntry {
                        key: '/',
                        label: t.wk_search_tasks().into(),
                        detail: self
                            .is_searching()
                            .then(|| format!("/{}", self.search.value)),
                        enabled: matches!(self.view, ViewMode::Tree | ViewMode::Board),
                        accent: ActionAccent::Primary,
                        action: ActionKind::StartSearch,
                    },
                ];
                if self.view == ViewMode::Usage {
                    let archived_detail = if self.usage_include_archived {
                        t.usage_scope_short_all()
                    } else {
                        t.usage_scope_short_active()
                    };
                    entries.push(WhichKeyEntry {
                        key: 's',
                        label: t.wk_usage_sort().into(),
                        detail: Some(t.usage_sort(self.usage_sort).into()),
                        enabled: true,
                        accent: ActionAccent::Primary,
                        action: ActionKind::CycleUsageSort,
                    });
                    entries.push(WhichKeyEntry {
                        key: 'a',
                        label: t.wk_usage_archived().into(),
                        detail: Some(archived_detail.into()),
                        enabled: true,
                        accent: ActionAccent::Default,
                        action: ActionKind::ToggleUsageArchived,
                    });
                }
                if self.view == ViewMode::Timeline {
                    entries.push(WhichKeyEntry {
                        key: 'a',
                        label: t.wk_timeline_active_only().into(),
                        detail: Some(
                            if self.timeline_active_only {
                                t.timeline_filter_active()
                            } else {
                                t.timeline_filter_all()
                            }
                            .into(),
                        ),
                        enabled: true,
                        accent: if self.timeline_active_only {
                            ActionAccent::Warning
                        } else {
                            ActionAccent::Default
                        },
                        action: ActionKind::ToggleTimelineActive,
                    });
                    entries.push(WhichKeyEntry {
                        key: 's',
                        label: t.wk_timeline_sort().into(),
                        detail: Some(t.timeline_sort_label(self.timeline_sort).into()),
                        enabled: true,
                        accent: ActionAccent::Primary,
                        action: ActionKind::CycleTimelineSort,
                    });
                }
                entries.push(WhichKeyEntry {
                    key: 'c',
                    label: t.wk_clear_filters().into(),
                    detail: None,
                    enabled: self.has_active_filters(),
                    accent: ActionAccent::Warning,
                    action: ActionKind::ClearFilters,
                });
                entries
            }
        }
    }

    /// Returns the contextual list of currently executable actions for the `Space` Action Menu.
    pub fn action_menu_items(&self) -> Vec<ActionMenuItem> {
        let t = self.t();
        let actions = self.available_actions();
        let mut items = Vec::new();

        // 1) Primary / Attention
        if actions.resolve_attention {
            items.push(ActionMenuItem {
                category: ActionCategory::Primary,
                kind: ActionKind::ResolveAttention,
                shortcut: "Enter",
                label: t.wk_resolve_attention().into(),
                detail: None,
                accent: ActionAccent::Warning,
            });
            items.push(ActionMenuItem {
                category: ActionCategory::Primary,
                kind: ActionKind::DismissAttention,
                shortcut: "x",
                label: t.wk_dismiss_attention().into(),
                detail: None,
                accent: ActionAccent::Default,
            });
        }
        if self.view == ViewMode::Timeline && self.selected_issue_id().is_some() {
            items.push(ActionMenuItem {
                category: ActionCategory::Primary,
                kind: ActionKind::OpenTimelineInTree,
                shortcut: "Enter",
                label: t.timeline_open_hint().into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }

        // 2) Review actions (only those currently available)
        if actions.approve {
            items.push(ActionMenuItem {
                category: ActionCategory::Review,
                kind: ActionKind::ApproveMerge,
                shortcut: "r a",
                label: if actions.has_pr {
                    t.btn_approve_merge()
                } else {
                    t.btn_approve()
                }
                .into(),
                detail: None,
                accent: ActionAccent::Positive,
            });
        }
        if actions.resolve_conflicts {
            items.push(ActionMenuItem {
                category: ActionCategory::Review,
                kind: ActionKind::ResolveConflicts,
                shortcut: "r m",
                label: t.btn_resolve_conflicts().into(),
                detail: None,
                accent: ActionAccent::Warning,
            });
        }
        if actions.request_changes {
            items.push(ActionMenuItem {
                category: ActionCategory::Review,
                kind: ActionKind::RequestChanges,
                shortcut: "r c",
                label: t.btn_request_changes().into(),
                detail: None,
                accent: ActionAccent::Warning,
            });
        }
        if actions.create_pr {
            items.push(ActionMenuItem {
                category: ActionCategory::Review,
                kind: ActionKind::CreatePr,
                shortcut: "r p",
                label: t.btn_create_pr().into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }
        if actions.run_review {
            items.push(ActionMenuItem {
                category: ActionCategory::Review,
                kind: ActionKind::RunAiReview,
                shortcut: "r r",
                label: t.wk_run_ai_review().into(),
                detail: None,
                accent: ActionAccent::Accent,
            });
        }
        if actions.open_viewer {
            items.push(ActionMenuItem {
                category: ActionCategory::Review,
                kind: ActionKind::OpenViewer,
                shortcut: "v / r v",
                label: if actions.has_pr {
                    t.btn_open_pr()
                } else {
                    t.btn_viewer()
                }
                .into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }
        if actions.view_diff {
            items.push(ActionMenuItem {
                category: ActionCategory::Review,
                kind: ActionKind::ViewDiff,
                shortcut: "d / r d",
                label: t.wk_inspect_diff().into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }
        if actions.toggle_mute_review {
            items.push(ActionMenuItem {
                category: ActionCategory::Review,
                kind: ActionKind::ToggleMuteReview,
                shortcut: "x / r x",
                label: if actions.review_muted {
                    t.wk_unmute_review()
                } else {
                    t.wk_mute_review()
                }
                .into(),
                detail: None,
                accent: ActionAccent::Default,
            });
        }

        // 3) Agent & Issue actions
        if actions.start_parent {
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::StartIssue,
                shortcut: "s / a s",
                label: t.wk_start_issue().into(),
                detail: None,
                accent: ActionAccent::Positive,
            });
        }
        if actions.refine_parent {
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::RefineParent,
                shortcut: "a r",
                label: t.wk_refine_spec().into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }
        if actions.move_to_todo {
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::MoveToTodo,
                shortcut: "a t",
                label: t.wk_move_to_todo().into(),
                detail: None,
                accent: ActionAccent::Warning,
            });
        }
        if actions.change_linear_status {
            let linear_state_detail = self
                .selected_issue_id()
                .and_then(|id| self.state().issue_by_id(&id))
                .and_then(|i| i.linear_fields.as_ref())
                .map(|f| f.state_name.trim())
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::ChangeLinearStatus,
                shortcut: "a l",
                label: t.wk_change_linear_status().into(),
                detail: linear_state_detail,
                accent: ActionAccent::Primary,
            });
        }
        if actions.message_parent {
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::MessageParent,
                shortcut: "c / a c",
                label: t.wk_message_parent().into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }
        if let Some(pause_label) = actions.toggle_pause_label {
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::TogglePause,
                shortcut: "p / a p",
                label: pause_label.into(),
                detail: None,
                accent: ActionAccent::Default,
            });
        }
        if actions.attach_worker {
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::AttachWorker,
                shortcut: "t / o t",
                label: t.wk_attach_worker().into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }
        if actions.decompose_parent {
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::DecomposeParent,
                shortcut: "a d",
                label: t.wk_decompose_parent().into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }
        if actions.wake_parent {
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::WakeParent,
                shortcut: "a w",
                label: t.wk_wake_parent().into(),
                detail: None,
                accent: ActionAccent::Default,
            });
        }
        if actions.fold_parent {
            items.push(ActionMenuItem {
                category: ActionCategory::Agent,
                kind: ActionKind::FoldParent,
                shortcut: "z",
                label: t.wk_fold_parent().into(),
                detail: None,
                accent: ActionAccent::Default,
            });
        }

        // 4) Open & Tools
        if actions.has_linear_url {
            items.push(ActionMenuItem {
                category: ActionCategory::Open,
                kind: ActionKind::OpenInLinear,
                shortcut: "o l",
                label: t.wk_open_linear().into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }
        let ws = &self.state().worker_settings;
        items.push(ActionMenuItem {
            category: ActionCategory::Open,
            kind: ActionKind::OpenWorkerConfig,
            shortcut: "o w",
            label: t.wk_worker_settings().into(),
            detail: Some(ws.compact_label()),
            accent: if ws.overridden {
                ActionAccent::Warning
            } else {
                ActionAccent::Default
            },
        });
        let hb = &self.state().heartbeat;
        let hb_detail = match hb.state {
            kura_core::HeartbeatState::Running => t.header_hb_run(),
            kura_core::HeartbeatState::Error => t.header_hb_err(),
            _ if hb.enabled => t.modal_heartbeat_enabled(),
            _ => t.modal_heartbeat_disabled(),
        };
        items.push(ActionMenuItem {
            category: ActionCategory::Open,
            kind: ActionKind::OpenHeartbeat,
            shortcut: "o h",
            label: t.wk_heartbeat().into(),
            detail: Some(hb_detail.into()),
            accent: match hb.state {
                kura_core::HeartbeatState::Running => ActionAccent::Accent,
                kura_core::HeartbeatState::Error => ActionAccent::Warning,
                _ if hb.enabled => ActionAccent::Positive,
                _ => ActionAccent::Default,
            },
        });
        items.push(ActionMenuItem {
            category: ActionCategory::Open,
            kind: ActionKind::OpenNotifications,
            shortcut: "o n",
            label: t.wk_notifications().into(),
            detail: (!self.notification_history.is_empty())
                .then(|| self.notification_history.len().to_string()),
            accent: ActionAccent::Default,
        });
        if self.view == ViewMode::Tree {
            items.push(ActionMenuItem {
                category: ActionCategory::Open,
                kind: ActionKind::ToggleDetailMeta,
                shortcut: "i",
                label: t.wk_toggle_details().into(),
                detail: Some(
                    if self.show_detail_meta {
                        t.wk_shown()
                    } else {
                        t.wk_hidden()
                    }
                    .into(),
                ),
                accent: ActionAccent::Default,
            });
        }
        items.push(ActionMenuItem {
            category: ActionCategory::Open,
            kind: ActionKind::OpenUsage,
            shortcut: "o u",
            label: t.wk_open_usage().into(),
            detail: None,
            accent: ActionAccent::Default,
        });
        items.push(ActionMenuItem {
            category: ActionCategory::Open,
            kind: ActionKind::OpenSettings,
            shortcut: "o s / ,",
            label: t.wk_open_settings().into(),
            detail: None,
            accent: ActionAccent::Default,
        });

        // 5) Filter & Sync
        if self.view == ViewMode::Usage {
            items.push(ActionMenuItem {
                category: ActionCategory::Filter,
                kind: ActionKind::CycleUsageSort,
                shortcut: "s / f s",
                label: t.wk_usage_sort().into(),
                detail: Some(t.usage_sort(self.usage_sort).into()),
                accent: ActionAccent::Primary,
            });
            items.push(ActionMenuItem {
                category: ActionCategory::Filter,
                kind: ActionKind::ToggleUsageArchived,
                shortcut: "f a",
                label: t.wk_usage_archived().into(),
                detail: Some(
                    if self.usage_include_archived {
                        t.usage_scope_short_all()
                    } else {
                        t.usage_scope_short_active()
                    }
                    .into(),
                ),
                accent: ActionAccent::Default,
            });
        }
        if self.view == ViewMode::Timeline {
            items.push(ActionMenuItem {
                category: ActionCategory::Filter,
                kind: ActionKind::ToggleTimelineActive,
                shortcut: "f a",
                label: t.wk_timeline_active_only().into(),
                detail: Some(
                    if self.timeline_active_only {
                        t.timeline_filter_active()
                    } else {
                        t.timeline_filter_all()
                    }
                    .into(),
                ),
                accent: if self.timeline_active_only {
                    ActionAccent::Warning
                } else {
                    ActionAccent::Default
                },
            });
            items.push(ActionMenuItem {
                category: ActionCategory::Filter,
                kind: ActionKind::CycleTimelineSort,
                shortcut: "h/l",
                label: t.wk_timeline_sort().into(),
                detail: Some(t.timeline_sort_label(self.timeline_sort).into()),
                accent: ActionAccent::Primary,
            });
        }
        items.push(ActionMenuItem {
            category: ActionCategory::Filter,
            kind: ActionKind::CycleRepoFilter,
            shortcut: "f r",
            label: t.wk_repo_filter().into(),
            detail: Some(self.active_repo_filter_label()),
            accent: ActionAccent::Default,
        });
        if matches!(self.view, ViewMode::Tree | ViewMode::Board) {
            items.push(ActionMenuItem {
                category: ActionCategory::Filter,
                kind: ActionKind::ToggleBacklog,
                shortcut: "f b",
                label: t.wk_toggle_backlog().into(),
                detail: Some(
                    if self.backlog_visible {
                        t.wk_shown()
                    } else {
                        t.wk_hidden()
                    }
                    .into(),
                ),
                accent: ActionAccent::Default,
            });
            items.push(ActionMenuItem {
                category: ActionCategory::Filter,
                kind: ActionKind::StartSearch,
                shortcut: "/",
                label: t.wk_search_tasks().into(),
                detail: None,
                accent: ActionAccent::Primary,
            });
        }
        if self.has_active_filters() {
            items.push(ActionMenuItem {
                category: ActionCategory::Filter,
                kind: ActionKind::ClearFilters,
                shortcut: "f c",
                label: t.wk_clear_filters().into(),
                detail: None,
                accent: ActionAccent::Warning,
            });
        }
        items.push(ActionMenuItem {
            category: ActionCategory::Filter,
            kind: ActionKind::SyncLinear,
            shortcut: "R",
            label: t.wk_sync_linear().into(),
            detail: None,
            accent: ActionAccent::Default,
        });

        items
    }

    pub fn execute_action(&mut self, action: ActionKind) {
        match action {
            ActionKind::ResolveAttention => self.open_attention_for_selection(),
            ActionKind::DismissAttention => self.dismiss_attention_for_selection(),
            ActionKind::OpenTimelineInTree => self.open_selected_timeline_issue(),
            ActionKind::ToggleTimelineActive => self.toggle_timeline_active_only(),
            ActionKind::CycleTimelineSort => self.cycle_timeline_sort_next(),
            ActionKind::StartIssue => self.start_selected_parent(),
            ActionKind::RefineParent => self.refine_selected_parent(),
            ActionKind::DecomposeParent => self.decompose_selected_parent(),
            ActionKind::WakeParent => self.wake_selected_parent(),
            ActionKind::MessageParent => self.open_parent_message_modal(),
            ActionKind::TogglePause => self.toggle_pause_selected_session(),
            ActionKind::AttachWorker => self.attach_selected_worker(),
            ActionKind::MoveToTodo => self.move_selected_issue_to_todo(),
            ActionKind::ChangeLinearStatus => self.open_linear_status_modal(),
            ActionKind::FoldParent => self.toggle_fold_selected_parent(),
            ActionKind::ViewDiff => self.open_diff_for_selection(),
            ActionKind::OpenViewer => self.open_external_viewer(),
            ActionKind::CreatePr => self.open_create_pr_modal(),
            ActionKind::RunAiReview => self.run_review_for_selection(),
            ActionKind::RequestChanges => self.open_request_changes_modal(),
            ActionKind::ResolveConflicts => self.open_resolve_conflicts_modal(),
            ActionKind::ApproveMerge => self.open_approve_modal(),
            ActionKind::ToggleMuteReview => self.toggle_mute_review_for_selection(),
            ActionKind::OpenInLinear => self.open_selected_in_linear(),
            ActionKind::OpenWorkerConfig => self.open_worker_config_modal(),
            ActionKind::OpenHeartbeat => self.open_heartbeat_modal(),
            ActionKind::OpenNotifications => self.open_notifications_modal(),
            ActionKind::OpenUsage => self.set_view(ViewMode::Usage),
            ActionKind::OpenSettings => self.set_view(ViewMode::Settings),
            ActionKind::ToggleDetailMeta => self.toggle_detail_meta(),
            ActionKind::CycleRepoFilter => self.cycle_repo_filter(),
            ActionKind::ToggleBacklog => self.toggle_backlog_visible(),
            ActionKind::StartSearch => {
                if matches!(self.view, ViewMode::Tree | ViewMode::Board) {
                    self.start_search();
                }
            }
            ActionKind::ClearFilters => self.clear_filters(),
            ActionKind::CycleUsageSort => self.cycle_usage_sort(),
            ActionKind::ToggleUsageArchived => self.toggle_usage_archived(),
            ActionKind::SyncLinear => self.sync_linear(),
            ActionKind::JumpTop => self.move_top(),
            ActionKind::TabOverview => {
                self.reset_detail_scrolls();
                self.detail_tab = DetailTab::Overview;
                if self.is_compact() && self.view == ViewMode::Tree {
                    self.compact_tree_detail = true;
                }
            }
            ActionKind::TabLogs => {
                self.reset_detail_scrolls();
                self.detail_tab = DetailTab::Logs;
                if self.is_compact() && self.view == ViewMode::Tree {
                    self.compact_tree_detail = true;
                }
            }
            ActionKind::TabParentMemo => {
                self.reset_detail_scrolls();
                self.detail_tab = DetailTab::ParentMemo;
                if self.is_compact() && self.view == ViewMode::Tree {
                    self.compact_tree_detail = true;
                }
            }
            ActionKind::TabDiff => self.open_diff_for_selection(),
        }
    }

    pub fn handle_prefix_key(&mut self, prefix: KeyPrefix, key: KeyEvent) {
        self.pending_prefix = None;
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {}
            KeyCode::Char('?') => {
                self.help_scroll = 0;
                self.show_help = true;
            }
            KeyCode::Char(c) => {
                let entries = self.which_key_entries(prefix);
                if let Some(entry) = entries.into_iter().find(|e| e.key == c) {
                    self.execute_action(entry.action);
                }
            }
            _ => {}
        }
    }

    pub(super) fn handle_action_menu_key(&mut self, key: KeyEvent) {
        let items = self.action_menu_items();
        let len = items.len();
        let Some(ActiveModal::ActionMenu(modal)) = &mut self.modal else {
            return;
        };
        if len > 0 && modal.selected >= len {
            modal.selected = len - 1;
        }

        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('d') if len > 0 => {
                    modal.selected = (modal.selected + 5).min(len - 1);
                }
                KeyCode::Char('u') => {
                    modal.selected = modal.selected.saturating_sub(5);
                }
                _ => {}
            }
            return;
        }

        match key.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char(' ') => {
                self.modal = None;
            }
            KeyCode::Char('j') | KeyCode::Down if len > 0 => {
                modal.selected = (modal.selected + 1) % len;
            }
            KeyCode::Char('k') | KeyCode::Up if len > 0 => {
                modal.selected = (modal.selected + len - 1) % len;
            }
            KeyCode::PageDown if len > 0 => {
                modal.selected = (modal.selected + 5).min(len - 1);
            }
            KeyCode::PageUp => {
                modal.selected = modal.selected.saturating_sub(5);
            }
            KeyCode::Char('g') | KeyCode::Home => {
                modal.selected = 0;
            }
            KeyCode::Char('G') | KeyCode::End if len > 0 => {
                modal.selected = len - 1;
            }
            KeyCode::Enter => {
                if let Some(item) = items.get(modal.selected) {
                    let kind = item.kind;
                    self.modal = None;
                    self.execute_action(kind);
                } else {
                    self.modal = None;
                }
            }
            _ => {}
        }
    }
}
