//! kura の `IssueStatus` と Linear の workflow state の対応表。
//! 読み取り（Linear → kura）と書き込み（kura → Linear）の両方がここを使う。

use crate::linear::LinearClient;
use crate::model::{IssueId, IssueStatus, ParentState};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::mpsc;
use std::thread;

/// Linear の state を kura の状態に分類する。
/// "In Review" は Linear では `started` 型の一状態で、名前でしか区別できない。
pub fn classify_linear_state(state_type: &str, state_name: &str) -> IssueStatus {
    match state_type {
        "backlog" | "triage" => IssueStatus::Backlog,
        "unstarted" => IssueStatus::Ready,
        "started"
            if state_name.to_ascii_lowercase().contains("review")
                || state_name.contains("レビュー") =>
        {
            IssueStatus::InReview
        }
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkflowState {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub state_type: String,
    #[serde(default)]
    pub position: f64,
}

impl WorkflowState {
    pub fn classify(&self) -> IssueStatus {
        classify_linear_state(&self.state_type, &self.name)
    }
}

/// Linear 上の対象 Issue の現在ステータスと、同じチームで選択可能なワークフロー状態一覧。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LinearIssueStates {
    pub issue_id: IssueId,
    pub current_state_id: Option<String>,
    pub current_state_name: String,
    pub states: Vec<WorkflowState>,
}

/// Linear UI と同じ並び順（triage → backlog → unstarted → started → completed → canceled）。
pub fn workflow_state_type_rank(state_type: &str) -> u8 {
    match state_type.to_ascii_lowercase().as_str() {
        "triage" => 0,
        "backlog" => 1,
        "unstarted" => 2,
        "started" => 3,
        "completed" => 4,
        "canceled" | "cancelled" => 5,
        _ => 6,
    }
}

pub fn sort_workflow_states(states: &mut [WorkflowState]) {
    states.sort_by(|a, b| {
        workflow_state_type_rank(&a.state_type)
            .cmp(&workflow_state_type_rank(&b.state_type))
            .then_with(|| a.position.total_cmp(&b.position))
            .then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
    });
}

/// Demo モード用の標準 Linear ワークフロー状態一覧。
pub fn demo_workflow_states() -> Vec<WorkflowState> {
    vec![
        WorkflowState {
            id: "demo-backlog".into(),
            name: "Backlog".into(),
            state_type: "backlog".into(),
            position: 0.0,
        },
        WorkflowState {
            id: "demo-todo".into(),
            name: "Todo".into(),
            state_type: "unstarted".into(),
            position: 1.0,
        },
        WorkflowState {
            id: "demo-in-progress".into(),
            name: "In Progress".into(),
            state_type: "started".into(),
            position: 2.0,
        },
        WorkflowState {
            id: "demo-in-review".into(),
            name: "In Review".into(),
            state_type: "started".into(),
            position: 3.0,
        },
        WorkflowState {
            id: "demo-done".into(),
            name: "Done".into(),
            state_type: "completed".into(),
            position: 4.0,
        },
        WorkflowState {
            id: "demo-canceled".into(),
            name: "Canceled".into(),
            state_type: "canceled".into(),
            position: 5.0,
        },
    ]
}

pub fn default_state_name_for_status(status: IssueStatus) -> &'static str {
    match status {
        IssueStatus::Backlog => "Backlog",
        IssueStatus::Ready => "Todo",
        IssueStatus::InProgress | IssueStatus::WaitingHuman | IssueStatus::Failed => "In Progress",
        IssueStatus::InReview => "In Review",
        IssueStatus::Done | IssueStatus::Archived => "Done",
    }
}

pub fn resolve_workflow_state_choice<'a>(
    states: &'a [WorkflowState],
    state_id: Option<&str>,
    state_name: &str,
) -> Result<&'a WorkflowState> {
    if let Some(id) = state_id.map(str::trim).filter(|s| !s.is_empty())
        && let Some(found) = states.iter().find(|s| s.id == id)
    {
        return Ok(found);
    }
    let name = state_name.trim();
    if let Some(found) = states.iter().find(|s| s.name.eq_ignore_ascii_case(name)) {
        return Ok(found);
    }
    if let Some(found) = states
        .iter()
        .find(|s| s.state_type.eq_ignore_ascii_case(name))
    {
        return Ok(found);
    }
    let available: Vec<&str> = states.iter().map(|s| s.name.as_str()).collect();
    bail!(
        "Unknown Linear workflow state `{name}`. Available states: {}",
        available.join(", ")
    );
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
    /// Linear の issue の現在状態とチームで選択可能なワークフロー状態一覧を取得する。
    pub fn fetch_issue_workflow_states(&self, issue_id: &str) -> Result<LinearIssueStates> {
        let data = self.graphql(ISSUE_WORKFLOW_QUERY, json!({ "id": issue_id }))?;
        let mut workflow: IssueWorkflowData =
            serde_json::from_value(data).context("Failed to decode Linear issue workflow")?;
        sort_workflow_states(&mut workflow.issue.team.states.nodes);
        Ok(LinearIssueStates {
            issue_id: IssueId(issue_id.to_string()),
            current_state_id: Some(workflow.issue.state.id),
            current_state_name: workflow.issue.state.name,
            states: workflow.issue.team.states.nodes,
        })
    }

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
            self.write_issue_state_id(issue_id, state_id)?;
        }
        Ok(change)
    }

    /// ユーザーが明示指定した Linear ワークフローステータスへ更新する。
    pub fn push_explicit_issue_state(
        &self,
        issue_id: &str,
        state_id: Option<&str>,
        state_name: &str,
        archive_guard_error: Option<&str>,
    ) -> Result<(StateChange, Option<String>)> {
        let trimmed_id = state_id.map(str::trim).filter(|s| !s.is_empty());
        let trimmed_name = state_name.trim();
        if let Some(sid) = trimmed_id
            && archive_guard_error.is_none()
        {
            self.write_issue_state_id(issue_id, sid)?;
            return Ok((
                StateChange::Update {
                    state_id: sid.to_string(),
                    state_name: trimmed_name.to_string(),
                },
                None,
            ));
        }

        let data = self.graphql(ISSUE_WORKFLOW_QUERY, json!({ "id": issue_id }))?;
        let workflow: IssueWorkflowData =
            serde_json::from_value(data).context("Failed to decode Linear issue workflow")?;
        let resolved = resolve_workflow_state_choice(
            &workflow.issue.team.states.nodes,
            trimmed_id,
            trimmed_name,
        )?;
        if resolved.classify().is_archived()
            && let Some(err) = archive_guard_error
        {
            bail!("{err}");
        }
        if workflow.issue.state.id != resolved.id {
            self.write_issue_state_id(issue_id, &resolved.id)?;
        }
        Ok((
            StateChange::Update {
                state_id: resolved.id.clone(),
                state_name: resolved.name.clone(),
            },
            Some(resolved.state_type.clone()),
        ))
    }

    fn write_issue_state_id(&self, issue_id: &str, state_id: &str) -> Result<()> {
        let data = self.graphql(
            ISSUE_STATE_MUTATION,
            json!({ "id": issue_id, "stateId": state_id }),
        )?;
        let updated: IssueUpdateData =
            serde_json::from_value(data).context("Failed to decode Linear issueUpdate")?;
        if !updated.issue_update.success {
            bail!("Linear issueUpdate returned success=false");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplicitLinearState {
    pub state_id: Option<String>,
    pub state_name: String,
    pub archive_guard_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusPushRollback {
    pub expected_status: IssueStatus,
    pub previous_status: IssueStatus,
    pub previous_state_name: Option<String>,
    pub previous_parent_state: Option<ParentState>,
}

pub struct StatusPushJob {
    pub client: LinearClient,
    pub issue_id: String,
    pub issue_key: String,
    pub desired: IssueStatus,
    pub explicit: Option<ExplicitLinearState>,
    pub rollback: Option<StatusPushRollback>,
}

pub struct StatusPushResult {
    pub issue_id: String,
    pub issue_key: String,
    pub desired: IssueStatus,
    pub explicit_state_name: Option<String>,
    pub resolved_state_type: Option<String>,
    pub rollback: Option<StatusPushRollback>,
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
                let (explicit_state_name, resolved_state_type, outcome) = match job.explicit {
                    Some(exp) => {
                        let res = job.client.push_explicit_issue_state(
                            &job.issue_id,
                            exp.state_id.as_deref(),
                            &exp.state_name,
                            exp.archive_guard_error.as_deref(),
                        );
                        match res {
                            Ok((change, state_type)) => {
                                (Some(exp.state_name), state_type, Ok(change))
                            }
                            Err(e) => (Some(exp.state_name), None, Err(format!("{e:#}"))),
                        }
                    }
                    None => (
                        None,
                        None,
                        job.client
                            .push_issue_status(&job.issue_id, job.desired)
                            .map_err(|e| format!("{e:#}")),
                    ),
                };
                let sent = result_tx.send(StatusPushResult {
                    issue_id: job.issue_id,
                    issue_key: job.issue_key,
                    desired: job.desired,
                    explicit_state_name,
                    resolved_state_type,
                    rollback: job.rollback,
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
            classify_linear_state("started", "レビュー中"),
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

    #[test]
    fn sorts_workflow_states_by_linear_category_then_position() {
        let mut states = vec![
            state("s-canceled", "Canceled", "canceled", 1.0),
            state("s-review", "In Review", "started", 1002.0),
            state("s-todo", "Todo", "unstarted", 1.0),
            state("s-done", "Done", "completed", 1.0),
            state("s-progress", "In Progress", "started", 2.0),
            state("s-backlog", "Backlog", "backlog", 0.0),
            state("s-triage", "Triage", "triage", 0.0),
        ];
        sort_workflow_states(&mut states);
        let names: Vec<&str> = states.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Triage",
                "Backlog",
                "Todo",
                "In Progress",
                "In Review",
                "Done",
                "Canceled",
            ]
        );
    }

    #[test]
    fn resolves_workflow_state_by_id_name_or_type() {
        let states = team();
        assert_eq!(
            resolve_workflow_state_choice(&states, Some("s-review"), "ignored")
                .unwrap()
                .name,
            "In Review"
        );
        assert_eq!(
            resolve_workflow_state_choice(&states, None, "released")
                .unwrap()
                .id,
            "s-released"
        );
        assert!(resolve_workflow_state_choice(&states, None, "Nonexistent").is_err());
    }
}
