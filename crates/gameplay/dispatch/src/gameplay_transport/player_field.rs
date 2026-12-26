//! Player field HP/condition successors join the existing PvP receipt and death
//! owners. Every tick resolves the current source; lineage is evidence only.
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::durability::DurabilityError;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::player_field::{PendingPlayerField};

#[path = "player_field/entry.rs"]
mod entry;
pub(super) use entry::PreparedPlayerFieldEntry;

pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::player_field::park;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::player_field::FIELD_RESTAGE_BUSY_LANE;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::actor_spell::player_field::{PlayerFieldContact};

impl crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn resolve_player_field(
        &self,
        permit: SpellLanePermit,
        pending: PendingPlayerField,
    ) -> Result<SpellLanePermit, DurabilityError> {
        self.combat().resolve_player_field(permit, pending).await
    }
}
