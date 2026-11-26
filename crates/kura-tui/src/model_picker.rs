use kura_core::{AgentBackend, ModelCatalog, ModelOption, discover_models_for_backend};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc;
use std::thread;

/// One selectable row in a model picker list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelPickerItem {
    /// Clears any explicit override so the harness/role default is used.
    Default,
    /// A model discovered from the harness's latest catalog/CLI/API.
    Catalog(ModelOption),
    /// A custom model ID typed by the user that does not exactly match any catalog entry.
    Custom(String),
}

impl ModelPickerItem {
    /// Value written into the config/override when this item is applied.
    pub fn value(&self) -> &str {
        match self {
            Self::Default => "",
            Self::Catalog(opt) => opt.id.as_str(),
            Self::Custom(s) => s.as_str(),
        }
    }
}

/// Interactive selection state for choosing a model from a [`ModelCatalog`] (or typing a custom ID).
#[derive(Debug, Clone)]
pub struct ModelPickerState {
    pub backend: AgentBackend,
    pub selected_idx: usize,
    pub scroll: Cell<usize>,
    /// False until the user edits the text input; while false, all catalog models remain visible
    /// (with the current value pre-selected) so the user can switch models with ↑/↓ immediately.
    pub filter_dirty: bool,
}

impl ModelPickerState {
    pub fn new(backend: AgentBackend, current_value: &str, catalog: Option<&ModelCatalog>) -> Self {
        let mut state = Self {
            backend,
            selected_idx: 0,
            scroll: Cell::new(0),
            filter_dirty: false,
        };
        state.sync_selection_to_value(current_value, catalog);
        state
    }

    pub fn sync_selection_to_value(&mut self, current_value: &str, catalog: Option<&ModelCatalog>) {
        let items = self.items(current_value, catalog);
        let trimmed = current_value.trim();
        if trimmed.is_empty() {
            self.selected_idx = 0;
        } else if let Some(pos) = items.iter().position(|item| item.value() == trimmed) {
            self.selected_idx = pos;
        } else {
            self.selected_idx = 0;
        }
    }

    /// Build the ordered list of selectable items given the current input text and catalog.
    pub fn items(&self, input_value: &str, catalog: Option<&ModelCatalog>) -> Vec<ModelPickerItem> {
        let trimmed = input_value.trim();
        let query = if self.filter_dirty {
            trimmed.to_ascii_lowercase()
        } else {
            String::new()
        };

        let mut out = Vec::new();
        if query.is_empty() || "default".contains(&query) || "(default)".contains(&query) {
            out.push(ModelPickerItem::Default);
        }

        let mut exact_match = false;
        if let Some(cat) = catalog {
            for opt in &cat.models {
                if !trimmed.is_empty() && opt.id == trimmed {
                    exact_match = true;
                }
                if query.is_empty() || matches_query(opt, &query) {
                    out.push(ModelPickerItem::Catalog(opt.clone()));
                }
            }
        }

        if !trimmed.is_empty() && !exact_match {
            out.push(ModelPickerItem::Custom(trimmed.to_string()));
        }

        out
    }

    pub fn clamp(&mut self, len: usize) {
        if len == 0 {
            self.selected_idx = 0;
        } else {
            self.selected_idx = self.selected_idx.min(len - 1);
        }
    }

    pub fn move_down(&mut self, len: usize) -> bool {
        if len == 0 || self.selected_idx + 1 >= len {
            return false;
        }
        self.selected_idx += 1;
        true
    }

    pub fn move_up(&mut self) -> bool {
        if self.selected_idx == 0 {
            return false;
        }
        self.selected_idx -= 1;
        true
    }

    pub fn selected_item(
        &self,
        input_value: &str,
        catalog: Option<&ModelCatalog>,
    ) -> Option<ModelPickerItem> {
        let items = self.items(input_value, catalog);
        items.get(self.selected_idx).cloned()
    }
}

fn matches_query(opt: &ModelOption, query_lower: &str) -> bool {
    opt.id.to_ascii_lowercase().contains(query_lower)
        || opt
            .display_name
            .as_deref()
            .is_some_and(|n| n.to_ascii_lowercase().contains(query_lower))
        || opt
            .description
            .as_deref()
            .is_some_and(|d| d.to_ascii_lowercase().contains(query_lower))
}

struct ModelCatalogJob {
    backend: AgentBackend,
    binary: String,
}

struct ModelCatalogWorker {
    req_tx: mpsc::Sender<ModelCatalogJob>,
    res_rx: mpsc::Receiver<ModelCatalog>,
}

impl ModelCatalogWorker {
    fn spawn() -> Self {
        let (req_tx, req_rx) = mpsc::channel::<ModelCatalogJob>();
        let (res_tx, res_rx) = mpsc::channel::<ModelCatalog>();
        thread::spawn(move || {
            while let Ok(job) = req_rx.recv() {
                let catalog = discover_models_for_backend(job.backend, &job.binary);
                if res_tx.send(catalog).is_err() {
                    break;
                }
            }
        });
        Self { req_tx, res_rx }
    }
}

/// Non-blocking per-harness model catalog cache owned by [`crate::app::App`].
pub struct ModelCatalogCache {
    catalogs: HashMap<AgentBackend, ModelCatalog>,
    loading: HashSet<AgentBackend>,
    worker: Option<ModelCatalogWorker>,
}

impl ModelCatalogCache {
    pub fn new(enable_background_worker: bool) -> Self {
        Self {
            catalogs: HashMap::new(),
            loading: HashSet::new(),
            worker: enable_background_worker.then(ModelCatalogWorker::spawn),
        }
    }

    pub fn get(&self, backend: AgentBackend) -> Option<&ModelCatalog> {
        self.catalogs.get(&normalize_backend(backend))
    }

    pub fn is_loading(&self, backend: AgentBackend) -> bool {
        self.loading.contains(&normalize_backend(backend))
    }

    pub fn has_in_flight(&self) -> bool {
        !self.loading.is_empty()
    }

    /// Trigger a background fetch for `backend` if not already cached or in flight.
    pub fn ensure_loaded(&mut self, backend: AgentBackend, binary: &str) {
        let key = normalize_backend(backend);
        if self.catalogs.contains_key(&key) || self.loading.contains(&key) {
            return;
        }
        self.dispatch_fetch(key, binary);
    }

    /// Force re-fetching the latest catalog for `backend` in the background.
    pub fn refresh(&mut self, backend: AgentBackend, binary: &str) {
        let key = normalize_backend(backend);
        if self.loading.contains(&key) {
            return;
        }
        self.dispatch_fetch(key, binary);
    }

    fn dispatch_fetch(&mut self, backend: AgentBackend, binary: &str) {
        let Some(worker) = self.worker.as_ref() else {
            return;
        };
        if worker
            .req_tx
            .send(ModelCatalogJob {
                backend,
                binary: binary.to_string(),
            })
            .is_ok()
        {
            self.loading.insert(backend);
        }
    }

    /// Drain any completed background fetches. Returns the list of backends that updated.
    pub fn drain(&mut self) -> Vec<AgentBackend> {
        let Some(worker) = self.worker.as_ref() else {
            return Vec::new();
        };
        let mut updated = Vec::new();
        while let Ok(catalog) = worker.res_rx.try_recv() {
            let key = normalize_backend(catalog.backend);
            self.loading.remove(&key);
            self.catalogs.insert(key, catalog);
            updated.push(key);
        }
        updated
    }

    #[cfg(test)]
    pub fn insert_for_test(&mut self, catalog: ModelCatalog) {
        let key = normalize_backend(catalog.backend);
        self.loading.remove(&key);
        self.catalogs.insert(key, catalog);
    }
}

fn normalize_backend(backend: AgentBackend) -> AgentBackend {
    match backend {
        AgentBackend::Simulated => AgentBackend::ClaudeCode,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kura_core::ModelCatalogSource;

    fn sample_catalog() -> ModelCatalog {
        ModelCatalog {
            backend: AgentBackend::ClaudeCode,
            source: ModelCatalogSource::LocalCache,
            models: vec![
                ModelOption {
                    id: "claude-opus-5-5".into(),
                    display_name: Some("Opus 5.5".into()),
                    description: Some("Complex work".into()),
                    is_default: false,
                },
                ModelOption {
                    id: "claude-sonnet-5-5".into(),
                    display_name: Some("Sonnet 5.5".into()),
                    description: Some("Fast coding".into()),
                    is_default: false,
                },
            ],
        }
    }

    #[test]
    fn initial_state_shows_all_models_and_preselects_current_value() {
        let cat = sample_catalog();
        let picker =
            ModelPickerState::new(AgentBackend::ClaudeCode, "claude-sonnet-5-5", Some(&cat));
        let items = picker.items("claude-sonnet-5-5", Some(&cat));
        assert_eq!(items.len(), 3); // Default + 2 catalog models
        assert_eq!(picker.selected_idx, 2);
        assert_eq!(
            picker
                .selected_item("claude-sonnet-5-5", Some(&cat))
                .unwrap()
                .value(),
            "claude-sonnet-5-5"
        );
    }

    #[test]
    fn typing_filters_catalog_and_offers_custom_entry_for_unknown_model() {
        let cat = sample_catalog();
        let mut picker = ModelPickerState::new(AgentBackend::ClaudeCode, "", Some(&cat));
        picker.filter_dirty = true;

        let filtered = picker.items("opus", Some(&cat));
        assert_eq!(filtered.len(), 2); // claude-opus-5-5 + Custom("opus")
        assert_eq!(filtered[0].value(), "claude-opus-5-5");
        assert_eq!(filtered[1], ModelPickerItem::Custom("opus".into()));

        let custom_only = picker.items("my-custom-model", Some(&cat));
        assert_eq!(
            custom_only,
            vec![ModelPickerItem::Custom("my-custom-model".into())]
        );
    }
}
