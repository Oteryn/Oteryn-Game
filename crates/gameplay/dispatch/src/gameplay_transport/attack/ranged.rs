//! RANGED-ATTACK-1: ranged facts and costs of the existing auto-attack owner.
use super::drain::SelectedSwing;
use super::*;
use crate::content::ProjectV2RangedElement as Element;
use crate::durability::character_equipment::EquipmentSnapshot;
#[cfg(test)]
#[allow(unused_imports)]
use crate::spell::formula::FormulaInputs;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;

mod from_memory;
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{PendingShot};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{ShotImpact};

use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction as items;
use crate::durability::spell_items_abi::SpellItemOperation;
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use crate::gameplay_transport::actor_spell::native_combat_cast;

#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::shot_gate;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::RangedDamage;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::{
    RangedLoadout, ScriptedArrow,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::ShotRefusal;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::analyser_element;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    MISS_OFFSETS, missile_can_land,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{lose_shot_ack_for, pause_shot_payment_for, pause_shot_read_for};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::StagedShot;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::loadout;
use crate::durability::spell_items_abi::{
    SourceCasterOrigin, SpellFieldOrigin, SpellItemTransactionRequest,
};
use crate::durability::spell_owner_commit::{SpellCommitWindow, SpellLanePermit};
use oteryn_gameplay_combat_rules::attack::target::{MELEE_RANGE, TargetValidity};
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::from_memory::{
    DecidedShot, ShotReads,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::Consumption;
use oteryn_gameplay_durability::durability::native_world_read::PreparedProjectileMap;
use oteryn_gameplay_progression::hit_training::HitBlock;
pub(super) use from_memory::install_queued_shot;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    ShotPayment, ShotPlayers, apply_creature_poison, poison_definition,
};
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    area_candidates, cost_binding, park, shooter_holds,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    LOSE_SHOT_ACK, PAUSE_SHOT_PAYMENT, PAUSE_SHOT_READ, ShotReadPause,
};

include!("ranged/commit.rs");
include!("ranged/damage.rs");

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
