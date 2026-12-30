//! Transfer identities and spent controls have the same lifetime as the scene.
use super::{Arc, BundleFacts, EntryFacts, TilePos};

impl BundleFacts {
    pub fn scene_deliveries(&self, position: TilePos) -> Option<Vec<[u8; 16]>> {
        let states = self.callbacks.lock().ok()?;
        Some(
            states
                .deliveries
                .get(&position)
                .into_iter()
                .flatten()
                .copied()
                .collect(),
        )
    }

    pub fn conversion_spent(&self, key: u64) -> bool {
        self.callbacks
            .lock()
            .map_or(true, |states| states.spent_conversions.contains(&key))
    }

    /// Bind the retry requirement and lever turn to the same map revision.
    pub fn turn_scene_control(
        &self,
        key: u64,
        revision: u64,
        after: EntryFacts,
        spent: bool,
    ) -> bool {
        let Ok(mut states) = self.callbacks.lock() else {
            return false;
        };
        if !Self::project_quest_callback(&mut states, key, revision, after, &[], &[], false, None) {
            return false;
        }
        if spent {
            Arc::make_mut(&mut states).spent_conversions.insert(key);
        }
        true
    }
}
