//! Crystal soul_war_mechanics.lua:434-480: the original committed Player STEP
//! selects one current searing fire or the original33792 Item-id callbacks.
//! These use the existing atomic Quest/Ground owner. Weeping's Item-only
//! callback uses the physical Item ledger and the same movement reservation.
//! SQL uncertainty retains that original translation and its exact Items.

use crate::durability::spell_owner_commit::SpellLanePermit;
pub mod creature;

#[cfg(any(test, feature = "test-support"))]
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::soul_war_source::step::PreparedSpiteStep;
#[cfg(any(test, feature = "test-support"))]
use crate::durability::quest_state::soul_war_source::step::SoulWarSourceStep;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::spite_step::PendingStep;
#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STEP_SPITE_RESOLUTION_FAULT:
        (crate::foundation::ExactActorRef, crate::foundation::GameSessionId, std::cell::Cell<bool>);
}

/// Called synchronously at the physical movement commit, before field cleanup
/// awaits. The paced caller also covers the synchronous entry-room fallback;
/// an already retained translation is never replaced by that second call.
#[allow(clippy::result_unit_err)]
pub fn stage(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    movement: MovementPositionSnapshot,
) -> Result<(), ()> {
    stage_with_items(owner, runtime, states, actor, session, movement, None)
}

#[allow(clippy::result_unit_err)]
pub fn stage_from_current_read(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    movement: MovementPositionSnapshot,
    read: &crate::durability::spell_item_transaction::StandingTileRead,
) -> Result<(), ()> {
    stage_with_items(owner, runtime, states, actor, session, movement, Some(read))
}

#[allow(clippy::result_unit_err)]
pub fn stage_with_items(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    runtime: &mut ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    movement: MovementPositionSnapshot,
    read: Option<&crate::durability::spell_item_transaction::StandingTileRead>,
) -> Result<(), ()> {
    let Some(native) = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
    else {
        return Ok(());
    };
    let Some(room) = owner.effective_rooms().gate_field_step_ingress() else {
        return Ok(());
    };
    let proof = if let Some(read) = read {
        PreparedSpiteStep::from_committed_movement_with_items(
            runtime,
            native,
            room,
            actor,
            session,
            movement,
            owner.reset_epoch,
            read,
        )
    } else {
        PreparedSpiteStep::from_committed_movement(
            runtime,
            native,
            room,
            actor,
            session,
            movement,
            owner.reset_epoch,
        )
    };
    let Some(proof) = proof else {
        return Ok(());
    };
    let state = &mut states.spite_steps;
    state
        .completed
        .retain(|(actor, session, _)| runtime.player_control_facts(*actor, *session).is_ok());
    if state
        .completed
        .iter()
        .any(|(old_actor, old_session, revision)| {
            *old_actor == actor && *old_session == session && *revision >= movement.revision()
        })
        || state.pending.iter().any(|entry| {
            entry.movement.actor() == actor
                && entry.movement.session() == session
                && entry.movement.movement() == movement
        })
    {
        return Ok(());
    }
    let mut reservation = runtime
        .prepare_source_actor_reservation(&proof)
        .map_err(|_| ())?;
    runtime
        .reserve_source_actors(&mut reservation, &proof)
        .map_err(|_| ())?;
    // No await separates the physical reservation from its retained source.
    state.pending.push(PendingStep {
        movement: proof,
        reservation,
        selected: None,
        completed_items: Vec::new(),
        fire_finished: false,
        quest_finished: false,
        weeping: None,
        megalomania: None,
    });
    states.owner_wake.notify_one();
    Ok(())
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    #[cfg(any(test, feature = "test-support"))]
    pub async fn retained_spite_movement_for_test(&self) -> Option<MovementPositionSnapshot> {
        self.states
            .spell_states
            .lock()
            .await
            .spite_steps
            .pending
            .first()
            .map(|pending| pending.movement.movement())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn retained_spite_step_for_test(
        &self,
    ) -> Option<(SoulWarSourceStep, CurrentCharacterGameplayFence)> {
        self.states
            .spell_states
            .lock()
            .await
            .spite_steps
            .pending
            .first()?
            .selected
            .clone()
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static SPITE_STEP_CAPTURED_TEST_BARRIER: Arc<tokio::sync::Notify>;
}

#[cfg(any(test, feature = "test-support"))]
pub async fn pause_captured_step_for_test() {
    if let Ok(entered) = SPITE_STEP_CAPTURED_TEST_BARRIER.try_with(Arc::clone) {
        entered.notify_one();
        std::future::pending::<()>().await;
    }
}

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub async fn resolve_spite_steps(
        &self,
        permit: &SpellLanePermit,
    ) -> Result<bool, oteryn_gameplay_dispatch_core::gameplay_transport::LaneStepError> {
        #[cfg(any(test, feature = "test-support"))]
        if STEP_SPITE_RESOLUTION_FAULT.try_with(|(actor, session, fired)| {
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
