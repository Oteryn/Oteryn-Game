//! RANGED-ATTACK-1: ranged facts and costs of the existing auto-attack owner.
use super::drain::SelectedSwing;
use super::*;
#[cfg(test)]
use crate::content::ProjectV2RangedElement as Element;
#[cfg(test)]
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
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::RangedDamage;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::RangedLoadout;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::ScriptedArrow;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::ShotRefusal;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::analyser_element;
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    MISS_OFFSETS, missile_can_land,
};
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{lose_shot_ack_for, pause_shot_payment_for, pause_shot_read_for};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::StagedShot;
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::loadout;
use crate::durability::spell_items_abi::SpellFieldOrigin;
use crate::durability::spell_owner_commit::{SpellCommitWindow, SpellLanePermit};
use oteryn_gameplay_combat_rules::attack::target::{MELEE_RANGE, TargetValidity};
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::from_memory::ShotReads;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::Consumption;
use oteryn_gameplay_durability::durability::native_world_read::PreparedProjectileMap;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    ShotPayment, ShotPlayers,
};
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    area_candidates, park, shooter_holds,
};
#[cfg(test)]
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    LOSE_SHOT_ACK, PAUSE_SHOT_PAYMENT, PAUSE_SHOT_READ, ShotReadPause,
};
#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    creature_damage, immune, native_health_primary_components,
};
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::settle_shot_cost;
use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::{
    pending_shot, same_equipment, sight_is_free, spent_ammunition,
};

include!("ranged/commit.rs");

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn park_committed_ranged_shot_for_test(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
    ) -> Result<(), &'static str> {
        let mut permit = self.optional_spell_lane_permit().await.ok_or("lane")?;
        let runtime = self.runtime.lock().await;
        let states = self.states.spell_states.lock().await;
        let objects = self.door.lock().await;
        let mut attack = self.states.attack.lock().await;
        let index = attack.index(actor, session).ok_or("attack entry")?;
        let entry = &mut attack.entries[index];
        let content = self
            .active_generation
            .and_then(|a| a.native_gameplay())
            .ok_or("content")?;
        let room = self.rooms().gate_auto_attack().ok_or("room")?;
        let constants = AttackConstants::checked_in().ok_or("constants")?;
        let selected = super::drain::select_swing(
            entry,
            &runtime,
            &states,
            room,
            content.source_digest(),
            self.owner_now(),
            constants,
        )
        .ok_or("selected")?;
        let staged =
            Self::stage_ranged_shot(&runtime, &states, &objects, room, content, entry, &selected)
                .ok_or("stage")?;
        drop(attack);
        drop(objects);
        drop(states);
        drop(runtime);
        let attempt = self
            .prepare_ranged_shot(&permit, room, content, actor, session, &selected, &staged)
            .await
            .ok_or("prepared")?;
        let mut window = permit.open_commit_window(attempt, park);
        let a = window.attempt().clone();
        self.root
            .commit_world_item_spell(
                &mut window,
                self.character,
                self.holder,
                a.fence,
                a.request.clone(),
                None,
                SpellFieldOrigin::System,
            )
            .await
            .map_err(|_| "commit")?;
        let attempt = window.install();
        // Lose the acknowledgement before installing runtime state. The ordinary next pass
        // must reconcile the exact receipt, without another unit, hit or training credit.
        permit.open_commit_window(attempt, park).park();
        Ok(())
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests;
