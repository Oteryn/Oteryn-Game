//! Core part of `gameplay_transport::monk_save`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::AdmissionOwners;
use crate::domain::CharacterId;

impl AdmissionOwners<'_, '_, '_> {
    /// The durable monk values a new runtime actor of `character_id` loads (§8.2). `None` when
    /// they cannot be read or are corrupt: the actor then fails closed.
    pub async fn load_monk_state(&self, character_id: CharacterId) -> Option<(u8, u64)> {
        let state = self
            .root
            .read_character_monk_state(self.character, character_id)
            .await
            .ok()?;
        Some((state.harmony(), state.serene_forced_remaining_micros()))
    }
}
