//! Reports kura's state to the terminal with the Program Status Protocol (OSC 7501), which Rex
//! shows as tab indicators and notifications. Spec: https://www.superlogical.com/rex/docs/build/program-status

use kura_core::{AttentionSeverity, IssueId, IssueStatus, StateSnapshot};
use std::collections::{BTreeMap, HashSet};

const APP: &str = "kura";
const MAX_TITLE_BYTES: usize = 192;
const MAX_MSG_BYTES: usize = 2048;
const MAX_ID_SEGMENT_BYTES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockedKind {
    Permission,
    Question,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    state: State,
    kind: Option<BlockedKind>,
    title: Option<String>,
    msg: Option<String>,
}

/// Tracks what was last written so that only changed records are re-sent each tick.
#[derive(Debug, Default)]
pub struct RexStatus {
    known: HashSet<IssueId>,
    /// Issues that were already In Review/Done/Failed when first seen (at startup or after a
    /// Linear sync); their finish is not news, so it is not reported until they run again.
    settled_when_first_seen: HashSet<IssueId>,
    /// Last report written per record id ("" is the root record).
    sent: BTreeMap<String, String>,
}

impl RexStatus {
    /// Returns the OSC 7501 sequences to write so the terminal matches `state`.
    pub fn update(&mut self, state: &StateSnapshot) -> Vec<String> {
        self.track_settled(state);
        let children = self.child_records(state);
        let root = root_record(&children);

        let mut out = Vec::new();
        self.send("", &root, &mut out);
        for (id, (_, record)) in &children {
            self.send(id, record, &mut out);
        }
        let stale: Vec<String> = self
            .sent
            .keys()
            .filter(|id| !id.is_empty() && !children.contains_key(*id))
            .cloned()
            .collect();
        for id in stale {
            self.sent.remove(&id);
            out.push(osc(&format!("state=clear:id={id}")));
        }
        out
    }

    /// Forgets what was sent, so the next `update` re-sends every record. Use after another
    /// program had the terminal and may have overwritten the root record.
    pub fn invalidate(&mut self) {
        // Keep the ids so records that disappear meanwhile are still cleared.
        self.sent.values_mut().for_each(String::clear);
    }

    /// Removes the records this process created and leaves the root idle. A bare `clear` is not
    /// used because it would also remove records other programs put on the terminal.
    pub fn shutdown(&mut self) -> Vec<String> {
        let mut out: Vec<String> = self
            .sent
            .keys()
            .filter(|id| !id.is_empty())
            .map(|id| osc(&format!("state=clear:id={id}")))
            .collect();
        out.push(osc(&format!("state=idle:app={APP}")));
        self.sent.clear();
        out
    }

    fn track_settled(&mut self, state: &StateSnapshot) {
        for issue in &state.issues {
            let first_seen = self.known.insert(issue.id.clone());
            let status = state.effective_human_status(issue);
            if !is_settled(status) {
                self.settled_when_first_seen.remove(&issue.id);
            } else if first_seen {
                self.settled_when_first_seen.insert(issue.id.clone());
            }
        }
    }

    /// One record per issue that is running, waiting on the user, or finished since kura
    /// started, keyed by record id. The issue key is kept for the root record's message.
    fn child_records(&self, state: &StateSnapshot) -> BTreeMap<String, (String, Record)> {
        let mut records = BTreeMap::new();
        for issue in &state.issues {
            if state.is_issue_archived(issue) {
                continue;
            }
            let quiet = self.settled_when_first_seen.contains(&issue.id);
            let Some(id) = record_id(&issue.key) else {
                continue;
            };
            let status = state.effective_human_status(issue);
            let (record_state, kind, msg) = match state.pending_attention_for_issue(&issue.id) {
                Some(att) => (
                    State::Blocked,
                    Some(blocked_kind(att.severity)),
                    att.title.clone(),
                ),
                None => match status {
                    IssueStatus::InProgress => (State::Working, None, issue.title.clone()),
                    IssueStatus::WaitingHuman => (
                        State::Blocked,
                        Some(BlockedKind::Question),
                        status_msg(status, &issue.title),
                    ),
                    IssueStatus::InReview | IssueStatus::Done if !quiet => {
                        (State::Done, None, status_msg(status, &issue.title))
                    }
                    IssueStatus::Failed if !quiet => {
                        (State::Error, None, status_msg(status, &issue.title))
                    }
                    IssueStatus::InReview | IssueStatus::Done | IssueStatus::Failed => continue,
                    IssueStatus::Backlog | IssueStatus::Ready | IssueStatus::Archived => continue,
                },
            };
            let record = Record {
                state: record_state,
                kind,
                title: Some(issue.key.clone()),
                msg: Some(msg),
            };
            records.insert(id, (issue.key.clone(), record));
        }

        // Include active external agent sessions (e.g. standalone `claude` via hooks) so
        // waiting/working states surface on kura's Rex tab as well.
        for sess in &state.sessions {
            if !sess.is_external() {
                continue;
            }
            let (record_state, kind, msg) = match sess.status {
                kura_core::SessionStatus::WaitingHuman => (
                    State::Blocked,
                    Some(BlockedKind::Permission),
                    sess.progress
                        .blocker_note
                        .clone()
                        .unwrap_or_else(|| "Approval needed".into()),
                ),
                kura_core::SessionStatus::Running => (
                    State::Working,
                    None,
                    sess.progress
                        .current_summary
                        .clone()
                        .or_else(|| {
                            state
                                .external_meta(&sess.id)
                                .and_then(|m| m.prompt_summary.clone())
                        })
                        .unwrap_or_else(|| "External agent working".into()),
                ),
                _ => continue,
            };
            let label = state.session_display_key(sess);
            let Some(id) = record_id(&format!("ext-{}", sess.id.0)) else {
                continue;
            };
            let record = Record {
                state: record_state,
                kind,
                title: Some(label.clone()),
                msg: Some(msg),
            };
            records.insert(id, (label, record));
        }
        records
    }

    fn send(&mut self, id: &str, record: &Record, out: &mut Vec<String>) {
        let report = encode(id, record);
        if self.sent.get(id) != Some(&report) {
            out.push(report.clone());
            self.sent.insert(id.to_string(), report);
        }
    }
}

fn is_settled(status: IssueStatus) -> bool {
    matches!(
        status,
        IssueStatus::InReview | IssueStatus::Done | IssueStatus::Failed
    )
}

fn blocked_kind(severity: AttentionSeverity) -> BlockedKind {
    match severity {
        AttentionSeverity::Approval => BlockedKind::Permission,
        AttentionSeverity::Blocker | AttentionSeverity::Decision => BlockedKind::Question,
    }
}

fn status_msg(status: IssueStatus, title: &str) -> String {
    format!("{}: {title}", status.label())
}

/// The root record shows the most urgent child state: blocked > error > working > done > idle.
fn root_record(children: &BTreeMap<String, (String, Record)>) -> Record {
    let count = |s: State| children.values().filter(|(_, r)| r.state == s).count();
    let blocked: Vec<&(String, Record)> = children
        .values()
        .filter(|(_, r)| r.state == State::Blocked)
        .collect();

    if let Some((key, first)) = blocked.first() {
        let mut msg = format!("{key}: {}", first.msg.as_deref().unwrap_or_default());
        if blocked.len() > 1 {
            msg.push_str(&format!(" (+{} more)", blocked.len() - 1));
        }
        return Record {
            state: State::Blocked,
            kind: first.kind,
            title: None,
            msg: Some(msg),
        };
    }

    let (failed, running, done) = (
        count(State::Error),
        count(State::Working),
        count(State::Done),
    );
    let state = if failed > 0 {
        State::Error
    } else if running > 0 {
        State::Working
    } else if done > 0 {
        State::Done
    } else {
        State::Idle
    };
    let summary: Vec<String> = [(failed, "failed"), (running, "running"), (done, "done")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, label)| format!("{n} {label}"))
        .collect();
    Record {
        state,
        kind: None,
        title: None,
        msg: (!summary.is_empty()).then(|| summary.join(", ")),
    }
}

fn encode(id: &str, record: &Record) -> String {
    let state = match record.state {
        State::Idle => "idle",
        State::Working => "working",
        State::Done => "done",
        State::Blocked => "blocked",
        State::Error => "error",
    };
    let mut pairs = vec![format!("state={state}")];
    if let Some(kind) = record.kind {
        let kind = match kind {
            BlockedKind::Permission => "permission",
            BlockedKind::Question => "question",
        };
        pairs.push(format!("kind={kind}"));
    }
    if id.is_empty() {
        pairs.push(format!("app={APP}"));
    } else {
        pairs.push(format!("id={id}"));
    }
    if let Some(title) = &record.title {
        pairs.push(format!(
            "title={}",
            base64(&clean_text(title, MAX_TITLE_BYTES))
        ));
    }
    if let Some(msg) = &record.msg {
        pairs.push(format!("msg={}", base64(&clean_text(msg, MAX_MSG_BYTES))));
    }
    osc(&pairs.join(":"))
}

fn osc(pairs: &str) -> String {
    format!("\x1b]7501;{pairs}\x1b\\")
}

fn base64(text: &str) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(text.len().div_ceil(3) * 4);
    for chunk in text.as_bytes().chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i) & 0x3f) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The protocol discards a whole report whose text has a control character or is too long,
/// so replace control characters with spaces and cut at a character boundary.
fn clean_text(text: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    for c in text.chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if out.len() + c.len_utf8() > max_bytes {
            break;
        }
        out.push(c);
    }
    out
}

fn record_id(key: &str) -> Option<String> {
    let id: String = key
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-'))
        .take(MAX_ID_SEGMENT_BYTES)
        .collect();
    (!id.is_empty()).then_some(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use kura_core::{
        AttentionId, AttentionRequest, AttentionStatus, Issue, IssueKind, RepoId, SessionId,
        SessionRole,
    };

    fn issue(key: &str, status: IssueStatus) -> Issue {
        Issue {
            id: IssueId(format!("id-{key}")),
            key: key.into(),
            title: format!("title of {key}"),
            description: String::new(),
            repo_id: RepoId("repo".into()),
            kind: IssueKind::Parent,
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

    fn attention(issue: &Issue, severity: AttentionSeverity, title: &str) -> AttentionRequest {
        AttentionRequest {
            id: AttentionId(format!("att-{}", issue.key)),
            issue_id: issue.id.clone(),
            session_id: SessionId("s".into()),
            repo_id: issue.repo_id.clone(),
            role: SessionRole::SubWorker,
            severity,
            title: title.into(),
            question: String::new(),
            context: String::new(),
            options: vec![],
            created_at: Utc::now(),
            status: AttentionStatus::Pending,
        }
    }

    fn snapshot(issues: Vec<Issue>) -> StateSnapshot {
        StateSnapshot {
            issues,
            ..Default::default()
        }
    }

    fn report(pairs: &str) -> String {
        format!("\x1b]7501;{pairs}\x1b\\")
    }

    #[test]
    fn base64_matches_spec_examples() {
        assert_eq!(base64("Deploying v2.4.1"), "RGVwbG95aW5nIHYyLjQuMQ==");
        assert_eq!(base64("Healthy"), "SGVhbHRoeQ==");
        assert_eq!(base64("US East"), "VVMgRWFzdA==");
        assert_eq!(base64(""), "");
    }

    #[test]
    fn running_issue_reports_working_child_and_root() {
        let mut rex = RexStatus::default();
        let out = rex.update(&snapshot(vec![issue("SIX-1", IssueStatus::InProgress)]));
        assert_eq!(
            out,
            vec![
                report(&format!(
                    "state=working:app=kura:msg={}",
                    base64("1 running")
                )),
                report(&format!(
                    "state=working:id=SIX-1:title={}:msg={}",
                    base64("SIX-1"),
                    base64("title of SIX-1")
                )),
            ]
        );
    }

    #[test]
    fn unchanged_state_sends_nothing() {
        let mut rex = RexStatus::default();
        let snap = snapshot(vec![issue("SIX-1", IssueStatus::InProgress)]);
        assert!(!rex.update(&snap).is_empty());
        assert!(rex.update(&snap).is_empty());
    }

    #[test]
    fn pending_attention_reports_blocked_with_kind() {
        let mut rex = RexStatus::default();
        let a = issue("SIX-1", IssueStatus::WaitingHuman);
        let b = issue("SIX-2", IssueStatus::InProgress);
        let mut snap = snapshot(vec![a.clone(), b]);
        snap.attentions = vec![attention(&a, AttentionSeverity::Approval, "Merge?")];
        let out = rex.update(&snap);
        assert_eq!(
            out[0],
            report(&format!(
                "state=blocked:kind=permission:app=kura:msg={}",
                base64("SIX-1: Merge?")
            ))
        );
        assert_eq!(
            out[1],
            report(&format!(
                "state=blocked:kind=permission:id=SIX-1:title={}:msg={}",
                base64("SIX-1"),
                base64("Merge?")
            ))
        );

        snap.attentions[0].severity = AttentionSeverity::Decision;
        let out = rex.update(&snap);
        assert!(out.iter().all(|r| r.contains("kind=question")), "{out:?}");
    }

    #[test]
    fn root_prefers_error_over_working() {
        let mut rex = RexStatus::default();
        let mut snap = snapshot(vec![
            issue("SIX-1", IssueStatus::InProgress),
            issue("SIX-2", IssueStatus::InProgress),
        ]);
        rex.update(&snap);
        snap.issues[1].status = IssueStatus::Failed;
        let out = rex.update(&snap);
        assert_eq!(
            out,
            vec![
                report(&format!(
                    "state=error:app=kura:msg={}",
                    base64("1 failed, 1 running")
                )),
                report(&format!(
                    "state=error:id=SIX-2:title={}:msg={}",
                    base64("SIX-2"),
                    base64("Failed: title of SIX-2")
                )),
            ]
        );
    }

    #[test]
    fn finished_issue_reports_done() {
        let mut rex = RexStatus::default();
        let mut snap = snapshot(vec![issue("SIX-1", IssueStatus::InProgress)]);
        rex.update(&snap);
        snap.issues[0].status = IssueStatus::InReview;
        let out = rex.update(&snap);
        assert_eq!(
            out,
            vec![
                report(&format!("state=done:app=kura:msg={}", base64("1 done"))),
                report(&format!(
                    "state=done:id=SIX-1:title={}:msg={}",
                    base64("SIX-1"),
                    base64("In Review: title of SIX-1")
                )),
            ]
        );
    }

    #[test]
    fn issues_already_settled_at_start_are_not_reported() {
        let mut rex = RexStatus::default();
        let out = rex.update(&snapshot(vec![
            issue("SIX-1", IssueStatus::Done),
            issue("SIX-2", IssueStatus::Failed),
            issue("SIX-3", IssueStatus::Backlog),
        ]));
        assert_eq!(out, vec![report("state=idle:app=kura")]);
    }

    #[test]
    fn settled_issue_with_pending_attention_is_blocked() {
        let mut rex = RexStatus::default();
        let a = issue("SIX-1", IssueStatus::InReview);
        let mut snap = snapshot(vec![a.clone()]);
        snap.attentions = vec![attention(&a, AttentionSeverity::Approval, "Merge?")];
        let out = rex.update(&snap);
        assert!(
            out.iter()
                .any(|r| r.starts_with("\x1b]7501;state=blocked:kind=permission:id=SIX-1")),
            "{out:?}"
        );
    }

    #[test]
    fn attention_raised_later_on_settled_issue_is_blocked() {
        let mut rex = RexStatus::default();
        let a = issue("SIX-1", IssueStatus::InReview);
        let mut snap = snapshot(vec![a.clone()]);
        rex.update(&snap);
        snap.attentions = vec![attention(&a, AttentionSeverity::Decision, "Which?")];
        let out = rex.update(&snap);
        assert!(
            out.iter()
                .any(|r| r.contains("state=blocked:kind=question:id=SIX-1")),
            "{out:?}"
        );
    }

    #[test]
    fn issue_first_seen_already_settled_is_not_reported() {
        let mut rex = RexStatus::default();
        rex.update(&snapshot(vec![]));
        let out = rex.update(&snapshot(vec![
            issue("SIX-1", IssueStatus::Done),
            issue("SIX-2", IssueStatus::Failed),
        ]));
        assert!(out.is_empty(), "{out:?}");
    }

    #[test]
    fn settled_issue_reported_again_after_rework() {
        let mut rex = RexStatus::default();
        let mut snap = snapshot(vec![issue("SIX-1", IssueStatus::Failed)]);
        rex.update(&snap);
        snap.issues[0].status = IssueStatus::InProgress;
        rex.update(&snap);
        snap.issues[0].status = IssueStatus::Failed;
        let out = rex.update(&snap);
        assert!(out.iter().any(|r| r.contains("id=SIX-1")), "{out:?}");
    }

    #[test]
    fn issue_returning_to_rest_or_archived_is_cleared() {
        let mut rex = RexStatus::default();
        let mut snap = snapshot(vec![
            issue("SIX-1", IssueStatus::InProgress),
            issue("SIX-2", IssueStatus::InProgress),
        ]);
        rex.update(&snap);
        snap.issues[0].status = IssueStatus::Ready;
        snap.issues[1].status = IssueStatus::Archived;
        let out = rex.update(&snap);
        assert_eq!(
            out,
            vec![
                report("state=idle:app=kura"),
                report("state=clear:id=SIX-1"),
                report("state=clear:id=SIX-2"),
            ]
        );
    }

    #[test]
    fn invalidate_resends_everything() {
        let mut rex = RexStatus::default();
        let snap = snapshot(vec![issue("SIX-1", IssueStatus::InProgress)]);
        let first = rex.update(&snap);
        rex.invalidate();
        assert_eq!(rex.update(&snap), first);
    }

    #[test]
    fn invalidate_still_clears_records_that_disappeared() {
        let mut rex = RexStatus::default();
        let mut snap = snapshot(vec![issue("SIX-1", IssueStatus::InProgress)]);
        rex.update(&snap);
        rex.invalidate();
        snap.issues[0].status = IssueStatus::Backlog;
        assert!(rex.update(&snap).contains(&report("state=clear:id=SIX-1")));
    }

    #[test]
    fn shutdown_clears_own_children_and_idles_root() {
        let mut rex = RexStatus::default();
        rex.update(&snapshot(vec![issue("SIX-1", IssueStatus::InProgress)]));
        assert_eq!(
            rex.shutdown(),
            vec![
                report("state=clear:id=SIX-1"),
                report("state=idle:app=kura")
            ]
        );
    }

    #[test]
    fn text_is_single_line_and_truncated_on_char_boundaries() {
        assert_eq!(clean_text("a\nb\tc\u{7f}d\u{85}e", 100), "a b c d e");
        let long = "あ".repeat(100); // 300 bytes
        let cut = clean_text(&long, MAX_TITLE_BYTES);
        assert!(cut.len() <= MAX_TITLE_BYTES);
        assert_eq!(cut, "あ".repeat(64));
    }

    #[test]
    fn record_id_follows_spec_grammar() {
        assert_eq!(record_id("SIX-21").as_deref(), Some("SIX-21"));
        assert_eq!(record_id("a b/c:d").as_deref(), Some("abcd"));
        assert_eq!(record_id(&"x".repeat(40)).map(|s| s.len()), Some(32));
        assert_eq!(record_id("日本"), None);
    }

    #[test]
    fn every_report_fits_spec_limits() {
        let mut rex = RexStatus::default();
        let mut a = issue("SIX-1", IssueStatus::InProgress);
        a.title = "長い".repeat(2000);
        let out = rex.update(&snapshot(vec![a]));
        for r in out {
            assert!(r.len() <= 4096, "{}", r.len());
        }
    }

    #[test]
    fn reports_working_while_ai_review_runs_and_done_when_finished() {
        let mut rex = RexStatus::default();
        let mut s = snapshot(vec![issue("SIX-1", IssueStatus::InProgress)]);
        let _ = rex.update(&s);

        s.issues[0].status = IssueStatus::InReview;
        let now = Utc::now();
        s.sessions.push(kura_core::AgentSession {
            id: kura_core::SessionId("rev-1".into()),
            issue_id: s.issues[0].id.clone(),
            repo_id: kura_core::RepoId("r1".into()),
            role: SessionRole::Reviewer,
            status: kura_core::SessionStatus::Running,
            backend: kura_core::AgentBackend::ClaudeCode,
            model: "opus".into(),
            effort: None,
            external_session_id: None,
            worktree_path: None,
            progress_pct: 30,
            tokens_used: 0,
            token_usage: kura_core::TokenUsage::default(),
            started_at: now,
            updated_at: now,
            logs: vec![],
            final_report: None,
            progress: kura_core::SessionProgress::default(),
        });
        // Still working while AI review runs -> no transition to done
        let while_reviewing = rex.update(&s);
        assert!(
            while_reviewing.iter().all(|r| !r.contains("state=done")),
            "{while_reviewing:?}"
        );

        // Once AI review finishes -> transitions to done (In Review)
        s.sessions[0].status = kura_core::SessionStatus::Completed;
        let after_review = rex.update(&s);
        assert!(
            after_review
                .iter()
                .any(|r| r.contains("id=SIX-1") && r.contains("state=done")),
            "{after_review:?}"
        );
    }
}
