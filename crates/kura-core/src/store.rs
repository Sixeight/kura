use crate::model::StateSnapshot;
use anyhow::Result;

/// 状態永続化層の抽象。
/// UX 検証フェーズは InMemoryStore、実運用フェーズでは SqliteStore (WAL) に差し替える。
pub trait StateStore: Send + Sync {
    fn load(&self) -> Result<StateSnapshot>;
    fn save(&mut self, state: &StateSnapshot) -> Result<()>;
}

#[derive(Debug, Default)]
pub struct InMemoryStore {
    snapshot: StateSnapshot,
}

impl InMemoryStore {
    pub fn new(initial: StateSnapshot) -> Self {
        Self { snapshot: initial }
    }
}

impl StateStore for InMemoryStore {
    fn load(&self) -> Result<StateSnapshot> {
        Ok(self.snapshot.clone())
    }

    fn save(&mut self, state: &StateSnapshot) -> Result<()> {
        self.snapshot = state.clone();
        Ok(())
    }
}
