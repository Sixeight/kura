use crate::config::KuraConfig;
use crate::model::AgentBackend;
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

const CLI_TIMEOUT: Duration = Duration::from_secs(4);
const API_TIMEOUT: Duration = Duration::from_secs(3);

/// A selectable model entry discovered for an agent harness.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOption {
    /// Exact model identifier passed to `--model` / `-m` and stored in `config.toml`.
    pub id: String,
    /// Human-readable display name when provided by the catalog/CLI.
    pub display_name: Option<String>,
    /// Short one-line description when provided by the catalog/CLI.
    pub description: Option<String>,
    /// True if the harness reports this model as its default/recommended model.
    pub is_default: bool,
}

impl ModelOption {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            display_name: None,
            description: None,
            is_default: false,
        }
    }
}

/// Where a [`ModelCatalog`] was sourced from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelCatalogSource {
    /// Live CLI subcommand output (e.g. `agy models`, `grok models`).
    Cli,
    /// Local model catalog cache maintained by the harness CLI.
    LocalCache,
    /// Remote provider `/v1/models` API.
    Api,
    /// Built-in fallback aliases when no live source was available.
    Fallback,
}

impl ModelCatalogSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cli => "live CLI",
            Self::LocalCache => "CLI cache",
            Self::Api => "API",
            Self::Fallback => "fallback",
        }
    }
}

/// Discovered list of models for a specific [`AgentBackend`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCatalog {
    pub backend: AgentBackend,
    pub models: Vec<ModelOption>,
    pub source: ModelCatalogSource,
}

impl ModelCatalog {
    pub fn empty(backend: AgentBackend) -> Self {
        Self {
            backend,
            models: Vec::new(),
            source: ModelCatalogSource::Fallback,
        }
    }
}

/// Discover the latest available models for `backend` using the configured binary from `config`.
pub fn discover_models_for_config(config: &KuraConfig, backend: AgentBackend) -> ModelCatalog {
    let binary = match backend {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => config.claude.binary.as_str(),
        AgentBackend::Antigravity => config.antigravity.binary.as_str(),
        AgentBackend::Codex => config.codex.binary.as_str(),
        AgentBackend::GrokBuild => config.grok.binary.as_str(),
    };
    discover_models_for_backend(backend, binary)
}

/// Discover the latest available models for `backend`.
///
/// Prefers live CLI output or the harness's own locally-synced model cache,
/// falling back to the provider's `/v1/models` API (when an API key env var is set)
/// and finally a minimal built-in fallback list.
pub fn discover_models_for_backend(backend: AgentBackend, binary: &str) -> ModelCatalog {
    match backend {
        AgentBackend::ClaudeCode | AgentBackend::Simulated => discover_claude_models(),
        AgentBackend::Codex => discover_codex_models(),
        AgentBackend::GrokBuild => discover_grok_models(binary),
        AgentBackend::Antigravity => discover_antigravity_models(binary),
    }
}

// ---------------------------------------------------------------------------
// Claude Code
// ---------------------------------------------------------------------------

fn discover_claude_models() -> ModelCatalog {
    if let Some(dir) = claude_model_catalog_dir() {
        let mut models = load_latest_claude_catalog(&dir);
        if !models.is_empty() {
            append_claude_aliases(&mut models);
            return ModelCatalog {
                backend: AgentBackend::ClaudeCode,
                models,
                source: ModelCatalogSource::LocalCache,
            };
        }
    }

    if let Some(mut models) = fetch_anthropic_models_api()
        && !models.is_empty()
    {
        append_claude_aliases(&mut models);
        return ModelCatalog {
            backend: AgentBackend::ClaudeCode,
            models,
            source: ModelCatalogSource::Api,
        };
    }

    let mut fallback = Vec::new();
    append_claude_aliases(&mut fallback);
    ModelCatalog {
        backend: AgentBackend::ClaudeCode,
        models: fallback,
        source: ModelCatalogSource::Fallback,
    }
}

fn claude_model_catalog_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("CLAUDE_CONFIG_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("cache").join("model-catalog"));
        }
    }
    dirs::home_dir().map(|h| h.join(".claude").join("cache").join("model-catalog"))
}

fn load_latest_claude_catalog(dir: &Path) -> Vec<ModelOption> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut best: Option<(u64, SystemTime, Vec<ModelOption>)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if name.contains("failed") {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Some((fetched_at, models)) = parse_claude_model_catalog_json(&raw) else {
            continue;
        };
        if models.is_empty() {
            continue;
        }
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let replace = match &best {
            None => true,
            Some((best_fetched, best_mtime, _)) => {
                (fetched_at, mtime) > (*best_fetched, *best_mtime)
            }
        };
        if replace {
            best = Some((fetched_at, mtime, models));
        }
    }
    best.map(|(_, _, models)| models).unwrap_or_default()
}

/// Parse a Claude Code `~/.claude/cache/model-catalog/*.json` file.
/// Returns `(fetched_at_ms, models)` with `"main"` section models ordered before `"overflow"`.
pub fn parse_claude_model_catalog_json(raw: &str) -> Option<(u64, Vec<ModelOption>)> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let fetched_at = v.get("fetchedAt").and_then(Value::as_u64).unwrap_or(0);
    let models_arr = v
        .get("catalog")
        .and_then(|c| c.get("config"))
        .and_then(|c| c.get("models"))
        .and_then(Value::as_array)?;

    let mut main_models = Vec::new();
    let mut other_models = Vec::new();
    let mut seen = HashSet::new();

    for item in models_arr {
        let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let display_name = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let section = item.get("section").and_then(Value::as_str).unwrap_or("");
        let opt = ModelOption {
            id: id.to_string(),
            display_name,
            description,
            is_default: false,
        };
        if section == "main" {
            main_models.push(opt);
        } else {
            other_models.push(opt);
        }
    }

    main_models.extend(other_models);
    Some((fetched_at, main_models))
}

fn append_claude_aliases(models: &mut Vec<ModelOption>) {
    let existing: HashSet<String> = models.iter().map(|m| m.id.clone()).collect();
    let aliases = [
        (
            "opus",
            "Opus (latest alias)",
            "Always resolves to the latest Opus model",
        ),
        (
            "sonnet",
            "Sonnet (latest alias)",
            "Always resolves to the latest Sonnet model",
        ),
        (
            "haiku",
            "Haiku (latest alias)",
            "Always resolves to the latest Haiku model",
        ),
    ];
    for (id, name, desc) in aliases {
        if !existing.contains(id) {
            models.push(ModelOption {
                id: id.to_string(),
                display_name: Some(name.to_string()),
                description: Some(desc.to_string()),
                is_default: false,
            });
        }
    }
}

fn fetch_anthropic_models_api() -> Option<Vec<ModelOption>> {
    let api_key = std::env::var("ANTHROPIC_API_KEY").ok()?;
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(API_TIMEOUT)
        .build()
        .ok()?;
    let resp = client
        .get("https://api.anthropic.com/v1/models")
        .header("x-api-key", api_key)
        .header("anthropic-version", "2023-06-01")
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().ok()?;
    let models = parse_anthropic_models_api_json(&body);
    (!models.is_empty()).then_some(models)
}

pub fn parse_anthropic_models_api_json(raw: &str) -> Vec<ModelOption> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let Some(data) = v.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in data {
        let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let display_name = item
            .get("display_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push(ModelOption {
            id: id.to_string(),
            display_name,
            description: None,
            is_default: false,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Codex
// ---------------------------------------------------------------------------

fn discover_codex_models() -> ModelCatalog {
    if let Some(codex_home) = codex_home_dir() {
        let cache_path = codex_home.join("models_cache.json");
        if let Ok(raw) = fs::read_to_string(&cache_path) {
            let models = parse_codex_models_cache_json(&raw);
            if !models.is_empty() {
                return ModelCatalog {
                    backend: AgentBackend::Codex,
                    models,
                    source: ModelCatalogSource::LocalCache,
                };
            }
        }
    }

    if let Some(models) = fetch_openai_models_api()
        && !models.is_empty()
    {
        return ModelCatalog {
            backend: AgentBackend::Codex,
            models,
            source: ModelCatalogSource::Api,
        };
    }

    if let Some(codex_home) = codex_home_dir()
        && let Ok(raw) = fs::read_to_string(codex_home.join("config.toml"))
        && let Ok(val) = raw.parse::<toml::Value>()
        && let Some(model) = val
            .get("model")
            .and_then(toml::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        return ModelCatalog {
            backend: AgentBackend::Codex,
            models: vec![ModelOption {
                id: model.to_string(),
                display_name: None,
                description: Some("Configured in ~/.codex/config.toml".into()),
                is_default: true,
            }],
            source: ModelCatalogSource::LocalCache,
        };
    }

    ModelCatalog::empty(AgentBackend::Codex)
}

fn codex_home_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("CODEX_HOME") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    dirs::home_dir().map(|h| h.join(".codex"))
}

/// Parse `~/.codex/models_cache.json`, filtering out hidden models and sorting by `priority`.
pub fn parse_codex_models_cache_json(raw: &str) -> Vec<ModelOption> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let Some(models_arr) = v.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };

    let mut entries: Vec<(i64, usize, ModelOption)> = Vec::new();
    let mut seen = HashSet::new();

    for (idx, item) in models_arr.iter().enumerate() {
        let visibility = item
            .get("visibility")
            .and_then(Value::as_str)
            .unwrap_or("list");
        if visibility.eq_ignore_ascii_case("hide") || visibility.eq_ignore_ascii_case("hidden") {
            continue;
        }
        let Some(slug) = item
            .get("slug")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(slug.to_string()) {
            continue;
        }
        let priority = item
            .get("priority")
            .and_then(Value::as_i64)
            .unwrap_or(i64::MAX);
        let display_name = item
            .get("display_name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        entries.push((
            priority,
            idx,
            ModelOption {
                id: slug.to_string(),
                display_name,
                description,
                is_default: false,
            },
        ));
    }

    entries.sort_by_key(|(prio, idx, _)| (*prio, *idx));
    entries.into_iter().map(|(_, _, opt)| opt).collect()
}

fn fetch_openai_models_api() -> Option<Vec<ModelOption>> {
    let api_key = std::env::var("OPENAI_API_KEY").ok()?;
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(API_TIMEOUT)
        .build()
        .ok()?;
    let resp = client
        .get("https://api.openai.com/v1/models")
        .bearer_auth(api_key)
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().ok()?;
    let models = parse_openai_models_api_json(&body);
    (!models.is_empty()).then_some(models)
}

pub fn parse_openai_models_api_json(raw: &str) -> Vec<ModelOption> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let Some(data) = v.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut rows: Vec<(i64, String)> = Vec::new();
    let mut seen = HashSet::new();
    for item in data {
        let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let lower = id.to_ascii_lowercase();
        let is_coding_model = lower.starts_with("gpt-")
            || lower.starts_with("o1")
            || lower.starts_with("o3")
            || lower.starts_with("o4")
            || lower.contains("codex");
        if !is_coding_model
            || lower.contains("audio")
            || lower.contains("realtime")
            || lower.contains("transcribe")
            || lower.contains("tts")
            || lower.contains("image")
            || lower.contains("search")
        {
            continue;
        }
        if !seen.insert(id.to_string()) {
            continue;
        }
        let created = item.get("created").and_then(Value::as_i64).unwrap_or(0);
        rows.push((created, id.to_string()));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    rows.into_iter()
        .map(|(_, id)| ModelOption::new(id))
        .collect()
}

// ---------------------------------------------------------------------------
// Grok Build
// ---------------------------------------------------------------------------

fn discover_grok_models(binary: &str) -> ModelCatalog {
    let mut cache_models = load_grok_models_cache();
    let cli_output = run_cli_with_timeout(binary, &["models"], CLI_TIMEOUT);
    let (cli_default, cli_models) = cli_output
        .as_deref()
        .map(parse_grok_models_cli_output)
        .unwrap_or((None, Vec::new()));

    if !cache_models.is_empty() {
        // Merge default marker and any additional models reported by `grok models`.
        let mut seen: HashSet<String> = cache_models.iter().map(|m| m.id.clone()).collect();
        if let Some(def) = &cli_default {
            for m in &mut cache_models {
                if &m.id == def {
                    m.is_default = true;
                }
            }
        }
        for m in cli_models {
            if seen.insert(m.id.clone()) {
                cache_models.push(m);
            }
        }
        return ModelCatalog {
            backend: AgentBackend::GrokBuild,
            models: cache_models,
            source: ModelCatalogSource::LocalCache,
        };
    }

    if !cli_models.is_empty() {
        return ModelCatalog {
            backend: AgentBackend::GrokBuild,
            models: cli_models,
            source: ModelCatalogSource::Cli,
        };
    }

    if let Some(models) = fetch_xai_models_api()
        && !models.is_empty()
    {
        return ModelCatalog {
            backend: AgentBackend::GrokBuild,
            models,
            source: ModelCatalogSource::Api,
        };
    }

    ModelCatalog::empty(AgentBackend::GrokBuild)
}

fn load_grok_models_cache() -> Vec<ModelOption> {
    let mut candidates = Vec::new();
    if let Some(cfg_dir) = dirs::config_dir() {
        candidates.push(cfg_dir.join("grok").join("models_cache.json"));
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".config").join("grok").join("models_cache.json"));
        candidates.push(home.join(".grok").join("models_cache.json"));
    }
    for path in candidates {
        if let Ok(raw) = fs::read_to_string(&path) {
            let models = parse_grok_models_cache_json(&raw);
            if !models.is_empty() {
                return models;
            }
        }
    }
    Vec::new()
}

/// Parse `~/.config/grok/models_cache.json`.
pub fn parse_grok_models_cache_json(raw: &str) -> Vec<ModelOption> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let Some(models_obj) = v.get("models").and_then(Value::as_object) else {
        return Vec::new();
    };

    let mut entries: Vec<(i64, String, ModelOption)> = Vec::new();
    for (key, entry) in models_obj {
        if entry.get("hidden").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let info = entry.get("info").unwrap_or(entry);
        let id = info
            .get("id")
            .or_else(|| info.get("model"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(key.as_str())
            .to_string();
        let display_name = info
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let description = info
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let order = entry
            .get("order")
            .and_then(Value::as_i64)
            .unwrap_or(i64::MAX);
        entries.push((
            order,
            id.clone(),
            ModelOption {
                id,
                display_name,
                description,
                is_default: false,
            },
        ));
    }

    // Order explicitly by `order` ascending when provided, otherwise newest version string first.
    entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    entries.into_iter().map(|(_, _, opt)| opt).collect()
}

/// Parse stdout of `grok models`:
/// ```text
/// Default model: grok-4.6
///
/// Available models:
///   * grok-4.6 (default)
///   - grok-4.5
/// ```
pub fn parse_grok_models_cli_output(output: &str) -> (Option<String>, Vec<ModelOption>) {
    let mut default_model: Option<String> = None;
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    let mut in_list = false;

    for raw_line in output.lines() {
        let line = strip_ansi(raw_line);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("Default model:") {
            let id = rest.trim();
            if !id.is_empty() {
                default_model = Some(id.to_string());
            }
            continue;
        }
        if trimmed.eq_ignore_ascii_case("Available models:") {
            in_list = true;
            continue;
        }
        if !in_list {
            continue;
        }
        let Some(rest) = trimmed
            .strip_prefix("* ")
            .or_else(|| trimmed.strip_prefix("- "))
            .or_else(|| trimmed.strip_prefix("• "))
        else {
            continue;
        };
        let is_default_bullet = trimmed.starts_with("* ") || rest.contains("(default)");
        let id = rest.split_whitespace().next().map(str::trim).unwrap_or("");
        if id.is_empty() || !seen.insert(id.to_string()) {
            continue;
        }
        models.push(ModelOption {
            id: id.to_string(),
            display_name: None,
            description: None,
            is_default: is_default_bullet || default_model.as_deref() == Some(id),
        });
    }

    (default_model, models)
}

fn fetch_xai_models_api() -> Option<Vec<ModelOption>> {
    let api_key = std::env::var("XAI_API_KEY").ok()?;
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(API_TIMEOUT)
        .build()
        .ok()?;
    let resp = client
        .get("https://api.x.ai/v1/models")
        .bearer_auth(api_key)
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().ok()?;
    let Ok(v) = serde_json::from_str::<Value>(&body) else {
        return None;
    };
    let data = v.get("data").and_then(Value::as_array)?;
    let mut rows: Vec<(i64, String)> = Vec::new();
    let mut seen = HashSet::new();
    for item in data {
        let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let created = item.get("created").and_then(Value::as_i64).unwrap_or(0);
        rows.push((created, id.to_string()));
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let models: Vec<ModelOption> = rows
        .into_iter()
        .map(|(_, id)| ModelOption::new(id))
        .collect();
    (!models.is_empty()).then_some(models)
}

// ---------------------------------------------------------------------------
// Antigravity
// ---------------------------------------------------------------------------

fn discover_antigravity_models(binary: &str) -> ModelCatalog {
    let mut cli_models = run_cli_with_timeout(binary, &["models"], CLI_TIMEOUT)
        .as_deref()
        .map(parse_antigravity_models_cli_output)
        .unwrap_or_default();

    let configured_model = load_antigravity_configured_model();

    if !cli_models.is_empty() {
        if let Some(cfg_model) = configured_model
            && let Some(existing) = cli_models.iter_mut().find(|m| {
                m.id == cfg_model || m.display_name.as_deref() == Some(cfg_model.as_str())
            })
        {
            existing.is_default = true;
        }
        return ModelCatalog {
            backend: AgentBackend::Antigravity,
            models: cli_models,
            source: ModelCatalogSource::Cli,
        };
    }

    if let Some(mut api_models) = fetch_gemini_models_api()
        && !api_models.is_empty()
    {
        if let Some(cfg_model) = configured_model
            && !api_models.iter().any(|m| m.id == cfg_model)
        {
            api_models.insert(
                0,
                ModelOption {
                    id: cfg_model,
                    display_name: None,
                    description: Some("Configured in Antigravity CLI settings".into()),
                    is_default: true,
                },
            );
        }
        return ModelCatalog {
            backend: AgentBackend::Antigravity,
            models: api_models,
            source: ModelCatalogSource::Api,
        };
    }

    if let Some(cfg_model) = configured_model {
        return ModelCatalog {
            backend: AgentBackend::Antigravity,
            models: vec![ModelOption {
                id: cfg_model,
                display_name: None,
                description: Some("Configured in ~/.gemini/antigravity-cli/settings.json".into()),
                is_default: true,
            }],
            source: ModelCatalogSource::LocalCache,
        };
    }

    ModelCatalog::empty(AgentBackend::Antigravity)
}

fn load_antigravity_configured_model() -> Option<String> {
    let home = dirs::home_dir()?;
    let path = home
        .join(".gemini")
        .join("antigravity-cli")
        .join("settings.json");
    let raw = fs::read_to_string(path).ok()?;
    parse_antigravity_settings_model(&raw)
}

pub fn parse_antigravity_settings_model(raw: &str) -> Option<String> {
    let v: Value = serde_json::from_str(raw).ok()?;
    v.get("model")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// Parse stdout of `agy models` / `antigravity models`.
/// Supports JSON output as well as bulleted or columnar text output while ignoring
/// progress banners (`Fetching available models...`) and sign-in error messages.
pub fn parse_antigravity_models_cli_output(output: &str) -> Vec<ModelOption> {
    let trimmed_all = output.trim();
    if trimmed_all.is_empty() {
        return Vec::new();
    }

    // 1. JSON array or object `{ "models": [...] }`
    if (trimmed_all.starts_with('[') || trimmed_all.starts_with('{'))
        && let Ok(v) = serde_json::from_str::<Value>(trimmed_all)
    {
        let arr = v
            .as_array()
            .or_else(|| v.get("models").and_then(Value::as_array));
        if let Some(arr) = arr {
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for item in arr {
                let id = item
                    .as_str()
                    .or_else(|| item.get("id").and_then(Value::as_str))
                    .or_else(|| item.get("model").and_then(Value::as_str))
                    .or_else(|| item.get("name").and_then(Value::as_str))
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let Some(id) = id else { continue };
                if !seen.insert(id.to_string()) {
                    continue;
                }
                let display_name = item
                    .get("displayName")
                    .or_else(|| item.get("display_name"))
                    .or_else(|| item.get("label"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && *s != id)
                    .map(str::to_string);
                let description = item
                    .get("description")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string);
                let is_default = item
                    .get("isDefault")
                    .or_else(|| item.get("is_default"))
                    .or_else(|| item.get("default"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                out.push(ModelOption {
                    id: id.to_string(),
                    display_name,
                    description,
                    is_default,
                });
            }
            if !out.is_empty() {
                return out;
            }
        }
    }

    // 2. Text output (bullets or columns)
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for raw_line in output.lines() {
        let cleaned = strip_ansi(raw_line);
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("fetching ")
            || lower.starts_with("error:")
            || lower.starts_with("usage:")
            || lower.starts_with("available models")
            || lower.starts_with("please sign in")
            || lower.starts_with("model ")
            || lower == "models:"
            || trimmed.chars().all(|c| c == '-' || c == '=' || c == '─')
        {
            continue;
        }

        let is_default_marker = trimmed.starts_with("* ")
            || trimmed.starts_with("● ")
            || lower.contains("(default)")
            || lower.contains("(current)");
        let body = trimmed
            .strip_prefix("* ")
            .or_else(|| trimmed.strip_prefix("- "))
            .or_else(|| trimmed.strip_prefix("• "))
            .or_else(|| trimmed.strip_prefix("● "))
            .unwrap_or(trimmed)
            .trim();

        // Split on 2+ spaces or ` - ` / ` — ` separator between id and description.
        let (id_part, desc_part) = if let Some((l, r)) = body.split_once(" — ") {
            (l.trim(), Some(r.trim()))
        } else if let Some((l, r)) = body.split_once(" - ") {
            (l.trim(), Some(r.trim()))
        } else if let Some(idx) = body.find("  ") {
            let (l, r) = body.split_at(idx);
            (l.trim(), Some(r.trim()))
        } else {
            (body, None)
        };

        let id_clean = id_part
            .trim_end_matches("(default)")
            .trim_end_matches("(current)")
            .trim();
        if id_clean.is_empty() || !seen.insert(id_clean.to_string()) {
            continue;
        }
        let description = desc_part
            .map(|d| {
                d.trim_end_matches("(default)")
                    .trim_end_matches("(current)")
                    .trim()
            })
            .filter(|d| !d.is_empty())
            .map(str::to_string);

        out.push(ModelOption {
            id: id_clean.to_string(),
            display_name: None,
            description,
            is_default: is_default_marker,
        });
    }
    out
}

fn fetch_gemini_models_api() -> Option<Vec<ModelOption>> {
    let api_key = std::env::var("GEMINI_API_KEY")
        .or_else(|_| std::env::var("GOOGLE_API_KEY"))
        .ok()?;
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return None;
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(API_TIMEOUT)
        .build()
        .ok()?;
    let resp = client
        .get("https://generativelanguage.googleapis.com/v1beta/models")
        .query(&[("key", api_key)])
        .send()
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().ok()?;
    let models = parse_gemini_models_api_json(&body);
    (!models.is_empty()).then_some(models)
}

pub fn parse_gemini_models_api_json(raw: &str) -> Vec<ModelOption> {
    let Ok(v) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let Some(models_arr) = v.get("models").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in models_arr {
        let supports_gen = item
            .get("supportedGenerationMethods")
            .and_then(Value::as_array)
            .is_none_or(|methods| {
                methods
                    .iter()
                    .any(|m| m.as_str() == Some("generateContent"))
            });
        if !supports_gen {
            continue;
        }
        let Some(name) = item
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let id = name.strip_prefix("models/").unwrap_or(name);
        if !id.starts_with("gemini-") || !seen.insert(id.to_string()) {
            continue;
        }
        let display_name = item
            .get("displayName")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push(ModelOption {
            id: id.to_string(),
            display_name,
            description,
            is_default: false,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn run_cli_with_timeout(binary: &str, args: &[&str], timeout: Duration) -> Option<String> {
    let trimmed = binary.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut child = Command::new(trimmed)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = String::new();
        let _ = stdout.read_to_string(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let output = reader.join().unwrap_or_default();
                if status.success() {
                    return Some(output);
                }
                // Some CLIs print partial model info even on non-zero exit (e.g. unauthenticated);
                // only return output if it looks non-empty.
                return (!output.trim().is_empty()).then_some(output);
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                return None;
            }
        }
    }
}

fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if ('@'..='~').contains(&next) {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_claude_model_catalog_with_main_before_overflow() {
        let json = r#"{
            "version": 2,
            "fetchedAt": 1795488798470,
            "catalog": {
                "surface": "cc",
                "config": {
                    "models": [
                        {"id": "claude-opus-4-6", "name": "Opus 4.6", "section": "overflow"},
                        {"id": "claude-opus-5-5", "name": "Opus 5.5", "description": "For complex work", "section": "main"},
                        {"id": "claude-sonnet-5-5", "name": "Sonnet 5.5", "description": "Efficient", "section": "main"}
                    ]
                }
            }
        }"#;
        let (fetched_at, models) = parse_claude_model_catalog_json(json).unwrap();
        assert_eq!(fetched_at, 1795488798470);
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["claude-opus-5-5", "claude-sonnet-5-5", "claude-opus-4-6"]
        );
        assert_eq!(models[0].display_name.as_deref(), Some("Opus 5.5"));
        assert_eq!(models[0].description.as_deref(), Some("For complex work"));
    }

    #[test]
    fn parses_codex_models_cache_filtering_hidden_and_sorting_by_priority() {
        let json = r#"{
            "models": [
                {"slug": "gpt-6-sol", "display_name": "GPT-6-Sol", "visibility": "list", "priority": 5},
                {"slug": "gpt-reserve", "display_name": "GPT-Reserve", "visibility": "hide", "priority": 1},
                {"slug": "gpt-6.2-sol", "display_name": "GPT-6.2-Sol", "description": "Fast coding model", "visibility": "list", "priority": 2}
            ]
        }"#;
        let models = parse_codex_models_cache_json(json);
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["gpt-6.2-sol", "gpt-6-sol"]);
        assert_eq!(models[0].display_name.as_deref(), Some("GPT-6.2-Sol"));
        assert_eq!(models[0].description.as_deref(), Some("Fast coding model"));
    }

    #[test]
    fn parses_grok_cache_and_cli_output() {
        let cache = r#"{
            "models": {
                "grok-4.6": {"info": {"id": "grok-4.6", "name": "Grok 4.6"}},
                "grok-4.7": {"info": {"id": "grok-4.7", "name": "Grok 4.7", "description": "Latest frontier"}},
                "grok-hidden": {"hidden": true, "info": {"id": "grok-hidden"}}
            }
        }"#;
        let models = parse_grok_models_cache_json(cache);
        let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["grok-4.7", "grok-4.6"]);

        let cli = "You are not authenticated.\n\nDefault model: grok-4.6\n\nAvailable models:\n  * grok-4.6 (default)\n  - grok-4.5\n";
        let (def, cli_models) = parse_grok_models_cli_output(cli);
        assert_eq!(def.as_deref(), Some("grok-4.6"));
        assert_eq!(cli_models.len(), 2);
        assert_eq!(cli_models[0].id, "grok-4.6");
        assert!(cli_models[0].is_default);
        assert_eq!(cli_models[1].id, "grok-4.5");
        assert!(!cli_models[1].is_default);
    }

    #[test]
    fn parses_antigravity_cli_output_and_ignores_signin_error() {
        let err_out =
            "Fetching available models...\nError: Please sign in to view available models.\n";
        assert!(parse_antigravity_models_cli_output(err_out).is_empty());

        let text_out = "Fetching available models...\nAvailable models:\n  * gemini-4-neon (default)  Fast everyday model\n  - gemini-4-pro — Complex reasoning\n";
        let models = parse_antigravity_models_cli_output(text_out);
        assert_eq!(models.len(), 2);
        assert_eq!(models[0].id, "gemini-4-neon");
        assert!(models[0].is_default);
        assert_eq!(
            models[0].description.as_deref(),
            Some("Fast everyday model")
        );
        assert_eq!(models[1].id, "gemini-4-pro");
        assert_eq!(models[1].description.as_deref(), Some("Complex reasoning"));

        let settings = r#"{"model": "Gemini 4 Neon (High)"}"#;
        assert_eq!(
            parse_antigravity_settings_model(settings).as_deref(),
            Some("Gemini 4 Neon (High)")
        );
    }

    #[test]
    fn parses_provider_api_responses() {
        let anthropic =
            r#"{"data": [{"id": "claude-opus-5-5", "display_name": "Claude Opus 5.5"}]}"#;
        let a_models = parse_anthropic_models_api_json(anthropic);
        assert_eq!(a_models.len(), 1);
        assert_eq!(a_models[0].id, "claude-opus-5-5");

        let openai = r#"{"data": [
            {"id": "gpt-6.2-sol", "created": 200},
            {"id": "gpt-6-realtime-audio", "created": 300},
            {"id": "o3-mini", "created": 100}
        ]}"#;
        let o_models = parse_openai_models_api_json(openai);
        let o_ids: Vec<&str> = o_models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(o_ids, vec!["gpt-6.2-sol", "o3-mini"]);

        let gemini = r#"{"models": [
            {"name": "models/gemini-4-neon", "displayName": "Gemini 4 Neon", "supportedGenerationMethods": ["generateContent"]},
            {"name": "models/embedding-001", "supportedGenerationMethods": ["embedContent"]}
        ]}"#;
        let g_models = parse_gemini_models_api_json(gemini);
        assert_eq!(g_models.len(), 1);
        assert_eq!(g_models[0].id, "gemini-4-neon");
    }
}
