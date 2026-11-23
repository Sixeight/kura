use crate::config::{KuraConfig, RepoConfig};
use crate::model::{Issue, IssueId, IssueKind, IssueStatus, RepoId};
use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

const LINEAR_GRAPHQL_URL: &str = "https://api.linear.app/graphql";

const SYNC_QUERY: &str = r#"
query KuraSyncIssues($teamKeys: [String!]!, $labelName: String) {
  issues(
    first: 50
    filter: {
      parent: { null: true }
      team: { key: { in: $teamKeys } }
      state: { type: { nin: ["canceled"] } }
      labels: { name: { eqIgnoreCase: $labelName } }
    }
    orderBy: updatedAt
  ) {
    nodes {
      id
      identifier
      title
      description
      url
      branchName
      team { key }
      state { type }
      labels { nodes { name } }
      children(first: 30) {
        nodes {
          id
          identifier
          title
          description
          url
          branchName
          team { key }
          state { type }
          labels { nodes { name } }
        }
      }
    }
  }
}
"#;

const SYNC_QUERY_NO_LABEL: &str = r#"
query KuraSyncIssuesAll($teamKeys: [String!]!) {
  issues(
    first: 50
    filter: {
      parent: { null: true }
      team: { key: { in: $teamKeys } }
      state: { type: { nin: ["canceled"] } }
    }
    orderBy: updatedAt
  ) {
    nodes {
      id
      identifier
      title
      description
      url
      branchName
      team { key }
      state { type }
      labels { nodes { name } }
      children(first: 30) {
        nodes {
          id
          identifier
          title
          description
          url
          branchName
          team { key }
          state { type }
          labels { nodes { name } }
        }
      }
    }
  }
}
"#;

const COMMENT_MUTATION: &str = r#"
mutation KuraAddComment($issueId: String!, $body: String!) {
  commentCreate(input: { issueId: $issueId, body: $body }) {
    success
  }
}
"#;

const DIAGNOSE_QUERY: &str = r#"
query KuraDiagnose {
  viewer {
    name
    email
  }
  teams(first: 20) {
    nodes {
      key
      name
    }
  }
  issues(first: 10, orderBy: updatedAt) {
    nodes {
      identifier
      title
      parent { identifier }
      team { key }
      state { name type }
      labels { nodes { name } }
    }
  }
}
"#;

#[derive(Debug, Clone)]
pub struct LinearDiagnosis {
    pub viewer: String,
    pub teams: Vec<(String, String)>,
    pub recent_issues: Vec<DiagnoseIssue>,
}

#[derive(Debug, Clone)]
pub struct DiagnoseIssue {
    pub identifier: String,
    pub title: String,
    pub team_key: String,
    pub parent_key: Option<String>,
    pub state_name: String,
    pub state_type: String,
    pub labels: Vec<String>,
}

#[derive(Clone)]
pub struct LinearClient {
    api_key: String,
    http: Client,
}

impl LinearClient {
    pub fn new(api_key: String) -> Result<Self> {
        let http = Client::builder().timeout(Duration::from_secs(20)).build()?;
        Ok(Self { api_key, http })
    }

    pub fn fetch_issues(&self, config: &KuraConfig) -> Result<Vec<Issue>> {
        if config.repos.is_empty() {
            bail!("No repositories configured in config.toml");
        }

        let mut team_keys: Vec<String> =
            config.repos.iter().map(|r| r.linear_team.clone()).collect();
        team_keys.sort();
        team_keys.dedup();

        let payload = if let Some(label) = config
            .linear
            .label
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            json!({
                "query": SYNC_QUERY,
                "variables": {
                    "teamKeys": team_keys,
                    "labelName": label,
                }
            })
        } else {
            json!({
                "query": SYNC_QUERY_NO_LABEL,
                "variables": {
                    "teamKeys": team_keys,
                }
            })
        };

        let resp = self
            .http
            .post(LINEAR_GRAPHQL_URL)
            .header("Authorization", &self.api_key)
            .json(&payload)
            .send()
            .context("Failed to call Linear GraphQL API")?;

        let status = resp.status();
        let body: GraphQlResponse = resp
            .json()
            .context("Failed to decode Linear GraphQL response")?;

        if !status.is_success() {
            bail!("Linear API returned HTTP {status}");
        }
        if let Some(errors) = body.errors
            && !errors.is_empty()
        {
            let msg = errors
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; ");
            bail!("Linear GraphQL error: {msg}");
        }

        let data = body
            .data
            .context("Linear GraphQL response contained no data")?;

        Ok(convert_nodes_to_issues(data.issues.nodes, &config.repos))
    }

    pub fn post_comment(&self, issue_id: &str, comment_body: &str) -> Result<()> {
        let payload = json!({
            "query": COMMENT_MUTATION,
            "variables": {
                "issueId": issue_id,
                "body": comment_body,
            }
        });

        let resp = self
            .http
            .post(LINEAR_GRAPHQL_URL)
            .header("Authorization", &self.api_key)
            .json(&payload)
            .send()
            .context("Failed to post comment to Linear")?;

        if !resp.status().is_success() {
            bail!("Linear commentCreate failed with HTTP {}", resp.status());
        }
        Ok(())
    }

    /// GraphQL を 1 回呼び、`data` を返す。HTTP エラーと GraphQL `errors` は Err にする。
    pub(crate) fn graphql(
        &self,
        query: &str,
        variables: serde_json::Value,
    ) -> Result<serde_json::Value> {
        let payload = json!({ "query": query, "variables": variables });
        let resp = self
            .http
            .post(LINEAR_GRAPHQL_URL)
            .header("Authorization", &self.api_key)
            .json(&payload)
            .send()
            .context("Failed to call Linear GraphQL API")?;
        let status = resp.status();
        let body: RawGraphQlResponse = resp
            .json()
            .context("Failed to decode Linear GraphQL response")?;
        if !status.is_success() {
            bail!("Linear API returned HTTP {status}");
        }
        if let Some(errors) = body.errors
            && !errors.is_empty()
        {
            let msg = errors
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; ");
            bail!("Linear GraphQL error: {msg}");
        }
        body.data
            .context("Linear GraphQL response contained no data")
    }

    pub fn diagnose(&self) -> Result<LinearDiagnosis> {
        let payload = json!({ "query": DIAGNOSE_QUERY });
        let resp = self
            .http
            .post(LINEAR_GRAPHQL_URL)
            .header("Authorization", &self.api_key)
            .json(&payload)
            .send()
            .context("Failed to call Linear GraphQL API")?;

        let status = resp.status();
        let body: DiagnoseGraphQlResponse = resp
            .json()
            .context("Failed to decode Linear diagnose response")?;

        if !status.is_success() {
            bail!("Linear API returned HTTP {status}");
        }
        if let Some(errors) = body.errors
            && !errors.is_empty()
        {
            let msg = errors
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join("; ");
            bail!("Linear GraphQL error: {msg}");
        }

        let data = body.data.context("Empty diagnose data")?;
        Ok(LinearDiagnosis {
            viewer: format!("{} <{}>", data.viewer.name, data.viewer.email),
            teams: data
                .teams
                .nodes
                .into_iter()
                .map(|t| (t.key, t.name))
                .collect(),
            recent_issues: data
                .issues
                .nodes
                .into_iter()
                .map(|i| DiagnoseIssue {
                    identifier: i.identifier,
                    title: i.title,
                    team_key: i.team.key,
                    parent_key: i.parent.map(|p| p.identifier),
                    state_name: i.state.name,
                    state_type: i.state.type_field,
                    labels: i.labels.nodes.into_iter().map(|l| l.name).collect(),
                })
                .collect(),
        })
    }
}

#[derive(Debug, Deserialize)]
struct DiagnoseGraphQlResponse {
    data: Option<DiagnoseData>,
    errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Deserialize)]
struct DiagnoseData {
    viewer: DiagnoseViewer,
    teams: DiagnoseTeamConn,
    issues: DiagnoseIssueConn,
}

#[derive(Debug, Deserialize)]
struct DiagnoseViewer {
    name: String,
    email: String,
}

#[derive(Debug, Deserialize)]
struct DiagnoseTeamConn {
    nodes: Vec<DiagnoseTeamNode>,
}

#[derive(Debug, Deserialize)]
struct DiagnoseTeamNode {
    key: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct DiagnoseIssueConn {
    nodes: Vec<DiagnoseIssueNode>,
}

#[derive(Debug, Deserialize)]
struct DiagnoseIssueNode {
    identifier: String,
    title: String,
    parent: Option<DiagnoseParentRef>,
    team: LinearTeam,
    state: DiagnoseStateNode,
    labels: LabelConnection,
}

#[derive(Debug, Deserialize)]
struct DiagnoseParentRef {
    identifier: String,
}

#[derive(Debug, Deserialize)]
struct DiagnoseStateNode {
    name: String,
    #[serde(rename = "type")]
    type_field: String,
}

#[derive(Debug, Deserialize)]
struct GraphQlResponse {
    data: Option<SyncData>,
    errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Deserialize)]
struct RawGraphQlResponse {
    data: Option<serde_json::Value>,
    errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Deserialize)]
struct GraphQlError {
    message: String,
}

#[derive(Debug, Deserialize)]
struct SyncData {
    issues: IssueConnection,
}

#[derive(Debug, Deserialize)]
struct IssueConnection {
    nodes: Vec<LinearParentNode>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinearParentNode {
    id: String,
    identifier: String,
    title: String,
    description: Option<String>,
    url: String,
    branch_name: Option<String>,
    team: LinearTeam,
    state: LinearState,
    labels: LabelConnection,
    children: ChildConnection,
}

#[derive(Debug, Deserialize)]
struct ChildConnection {
    nodes: Vec<LinearChildNode>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinearChildNode {
    id: String,
    identifier: String,
    title: String,
    description: Option<String>,
    url: String,
    branch_name: Option<String>,
    team: LinearTeam,
    state: LinearState,
    labels: LabelConnection,
}

#[derive(Debug, Deserialize)]
struct LinearTeam {
    key: String,
}

#[derive(Debug, Deserialize)]
struct LinearState {
    #[serde(rename = "type")]
    state_type: String,
}

#[derive(Debug, Deserialize)]
struct LabelConnection {
    nodes: Vec<LabelNode>,
}

#[derive(Debug, Deserialize)]
struct LabelNode {
    name: String,
}

fn convert_nodes_to_issues(nodes: Vec<LinearParentNode>, repos: &[RepoConfig]) -> Vec<Issue> {
    let mut out = Vec::new();
    for parent in nodes {
        let parent_labels: Vec<String> = parent.labels.nodes.into_iter().map(|l| l.name).collect();
        let parent_repo = resolve_repo_id(&parent.team.key, &parent_labels, repos);
        let parent_id = IssueId(parent.id);

        out.push(Issue {
            id: parent_id.clone(),
            key: parent.identifier,
            title: parent.title,
            description: parent.description.unwrap_or_default(),
            repo_id: parent_repo.clone(),
            kind: IssueKind::Parent,
            status: map_linear_state(&parent.state.state_type),
            linear_url: parent.url,
            branch_name: parent.branch_name.filter(|s| !s.is_empty()),
            pr_url: None,
            review_summary: None,
        });

        for child in parent.children.nodes {
            let child_labels: Vec<String> =
                child.labels.nodes.into_iter().map(|l| l.name).collect();
            // 1) Explicit label on sub-issue, 2) Same team inherits parent repo, 3) Cross-team fallback
            let child_repo = find_repo_by_label(&child_labels, repos).unwrap_or_else(|| {
                if child.team.key.eq_ignore_ascii_case(&parent.team.key) {
                    parent_repo.clone()
                } else {
                    resolve_repo_id(&child.team.key, &child_labels, repos)
                }
            });
            out.push(Issue {
                id: IssueId(child.id),
                key: child.identifier,
                title: child.title,
                description: child.description.unwrap_or_default(),
                repo_id: child_repo,
                kind: IssueKind::Sub {
                    parent_id: parent_id.clone(),
                },
                status: map_linear_state(&child.state.state_type),
                linear_url: child.url,
                branch_name: child.branch_name.filter(|s| !s.is_empty()),
                pr_url: None,
                review_summary: None,
            });
        }
    }
    out
}

fn find_repo_by_label(labels: &[String], repos: &[RepoConfig]) -> Option<RepoId> {
    for repo in repos {
        if let Some(target_label) = &repo.linear_label
            && labels.iter().any(|l| l.eq_ignore_ascii_case(target_label))
        {
            return Some(RepoId(repo.id.clone()));
        }
    }
    None
}

/// Route an issue to a configured repository:
/// 1. Exact match on `repo.linear_label` in issue labels
/// 2. Match on `repo.linear_team`
/// 3. Fallback to the first configured repository
fn resolve_repo_id(team_key: &str, labels: &[String], repos: &[RepoConfig]) -> RepoId {
    if let Some(id) = find_repo_by_label(labels, repos) {
        return id;
    }
    for repo in repos {
        if repo.linear_team.eq_ignore_ascii_case(team_key) {
            return RepoId(repo.id.clone());
        }
    }
    RepoId(
        repos
            .first()
            .map(|r| r.id.clone())
            .unwrap_or_else(|| "default".into()),
    )
}

fn map_linear_state(state_type: &str) -> IssueStatus {
    crate::linear_status::classify_linear_state(state_type, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_cross_repo_sub_issues_by_label_and_team() {
        let repos = vec![
            RepoConfig {
                id: "api".into(),
                name: "api-server".into(),
                path: "/tmp/api".into(),
                default_branch: "main".into(),
                linear_team: "CORE".into(),
                linear_label: Some("repo:api".into()),
                review_mode: None,
            },
            RepoConfig {
                id: "web".into(),
                name: "web-console".into(),
                path: "/tmp/web".into(),
                default_branch: "main".into(),
                linear_team: "CORE".into(),
                linear_label: Some("repo:web".into()),
                review_mode: None,
            },
        ];

        let raw = r#"{
          "data": {
            "issues": {
              "nodes": [{
                "id": "p-1",
                "identifier": "CORE-100",
                "title": "SSO",
                "description": "Parent desc",
                "url": "https://linear.app/x/CORE-100",
                "branchName": null,
                "team": { "key": "CORE" },
                "state": { "type": "unstarted" },
                "labels": { "nodes": [{ "name": "kura" }] },
                "children": {
                  "nodes": [
                    {
                      "id": "c-1",
                      "identifier": "CORE-101",
                      "title": "API part",
                      "description": null,
                      "url": "https://linear.app/x/CORE-101",
                      "branchName": "feat/core-101",
                      "team": { "key": "CORE" },
                      "state": { "type": "unstarted" },
                      "labels": { "nodes": [{ "name": "repo:api" }] }
                    },
                    {
                      "id": "c-2",
                      "identifier": "CORE-102",
                      "title": "Web part",
                      "description": "UI",
                      "url": "https://linear.app/x/CORE-102",
                      "branchName": null,
                      "team": { "key": "CORE" },
                      "state": { "type": "completed" },
                      "labels": { "nodes": [{ "name": "repo:web" }] }
                    }
                  ]
                }
              }]
            }
          }
        }"#;

        let parsed: GraphQlResponse = serde_json::from_str(raw).unwrap();
        let issues = convert_nodes_to_issues(parsed.data.unwrap().issues.nodes, &repos);
        assert_eq!(issues.len(), 3);
        assert_eq!(issues[0].repo_id, RepoId("api".into()));
        assert_eq!(issues[1].repo_id, RepoId("api".into()));
        assert_eq!(issues[2].repo_id, RepoId("web".into()));
        assert_eq!(issues[2].status, IssueStatus::Done);
    }
}
