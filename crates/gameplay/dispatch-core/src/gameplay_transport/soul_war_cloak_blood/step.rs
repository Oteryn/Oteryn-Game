//! Core part of `gameplay_transport::soul_war_cloak_blood::step`, moved unchanged from `oteryn-gameplay-dispatch`.

use crate::durability::creature_source_items::{CloakBloodPlayerStep, cloak_blood_percentage};
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementPositionSnapshot};
use crate::gameplay_transport::actor_spell::ChannelSpellStates;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;

#[derive(Debug)]
pub struct PendingBloodStep {
    pub source: CloakBloodPlayerStep,
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub maximum_health: u32,
    pub cell: (i32, i32, i16),
    pub applied: AtomicUsize,
}

#[cfg(any(test, feature = "test-support"))]
impl PendingBloodStep {
    pub fn source_for_test(&self) -> &CloakBloodPlayerStep {
        &self.source
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the actual movement owner supplies its sealed destination read and committed position"
)]
pub fn stage(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &crate::content::QualifiedNativeEntryRoom,
    native: &crate::content::native_gameplay::NativeGameplayState,
    read: &crate::durability::spell_item_transaction::StandingTileRead,
    actor: ExactActorRef,
    session: GameSessionId,
    committed: MovementPositionSnapshot,
    now: u64,
) -> Result<(), crate::durability::DurabilityError> {
    if !read
        .items()
        .iter()
        .any(|item| cloak_blood_percentage(&item.definition.production_key).is_some())
    {
        return Ok(());
    }
    let source = CloakBloodPlayerStep::from_current_player_step(
        runtime, room, native, actor, session, committed, now, read,
    )
    .map_err(|_| crate::durability::DurabilityError::Unavailable)?;
    let maximum_health = states
        .get(runtime, actor, session)
        .ok_or(crate::durability::DurabilityError::Unavailable)?
        .vitals()
        .max_health;
    states.cloak_blood_steps.push(Arc::new(PendingBloodStep {
        source,
        actor,
        session,
        maximum_health,
        cell: (
            committed.position().x,
            committed.position().y,
            committed.position().floor,
        ),
        applied: AtomicUsize::new(0),
    }));
    states.owner_wake.notify_one();
    Ok(())
}
