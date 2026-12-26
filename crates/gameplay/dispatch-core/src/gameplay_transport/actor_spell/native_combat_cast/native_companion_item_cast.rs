//! Core part of `gameplay_transport::actor_spell::native_combat_cast::native_companion_item_cast`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::durability::spell_familiar_group::FamiliarGroupSnapshot;
use crate::spell::companion_lifecycle::AcquisitionOwnerFacts;
use crate::spell::companion_lifecycle::CompanionSpawnReservation;

#[derive(Debug)]
pub struct PreparedDirectCompanionState {
    pub reservation: crate::spell::companion_lifecycle::DirectCompanionReservation,
    pub restrictions: AcquisitionOwnerFacts,
}

#[derive(Debug)]
pub struct PreparedCorpseCompanionState {
    pub target: TilePosition,
    pub spawn: CompanionSpawnReservation,
    pub restrictions: AcquisitionOwnerFacts,
    pub group: FamiliarGroupSnapshot,
}
