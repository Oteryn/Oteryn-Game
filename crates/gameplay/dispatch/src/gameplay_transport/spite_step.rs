//! Crystal soul_war_mechanics.lua:434-480: the original committed Player STEP
//! selects one current searing fire or the original33792 Item-id callbacks.
//! These use the existing atomic Quest/Ground owner. Weeping's Item-only
//! callback uses the physical Item ledger and the same movement reservation.
//! SQL uncertainty retains that original translation and its exact Items.
mod creature;
use super::{ComposedFreshAdmission, actor_spell::ChannelSpellStates};
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::character_progression::CurrentCharacterGameplayFence;
#[cfg(test)]
#[allow(unused_imports)]
use crate::durability::quest_state::soul_war_source::step::SoulWarSourceStep;
use crate::durability::spell_owner_commit::SpellLanePermit;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use std::sync::Arc;

#[cfg(test)]
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::spite_step::{
    SPITE_STEP_CAPTURED_TEST_BARRIER, pause_captured_step_for_test,
};

pub(super) fn stage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    movement: MovementPositionSnapshot,
) -> Result<(), ()> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::spite_step::stage(
        &owner.quests(),
        runtime,
        states,
        actor,
        session,
        movement,
    )
}

pub(super) fn stage_from_current_read(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    movement: MovementPositionSnapshot,
    read: &crate::durability::spell_item_transaction::StandingTileRead,
) -> Result<(), ()> {
    oteryn_gameplay_dispatch_quests::gameplay_transport::spite_step::stage_from_current_read(
        &owner.quests(),
        runtime,
        states,
        actor,
        session,
        movement,
        read,
    )
}

impl ComposedFreshAdmission<'_, '_, '_> {
    #[cfg(test)]
    pub(super) async fn retained_spite_movement_for_test(
        &self,
    ) -> Option<MovementPositionSnapshot> {
        self.quests().retained_spite_movement_for_test().await
    }

    #[cfg(test)]
    pub(super) async fn retained_spite_step_for_test(
        &self,
    ) -> Option<(SoulWarSourceStep, CurrentCharacterGameplayFence)> {
        self.quests().retained_spite_step_for_test().await
    }

    pub(super) async fn resolve_spite_steps(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<bool, super::LaneStepError> {
        #[cfg(test)]
        if super::paced_movement::STEP_SPITE_RESOLUTION_FAULT.try_with(|(actor, session, fired)| {
            if !fired.get() && self.states.step_publications.contains(*actor, *session) {
                fired.set(true);
                true
            } else {
                false
            }
        }) == Ok(true)
        {
            return Ok(false);
        }
        // A preceding field COMMIT must install or prove rollback first. The
        // retained source reservation already protects this exact translation.
        if permit.has_unresolved() {
            return Ok(false);
        }
        // Every entry is one actual admitted actor's already committed movement;
        // a pass snapshots that finite queue, without a new retry budget.
        let count = self
            .states
            .spell_states
            .lock()
            .await
            .spite_steps
            .pending
            .iter()
            .map(|pending| pending.movement.callback_count().saturating_add(1))
            .sum::<usize>();
        for _ in 0..count {
            self.resolve_one_spite_step(permit).await?;
        }
        Ok(self
            .states
            .spell_states
            .lock()
            .await
            .spite_steps
            .pending
            .is_empty())
    }
}
