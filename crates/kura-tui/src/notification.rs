use crate::i18n::Text;
use kura_core::{AttentionId, IssueId, IssueStatus, SessionId, SessionStatus, StateSnapshot};
use std::collections::{HashMap, HashSet};

/// Ticks a notification stays on screen (tick = 250ms, so 8 seconds).
pub const NOTIFICATION_TTL: u8 = 32;
pub const MAX_VISIBLE_NOTIFICATIONS: usize = 3;
/// Notifications kept in the in-memory history shown by the notifications modal.
pub const NOTIFICATION_HISTORY_LIMIT: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationLevel {
    Info,
    Success,
    Attention,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub level: NotificationLevel,
    pub issue_key: String,
    pub issue_title: Option<String>,
    pub message: String,
    pub ttl: u8,
}

/// A notification kept after its toast has expired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationRecord {
    pub at: chrono::DateTime<chrono::Local>,
    pub level: NotificationLevel,
    pub issue_key: String,
    pub issue_title: Option<String>,
    pub message: String,
}

/// Remembers the last observed state and reports what changed since then.
/// Issues, sessions, and attentions that first appear (e.g. after a Linear sync) are recorded
/// without notifying, so only transitions of already known items surface.
#[derive(Debug, Default)]
pub struct NotificationTracker {
    seeded: bool,
    issue_status: HashMap<IssueId, IssueStatus>,
    session_status: HashMap<SessionId, SessionStatus>,
    pending_attentions: HashSet<AttentionId>,
}

impl NotificationTracker {
    #[cfg(test)]
    pub fn observe(&mut self, state: &StateSnapshot) -> Vec<Notification> {
        self.observe_in(state, Text::new(kura_core::Language::En))
    }

    pub fn observe_in(&mut self, state: &StateSnapshot, text: Text) -> Vec<Notification> {
        if !self.seeded {
            self.remember(state);
            return Vec::new();
        }

        let new_attentions: Vec<_> = state
            .attentions
            .iter()
            .filter(|a| a.is_pending() && !self.pending_attentions.contains(&a.id))
            .collect();
        let mut notified_issues: HashSet<&IssueId> = HashSet::new();

        // A failed worker also flips its issue to WaitingHuman and raises an attention in the
        // same tick, so failures are detected first and absorb the other two.
        let mut failures = Vec::new();
        for sess in &state.sessions {
            // Sessions are never created by a Linear sync, so an unknown one that is already
            // Failed is a worker that failed to launch.
            let was_failed = self.session_status.get(&sess.id) == Some(&SessionStatus::Failed);
            if sess.status != SessionStatus::Failed
                || was_failed
                || !notified_issues.insert(&sess.issue_id)
            {
                continue;
            }
            let message = match new_attentions.iter().find(|a| a.issue_id == sess.issue_id) {
                Some(att) => text.notif_agent_failed_with_title(&att.title),
                None => text.notif_agent_failed().into(),
            };
            failures.push(notification(
                NotificationLevel::Error,
                issue_key(state, &sess.issue_id),
                issue_title(state, &sess.issue_id),
                message,
            ));
        }

        let mut attentions = Vec::new();
        for att in &new_attentions {
            if !notified_issues.insert(&att.issue_id) {
                continue;
            }
            attentions.push(notification(
                NotificationLevel::Attention,
                issue_key(state, &att.issue_id),
                issue_title(state, &att.issue_id),
                text.notif_needs_decision(&att.title),
            ));
        }

        // External sessions (e.g. standalone `claude` via hooks) raise WaitingHuman without
        // creating an AttentionRequest, so surface transitions into WaitingHuman directly.
        for sess in &state.sessions {
            if !sess.is_external() || sess.status != SessionStatus::WaitingHuman {
                continue;
            }
            let was_waiting =
                self.session_status.get(&sess.id) == Some(&SessionStatus::WaitingHuman);
            if was_waiting {
                continue;
            }
            let detail = sess
                .progress
                .blocker_note
                .as_deref()
                .unwrap_or("approval required");
            attentions.push(notification(
                NotificationLevel::Attention,
                state.session_display_key(sess),
                issue_title(state, &sess.issue_id),
                text.notif_external_needs_attention(detail),
            ));
        }

        let mut transitions = Vec::new();
        for issue in &state.issues {
            let Some(prev) = self.issue_status.get(&issue.id) else {
                continue;
            };
            let current = state.effective_human_status(issue);
            if *prev == current || notified_issues.contains(&issue.id) {
                continue;
            }
            let (level, label) = match current {
                IssueStatus::WaitingHuman => {
                    (NotificationLevel::Attention, text.issue_status(current))
                }
                IssueStatus::InReview => {
                    if state.is_awaiting_team_review(issue) {
                        continue;
                    }
                    let label = if state.is_awaiting_pr_for_team_review(issue) {
                        text.notif_ready_for_pr()
                    } else {
                        text.issue_status(current)
                    };
                    (NotificationLevel::Info, label)
                }
                IssueStatus::Done => (NotificationLevel::Success, text.issue_status(current)),
                IssueStatus::Failed => (NotificationLevel::Error, text.issue_status(current)),
                IssueStatus::Backlog
                | IssueStatus::Ready
                | IssueStatus::InProgress
                | IssueStatus::Archived => continue,
            };
            let title = (!issue.title.trim().is_empty()).then(|| issue.title.clone());
            transitions.push(notification(
                level,
                issue.key.clone(),
                title,
                format!("{label}: {}", issue.title),
            ));
        }

        self.remember(state);
        // Newest-last order matters: the visible cap drops from the front, so the items that
        // need a response go last.
        transitions
            .into_iter()
            .chain(failures)
            .chain(attentions)
            .collect()
    }

    fn remember(&mut self, state: &StateSnapshot) {
        self.seeded = true;
        self.issue_status = state
            .issues
            .iter()
            .map(|i| (i.id.clone(), state.effective_human_status(i)))
            .collect();
        self.session_status = state
            .sessions
            .iter()
            .map(|s| (s.id.clone(), s.status))
            .collect();
        self.pending_attentions = state
            .attentions
            .iter()
            .filter(|a| a.is_pending())
            .map(|a| a.id.clone())
            .collect();
    }
}

fn issue_key(state: &StateSnapshot, id: &IssueId) -> String {
    state
        .issue_by_id(id)
        .map(|i| i.key.clone())
        .unwrap_or_else(|| id.0.clone())
}

fn issue_title(state: &StateSnapshot, id: &IssueId) -> Option<String> {
    state
        .issue_by_id(id)
        .map(|i| i.title.trim())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

fn notification(
    level: NotificationLevel,
    issue_key: String,
    issue_title: Option<String>,
    message: String,
) -> Notification {
    Notification {
        level,
        issue_key,
        issue_title,
        message,
        ttl: NOTIFICATION_TTL,
    }
}

/// Adds new notifications (newest last), keeping at most `MAX_VISIBLE_NOTIFICATIONS`.
pub fn push_notifications(queue: &mut Vec<Notification>, new: Vec<Notification>) {
    queue.extend(new);
    let overflow = queue.len().saturating_sub(MAX_VISIBLE_NOTIFICATIONS);
    queue.drain(..overflow);
}

/// Appends `new` to the history (newest last), keeping at most `NOTIFICATION_HISTORY_LIMIT`.
pub fn record_notifications(history: &mut Vec<NotificationRecord>, new: &[Notification]) {
    let at = chrono::Local::now();
    history.extend(new.iter().map(|n| NotificationRecord {
        at,
        level: n.level,
        issue_key: n.issue_key.clone(),
        issue_title: n.issue_title.clone(),
        message: n.message.clone(),
    }));
    let overflow = history.len().saturating_sub(NOTIFICATION_HISTORY_LIMIT);
    history.drain(..overflow);
}

/// Counts down every notification by one tick and drops expired ones.
pub fn expire_notifications(queue: &mut Vec<Notification>) {
    queue.retain_mut(|n| {
        n.ttl = n.ttl.saturating_sub(1);
        n.ttl > 0
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use kura_core::{
        AgentBackend, AgentSession, AttentionRequest, AttentionSeverity, AttentionStatus, Issue,
        IssueKind, RepoId, SessionRole,
    };

    fn issue(id: &str, status: IssueStatus) -> Issue {
        Issue {
            id: IssueId(id.into()),
            key: id.to_uppercase(),
            title: format!("title {id}"),
            description: String::new(),
            repo_id: RepoId("repo".into()),
            kind: IssueKind::Sub {
                parent_id: IssueId("parent".into()),
            },
            status,
            linear_url: String::new(),
            branch_name: None,
            pr_url: None,
            review_summary: None,
            agent_review: None,
            linear_fields: None,
            review_muted: false,
        }
    }

    fn attention(id: &str, issue_id: &str) -> AttentionRequest {
        AttentionRequest {
            id: AttentionId(id.into()),
            issue_id: IssueId(issue_id.into()),
            session_id: SessionId("s".into()),
            repo_id: RepoId("repo".into()),
            role: SessionRole::SubWorker,
            severity: AttentionSeverity::Decision,
            title: "pick one".into(),
            question: String::new(),
            context: String::new(),
            options: vec![],
            created_at: Utc::now(),
            status: AttentionStatus::Pending,
        }
    }

    fn session(id: &str, issue_id: &str, status: SessionStatus) -> AgentSession {
        let now = Utc::now();
        AgentSession {
            id: SessionId(id.into()),
            issue_id: IssueId(issue_id.into()),
            repo_id: RepoId("repo".into()),
            role: SessionRole::SubWorker,
            status,
            backend: AgentBackend::ClaudeCode,
            model: "opus".into(),
            effort: None,
            external_session_id: None,
            worktree_path: None,
            progress_pct: 0,
            tokens_used: 0,
            token_usage: kura_core::TokenUsage::default(),
            started_at: now,
            updated_at: now,
            logs: vec![],
            final_report: None,
            progress: kura_core::SessionProgress::default(),
        }
    }

    fn snapshot(issues: Vec<Issue>) -> StateSnapshot {
        StateSnapshot {
            issues,
            ..Default::default()
        }
    }

    #[test]
    fn first_observation_does_not_notify() {
        let mut t = NotificationTracker::default();
        let mut s = snapshot(vec![issue("a", IssueStatus::Done)]);
        s.attentions.push(attention("att", "a"));
        assert!(t.observe(&s).is_empty());
    }

    #[test]
    fn issue_transition_to_in_review_notifies_once() {
        let mut t = NotificationTracker::default();
        t.observe(&snapshot(vec![issue("a", IssueStatus::InProgress)]));
        let n = t.observe(&snapshot(vec![issue("a", IssueStatus::InReview)]));
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].issue_key, "A");
        assert_eq!(n[0].level, NotificationLevel::Info);
        assert!(n[0].message.contains("In Review"), "{}", n[0].message);
        assert!(
            t.observe(&snapshot(vec![issue("a", IssueStatus::InReview)]))
                .is_empty()
        );
    }

    #[test]
    fn transition_to_in_progress_is_not_notified() {
        let mut t = NotificationTracker::default();
        t.observe(&snapshot(vec![issue("a", IssueStatus::Ready)]));
        assert!(
            t.observe(&snapshot(vec![issue("a", IssueStatus::InProgress)]))
                .is_empty()
        );
    }

    #[test]
    fn newly_appearing_issue_is_not_notified() {
        let mut t = NotificationTracker::default();
        t.observe(&snapshot(vec![]));
        assert!(
            t.observe(&snapshot(vec![issue("a", IssueStatus::Done)]))
                .is_empty()
        );
    }

    #[test]
    fn new_pending_attention_notifies() {
        let mut t = NotificationTracker::default();
        t.observe(&snapshot(vec![issue("a", IssueStatus::WaitingHuman)]));
        let mut s = snapshot(vec![issue("a", IssueStatus::WaitingHuman)]);
        s.attentions.push(attention("att", "a"));
        let n = t.observe(&s);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].level, NotificationLevel::Attention);
        assert!(n[0].message.contains("pick one"), "{}", n[0].message);
    }

    #[test]
    fn attention_and_status_change_in_same_tick_notify_once() {
        let mut t = NotificationTracker::default();
        t.observe(&snapshot(vec![issue("a", IssueStatus::InProgress)]));
        let mut s = snapshot(vec![issue("a", IssueStatus::WaitingHuman)]);
        s.attentions.push(attention("att", "a"));
        let n = t.observe(&s);
        assert_eq!(n.len(), 1);
        assert!(n[0].message.contains("pick one"), "{}", n[0].message);
    }

    #[test]
    fn session_failure_notifies() {
        let mut t = NotificationTracker::default();
        let mut s = snapshot(vec![issue("a", IssueStatus::InProgress)]);
        s.sessions.push(session("s1", "a", SessionStatus::Running));
        t.observe(&s);
        s.sessions[0].status = SessionStatus::Failed;
        let n = t.observe(&s);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].level, NotificationLevel::Error);
        assert_eq!(n[0].issue_key, "A");
        assert_eq!(n[0].message, "agent failed");
    }

    #[test]
    fn worker_failure_with_attention_notifies_as_error() {
        // The engine marks the session Failed, the issue WaitingHuman, and raises an attention
        // in the same tick; the failure is what the user needs to see.
        let mut t = NotificationTracker::default();
        let mut s = snapshot(vec![issue("a", IssueStatus::InProgress)]);
        s.sessions.push(session("s1", "a", SessionStatus::Running));
        t.observe(&s);
        s.sessions[0].status = SessionStatus::Failed;
        s.issues[0].status = IssueStatus::WaitingHuman;
        s.attentions.push(attention("att", "a"));
        let n = t.observe(&s);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].level, NotificationLevel::Error);
        assert!(n[0].message.contains("pick one"), "{}", n[0].message);
    }

    #[test]
    fn session_that_appears_already_failed_notifies() {
        let mut t = NotificationTracker::default();
        t.observe(&snapshot(vec![issue("a", IssueStatus::Ready)]));
        let mut s = snapshot(vec![issue("a", IssueStatus::WaitingHuman)]);
        s.sessions.push(session("s1", "a", SessionStatus::Failed));
        let n = t.observe(&s);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].level, NotificationLevel::Error);
    }

    #[test]
    fn attentions_come_last_so_the_visible_cap_keeps_them() {
        let mut t = NotificationTracker::default();
        let ids = ["a", "b", "c", "d"];
        t.observe(&snapshot(
            ids.iter()
                .map(|id| issue(id, IssueStatus::InProgress))
                .collect(),
        ));
        let mut s = snapshot(ids.iter().map(|id| issue(id, IssueStatus::Done)).collect());
        s.issues[0].status = IssueStatus::WaitingHuman;
        s.attentions.push(attention("att", "a"));
        let mut q = Vec::new();
        push_notifications(&mut q, t.observe(&s));
        assert_eq!(
            q.last().map(|n| n.level),
            Some(NotificationLevel::Attention)
        );
    }

    #[test]
    fn queue_keeps_newest_and_expires_after_ttl() {
        let mut q = Vec::new();
        let make = |k: &str| notification(NotificationLevel::Info, k.into(), None, String::new());
        push_notifications(&mut q, vec![make("1"), make("2"), make("3"), make("4")]);
        let keys: Vec<_> = q.iter().map(|n| n.issue_key.as_str()).collect();
        assert_eq!(keys, ["2", "3", "4"]);
        for _ in 0..NOTIFICATION_TTL - 1 {
            expire_notifications(&mut q);
        }
        assert_eq!(q.len(), 3);
        expire_notifications(&mut q);
        assert!(q.is_empty());
    }

    #[test]
    fn japanese_notifications_use_localized_messages() {
        let ja = Text::new(kura_core::Language::Ja);
        let mut t = NotificationTracker::default();
        let mut s = snapshot(vec![issue("a", IssueStatus::InProgress)]);
        s.sessions.push(session("s1", "a", SessionStatus::Running));
        assert!(t.observe_in(&s, ja).is_empty());

        s.issues[0].status = IssueStatus::InReview;
        let review_notifs = t.observe_in(&s, ja);
        assert_eq!(review_notifs.len(), 1);
        assert!(
            review_notifs[0].message.contains("レビュー待ち"),
            "{}",
            review_notifs[0].message
        );

        s.attentions.push(attention("att", "a"));
        let att_notifs = t.observe_in(&s, ja);
        assert_eq!(att_notifs.len(), 1);
        assert!(
            att_notifs[0].message.contains("判断待ち: pick one"),
            "{}",
            att_notifs[0].message
        );
    }

    #[test]
    fn defers_in_review_notification_until_ai_review_finishes() {
        let mut t = NotificationTracker::default();
        let mut s = snapshot(vec![issue("a", IssueStatus::InProgress)]);
        assert!(t.observe(&s).is_empty());

        // Worker moves issue to InReview and AI review starts in the same tick -> no human notification yet
        s.issues[0].status = IssueStatus::InReview;
        let mut rev = session("rev-1", "a", SessionStatus::Running);
        rev.role = SessionRole::Reviewer;
        s.sessions.push(rev);
        assert!(t.observe(&s).is_empty());

        // AI review completes -> now notify human that the task is In Review
        s.sessions[0].status = SessionStatus::Completed;
        let notifs = t.observe(&s);
        assert_eq!(notifs.len(), 1);
        assert_eq!(notifs[0].level, NotificationLevel::Info);
        assert!(notifs[0].message.contains("In Review"));
    }

    #[test]
    fn history_keeps_notifications_after_they_expire_and_caps_at_limit() {
        let mut history = Vec::new();
        let toast = |n: usize| Notification {
            level: NotificationLevel::Info,
            issue_key: format!("SIX-{n}"),
            issue_title: None,
            message: format!("msg {n}"),
            ttl: NOTIFICATION_TTL,
        };

        record_notifications(&mut history, &[toast(1), toast(2)]);
        assert_eq!(history.len(), 2);
        assert_eq!(history[1].issue_key, "SIX-2", "newest last");

        let many: Vec<_> = (0..NOTIFICATION_HISTORY_LIMIT + 5).map(toast).collect();
        record_notifications(&mut history, &many);
        assert_eq!(history.len(), NOTIFICATION_HISTORY_LIMIT);
        assert_eq!(
            history.last().unwrap().issue_key,
            format!("SIX-{}", NOTIFICATION_HISTORY_LIMIT + 4)
        );
    }
}
