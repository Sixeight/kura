use kura_core::{AttentionId, IssueId, IssueStatus, SessionId, SessionStatus, StateSnapshot};
use std::collections::{HashMap, HashSet};

/// Ticks a notification stays on screen (tick = 250ms, so 8 seconds).
pub const NOTIFICATION_TTL: u8 = 32;
pub const MAX_VISIBLE_NOTIFICATIONS: usize = 3;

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
    pub message: String,
    pub ttl: u8,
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
    pub fn observe(&mut self, state: &StateSnapshot) -> Vec<Notification> {
        let mut out = Vec::new();
        let mut notified_issues: HashSet<&IssueId> = HashSet::new();

        if self.seeded {
            for att in state.attentions.iter().filter(|a| a.is_pending()) {
                if self.pending_attentions.contains(&att.id) {
                    continue;
                }
                let key = issue_key(state, &att.issue_id);
                out.push(notification(
                    NotificationLevel::Attention,
                    key,
                    format!("needs a decision: {}", att.title),
                ));
                notified_issues.insert(&att.issue_id);
            }

            for issue in &state.issues {
                let Some(prev) = self.issue_status.get(&issue.id) else {
                    continue;
                };
                if *prev == issue.status || notified_issues.contains(&issue.id) {
                    continue;
                }
                let level = match issue.status {
                    IssueStatus::WaitingHuman => NotificationLevel::Attention,
                    IssueStatus::InReview => NotificationLevel::Info,
                    IssueStatus::Done => NotificationLevel::Success,
                    IssueStatus::Failed => NotificationLevel::Error,
                    IssueStatus::Backlog | IssueStatus::Ready | IssueStatus::InProgress => {
                        continue;
                    }
                };
                out.push(notification(
                    level,
                    issue.key.clone(),
                    format!("{}: {}", issue.status.label(), issue.title),
                ));
                notified_issues.insert(&issue.id);
            }

            for sess in &state.sessions {
                let Some(prev) = self.session_status.get(&sess.id) else {
                    continue;
                };
                if *prev == sess.status
                    || sess.status != SessionStatus::Failed
                    || notified_issues.contains(&sess.issue_id)
                {
                    continue;
                }
                out.push(notification(
                    NotificationLevel::Error,
                    issue_key(state, &sess.issue_id),
                    "agent session failed".into(),
                ));
                notified_issues.insert(&sess.issue_id);
            }
        }

        self.seeded = true;
        self.issue_status = state
            .issues
            .iter()
            .map(|i| (i.id.clone(), i.status))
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
        out
    }
}

fn issue_key(state: &StateSnapshot, id: &IssueId) -> String {
    state
        .issue_by_id(id)
        .map(|i| i.key.clone())
        .unwrap_or_else(|| id.0.clone())
}

fn notification(level: NotificationLevel, issue_key: String, message: String) -> Notification {
    Notification {
        level,
        issue_key,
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
            external_session_id: None,
            worktree_path: None,
            progress_pct: 0,
            tokens_used: 0,
            started_at: now,
            updated_at: now,
            logs: vec![],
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
    }

    #[test]
    fn queue_keeps_newest_and_expires_after_ttl() {
        let mut q = Vec::new();
        let make = |k: &str| notification(NotificationLevel::Info, k.into(), String::new());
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
}
