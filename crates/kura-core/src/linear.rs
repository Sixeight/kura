use crate::config::{KuraConfig, RepoConfig};
use crate::model::{Issue, IssueId, IssueKind, IssueStatus, LinearFields, RepoId};
use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::time::Duration;

const LINEAR_GRAPHQL_URL: &str = "https://api.linear.app/graphql";
const TRACKED_SYNC_BATCH_SIZE: usize = 50;

const SYNC_QUERY: &str = r#"
query KuraSyncIssues($filter: IssueFilter!, $after: String) {
  issues(
    first: 50
    after: $after
    filter: $filter
    orderBy: updatedAt
  ) {
    pageInfo { hasNextPage endCursor }
    nodes {
      id
      identifier
      title
      description
      url
      branchName
      priority
      assignee { name }
      team { key }
      state { name type }
      labels { nodes { name } }
      attachments(first: 10) {
        nodes {
          url
          sourceType
          metadata
        }
      }
      children(first: 30) {
        nodes {
          id
          identifier
          title
          description
          url
          branchName
          priority
          assignee { name }
          team { key }
          state { name type }
          labels { nodes { name } }
        }
      }
    }
  }
}
"#;

const TRACKED_SYNC_QUERY: &str = r#"
query KuraSyncTrackedIssues($filter: IssueFilter!, $after: String) {
  issues(
    first: 50
    after: $after
    includeArchived: true
    filter: $filter
    orderBy: updatedAt
  ) {
    pageInfo { hasNextPage endCursor }
    nodes {
      id
      identifier
      title
      description
      url
      branchName
      priority
      archivedAt
      trashed
      parent {
        id
        team { key }
        labels { nodes { name } }
      }
      assignee { name }
      team { key }
      state { name type }
      labels { nodes { name } }
      attachments(first: 10) {
        nodes {
          url
          sourceType
          metadata
        }
      }
    }
  }
}
"#;

const ISSUE_ATTACHMENTS_QUERY: &str = r#"
query KuraSyncIssueAttachments($filter: IssueFilter!, $after: String) {
  issues(
    first: 50
    after: $after
    filter: $filter
  ) {
    pageInfo { hasNextPage endCursor }
    nodes {
      id
      attachments(first: 10) {
        nodes {
          url
          sourceType
          metadata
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

const ISSUE_DETAIL_QUERY: &str = r#"
query KuraIssueDetail($id: String!) {
  issue(id: $id) {
    id
    identifier
    title
    description
    url
    priority
    branchName
    state { id name type }
    assignee { id name email }
    labels { nodes { id name } }
    comments(last: 20) {
      nodes {
        id
        body
        createdAt
        user { name }
      }
    }
    team {
      id
      key
      name
      states(first: 50) {
        nodes { id name type }
      }
      labels(first: 100) {
        nodes { id name }
      }
    }
  }
  issueLabels(first: 100) {
    nodes { id name }
  }
}
"#;

const ISSUE_CREATE_MUTATION: &str = r#"
mutation KuraCreateIssue($input: IssueCreateInput!) {
  issueCreate(input: $input) {
    success
    issue {
      id
      identifier
      title
      description
      url
      branchName
      priority
      assignee { name }
      team { key }
      state { name type }
      labels { nodes { name } }
    }
  }
}
"#;

const TEAM_METADATA_QUERY: &str = r#"
query KuraTeamMetadata {
  teams(first: 50) {
    nodes {
      id
      key
      name
      states(first: 50) {
        nodes { id name type }
      }
      labels(first: 100) {
        nodes { id name }
      }
    }
  }
  issueLabels(first: 100) {
    nodes { id name }
  }
}
"#;

const ISSUE_UPDATE_MUTATION: &str = r#"
mutation KuraUpdateIssue($id: String!, $input: IssueUpdateInput!) {
  issueUpdate(id: $id, input: $input) {
    success
    issue {
      id
      identifier
      title
      description
      url
      branchName
      priority
      team { key }
      state { name type }
      labels { nodes { name } }
    }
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
      assignee { name }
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
    pub assignee: Option<String>,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinearComment {
    pub id: String,
    pub author: String,
    pub body: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinearWorkflowState {
    pub id: String,
    pub name: String,
    pub state_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinearLabel {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinearIssueDetail {
    pub id: String,
    pub key: String,
    pub title: String,
    pub description: String,
    pub url: String,
    pub priority: i32,
    pub branch_name: Option<String>,
    pub state_name: String,
    pub state_type: String,
    pub assignee: Option<String>,
    pub labels: Vec<String>,
    pub comments: Vec<LinearComment>,
    pub team_id: String,
    pub team_key: String,
    pub team_name: String,
    pub available_states: Vec<LinearWorkflowState>,
    pub available_labels: Vec<LinearLabel>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateSubIssueInput {
    pub title: String,
    pub description: Option<String>,
    pub priority: Option<i32>,
    pub state_name: Option<String>,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateParentIssueInput {
    pub title: String,
    pub description: Option<String>,
    pub team_id: Option<String>,
    pub team_key: Option<String>,
    pub priority: Option<i32>,
    pub state_name: Option<String>,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinearTeamMetadata {
    pub id: String,
    pub key: String,
    pub name: String,
    pub available_states: Vec<LinearWorkflowState>,
    pub available_labels: Vec<LinearLabel>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateIssueInput {
    pub title: Option<String>,
    pub description: Option<String>,
    pub priority: Option<i32>,
    pub state_name: Option<String>,
    pub labels: Option<Vec<String>>,
    pub add_labels: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinearUpdatedIssue {
    pub id: String,
    pub key: String,
    pub title: String,
    pub description: String,
    pub url: String,
    pub priority: i32,
    pub state_name: String,
    pub status: IssueStatus,
    pub labels: Vec<String>,
    pub repo_id: RepoId,
    pub branch_name: Option<String>,
}

#[derive(Clone)]
pub struct LinearClient {
    api_key: String,
    endpoint: String,
    http: Client,
}

impl LinearClient {
    pub fn new(api_key: String) -> Result<Self> {
        Self::build(api_key, LINEAR_GRAPHQL_URL.to_string())
    }

    #[cfg(test)]
    pub(crate) fn with_endpoint(api_key: String, endpoint: String) -> Result<Self> {
        Self::build(api_key, endpoint)
    }

    fn build(api_key: String, endpoint: String) -> Result<Self> {
        let http = Client::builder().timeout(Duration::from_secs(20)).build()?;
        Ok(Self {
            api_key,
            endpoint,
            http,
        })
    }

    #[cfg(test)]
    pub(crate) fn api_key(&self) -> &str {
        &self.api_key
    }

    pub fn fetch_issues(&self, config: &KuraConfig) -> Result<Vec<Issue>> {
        let assignees = config.linear.normalized_assignees();
        self.fetch_issues_for_workspace(&config.repos, config.linear.label.as_deref(), &assignees)
    }

    pub fn fetch_issues_for_workspace(
        &self,
        repos: &[RepoConfig],
        label: Option<&str>,
        assignees: &[&str],
    ) -> Result<Vec<Issue>> {
        self.fetch_issues_for_workspace_with_tracked(repos, label, assignees, &[])
    }

    /// Fetch open parent issues (and their children) matching the workspace filter, plus the
    /// current Linear state of any already-synced `tracked_issue_ids` omitted from the open query
    /// (for example because they moved to a completed/canceled state on Linear).
    pub fn fetch_issues_for_workspace_with_tracked(
        &self,
        repos: &[RepoConfig],
        label: Option<&str>,
        assignees: &[&str],
        tracked_issue_ids: &[String],
    ) -> Result<Vec<Issue>> {
        if repos.is_empty() {
            bail!("No repositories configured in config.toml");
        }

        let mut team_keys: Vec<String> = repos.iter().map(|r| r.linear_team.clone()).collect();
        team_keys.sort();
        team_keys.dedup();

        let filter = build_sync_filter(&team_keys, label, assignees);
        let mut nodes = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let page = self.fetch_sync_page(&filter, after.as_deref())?;
            nodes.extend(page.nodes);
            match page.page_info.end_cursor {
                Some(cursor) if page.page_info.has_next_page => after = Some(cursor),
                _ => break,
            }
        }

        let mut issues = convert_nodes_to_issues(nodes, repos);
        let mut fetched_ids: HashSet<String> = issues.iter().map(|i| i.id.0.clone()).collect();
        let open_parent_ids: HashSet<String> = issues
            .iter()
            .filter(|i| i.is_parent())
            .map(|i| i.id.0.clone())
            .collect();

        let mut seen_missing = HashSet::new();
        let missing_ids: Vec<&str> = tracked_issue_ids
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|id| !id.is_empty() && !fetched_ids.contains(*id) && seen_missing.insert(*id))
            .collect();

        if !missing_ids.is_empty() {
            let mut tracked_nodes = Vec::new();
            for chunk in missing_ids.chunks(TRACKED_SYNC_BATCH_SIZE) {
                let id_filter = build_tracked_sync_filter(chunk);
                let mut after: Option<String> = None;
                loop {
                    let page = self.fetch_tracked_sync_page(&id_filter, after.as_deref())?;
                    tracked_nodes.extend(page.nodes);
                    match page.page_info.end_cursor {
                        Some(cursor) if page.page_info.has_next_page => after = Some(cursor),
                        _ => break,
                    }
                }
            }
            for issue in convert_tracked_nodes_to_issues(tracked_nodes, repos, &open_parent_ids) {
                if fetched_ids.insert(issue.id.0.clone()) {
                    issues.push(issue);
                }
            }
        }

        // Sub-issues returned inline via `children(first: 30)` omit `attachments` to keep the
        // nested query well under Linear's 10,000-point complexity ceiling. Fetch their GitHub PR
        // attachments via a flat batched query only when open sub-issues are present.
        let sub_ids_for_attachments: Vec<String> = issues
            .iter()
            .filter(|i| !i.is_parent() && !i.is_archived() && i.pr_url.is_none())
            .map(|i| i.id.0.clone())
            .collect();
        if !sub_ids_for_attachments.is_empty()
            && let Ok(pr_by_id) = self.fetch_open_pr_urls_for_issues(&sub_ids_for_attachments)
        {
            for issue in &mut issues {
                if issue.pr_url.is_none()
                    && let Some(pr_url) = pr_by_id.get(&issue.id.0)
                {
                    issue.pr_url = Some(pr_url.clone());
                }
            }
        }

        Ok(issues)
    }

    fn fetch_sync_page(&self, filter: &Value, after: Option<&str>) -> Result<IssueConnection> {
        let payload = json!({
            "query": SYNC_QUERY,
            "variables": {
                "filter": filter,
                "after": after,
            }
        });

        let resp = self
            .http
            .post(&self.endpoint)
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

        Ok(data.issues)
    }

    fn fetch_tracked_sync_page(
        &self,
        filter: &Value,
        after: Option<&str>,
    ) -> Result<TrackedIssueConnection> {
        let payload = json!({
            "query": TRACKED_SYNC_QUERY,
            "variables": {
                "filter": filter,
                "after": after,
            }
        });

        let resp = self
            .http
            .post(&self.endpoint)
            .header("Authorization", &self.api_key)
            .json(&payload)
            .send()
            .context("Failed to call Linear GraphQL API")?;

        let status = resp.status();
        let body: TrackedGraphQlResponse = resp
            .json()
            .context("Failed to decode Linear tracked-issues GraphQL response")?;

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

        Ok(data.issues)
    }

    fn fetch_open_pr_urls_for_issues(
        &self,
        issue_ids: &[String],
    ) -> Result<std::collections::HashMap<String, String>> {
        let mut out = std::collections::HashMap::new();
        for chunk in issue_ids.chunks(TRACKED_SYNC_BATCH_SIZE) {
            let chunk_refs: Vec<&str> = chunk.iter().map(String::as_str).collect();
            let filter = build_tracked_sync_filter(&chunk_refs);
            let mut after: Option<String> = None;
            loop {
                let page = self.fetch_issue_attachments_page(&filter, after.as_deref())?;
                for node in page.nodes {
                    if let Some(pr_url) = extract_open_github_pr_url(&node.attachments.nodes) {
                        out.insert(node.id, pr_url);
                    }
                }
                match page.page_info.end_cursor {
                    Some(cursor) if page.page_info.has_next_page => after = Some(cursor),
                    _ => break,
                }
            }
        }
        Ok(out)
    }

    fn fetch_issue_attachments_page(
        &self,
        filter: &Value,
        after: Option<&str>,
    ) -> Result<IssueAttachmentsConnection> {
        let payload = json!({
            "query": ISSUE_ATTACHMENTS_QUERY,
            "variables": {
                "filter": filter,
                "after": after,
            }
        });

        let resp = self
            .http
            .post(&self.endpoint)
            .header("Authorization", &self.api_key)
            .json(&payload)
            .send()
            .context("Failed to call Linear GraphQL API")?;

        let status = resp.status();
        let body: IssueAttachmentsGraphQlResponse = resp
            .json()
            .context("Failed to decode Linear issue-attachments GraphQL response")?;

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

        Ok(data.issues)
    }

    pub fn post_comment(&self, issue_id: &str, comment_body: &str) -> Result<()> {
        let payload = json!({
            "query": COMMENT_MUTATION,
            "variables": {
                "issueId": issue_id,
                "body": comment_body,
            }
        });

        let data: Value = self.execute_graphql(&payload, "Linear commentCreate")?;
        let success = data
            .get("commentCreate")
            .and_then(|c| c.get("success"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !success {
            bail!("Linear commentCreate returned success=false");
        }
        Ok(())
    }

    pub fn fetch_issue_detail(&self, issue_id: &str) -> Result<LinearIssueDetail> {
        let payload = json!({
            "query": ISSUE_DETAIL_QUERY,
            "variables": { "id": issue_id }
        });
        let data: Value = self.execute_graphql(&payload, "Linear issue detail")?;
        parse_issue_detail_response(&data)
    }

    pub fn create_sub_issue(
        &self,
        parent_issue_id: &str,
        parent_repo_id: &RepoId,
        input: &CreateSubIssueInput,
        repos: &[RepoConfig],
    ) -> Result<Issue> {
        let title = input.title.trim();
        if title.is_empty() {
            bail!("Sub-issue title cannot be empty");
        }

        let parent_detail = self.fetch_issue_detail(parent_issue_id)?;

        let mut gql_input = Map::new();
        gql_input.insert("parentId".into(), json!(parent_issue_id));
        gql_input.insert("teamId".into(), json!(parent_detail.team_id));
        gql_input.insert("title".into(), json!(title));
        if let Some(desc) = &input.description {
            gql_input.insert("description".into(), json!(desc));
        }
        if let Some(priority) = input.priority {
            if !(0..=4).contains(&priority) {
                bail!("Linear priority must be between 0 (none) and 4 (low)");
            }
            gql_input.insert("priority".into(), json!(priority));
        }
        if let Some(state_name) = input
            .state_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let state_id = resolve_state_id(&parent_detail.available_states, state_name)?;
            gql_input.insert("stateId".into(), json!(state_id));
        }
        if !input.labels.is_empty() {
            let label_ids = resolve_label_ids(&parent_detail.available_labels, &input.labels)?;
            gql_input.insert("labelIds".into(), json!(label_ids));
        }

        let payload = json!({
            "query": ISSUE_CREATE_MUTATION,
            "variables": { "input": Value::Object(gql_input) }
        });
        let data: Value = self.execute_graphql(&payload, "Linear issueCreate")?;
        parse_created_sub_issue(
            &data,
            parent_issue_id,
            &parent_detail.team_key,
            parent_repo_id,
            repos,
        )
    }

    pub fn fetch_teams_metadata(&self) -> Result<Vec<LinearTeamMetadata>> {
        let payload = json!({ "query": TEAM_METADATA_QUERY });
        let data: Value = self.execute_graphql(&payload, "Linear team metadata")?;
        parse_teams_metadata_response(&data)
    }

    pub fn create_parent_issue(
        &self,
        input: &CreateParentIssueInput,
        target_repo_id: Option<&RepoId>,
        repos: &[RepoConfig],
    ) -> Result<Issue> {
        let title = input.title.trim();
        if title.is_empty() {
            bail!("Parent issue title cannot be empty");
        }
        if let Some(priority) = input.priority
            && !(0..=4).contains(&priority)
        {
            bail!("Linear priority must be between 0 (none) and 4 (low)");
        }

        let team_id_arg = input
            .team_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let team_key_arg = input
            .team_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let state_name = input
            .state_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let has_labels = input.labels.iter().any(|l| !l.trim().is_empty());

        let needs_metadata = team_id_arg.is_none() || state_name.is_some() || has_labels;
        let team = if needs_metadata {
            let teams = self.fetch_teams_metadata()?;
            Some(resolve_team_metadata(&teams, team_id_arg, team_key_arg)?.clone())
        } else {
            None
        };

        let resolved_team_id = team
            .as_ref()
            .map(|t| t.id.as_str())
            .or(team_id_arg)
            .ok_or_else(|| anyhow::anyhow!("Failed to resolve Linear team ID"))?;

        let gql_input = build_parent_issue_create_input(input, resolved_team_id, team.as_ref())?;
        let payload = json!({
            "query": ISSUE_CREATE_MUTATION,
            "variables": { "input": Value::Object(gql_input) }
        });
        let data: Value = self.execute_graphql(&payload, "Linear issueCreate")?;
        parse_created_parent_issue(&data, target_repo_id, repos)
    }

    pub fn update_issue(
        &self,
        issue_id: &str,
        input: &UpdateIssueInput,
        repos: &[RepoConfig],
    ) -> Result<LinearUpdatedIssue> {
        self.update_issue_with_archive_guard(issue_id, input, repos, None)
    }

    pub fn update_issue_with_archive_guard(
        &self,
        issue_id: &str,
        input: &UpdateIssueInput,
        repos: &[RepoConfig],
        archive_guard_error: Option<&str>,
    ) -> Result<LinearUpdatedIssue> {
        let needs_metadata =
            input.state_name.is_some() || input.labels.is_some() || !input.add_labels.is_empty();
        let detail = if needs_metadata {
            Some(self.fetch_issue_detail(issue_id)?)
        } else {
            None
        };

        let gql_input = build_issue_update_gql_input(input, detail.as_ref(), archive_guard_error)?;

        let payload = json!({
            "query": ISSUE_UPDATE_MUTATION,
            "variables": {
                "id": issue_id,
                "input": Value::Object(gql_input),
            }
        });
        let data: Value = self.execute_graphql(&payload, "Linear issueUpdate")?;
        parse_updated_issue(&data, repos)
    }

    fn execute_graphql(&self, payload: &Value, op_name: &str) -> Result<Value> {
        let resp = self
            .http
            .post(&self.endpoint)
            .header("Authorization", &self.api_key)
            .json(payload)
            .send()
            .with_context(|| format!("Failed to call {op_name}"))?;

        let status = resp.status();
        let body: Value = resp
            .json()
            .with_context(|| format!("Failed to decode {op_name} response"))?;

        if !status.is_success() {
            bail!("{op_name} failed with HTTP {status}");
        }
        if let Some(errors) = body.get("errors").and_then(Value::as_array)
            && !errors.is_empty()
        {
            let msg = errors
                .iter()
                .filter_map(|e| e.get("message").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("; ");
            bail!("{op_name} GraphQL error: {msg}");
        }
        body.get("data")
            .cloned()
            .filter(|v| !v.is_null())
            .with_context(|| format!("{op_name} returned no data"))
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
            .post(&self.endpoint)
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
            .post(&self.endpoint)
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
                    assignee: i.assignee.map(|u| u.name),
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
    assignee: Option<LinearUser>,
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
struct TrackedGraphQlResponse {
    data: Option<TrackedSyncData>,
    errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Deserialize)]
struct TrackedSyncData {
    issues: TrackedIssueConnection,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackedIssueConnection {
    nodes: Vec<LinearTrackedNode>,
    #[serde(default)]
    page_info: PageInfo,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinearTrackedNode {
    id: String,
    identifier: String,
    title: String,
    description: Option<String>,
    url: String,
    branch_name: Option<String>,
    #[serde(default)]
    priority: f64,
    #[serde(default)]
    archived_at: Option<String>,
    #[serde(default)]
    trashed: Option<bool>,
    #[serde(default)]
    parent: Option<LinearTrackedParentRef>,
    assignee: Option<LinearUser>,
    team: LinearTeam,
    state: LinearState,
    labels: LabelConnection,
    #[serde(default)]
    attachments: AttachmentConnection,
}

#[derive(Debug, Deserialize)]
struct IssueAttachmentsGraphQlResponse {
    data: Option<IssueAttachmentsData>,
    errors: Option<Vec<GraphQlError>>,
}

#[derive(Debug, Deserialize)]
struct IssueAttachmentsData {
    issues: IssueAttachmentsConnection,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct IssueAttachmentsConnection {
    nodes: Vec<LinearIssueAttachmentsNode>,
    #[serde(default)]
    page_info: PageInfo,
}

#[derive(Debug, Deserialize)]
struct LinearIssueAttachmentsNode {
    id: String,
    #[serde(default)]
    attachments: AttachmentConnection,
}

#[derive(Debug, Default, Deserialize)]
struct AttachmentConnection {
    #[serde(default)]
    nodes: Vec<LinearAttachmentNode>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinearAttachmentNode {
    #[serde(default)]
    url: String,
    #[serde(default)]
    #[allow(dead_code)]
    source_type: Option<String>,
    #[serde(default)]
    metadata: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct LinearTrackedParentRef {
    id: String,
    team: LinearTeam,
    labels: LabelConnection,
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
#[serde(rename_all = "camelCase")]
struct IssueConnection {
    nodes: Vec<LinearParentNode>,
    #[serde(default)]
    page_info: PageInfo,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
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
    #[serde(default)]
    priority: f64,
    assignee: Option<LinearUser>,
    team: LinearTeam,
    state: LinearState,
    labels: LabelConnection,
    #[serde(default)]
    attachments: AttachmentConnection,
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
    #[serde(default)]
    priority: f64,
    assignee: Option<LinearUser>,
    team: LinearTeam,
    state: LinearState,
    labels: LabelConnection,
    #[serde(default)]
    attachments: AttachmentConnection,
}

#[derive(Debug, Deserialize)]
struct LinearTeam {
    key: String,
}

#[derive(Debug, Deserialize)]
struct LinearState {
    #[serde(default)]
    name: String,
    #[serde(rename = "type")]
    state_type: String,
}

#[derive(Debug, Deserialize)]
struct LinearUser {
    name: String,
}

fn linear_fields(
    state: &LinearState,
    priority: f64,
    assignee: Option<LinearUser>,
    labels: &[String],
) -> LinearFields {
    LinearFields {
        state_name: state.name.clone(),
        priority: priority as i32,
        assignee: assignee.map(|u| u.name),
        labels: labels.to_vec(),
    }
}

#[derive(Debug, Deserialize)]
struct LabelConnection {
    nodes: Vec<LabelNode>,
}

#[derive(Debug, Deserialize)]
struct LabelNode {
    name: String,
}

fn build_sync_filter(team_keys: &[String], label: Option<&str>, assignees: &[&str]) -> Value {
    let mut filter = Map::new();
    filter.insert("parent".into(), json!({ "null": true }));
    // A repository without a team key covers every team in its workspace.
    if team_keys.iter().all(|k| !k.trim().is_empty()) {
        filter.insert("team".into(), json!({ "key": { "in": team_keys } }));
    }
    filter.insert(
        "state".into(),
        json!({ "type": { "nin": ["completed", "canceled"] } }),
    );
    if let Some(label) = label.map(str::trim).filter(|s| !s.is_empty()) {
        filter.insert(
            "labels".into(),
            json!({ "name": { "eqIgnoreCase": label } }),
        );
    }
    if let Some(assignee_filter) = build_assignee_filter(assignees) {
        filter.insert("assignee".into(), assignee_filter);
    }
    Value::Object(filter)
}

fn build_tracked_sync_filter(issue_ids: &[&str]) -> Value {
    json!({
        "id": { "in": issue_ids }
    })
}

fn build_assignee_filter(assignees: &[&str]) -> Option<Value> {
    let mut clauses = Vec::new();
    for raw in assignees {
        let value = raw.trim();
        if value.is_empty() {
            continue;
        }
        if value.eq_ignore_ascii_case("me") || value.eq_ignore_ascii_case("@me") {
            clauses.push(json!({ "isMe": { "eq": true } }));
        } else if value.contains('@') {
            clauses.push(json!({ "email": { "eqIgnoreCase": value } }));
        } else {
            clauses.push(json!({ "name": { "eqIgnoreCase": value } }));
            clauses.push(json!({ "displayName": { "eqIgnoreCase": value } }));
        }
    }
    match clauses.len() {
        0 => None,
        1 => clauses.into_iter().next(),
        _ => Some(json!({ "or": clauses })),
    }
}

fn is_github_pr_url(url: &str) -> bool {
    let trimmed = url.trim();
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://github.com/") {
        r
    } else if let Some(r) = lower.strip_prefix("http://github.com/") {
        r
    } else {
        return false;
    };
    let path = rest.split(['?', '#']).next().unwrap_or(rest);
    let mut segments = path.split('/').filter(|s| !s.is_empty());
    let Some(owner) = segments.next() else {
        return false;
    };
    let Some(repo) = segments.next() else {
        return false;
    };
    let Some(kind) = segments.next() else {
        return false;
    };
    let Some(number) = segments.next() else {
        return false;
    };
    !owner.is_empty()
        && !repo.is_empty()
        && kind == "pull"
        && number.parse::<u64>().is_ok_and(|n| n > 0)
}

fn attachment_pr_is_closed_or_merged(metadata: Option<&Value>) -> bool {
    let Some(map) = metadata.and_then(Value::as_object) else {
        return false;
    };
    for key in ["status", "state"] {
        if let Some(status) = map.get(key).and_then(Value::as_str)
            && matches!(
                status.trim().to_ascii_lowercase().as_str(),
                "merged" | "closed" | "cancelled" | "canceled"
            )
        {
            return true;
        }
    }
    if map.get("merged").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    for key in ["mergedAt", "closedAt"] {
        if map
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
        {
            return true;
        }
    }
    false
}

fn attachment_pr_is_draft(metadata: Option<&Value>) -> bool {
    let Some(map) = metadata.and_then(Value::as_object) else {
        return false;
    };
    if map.get("draft").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    for key in ["status", "state"] {
        if let Some(status) = map.get(key).and_then(Value::as_str)
            && status.trim().eq_ignore_ascii_case("draft")
        {
            return true;
        }
    }
    false
}

/// Extract an open (non-merged, non-closed) GitHub PR URL from Linear issue attachments.
/// Prefers ready PRs over draft PRs when multiple open PRs are attached.
fn extract_open_github_pr_url(attachments: &[LinearAttachmentNode]) -> Option<String> {
    let mut draft_fallback: Option<String> = None;
    for attachment in attachments {
        let url = attachment.url.trim();
        if !is_github_pr_url(url) {
            continue;
        }
        if attachment_pr_is_closed_or_merged(attachment.metadata.as_ref()) {
            continue;
        }
        if attachment_pr_is_draft(attachment.metadata.as_ref()) {
            if draft_fallback.is_none() {
                draft_fallback = Some(url.to_string());
            }
        } else {
            return Some(url.to_string());
        }
    }
    draft_fallback
}

fn convert_nodes_to_issues(nodes: Vec<LinearParentNode>, repos: &[RepoConfig]) -> Vec<Issue> {
    let mut out = Vec::new();
    for parent in nodes {
        let parent_labels: Vec<String> = parent.labels.nodes.into_iter().map(|l| l.name).collect();
        let parent_repo = resolve_repo_id(&parent.team.key, &parent_labels, repos);
        let parent_id = IssueId(parent.id);
        let parent_pr_url = extract_open_github_pr_url(&parent.attachments.nodes);

        out.push(Issue {
            id: parent_id.clone(),
            key: parent.identifier,
            title: parent.title,
            description: parent.description.unwrap_or_default(),
            repo_id: parent_repo.clone(),
            kind: IssueKind::Parent,
            status: map_linear_state(&parent.state.state_type, &parent.state.name),
            linear_url: parent.url,
            branch_name: parent.branch_name.filter(|s| !s.is_empty()),
            pr_url: parent_pr_url,
            review_summary: None,
            agent_review: None,
            linear_fields: Some(linear_fields(
                &parent.state,
                parent.priority,
                parent.assignee,
                &parent_labels,
            )),
            review_muted: false,
        });

        for child in parent.children.nodes {
            let child_labels: Vec<String> =
                child.labels.nodes.into_iter().map(|l| l.name).collect();
            let child_pr_url = extract_open_github_pr_url(&child.attachments.nodes);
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
                status: map_linear_state(&child.state.state_type, &child.state.name),
                linear_url: child.url,
                branch_name: child.branch_name.filter(|s| !s.is_empty()),
                pr_url: child_pr_url,
                review_summary: None,
                agent_review: None,
                linear_fields: Some(linear_fields(
                    &child.state,
                    child.priority,
                    child.assignee,
                    &child_labels,
                )),
                review_muted: false,
            });
        }
    }
    out
}

fn convert_tracked_nodes_to_issues(
    nodes: Vec<LinearTrackedNode>,
    repos: &[RepoConfig],
    open_parent_ids: &HashSet<String>,
) -> Vec<Issue> {
    let mut out = Vec::with_capacity(nodes.len());
    for node in nodes {
        let labels: Vec<String> = node.labels.nodes.into_iter().map(|l| l.name).collect();
        let pr_url = extract_open_github_pr_url(&node.attachments.nodes);
        let (kind, repo_id, in_open_scope) = match node.parent {
            Some(parent) => {
                let parent_labels: Vec<String> =
                    parent.labels.nodes.into_iter().map(|l| l.name).collect();
                let parent_repo = resolve_repo_id(&parent.team.key, &parent_labels, repos);
                let child_repo = find_repo_by_label(&labels, repos).unwrap_or_else(|| {
                    if node.team.key.eq_ignore_ascii_case(&parent.team.key) {
                        parent_repo
                    } else {
                        resolve_repo_id(&node.team.key, &labels, repos)
                    }
                });
                let open = open_parent_ids.contains(&parent.id);
                (
                    IssueKind::Sub {
                        parent_id: IssueId(parent.id),
                    },
                    child_repo,
                    open,
                )
            }
            None => (
                IssueKind::Parent,
                resolve_repo_id(&node.team.key, &labels, repos),
                false,
            ),
        };

        let raw_status = if node.archived_at.is_some() || node.trashed.unwrap_or(false) {
            IssueStatus::Archived
        } else {
            map_linear_state(&node.state.state_type, &node.state.name)
        };
        // A tracked parent omitted from the open sync query is either completed/canceled/archived
        // or no longer matches the workspace filter. A tracked sub-issue stays active only when
        // its parent was returned as open in this sync (e.g. a parent with >30 children).
        let status = if raw_status.is_archived() || !in_open_scope {
            IssueStatus::Archived
        } else {
            raw_status
        };

        out.push(Issue {
            id: IssueId(node.id),
            key: node.identifier,
            title: node.title,
            description: node.description.unwrap_or_default(),
            repo_id,
            kind,
            status,
            linear_url: node.url,
            branch_name: node.branch_name.filter(|s| !s.is_empty()),
            pr_url,
            review_summary: None,
            agent_review: None,
            linear_fields: Some(linear_fields(
                &node.state,
                node.priority,
                node.assignee,
                &labels,
            )),
            review_muted: false,
        });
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
/// 3. A repository without `linear_team`, which covers every team
/// 4. Fallback to the first configured repository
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
            .iter()
            .find(|r| r.linear_team.trim().is_empty())
            .or_else(|| repos.first())
            .map(|r| r.id.clone())
            .unwrap_or_else(|| "default".into()),
    )
}

fn map_linear_state(state_type: &str, state_name: &str) -> IssueStatus {
    crate::linear_status::classify_linear_state(state_type, state_name)
}

pub(crate) fn is_known_terminal_linear_state_name(state_name: &str) -> bool {
    matches!(
        state_name.trim().to_ascii_lowercase().as_str(),
        "completed" | "canceled" | "cancelled" | "done"
    )
}

fn resolve_workflow_state<'a>(
    states: &'a [LinearWorkflowState],
    name_or_type: &str,
) -> Result<&'a LinearWorkflowState> {
    if let Some(st) = states
        .iter()
        .find(|s| s.name.eq_ignore_ascii_case(name_or_type))
    {
        return Ok(st);
    }
    if let Some(st) = states
        .iter()
        .find(|s| s.state_type.eq_ignore_ascii_case(name_or_type))
    {
        return Ok(st);
    }
    let valid: Vec<&str> = states.iter().map(|s| s.name.as_str()).collect();
    bail!(
        "Unknown Linear workflow state `{name_or_type}`. Available states: {}",
        valid.join(", ")
    );
}

fn resolve_state_id(states: &[LinearWorkflowState], name_or_type: &str) -> Result<String> {
    resolve_workflow_state(states, name_or_type).map(|st| st.id.clone())
}

pub(crate) fn build_issue_update_gql_input(
    input: &UpdateIssueInput,
    detail: Option<&LinearIssueDetail>,
    archive_guard_error: Option<&str>,
) -> Result<Map<String, Value>> {
    let mut gql_input = Map::new();
    if let Some(title) = &input.title {
        let trimmed = title.trim();
        if trimmed.is_empty() {
            bail!("Issue title cannot be empty");
        }
        gql_input.insert("title".into(), json!(trimmed));
    }
    if let Some(desc) = &input.description {
        gql_input.insert("description".into(), json!(desc));
    }
    if let Some(priority) = input.priority {
        if !(0..=4).contains(&priority) {
            bail!("Linear priority must be between 0 (none) and 4 (low)");
        }
        gql_input.insert("priority".into(), json!(priority));
    }
    if let Some(state_name) = input
        .state_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let states = &detail
            .context("Missing Linear issue detail while resolving workflow state")?
            .available_states;
        let state = resolve_workflow_state(states, state_name)?;
        if map_linear_state(&state.state_type, &state.name).is_archived()
            && let Some(err_msg) = archive_guard_error
        {
            bail!("{err_msg}");
        }
        gql_input.insert("stateId".into(), json!(state.id));
    }
    if let Some(labels) = &input.labels {
        let avail = &detail
            .context("Missing Linear issue detail while resolving labels")?
            .available_labels;
        let label_ids = resolve_label_ids(avail, labels)?;
        gql_input.insert("labelIds".into(), json!(label_ids));
    } else if !input.add_labels.is_empty() {
        let avail = &detail
            .context("Missing Linear issue detail while resolving added labels")?
            .available_labels;
        let label_ids = resolve_label_ids(avail, &input.add_labels)?;
        gql_input.insert("addedLabelIds".into(), json!(label_ids));
    }

    if gql_input.is_empty() {
        bail!("No fields provided to update");
    }

    Ok(gql_input)
}

fn resolve_label_ids(available: &[LinearLabel], requested: &[String]) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for raw in requested {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(found) = available
            .iter()
            .find(|l| l.name.eq_ignore_ascii_case(trimmed))
        else {
            let valid: Vec<&str> = available.iter().map(|l| l.name.as_str()).collect();
            bail!(
                "Unknown Linear label `{trimmed}`. Available labels: {}",
                valid.join(", ")
            );
        };
        if !ids.contains(&found.id) {
            ids.push(found.id.clone());
        }
    }
    Ok(ids)
}

fn parse_issue_detail_response(data: &Value) -> Result<LinearIssueDetail> {
    let issue = data
        .get("issue")
        .filter(|v| !v.is_null())
        .context("Linear issue not found")?;

    let id = issue
        .get("id")
        .and_then(Value::as_str)
        .context("Missing issue.id")?
        .to_string();
    let key = issue
        .get("identifier")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = issue
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let description = issue
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let url = issue
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let priority = issue.get("priority").and_then(Value::as_i64).unwrap_or(0) as i32;
    let branch_name = issue
        .get("branchName")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let state_name = issue
        .get("state")
        .and_then(|s| s.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let state_type = issue
        .get("state")
        .and_then(|s| s.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let assignee = issue
        .get("assignee")
        .filter(|v| !v.is_null())
        .and_then(|a| {
            let name = a.get("name").and_then(Value::as_str)?;
            let email = a.get("email").and_then(Value::as_str);
            Some(match email {
                Some(e) if !e.is_empty() => format!("{name} <{e}>"),
                _ => name.to_string(),
            })
        });

    let labels = issue
        .get("labels")
        .and_then(|l| l.get("nodes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|n| n.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let comments = issue
        .get("comments")
        .and_then(|c| c.get("nodes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|n| LinearComment {
                    id: n
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    author: n
                        .get("user")
                        .and_then(|u| u.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or("Unknown")
                        .to_string(),
                    body: n
                        .get("body")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    created_at: n
                        .get("createdAt")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                })
                .collect()
        })
        .unwrap_or_default();

    let team = issue.get("team").context("Missing issue.team")?;
    let team_id = team
        .get("id")
        .and_then(Value::as_str)
        .context("Missing team.id")?
        .to_string();
    let team_key = team
        .get("key")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let team_name = team
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let available_states = team
        .get("states")
        .and_then(|s| s.get("nodes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|n| {
                    Some(LinearWorkflowState {
                        id: n.get("id")?.as_str()?.to_string(),
                        name: n.get("name")?.as_str()?.to_string(),
                        state_type: n.get("type")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let mut available_labels: Vec<LinearLabel> = Vec::new();
    for arr in [
        team.get("labels")
            .and_then(|l| l.get("nodes"))
            .and_then(Value::as_array),
        data.get("issueLabels")
            .and_then(|l| l.get("nodes"))
            .and_then(Value::as_array),
    ]
    .into_iter()
    .flatten()
    {
        for n in arr {
            if let (Some(lid), Some(lname)) = (
                n.get("id").and_then(Value::as_str),
                n.get("name").and_then(Value::as_str),
            ) && !available_labels.iter().any(|l| l.id == lid)
            {
                available_labels.push(LinearLabel {
                    id: lid.to_string(),
                    name: lname.to_string(),
                });
            }
        }
    }

    Ok(LinearIssueDetail {
        id,
        key,
        title,
        description,
        url,
        priority,
        branch_name,
        state_name,
        state_type,
        assignee,
        labels,
        comments,
        team_id,
        team_key,
        team_name,
        available_states,
        available_labels,
    })
}

fn parse_created_sub_issue(
    data: &Value,
    parent_issue_id: &str,
    parent_team_key: &str,
    parent_repo_id: &RepoId,
    repos: &[RepoConfig],
) -> Result<Issue> {
    let created = data
        .get("issueCreate")
        .context("Missing issueCreate in Linear response")?;
    if !created
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        bail!("Linear issueCreate returned success=false");
    }
    let node = created
        .get("issue")
        .filter(|v| !v.is_null())
        .context("Linear issueCreate returned no issue")?;

    let id = node
        .get("id")
        .and_then(Value::as_str)
        .context("Missing created issue id")?
        .to_string();
    let key = node
        .get("identifier")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = node
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let description = node
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let url = node
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let branch_name = node
        .get("branchName")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let team_key = node
        .get("team")
        .and_then(|t| t.get("key"))
        .and_then(Value::as_str)
        .unwrap_or(parent_team_key);
    let state_type = node
        .get("state")
        .and_then(|s| s.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("unstarted");
    let labels: Vec<String> = node
        .get("labels")
        .and_then(|l| l.get("nodes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|n| n.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let repo_id = find_repo_by_label(&labels, repos).unwrap_or_else(|| {
        if team_key.eq_ignore_ascii_case(parent_team_key) {
            parent_repo_id.clone()
        } else {
            resolve_repo_id(team_key, &labels, repos)
        }
    });

    Ok(Issue {
        id: IssueId(id),
        key,
        title,
        description,
        repo_id,
        kind: IssueKind::Sub {
            parent_id: IssueId(parent_issue_id.to_string()),
        },
        status: map_linear_state(state_type, ""),
        linear_url: url,
        branch_name,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: None,
        review_muted: false,
    })
}

fn parse_teams_metadata_response(data: &Value) -> Result<Vec<LinearTeamMetadata>> {
    let workspace_labels: Vec<LinearLabel> = data
        .get("issueLabels")
        .and_then(|l| l.get("nodes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|n| {
                    Some(LinearLabel {
                        id: n.get("id")?.as_str()?.to_string(),
                        name: n.get("name")?.as_str()?.to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let team_nodes = data
        .get("teams")
        .and_then(|t| t.get("nodes"))
        .and_then(Value::as_array)
        .context("Missing teams.nodes in Linear response")?;

    let mut teams = Vec::with_capacity(team_nodes.len());
    for team in team_nodes {
        let Some(id) = team.get("id").and_then(Value::as_str) else {
            continue;
        };
        let key = team
            .get("key")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let name = team
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let available_states = team
            .get("states")
            .and_then(|s| s.get("nodes"))
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|n| {
                        Some(LinearWorkflowState {
                            id: n.get("id")?.as_str()?.to_string(),
                            name: n.get("name")?.as_str()?.to_string(),
                            state_type: n.get("type")?.as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut available_labels: Vec<LinearLabel> = Vec::new();
        if let Some(arr) = team
            .get("labels")
            .and_then(|l| l.get("nodes"))
            .and_then(Value::as_array)
        {
            for n in arr {
                if let (Some(lid), Some(lname)) = (
                    n.get("id").and_then(Value::as_str),
                    n.get("name").and_then(Value::as_str),
                ) && !available_labels.iter().any(|l| l.id == lid)
                {
                    available_labels.push(LinearLabel {
                        id: lid.to_string(),
                        name: lname.to_string(),
                    });
                }
            }
        }
        for label in &workspace_labels {
            if !available_labels.iter().any(|l| l.id == label.id) {
                available_labels.push(label.clone());
            }
        }

        teams.push(LinearTeamMetadata {
            id: id.to_string(),
            key,
            name,
            available_states,
            available_labels,
        });
    }

    Ok(teams)
}

fn resolve_team_metadata<'a>(
    teams: &'a [LinearTeamMetadata],
    team_id: Option<&str>,
    team_key: Option<&str>,
) -> Result<&'a LinearTeamMetadata> {
    if let Some(tid) = team_id.map(str::trim).filter(|s| !s.is_empty()) {
        return teams
            .iter()
            .find(|t| t.id == tid)
            .ok_or_else(|| anyhow::anyhow!("Unknown Linear team id `{tid}`"));
    }
    if let Some(tkey) = team_key.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(found) = teams.iter().find(|t| t.key.eq_ignore_ascii_case(tkey)) {
            return Ok(found);
        }
        let valid: Vec<&str> = teams.iter().map(|t| t.key.as_str()).collect();
        bail!(
            "Unknown Linear team `{tkey}`. Available teams: {}",
            valid.join(", ")
        );
    }
    teams
        .first()
        .ok_or_else(|| anyhow::anyhow!("No Linear teams found in workspace"))
}

fn build_parent_issue_create_input(
    input: &CreateParentIssueInput,
    team_id: &str,
    team_metadata: Option<&LinearTeamMetadata>,
) -> Result<Map<String, Value>> {
    let title = input.title.trim();
    if title.is_empty() {
        bail!("Parent issue title cannot be empty");
    }

    let mut gql_input = Map::new();
    gql_input.insert("teamId".into(), json!(team_id));
    gql_input.insert("title".into(), json!(title));
    if let Some(desc) = &input.description {
        gql_input.insert("description".into(), json!(desc));
    }
    if let Some(priority) = input.priority {
        if !(0..=4).contains(&priority) {
            bail!("Linear priority must be between 0 (none) and 4 (low)");
        }
        gql_input.insert("priority".into(), json!(priority));
    }
    if let Some(state_name) = input
        .state_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let states = &team_metadata
            .context("Missing Linear team metadata to resolve workflow state")?
            .available_states;
        let state_id = resolve_state_id(states, state_name)?;
        gql_input.insert("stateId".into(), json!(state_id));
    }
    if input.labels.iter().any(|l| !l.trim().is_empty()) {
        let labels = &team_metadata
            .context("Missing Linear team metadata to resolve labels")?
            .available_labels;
        let label_ids = resolve_label_ids(labels, &input.labels)?;
        if !label_ids.is_empty() {
            gql_input.insert("labelIds".into(), json!(label_ids));
        }
    }
    Ok(gql_input)
}

fn parse_created_parent_issue(
    data: &Value,
    target_repo_id: Option<&RepoId>,
    repos: &[RepoConfig],
) -> Result<Issue> {
    let created = data
        .get("issueCreate")
        .context("Missing issueCreate in Linear response")?;
    if !created
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        bail!("Linear issueCreate returned success=false");
    }
    let node = created
        .get("issue")
        .filter(|v| !v.is_null())
        .context("Linear issueCreate returned no issue")?;

    let id = node
        .get("id")
        .and_then(Value::as_str)
        .context("Missing created issue id")?
        .to_string();
    let key = node
        .get("identifier")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = node
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let description = node
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let url = node
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let branch_name = node
        .get("branchName")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let priority = node.get("priority").and_then(Value::as_i64).unwrap_or(0) as i32;
    let assignee = node
        .get("assignee")
        .and_then(|a| a.get("name"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let team_key = node
        .get("team")
        .and_then(|t| t.get("key"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let state_name = node
        .get("state")
        .and_then(|s| s.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let state_type = node
        .get("state")
        .and_then(|s| s.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("unstarted");
    let labels: Vec<String> = node
        .get("labels")
        .and_then(|l| l.get("nodes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|n| n.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let repo_id = find_repo_by_label(&labels, repos)
        .or_else(|| target_repo_id.cloned())
        .unwrap_or_else(|| resolve_repo_id(team_key, &labels, repos));

    Ok(Issue {
        id: IssueId(id),
        key,
        title,
        description,
        repo_id,
        kind: IssueKind::Parent,
        status: map_linear_state(state_type, &state_name),
        linear_url: url,
        branch_name,
        pr_url: None,
        review_summary: None,
        agent_review: None,
        linear_fields: Some(LinearFields {
            state_name,
            priority,
            assignee,
            labels,
        }),
        review_muted: false,
    })
}

fn parse_updated_issue(data: &Value, repos: &[RepoConfig]) -> Result<LinearUpdatedIssue> {
    let updated = data
        .get("issueUpdate")
        .context("Missing issueUpdate in Linear response")?;
    if !updated
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        bail!("Linear issueUpdate returned success=false");
    }
    let node = updated
        .get("issue")
        .filter(|v| !v.is_null())
        .context("Linear issueUpdate returned no issue")?;

    let id = node
        .get("id")
        .and_then(Value::as_str)
        .context("Missing updated issue id")?
        .to_string();
    let key = node
        .get("identifier")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = node
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let description = node
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let url = node
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let priority = node.get("priority").and_then(Value::as_i64).unwrap_or(0) as i32;
    let branch_name = node
        .get("branchName")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let team_key = node
        .get("team")
        .and_then(|t| t.get("key"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let state_name = node
        .get("state")
        .and_then(|s| s.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let state_type = node
        .get("state")
        .and_then(|s| s.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("unstarted");
    let labels: Vec<String> = node
        .get("labels")
        .and_then(|l| l.get("nodes"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|n| n.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let repo_id = resolve_repo_id(team_key, &labels, repos);
    let status = map_linear_state(state_type, &state_name);

    Ok(LinearUpdatedIssue {
        id,
        key,
        title,
        description,
        url,
        priority,
        state_name,
        status,
        labels,
        repo_id,
        branch_name,
    })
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
                linear_workspace: None,
                linear_team: "CORE".into(),
                linear_label: Some("repo:api".into()),
                review_mode: None,
                ..Default::default()
            },
            RepoConfig {
                id: "web".into(),
                name: "web-console".into(),
                path: "/tmp/web".into(),
                default_branch: "main".into(),
                linear_workspace: None,
                linear_team: "CORE".into(),
                linear_label: Some("repo:web".into()),
                review_mode: None,
                ..Default::default()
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
        assert_eq!(issues[2].status, IssueStatus::Archived);
    }

    #[test]
    fn sync_reads_state_name_to_tell_in_review_from_in_progress() {
        let node = |id: &str, name: &str| {
            serde_json::json!({
                "id": id, "identifier": id, "title": id, "description": null,
                "url": "https://linear.app/x", "branchName": null,
                "team": { "key": "CORE" },
                "state": { "type": "started", "name": name },
                "labels": { "nodes": [] },
                "children": { "nodes": [] }
            })
        };
        let nodes: Vec<LinearParentNode> = serde_json::from_value(serde_json::json!([
            node("p-1", "In Progress"),
            node("p-2", "In Review"),
        ]))
        .unwrap();
        let repos = vec![RepoConfig {
            id: "api".into(),
            name: "api".into(),
            path: "/tmp/api".into(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "CORE".into(),
            linear_label: None,
            review_mode: None,
            ..Default::default()
        }];
        let issues = convert_nodes_to_issues(nodes, &repos);
        assert_eq!(issues[0].status, IssueStatus::InProgress);
        assert_eq!(issues[1].status, IssueStatus::InReview);
        assert!(SYNC_QUERY.contains("state { name type }"));
    }

    #[test]
    fn parses_issue_detail_created_and_updated_linear_responses() {
        let detail_json: Value = serde_json::from_str(
            r#"{
              "issue": {
                "id": "p-1",
                "identifier": "CORE-100",
                "title": "SSO Login",
                "description": "Implement OIDC",
                "url": "https://linear.app/x/CORE-100",
                "priority": 2,
                "branchName": "feat/sso",
                "state": { "id": "st-2", "name": "In Progress", "type": "started" },
                "assignee": { "id": "u-1", "name": "Alice", "email": "alice@example.com" },
                "labels": { "nodes": [{ "id": "l-1", "name": "kura" }] },
                "comments": {
                  "nodes": [{
                    "id": "cm-1",
                    "body": "Please use PKCE",
                    "createdAt": "2026-11-23T08:00:00Z",
                    "user": { "name": "Bob" }
                  }]
                },
                "team": {
                  "id": "team-1",
                  "key": "CORE",
                  "name": "Core",
                  "states": {
                    "nodes": [
                      { "id": "st-1", "name": "Todo", "type": "unstarted" },
                      { "id": "st-2", "name": "In Progress", "type": "started" }
                    ]
                  },
                  "labels": {
                    "nodes": [{ "id": "l-1", "name": "kura" }, { "id": "l-2", "name": "repo:api" }]
                  }
                }
              },
              "issueLabels": {
                "nodes": [{ "id": "l-1", "name": "kura" }, { "id": "l-3", "name": "backend" }]
              }
            }"#,
        )
        .unwrap();

        let detail = parse_issue_detail_response(&detail_json).unwrap();
        assert_eq!(detail.key, "CORE-100");
        assert_eq!(detail.priority, 2);
        assert_eq!(
            detail.assignee.as_deref(),
            Some("Alice <alice@example.com>")
        );
        assert_eq!(detail.comments.len(), 1);
        assert_eq!(detail.comments[0].author, "Bob");
        assert_eq!(detail.available_labels.len(), 3);
        assert_eq!(
            resolve_state_id(&detail.available_states, "todo").unwrap(),
            "st-1"
        );
        assert_eq!(
            resolve_label_ids(
                &detail.available_labels,
                &["repo:api".into(), "BACKEND".into()]
            )
            .unwrap(),
            vec!["l-2", "l-3"]
        );
        assert!(resolve_state_id(&detail.available_states, "nonexistent").is_err());

        let repos = vec![RepoConfig {
            id: "api".into(),
            name: "api-server".into(),
            path: "/tmp/api".into(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "CORE".into(),
            linear_label: Some("repo:api".into()),
            review_mode: None,
            ..Default::default()
        }];
        let created_json: Value = serde_json::from_str(
            r#"{
              "issueCreate": {
                "success": true,
                "issue": {
                  "id": "sub-99",
                  "identifier": "CORE-199",
                  "title": "Add PKCE verifier",
                  "description": "Details",
                  "url": "https://linear.app/x/CORE-199",
                  "branchName": null,
                  "team": { "key": "CORE" },
                  "state": { "name": "Todo", "type": "unstarted" },
                  "labels": { "nodes": [{ "name": "repo:api" }] }
                }
              }
            }"#,
        )
        .unwrap();
        let created =
            parse_created_sub_issue(&created_json, "p-1", "CORE", &RepoId("api".into()), &repos)
                .unwrap();
        assert_eq!(created.key, "CORE-199");
        assert_eq!(created.parent_id(), Some(&IssueId("p-1".into())));
        assert_eq!(created.repo_id, RepoId("api".into()));

        let updated_json: Value = serde_json::from_str(
            r#"{
              "issueUpdate": {
                "success": true,
                "issue": {
                  "id": "sub-99",
                  "identifier": "CORE-199",
                  "title": "Add PKCE verifier (v2)",
                  "description": "Updated",
                  "url": "https://linear.app/x/CORE-199",
                  "branchName": null,
                  "priority": 1,
                  "team": { "key": "CORE" },
                  "state": { "name": "Done", "type": "completed" },
                  "labels": { "nodes": [{ "name": "repo:api" }] }
                }
              }
            }"#,
        )
        .unwrap();
        let updated = parse_updated_issue(&updated_json, &repos).unwrap();
        assert_eq!(updated.title, "Add PKCE verifier (v2)");
        assert_eq!(updated.priority, 1);
        assert_eq!(updated.status, IssueStatus::Archived);
    }

    #[test]
    fn sync_keeps_linear_state_priority_assignee_and_labels() {
        let repos = vec![RepoConfig {
            id: "api".into(),
            name: "api-server".into(),
            path: "/tmp/api".into(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "CORE".into(),
            linear_label: None,
            review_mode: None,
            ..Default::default()
        }];
        let raw = r#"{
          "data": {
            "issues": {
              "nodes": [{
                "id": "p-1",
                "identifier": "CORE-100",
                "title": "SSO",
                "description": null,
                "url": "https://linear.app/x/CORE-100",
                "branchName": null,
                "priority": 2.0,
                "assignee": { "name": "Alice" },
                "team": { "key": "CORE" },
                "state": { "name": "In Progress", "type": "started" },
                "labels": { "nodes": [{ "name": "kura" }, { "name": "auth" }] },
                "children": {
                  "nodes": [{
                    "id": "c-1",
                    "identifier": "CORE-101",
                    "title": "API part",
                    "description": null,
                    "url": "https://linear.app/x/CORE-101",
                    "branchName": null,
                    "priority": 0,
                    "assignee": null,
                    "team": { "key": "CORE" },
                    "state": { "name": "Todo", "type": "unstarted" },
                    "labels": { "nodes": [] }
                  }]
                }
              }]
            }
          }
        }"#;

        let parsed: GraphQlResponse = serde_json::from_str(raw).unwrap();
        let issues = convert_nodes_to_issues(parsed.data.unwrap().issues.nodes, &repos);

        assert_eq!(
            issues[0].linear_fields,
            Some(LinearFields {
                state_name: "In Progress".into(),
                priority: 2,
                assignee: Some("Alice".into()),
                labels: vec!["kura".into(), "auth".into()],
            })
        );
        assert_eq!(
            issues[1].linear_fields,
            Some(LinearFields {
                state_name: "Todo".into(),
                priority: 0,
                assignee: None,
                labels: vec![],
            })
        );
    }

    #[test]
    fn sync_queries_request_fields_shown_in_tui() {
        assert_eq!(SYNC_QUERY.matches("state { name type }").count(), 2);
        assert_eq!(SYNC_QUERY.matches("priority").count(), 2);
        assert_eq!(SYNC_QUERY.matches("assignee { name }").count(), 2);
    }

    #[test]
    fn sync_filter_without_team_key_spans_all_teams() {
        let filter = build_sync_filter(&["".into()], None, &["me"]);
        assert!(filter.get("team").is_none());

        let mixed = build_sync_filter(&["  ".into(), "SIX".into()], None, &[]);
        assert!(mixed.get("team").is_none());
    }

    #[test]
    fn issues_without_label_or_team_match_route_to_repo_without_team() {
        let repos = vec![
            RepoConfig {
                id: "api".into(),
                linear_team: "CORE".into(),
                ..Default::default()
            },
            RepoConfig {
                id: "app".into(),
                linear_team: "".into(),
                ..Default::default()
            },
        ];
        assert_eq!(resolve_repo_id("TDA", &[], &repos), RepoId("app".into()));
        assert_eq!(resolve_repo_id("CORE", &[], &repos), RepoId("api".into()));
    }

    #[test]
    fn sync_query_pages_through_all_issues() {
        assert!(SYNC_QUERY.contains("after: $after"));
        assert!(SYNC_QUERY.contains("pageInfo { hasNextPage endCursor }"));

        let body: GraphQlResponse = serde_json::from_str(
            r#"{"data":{"issues":{"nodes":[],"pageInfo":{"hasNextPage":true,"endCursor":"c1"}}}}"#,
        )
        .unwrap();
        let page = body.data.unwrap().issues.page_info;
        assert!(page.has_next_page);
        assert_eq!(page.end_cursor.as_deref(), Some("c1"));
    }

    #[test]
    fn sync_filter_excludes_completed_and_canceled_issues() {
        let filter = build_sync_filter(&["SIX".into()], None, &[]);
        assert_eq!(
            filter,
            json!({
                "parent": { "null": true },
                "team": { "key": { "in": ["SIX"] } },
                "state": { "type": { "nin": ["completed", "canceled"] } },
            })
        );
    }

    #[test]
    fn sync_filter_adds_label_and_assignee_conditions() {
        let me_filter = build_sync_filter(&["SIX".into()], Some("kura"), &["me"]);
        assert_eq!(
            me_filter,
            json!({
                "parent": { "null": true },
                "team": { "key": { "in": ["SIX"] } },
                "state": { "type": { "nin": ["completed", "canceled"] } },
                "labels": { "name": { "eqIgnoreCase": "kura" } },
                "assignee": { "isMe": { "eq": true } },
            })
        );

        let at_me = build_sync_filter(&["SIX".into()], None, &["@ME"]);
        assert_eq!(at_me["assignee"], json!({ "isMe": { "eq": true } }));

        let by_email = build_sync_filter(&["SIX".into()], None, &["alice@example.com"]);
        assert_eq!(
            by_email["assignee"],
            json!({ "email": { "eqIgnoreCase": "alice@example.com" } })
        );

        let by_name = build_sync_filter(&["SIX".into()], None, &["Sixeight"]);
        assert_eq!(
            by_name["assignee"],
            json!({
                "or": [
                    { "name": { "eqIgnoreCase": "Sixeight" } },
                    { "displayName": { "eqIgnoreCase": "Sixeight" } },
                ]
            })
        );

        let multi = build_sync_filter(&["SIX".into()], None, &["me", "bob@example.com", "Carol"]);
        assert_eq!(
            multi["assignee"],
            json!({
                "or": [
                    { "isMe": { "eq": true } },
                    { "email": { "eqIgnoreCase": "bob@example.com" } },
                    { "name": { "eqIgnoreCase": "Carol" } },
                    { "displayName": { "eqIgnoreCase": "Carol" } },
                ]
            })
        );

        let blank = build_sync_filter(&["SIX".into()], Some("  "), &["", "   "]);
        assert!(blank.get("labels").is_none());
        assert!(blank.get("assignee").is_none());
    }

    #[test]
    fn resolves_team_metadata_builds_parent_input_and_parses_created_parent_issue() {
        let teams_json: Value = serde_json::from_str(
            r#"{
              "teams": {
                "nodes": [
                  {
                    "id": "team-1",
                    "key": "SIX",
                    "name": "Sixeight",
                    "states": {
                      "nodes": [
                        { "id": "st-backlog", "name": "Backlog", "type": "backlog" },
                        { "id": "st-todo", "name": "Todo", "type": "unstarted" }
                      ]
                    },
                    "labels": {
                      "nodes": [
                        { "id": "lbl-1", "name": "kura" },
                        { "id": "lbl-2", "name": "repo:kura" }
                      ]
                    }
                  },
                  {
                    "id": "team-2",
                    "key": "CORE",
                    "name": "Core",
                    "states": { "nodes": [] },
                    "labels": { "nodes": [] }
                  }
                ]
              },
              "issueLabels": {
                "nodes": [
                  { "id": "lbl-1", "name": "kura" },
                  { "id": "lbl-3", "name": "follow-up" }
                ]
              }
            }"#,
        )
        .unwrap();

        let teams = parse_teams_metadata_response(&teams_json).unwrap();
        assert_eq!(teams.len(), 2);
        assert_eq!(teams[0].available_labels.len(), 3);

        let by_key = resolve_team_metadata(&teams, None, Some("six")).unwrap();
        assert_eq!(by_key.id, "team-1");
        let by_id = resolve_team_metadata(&teams, Some("team-2"), Some("SIX")).unwrap();
        assert_eq!(by_id.key, "CORE");
        let fallback = resolve_team_metadata(&teams, None, None).unwrap();
        assert_eq!(fallback.id, "team-1");
        assert!(resolve_team_metadata(&teams, None, Some("NOPE")).is_err());
        assert!(resolve_team_metadata(&teams, Some("team-missing"), None).is_err());

        let input = CreateParentIssueInput {
            title: "Investigate flaky CI".into(),
            description: Some("Details".into()),
            team_id: None,
            team_key: Some("SIX".into()),
            priority: Some(2),
            state_name: Some("Todo".into()),
            labels: vec!["kura".into(), "follow-up".into()],
        };
        let gql = build_parent_issue_create_input(&input, &by_key.id, Some(by_key)).unwrap();
        assert!(!gql.contains_key("parentId"));
        assert_eq!(gql["teamId"], json!("team-1"));
        assert_eq!(gql["title"], json!("Investigate flaky CI"));
        assert_eq!(gql["description"], json!("Details"));
        assert_eq!(gql["priority"], json!(2));
        assert_eq!(gql["stateId"], json!("st-todo"));
        assert_eq!(gql["labelIds"], json!(["lbl-1", "lbl-3"]));

        let bad_prio = CreateParentIssueInput {
            title: "Bad priority".into(),
            priority: Some(9),
            ..Default::default()
        };
        assert!(build_parent_issue_create_input(&bad_prio, "team-1", None).is_err());

        let repos = vec![RepoConfig {
            id: "kura".into(),
            name: "kura".into(),
            path: "/tmp/kura".into(),
            default_branch: "main".into(),
            linear_workspace: None,
            linear_team: "SIX".into(),
            linear_label: Some("repo:kura".into()),
            review_mode: None,
            ..Default::default()
        }];
        let created_json: Value = serde_json::from_str(
            r#"{
              "issueCreate": {
                "success": true,
                "issue": {
                  "id": "parent-99",
                  "identifier": "SIX-99",
                  "title": "Investigate flaky CI",
                  "description": "Details",
                  "url": "https://linear.app/sixeight/issue/SIX-99",
                  "branchName": "sixeight/six-99-investigate-flaky-ci",
                  "priority": 2,
                  "assignee": null,
                  "team": { "key": "SIX" },
                  "state": { "name": "Todo", "type": "unstarted" },
                  "labels": { "nodes": [{ "name": "kura" }, { "name": "follow-up" }] }
                }
              }
            }"#,
        )
        .unwrap();
        let created =
            parse_created_parent_issue(&created_json, Some(&RepoId("kura".into())), &repos)
                .unwrap();
        assert!(created.is_parent());
        assert_eq!(created.id, IssueId("parent-99".into()));
        assert_eq!(created.key, "SIX-99");
        assert_eq!(created.repo_id, RepoId("kura".into()));
        assert_eq!(created.status, IssueStatus::Ready);
        assert_eq!(
            created.linear_fields,
            Some(LinearFields {
                state_name: "Todo".into(),
                priority: 2,
                assignee: None,
                labels: vec!["kura".into(), "follow-up".into()],
            })
        );
    }

    #[test]
    fn build_issue_update_gql_input_enforces_archive_guard_on_custom_terminal_states() {
        let detail = LinearIssueDetail {
            id: "iss-1".into(),
            key: "SIX-86".into(),
            title: "Parent".into(),
            description: "".into(),
            url: "https://linear.app/sixeight/issue/SIX-86".into(),
            priority: 2,
            branch_name: None,
            state_name: "In Progress".into(),
            state_type: "started".into(),
            assignee: None,
            labels: vec![],
            comments: vec![],
            team_id: "team-1".into(),
            team_key: "SIX".into(),
            team_name: "Sixeight".into(),
            available_states: vec![
                LinearWorkflowState {
                    id: "st-progress".into(),
                    name: "In Progress".into(),
                    state_type: "started".into(),
                },
                LinearWorkflowState {
                    id: "st-released".into(),
                    name: "Released".into(),
                    state_type: "completed".into(),
                },
                LinearWorkflowState {
                    id: "st-wontfix".into(),
                    name: "Won't Fix".into(),
                    state_type: "canceled".into(),
                },
            ],
            available_labels: vec![],
        };

        // Custom completed state is rejected when archive guard is active
        let released_input = UpdateIssueInput {
            state_name: Some("Released".into()),
            ..Default::default()
        };
        let err = build_issue_update_gql_input(
            &released_input,
            Some(&detail),
            Some("active worker exists"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("active worker exists"));

        // Custom canceled state is also rejected when archive guard is active
        let wontfix_input = UpdateIssueInput {
            state_name: Some("Won't Fix".into()),
            ..Default::default()
        };
        let err = build_issue_update_gql_input(
            &wontfix_input,
            Some(&detail),
            Some("active worker exists"),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("active worker exists"));

        // Non-terminal state is allowed even when archive guard is active
        let active_input = UpdateIssueInput {
            state_name: Some("In Progress".into()),
            ..Default::default()
        };
        let gql = build_issue_update_gql_input(
            &active_input,
            Some(&detail),
            Some("active worker exists"),
        )
        .unwrap();
        assert_eq!(gql["stateId"], json!("st-progress"));

        // Custom completed state is allowed when archive guard is None
        let gql = build_issue_update_gql_input(&released_input, Some(&detail), None).unwrap();
        assert_eq!(gql["stateId"], json!("st-released"));
    }

    fn spawn_mock_linear_server(
        responses: Vec<Value>,
    ) -> (
        String,
        std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
        std::thread::JoinHandle<()>,
    ) {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let recorded_clone = Arc::clone(&recorded);
        let handle = std::thread::spawn(move || {
            for response in responses {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let header_end = loop {
                    let n = stream.read(&mut tmp).unwrap();
                    if n == 0 {
                        break 0;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos + 4;
                    }
                };
                let headers = String::from_utf8_lossy(&buf[..header_end]);
                let content_len: usize = headers
                    .lines()
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        k.eq_ignore_ascii_case("content-length")
                            .then(|| v.trim().parse::<usize>().ok())
                            .flatten()
                    })
                    .unwrap_or(0);
                while buf.len() < header_end + content_len {
                    let n = stream.read(&mut tmp).unwrap();
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let body_json: Value =
                    serde_json::from_slice(&buf[header_end..header_end + content_len]).unwrap();
                recorded_clone.lock().unwrap().push(body_json);

                let resp_body = serde_json::to_string(&response).unwrap();
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_body.len(),
                    resp_body
                );
                stream.write_all(resp.as_bytes()).unwrap();
            }
        });
        (format!("http://{addr}/graphql"), recorded, handle)
    }

    #[test]
    fn tracked_sync_fetches_completed_and_canceled_issues_omitted_from_open_query() {
        let repos = vec![
            RepoConfig {
                id: "api".into(),
                name: "api".into(),
                path: "/tmp/api".into(),
                default_branch: "main".into(),
                linear_team: "CORE".into(),
                linear_label: Some("repo:api".into()),
                ..Default::default()
            },
            RepoConfig {
                id: "web".into(),
                name: "web".into(),
                path: "/tmp/web".into(),
                default_branch: "main".into(),
                linear_team: "CORE".into(),
                linear_label: Some("repo:web".into()),
                ..Default::default()
            },
        ];

        // 1st response: open query returns only p-open (and its first child c-open)
        let open_resp = json!({
            "data": {
                "issues": {
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": [{
                        "id": "p-open",
                        "identifier": "CORE-1",
                        "title": "Open parent",
                        "description": null,
                        "url": "https://linear.app/x/CORE-1",
                        "branchName": null,
                        "priority": 2,
                        "assignee": { "name": "Alice" },
                        "team": { "key": "CORE" },
                        "state": { "name": "In Progress", "type": "started" },
                        "labels": { "nodes": [{ "name": "repo:api" }] },
                        "children": { "nodes": [] }
                    }]
                }
            }
        });

        // 2nd response: tracked by-ID query returns completed parent, its canceled sub,
        // an open sub of p-open (beyond first 30 children), and a trashed issue
        let tracked_resp = json!({
            "data": {
                "issues": {
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": [
                        {
                            "id": "p-done",
                            "identifier": "CORE-2",
                            "title": "Finished parent (updated)",
                            "description": "Shipped",
                            "url": "https://linear.app/x/CORE-2",
                            "branchName": "feat/core-2",
                            "priority": 1,
                            "archivedAt": null,
                            "trashed": false,
                            "parent": null,
                            "assignee": { "name": "Bob" },
                            "team": { "key": "CORE" },
                            "state": { "name": "Done", "type": "completed" },
                            "labels": { "nodes": [{ "name": "repo:api" }] }
                        },
                        {
                            "id": "s-canceled",
                            "identifier": "CORE-3",
                            "title": "Dropped sub",
                            "description": null,
                            "url": "https://linear.app/x/CORE-3",
                            "branchName": null,
                            "priority": 0,
                            "archivedAt": null,
                            "trashed": false,
                            "parent": {
                                "id": "p-done",
                                "team": { "key": "CORE" },
                                "labels": { "nodes": [{ "name": "repo:api" }] }
                            },
                            "assignee": null,
                            "team": { "key": "CORE" },
                            "state": { "name": "Canceled", "type": "canceled" },
                            "labels": { "nodes": [{ "name": "repo:web" }] }
                        },
                        {
                            "id": "s-overflow",
                            "identifier": "CORE-31",
                            "title": "31st sub of open parent",
                            "description": null,
                            "url": "https://linear.app/x/CORE-31",
                            "branchName": null,
                            "priority": 3,
                            "archivedAt": null,
                            "trashed": false,
                            "parent": {
                                "id": "p-open",
                                "team": { "key": "CORE" },
                                "labels": { "nodes": [{ "name": "repo:api" }] }
                            },
                            "assignee": { "name": "Alice" },
                            "team": { "key": "CORE" },
                            "state": { "name": "In Review", "type": "started" },
                            "labels": { "nodes": [] }
                        },
                        {
                            "id": "p-trashed",
                            "identifier": "CORE-4",
                            "title": "Trashed while started",
                            "description": null,
                            "url": "https://linear.app/x/CORE-4",
                            "branchName": null,
                            "priority": 0,
                            "archivedAt": "2026-11-26T00:00:00Z",
                            "trashed": true,
                            "parent": null,
                            "assignee": null,
                            "team": { "key": "CORE" },
                            "state": { "name": "In Progress", "type": "started" },
                            "labels": { "nodes": [] }
                        }
                    ]
                }
            }
        });

        let (endpoint, recorded, handle) = spawn_mock_linear_server(vec![open_resp, tracked_resp]);
        let client = LinearClient::with_endpoint("test-key".into(), endpoint).unwrap();

        let tracked_ids = vec![
            "p-open".into(),
            "p-done".into(),
            "s-canceled".into(),
            "s-overflow".into(),
            "p-trashed".into(),
        ];
        let issues = client
            .fetch_issues_for_workspace_with_tracked(&repos, None, &[], &tracked_ids)
            .unwrap();
        handle.join().unwrap();

        let requests = recorded.lock().unwrap();
        assert_eq!(requests.len(), 2);
        // Second request must query only the missing tracked IDs with includeArchived: true
        assert!(
            requests[1]["query"]
                .as_str()
                .unwrap()
                .contains("includeArchived: true")
        );
        assert_eq!(
            requests[1]["variables"]["filter"],
            json!({ "id": { "in": ["p-done", "s-canceled", "s-overflow", "p-trashed"] } })
        );

        let by_id = |id: &str| issues.iter().find(|i| i.id.0 == id).unwrap();

        let p_done = by_id("p-done");
        assert_eq!(p_done.status, IssueStatus::Archived);
        assert_eq!(p_done.title, "Finished parent (updated)");
        assert_eq!(p_done.description, "Shipped");
        assert_eq!(
            p_done.linear_fields,
            Some(LinearFields {
                state_name: "Done".into(),
                priority: 1,
                assignee: Some("Bob".into()),
                labels: vec!["repo:api".into()],
            })
        );

        let s_canceled = by_id("s-canceled");
        assert_eq!(s_canceled.status, IssueStatus::Archived);
        assert_eq!(s_canceled.repo_id, RepoId("web".into()));
        assert_eq!(s_canceled.parent_id(), Some(&IssueId("p-done".into())));
        assert_eq!(
            s_canceled
                .linear_fields
                .as_ref()
                .map(|f| f.state_name.as_str()),
            Some("Canceled")
        );

        // Sub-issue of an open parent stays active with its current status and inherits parent repo
        let s_overflow = by_id("s-overflow");
        assert_eq!(s_overflow.status, IssueStatus::InReview);
        assert_eq!(s_overflow.repo_id, RepoId("api".into()));
        assert_eq!(s_overflow.parent_id(), Some(&IssueId("p-open".into())));

        // Archived/trashed issue in Linear maps to Archived even if workflow state is started
        let p_trashed = by_id("p-trashed");
        assert_eq!(p_trashed.status, IssueStatus::Archived);
        assert_eq!(
            p_trashed
                .linear_fields
                .as_ref()
                .map(|f| f.state_name.as_str()),
            Some("In Progress")
        );
    }

    #[test]
    fn tracked_sync_skips_extra_request_when_all_tracked_ids_returned_by_open_query() {
        let repos = vec![RepoConfig {
            id: "api".into(),
            linear_team: "CORE".into(),
            ..Default::default()
        }];
        let open_resp = json!({
            "data": {
                "issues": {
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": [{
                        "id": "p-1",
                        "identifier": "CORE-1",
                        "title": "Open",
                        "description": null,
                        "url": "https://linear.app/x/CORE-1",
                        "branchName": null,
                        "priority": 0,
                        "assignee": null,
                        "team": { "key": "CORE" },
                        "state": { "name": "Todo", "type": "unstarted" },
                        "labels": { "nodes": [] },
                        "children": { "nodes": [] }
                    }]
                }
            }
        });
        let (endpoint, recorded, handle) = spawn_mock_linear_server(vec![open_resp]);
        let client = LinearClient::with_endpoint("test-key".into(), endpoint).unwrap();

        let issues = client
            .fetch_issues_for_workspace_with_tracked(&repos, None, &[], &["p-1".into()])
            .unwrap();
        handle.join().unwrap();

        assert_eq!(issues.len(), 1);
        assert_eq!(recorded.lock().unwrap().len(), 1);
    }

    #[test]
    fn tracked_sync_archives_open_parent_that_dropped_out_of_workspace_filter_while_updating_fields()
     {
        let repos = vec![RepoConfig {
            id: "api".into(),
            linear_team: "CORE".into(),
            ..Default::default()
        }];
        let open_resp = json!({
            "data": {
                "issues": {
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": []
                }
            }
        });
        let tracked_resp = json!({
            "data": {
                "issues": {
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": [{
                        "id": "p-reassigned",
                        "identifier": "CORE-9",
                        "title": "Reassigned issue",
                        "description": null,
                        "url": "https://linear.app/x/CORE-9",
                        "branchName": null,
                        "priority": 2,
                        "archivedAt": null,
                        "trashed": false,
                        "parent": null,
                        "assignee": { "name": "SomeoneElse" },
                        "team": { "key": "CORE" },
                        "state": { "name": "In Progress", "type": "started" },
                        "labels": { "nodes": [] }
                    }]
                }
            }
        });
        let (endpoint, _recorded, handle) = spawn_mock_linear_server(vec![open_resp, tracked_resp]);
        let client = LinearClient::with_endpoint("test-key".into(), endpoint).unwrap();

        let issues = client
            .fetch_issues_for_workspace_with_tracked(
                &repos,
                Some("kura"),
                &["me"],
                &["p-reassigned".into()],
            )
            .unwrap();
        handle.join().unwrap();

        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].status, IssueStatus::Archived);
        assert_eq!(
            issues[0].linear_fields,
            Some(LinearFields {
                state_name: "In Progress".into(),
                priority: 2,
                assignee: Some("SomeoneElse".into()),
                labels: vec![],
            })
        );
    }

    #[test]
    fn tracked_sync_batches_more_than_50_missing_ids() {
        let repos = vec![RepoConfig {
            id: "api".into(),
            linear_team: "CORE".into(),
            ..Default::default()
        }];
        let empty_page = json!({
            "data": {
                "issues": {
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": []
                }
            }
        });
        let (endpoint, recorded, handle) =
            spawn_mock_linear_server(vec![empty_page.clone(), empty_page.clone(), empty_page]);
        let client = LinearClient::with_endpoint("test-key".into(), endpoint).unwrap();

        let tracked_ids: Vec<String> = (0..55).map(|i| format!("id-{i:02}")).collect();
        let issues = client
            .fetch_issues_for_workspace_with_tracked(&repos, None, &[], &tracked_ids)
            .unwrap();
        handle.join().unwrap();

        assert!(issues.is_empty());
        let requests = recorded.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert_eq!(
            requests[1]["variables"]["filter"]["id"]["in"]
                .as_array()
                .unwrap()
                .len(),
            50
        );
        assert_eq!(
            requests[2]["variables"]["filter"]["id"]["in"]
                .as_array()
                .unwrap()
                .len(),
            5
        );
    }

    #[test]
    fn extracts_open_github_pr_url_from_attachments_and_ignores_closed_merged_or_non_pr() {
        let attachments: Vec<LinearAttachmentNode> = serde_json::from_value(json!([
            {
                "url": "https://github.com/acme/repo/issues/10",
                "sourceType": "github",
                "metadata": { "status": "open" }
            },
            {
                "url": "https://github.com/acme/repo/pull/11",
                "sourceType": "github",
                "metadata": { "status": "merged", "mergedAt": "2026-11-20T00:00:00Z" }
            },
            {
                "url": "https://github.com/acme/repo/pull/12",
                "sourceType": "github",
                "metadata": { "status": "closed" }
            },
            {
                "url": "https://github.com/acme/repo/pull/13",
                "sourceType": "github",
                "metadata": { "status": "draft" }
            },
            {
                "url": "https://github.com/acme/repo/pull/14",
                "sourceType": "github",
                "metadata": { "status": "inReview" }
            }
        ]))
        .unwrap();

        // Prefers ready open PR (#14) over draft PR (#13), ignoring issue (#10), merged (#11), closed (#12).
        assert_eq!(
            extract_open_github_pr_url(&attachments).as_deref(),
            Some("https://github.com/acme/repo/pull/14")
        );

        let draft_only: Vec<LinearAttachmentNode> = serde_json::from_value(json!([
            {
                "url": "https://github.com/acme/repo/pull/13",
                "sourceType": "github",
                "metadata": { "status": "draft" }
            }
        ]))
        .unwrap();
        assert_eq!(
            extract_open_github_pr_url(&draft_only).as_deref(),
            Some("https://github.com/acme/repo/pull/13")
        );

        let merged_only: Vec<LinearAttachmentNode> = serde_json::from_value(json!([
            {
                "url": "https://github.com/acme/repo/pull/11",
                "sourceType": "github",
                "metadata": { "merged": true }
            }
        ]))
        .unwrap();
        assert_eq!(extract_open_github_pr_url(&merged_only), None);
    }

    #[test]
    fn sync_populates_open_pr_urls_for_parents_and_batched_sub_issues() {
        let repos = vec![RepoConfig {
            id: "api".into(),
            linear_team: "CORE".into(),
            ..Default::default()
        }];
        let open_resp = json!({
            "data": {
                "issues": {
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": [
                        {
                            "id": "p-1",
                            "identifier": "CORE-1",
                            "title": "Parent with PR",
                            "description": null,
                            "url": "https://linear.app/x/CORE-1",
                            "branchName": "feat/core-1",
                            "priority": 2,
                            "assignee": null,
                            "team": { "key": "CORE" },
                            "state": { "name": "In Progress", "type": "started" },
                            "labels": { "nodes": [] },
                            "attachments": {
                                "nodes": [{
                                    "url": "https://github.com/acme/api/pull/51",
                                    "sourceType": "github",
                                    "metadata": { "status": "open" }
                                }]
                            },
                            "children": {
                                "nodes": [{
                                    "id": "c-1",
                                    "identifier": "CORE-2",
                                    "title": "Child with PR",
                                    "description": null,
                                    "url": "https://linear.app/x/CORE-2",
                                    "branchName": "feat/core-2",
                                    "priority": 2,
                                    "assignee": null,
                                    "team": { "key": "CORE" },
                                    "state": { "name": "In Progress", "type": "started" },
                                    "labels": { "nodes": [] }
                                }]
                            }
                        }
                    ]
                }
            }
        });
        let child_attachments_resp = json!({
            "data": {
                "issues": {
                    "pageInfo": { "hasNextPage": false, "endCursor": null },
                    "nodes": [{
                        "id": "c-1",
                        "attachments": {
                            "nodes": [{
                                "url": "https://github.com/acme/api/pull/52",
                                "sourceType": "github",
                                "metadata": { "status": "draft" }
                            }]
                        }
                    }]
                }
            }
        });

        let (endpoint, recorded, handle) =
            spawn_mock_linear_server(vec![open_resp, child_attachments_resp]);
        let client = LinearClient::with_endpoint("test-key".into(), endpoint).unwrap();

        let issues = client
            .fetch_issues_for_workspace_with_tracked(&repos, None, &[], &[])
            .unwrap();
        handle.join().unwrap();

        assert_eq!(recorded.lock().unwrap().len(), 2);
        let p1 = issues.iter().find(|i| i.id.0 == "p-1").unwrap();
        let c1 = issues.iter().find(|i| i.id.0 == "c-1").unwrap();
        assert_eq!(
            p1.pr_url.as_deref(),
            Some("https://github.com/acme/api/pull/51")
        );
        assert_eq!(
            c1.pr_url.as_deref(),
            Some("https://github.com/acme/api/pull/52")
        );
    }
}
