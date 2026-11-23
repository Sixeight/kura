//! kura の `IssueStatus` と Linear の workflow state の対応表。
//! 読み取り（Linear → kura）と書き込み（kura → Linear）の両方がここを使う。

use crate::linear::LinearClient;
use crate::model::IssueStatus;
use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::json;
use std::sync::mpsc;
use std::thread;

/// Linear の state を kura の状態に分類する。
/// "In Review" は Linear では `started` 型の一状態で、名前でしか区別できない。
pub fn classify_linear_state(state_type: &str, state_name: &str) -> IssueStatus {
    match state_type {
        "backlog" | "triage" => IssueStatus::Backlog,
        "unstarted" => IssueStatus::Ready,
        "started" if state_name.to_ascii_lowercase().contains("review") => IssueStatus::InReview,
        "started" => IssueStatus::InProgress,
        // Completed / Canceled は Linear 上で終了済みなので Archive 状態にする
        "completed" | "canceled" => IssueStatus::Archived,
        _ => IssueStatus::Ready,
    }
}

/// kura の状態遷移のうち Linear へ反映するもの。それ以外は Linear を動かさない。
/// Ready への遷移は Backlog からの Todo 化だけを反映し、差し戻しやエスカレーションでは動かさない。
pub fn is_pushed_to_linear(previous: IssueStatus, current: IssueStatus) -> bool {
    matches!(
        current,
        IssueStatus::InProgress | IssueStatus::InReview | IssueStatus::Done
    ) || (previous == IssueStatus::Backlog && current == IssueStatus::Ready)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct WorkflowState {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub state_type: String,
    #[serde(default)]
    pub position: f64,
}

impl WorkflowState {
    fn classify(&self) -> IssueStatus {
        classify_linear_state(&self.state_type, &self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StateChange {
    /// 現在の state がすでに目的の状態に分類される（エコーや手動変更を上書きしない）。
    AlreadyInState,
    /// チームに目的の状態へ分類される state がない。
    NoMatchingState,
    Update {
        state_id: String,
        state_name: String,
    },
}

/// 書き込み前に現在値と比較し、同じ分類なら何もしない。
pub fn plan_state_change(
    current: &WorkflowState,
    team_states: &[WorkflowState],
    desired: IssueStatus,
) -> StateChange {
    // kura 上の Done は Linear の completed 状態（読み取り時は Archived）に対応する
    let target = if desired == IssueStatus::Done {
        IssueStatus::Archived
    } else {
        desired
    };
    if current.classify() == target {
        return StateChange::AlreadyInState;
    }
    let mut candidates: Vec<&WorkflowState> = team_states
        .iter()
        .filter(|s| s.state_type != "canceled" && s.classify() == target)
        .collect();
    candidates.sort_by(|a, b| a.position.total_cmp(&b.position));
    match candidates.first() {
        Some(s) => StateChange::Update {
            state_id: s.id.clone(),
            state_name: s.name.clone(),
        },
        None => StateChange::NoMatchingState,
    }
}

const ISSUE_WORKFLOW_QUERY: &str = r#"
query KuraIssueWorkflow($id: String!) {
  issue(id: $id) {
    state { id name type position }
    team { states(first: 100) { nodes { id name type position } } }
  }
}
"#;

const ISSUE_STATE_MUTATION: &str = r#"
mutation KuraUpdateIssueState($id: String!, $stateId: String!) {
  issueUpdate(id: $id, input: { stateId: $stateId }) {
    success
  }
}
"#;

#[derive(Debug, Deserialize)]
struct IssueWorkflowData {
    issue: IssueWorkflowNode,
}

#[derive(Debug, Deserialize)]
struct IssueWorkflowNode {
    state: WorkflowState,
    team: TeamStates,
}

#[derive(Debug, Deserialize)]
struct TeamStates {
    states: StateConnection,
}

#[derive(Debug, Deserialize)]
struct StateConnection {
    nodes: Vec<WorkflowState>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IssueUpdateData {
    issue_update: MutationSuccess,
}

#[derive(Debug, Deserialize)]
struct MutationSuccess {
    success: bool,
}

impl LinearClient {
    /// Linear の issue を `desired` に分類される state へ動かす。現在値が同じ分類なら書き込まない。
    pub fn push_issue_status(&self, issue_id: &str, desired: IssueStatus) -> Result<StateChange> {
        let data = self.graphql(ISSUE_WORKFLOW_QUERY, json!({ "id": issue_id }))?;
        let workflow: IssueWorkflowData =
            serde_json::from_value(data).context("Failed to decode Linear issue workflow")?;
        let change = plan_state_change(
            &workflow.issue.state,
            &workflow.issue.team.states.nodes,
            desired,
        );
        if let StateChange::Update { state_id, .. } = &change {
            let data = self.graphql(
                ISSUE_STATE_MUTATION,
                json!({ "id": issue_id, "stateId": state_id }),
            )?;
            let updated: IssueUpdateData =
                serde_json::from_value(data).context("Failed to decode Linear issueUpdate")?;
            if !updated.issue_update.success {
                bail!("Linear issueUpdate returned success=false");
            }
        }
        Ok(change)
    }
}

pub struct StatusPushJob {
    pub client: LinearClient,
    pub issue_id: String,
    pub issue_key: String,
    pub desired: IssueStatus,
}

pub struct StatusPushResult {
    pub issue_id: String,
    pub issue_key: String,
    pub desired: IssueStatus,
    pub outcome: Result<StateChange, String>,
}

/// 状態の反映を 1 本のスレッドで順に処理する。InProgress → InReview の順序を崩さないため。
pub struct StatusPusher {
    pub jobs: mpsc::Sender<StatusPushJob>,
    pub results: mpsc::Receiver<StatusPushResult>,
}

impl StatusPusher {
    pub fn spawn() -> Self {
        let (job_tx, job_rx) = mpsc::channel::<StatusPushJob>();
        let (result_tx, result_rx) = mpsc::channel();
        thread::spawn(move || {
            for job in job_rx {
                let outcome = job
                    .client
                    .push_issue_status(&job.issue_id, job.desired)
                    .map_err(|e| format!("{e:#}"));
                let sent = result_tx.send(StatusPushResult {
                    issue_id: job.issue_id,
                    issue_key: job.issue_key,
                    desired: job.desired,
                    outcome,
                });
                if sent.is_err() {
                    break;
                }
            }
        });
        Self {
            jobs: job_tx,
            results: result_rx,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(id: &str, name: &str, ty: &str, position: f64) -> WorkflowState {
        WorkflowState {
            id: id.into(),
            name: name.into(),
            state_type: ty.into(),
            position,
        }
    }

    fn team() -> Vec<WorkflowState> {
        vec![
            state("s-backlog", "Backlog", "backlog", 0.0),
            state("s-todo", "Todo", "unstarted", 1.0),
            state("s-review", "In Review", "started", 3.0),
            state("s-progress", "In Progress", "started", 2.0),
            state("s-done", "Done", "completed", 4.0),
            state("s-released", "Released", "completed", 5.0),
            state("s-canceled", "Canceled", "canceled", 6.0),
        ]
    }

    #[test]
    fn classifies_review_state_by_name() {
        assert_eq!(
            classify_linear_state("started", "In Review"),
            IssueStatus::InReview
        );
        assert_eq!(
            classify_linear_state("started", "In Progress"),
            IssueStatus::InProgress
        );
        assert_eq!(
            classify_linear_state("completed", "Done"),
            IssueStatus::Archived
        );
        assert_eq!(
            classify_linear_state("unstarted", "Todo"),
            IssueStatus::Ready
        );
    }

    #[test]
    fn progress_review_done_and_backlog_to_ready_are_pushed() {
        use IssueStatus::*;
        assert!(is_pushed_to_linear(Ready, InProgress));
        assert!(is_pushed_to_linear(InProgress, InReview));
        assert!(is_pushed_to_linear(InReview, Done));
        assert!(is_pushed_to_linear(Backlog, Ready));
        assert!(!is_pushed_to_linear(Done, Archived));
        assert!(!is_pushed_to_linear(WaitingHuman, Ready));
        assert!(!is_pushed_to_linear(Failed, Ready));
        assert!(!is_pushed_to_linear(InProgress, WaitingHuman));
        assert!(!is_pushed_to_linear(InProgress, Failed));
        assert!(!is_pushed_to_linear(Ready, Backlog));
    }

    #[test]
    fn picks_matching_state_for_each_target() {
        let states = team();
        let todo = &states[1];
        let expect = |id: &str, name: &str| StateChange::Update {
            state_id: id.into(),
            state_name: name.into(),
        };
        assert_eq!(
            plan_state_change(todo, &states, IssueStatus::InProgress),
            expect("s-progress", "In Progress")
        );
        assert_eq!(
            plan_state_change(todo, &states, IssueStatus::InReview),
            expect("s-review", "In Review")
        );
        assert_eq!(
            plan_state_change(todo, &states, IssueStatus::Done),
            expect("s-done", "Done")
        );
        assert_eq!(
            plan_state_change(&states[0], &states, IssueStatus::Ready),
            expect("s-todo", "Todo")
        );
    }

    #[test]
    fn skips_write_when_current_state_already_matches() {
        let states = team();
        // Released は completed 型なので Done 扱い。Done へ戻さない。
        assert_eq!(
            plan_state_change(&states[5], &states, IssueStatus::Done),
            StateChange::AlreadyInState
        );
        assert_eq!(
            plan_state_change(&states[2], &states, IssueStatus::InReview),
            StateChange::AlreadyInState
        );
    }

    #[test]
    fn canceled_counts_as_done_but_is_never_a_target() {
        assert_eq!(
            classify_linear_state("canceled", "Canceled"),
            IssueStatus::Archived
        );
        let states = team();
        // 人が Canceled にした issue を Done で上書きしない
        assert_eq!(
            plan_state_change(&states[6], &states, IssueStatus::Done),
            StateChange::AlreadyInState
        );
        let only_canceled = vec![states[1].clone(), states[6].clone()];
        assert_eq!(
            plan_state_change(&states[1], &only_canceled, IssueStatus::Done),
            StateChange::NoMatchingState
        );
    }

    #[test]
    fn reports_missing_review_state() {
        let states: Vec<WorkflowState> = team()
            .into_iter()
            .filter(|s| s.name != "In Review")
            .collect();
        assert_eq!(
            plan_state_change(&states[1], &states, IssueStatus::InReview),
            StateChange::NoMatchingState
        );
    }

    #[test]
    fn decodes_issue_workflow_response_and_finds_review_state() {
        let raw = serde_json::json!({
            "issue": {
                "state": { "id": "s-todo", "name": "Todo", "type": "unstarted", "position": 1 },
                "team": { "states": { "nodes": [
                    { "id": "s-progress", "name": "In Progress", "type": "started", "position": 2 },
                    { "id": "s-done", "name": "Done", "type": "completed", "position": 3 },
                    { "id": "s-dup", "name": "Duplicate", "type": "duplicate", "position": 5 },
                    { "id": "s-review", "name": "In Review", "type": "started", "position": 1002 }
                ] } }
            }
        });
        let data: IssueWorkflowData = serde_json::from_value(raw).unwrap();
        let states = &data.issue.team.states.nodes;
        assert_eq!(
            plan_state_change(&data.issue.state, states, IssueStatus::InReview),
            StateChange::Update {
                state_id: "s-review".into(),
                state_name: "In Review".into(),
            }
        );
    }
}
