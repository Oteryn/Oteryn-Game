//! A shot without a holder pass (channel memory save design 8.3).
//!
//! The arrow or bolt is a unit of the quiver copy that the weapon was read from, and the Ground
//! under the shot is the copy that monster turns decide from. The shot hits in the turn that
//! rechecked it; its unit is one entry of the list of the Channel, recorded in that same turn.
//!
//! What memory does not hold is read as before, and a unit that the list does not take is paid by
//! its transaction before the shot hits: a throwing weapon, ammunition in the ammunition slot, a
//! shot during a stored command of the shooter, and every shot while the list is off.
use super::*;
use crate::durability::spell_items_abi::DurableInventoryConsumption;
pub(super) use oteryn_gameplay_dispatch_combat::gameplay_transport::attack::ranged::from_memory::{
    DecidedShot, ShotReads,
};

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Decides a shot without a pass. `None` when the stored rows decide, `Some(None)` when the
    /// shooter does not see its target.
    pub(super) async fn decide_shot_from_memory(
        &self,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        (actor, selected): (ExactActorRef, &SelectedSwing),
        staged: &StagedShot,
        fence: &CurrentCharacterItemFence,
        unit: Option<&DurableInventoryConsumption>,
    ) -> Option<Option<DecidedShot>> {
        self.journal_of(fence)?;
        if staged.projectile.is_some() && unit.is_none() {
            return None;
        }
        let operations = unit
            .cloned()
            .map(SpellItemOperation::ConsumeInventory)
            .into_iter()
            .collect();
        if staged.area.is_none() && sight_is_free(staged.from.position(), staged.to.position()) {
            return Some(Some((operations, ShotImpact::Ordinary)));
        }
        let mut reads = ShotReads::Kept(staged.facts.as_deref()?);
        if !staged.reaches(&mut reads, room).await.ok()? {
            return Some(None);
        }
        // A black skull refuses this arrow, and only a stored cast tells that there is none.
        if matches!(staged.area, Some((ScriptedArrow::Burst, _)))
            && !self
                .states
                .owner_copies
                .caster(fence.game_session_id)
                .is_some_and(|caster| caster.unskulled)
        {
            return None;
        }
        let impact = staged
            .strikes(&mut reads, room, content, actor, selected)
            .await
            .ok()?;
        Some(Some((operations, impact)))
    }

    /// Puts the unit of a rechecked shot into the list and takes it out of the quiver copy.
    /// `false` changes nothing: the shot is paid by its transaction.
    pub(in crate::gameplay_transport::attack) fn queue_ranged_shot(
        &self,
        attempt: &PendingShot,
    ) -> bool {
        let Some((journal, _)) = self.journal_of(&attempt.fence) else {
            return false;
        };
        let Some(spent) = spent_ammunition(&attempt.request) else {
            return false;
        };
        let Some(shot) =
            items::QueuedShot::entry(self.root, &attempt.fence, attempt.request.clone())
        else {
            return false;
        };
        let queued = self.states.owner_copies.shoot(attempt.session, &spent, || {
            journal.record_beside(shot).is_ok()
        });
        if queued {
            // The client's arrow count follows with the live inventory projection.
            self.states
                .tutorial_sessions
                .inventory_changed(attempt.session);
        }
        queued
    }
}

/// Installs a shot whose unit is in the list, in the owner turn that rechecked it.
pub(in crate::gameplay_transport::attack) fn install_queued_shot(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    attempt: PendingShot,
) -> Option<ShotImpact> {
    let (actor, session) = (attempt.actor, attempt.session);
    states
        .analyser
        .supplies(actor, session, &attempt.request.operations);
    attack.forget_weapon(actor, session);
    install_free_shot(runtime, states, attempt)
}
