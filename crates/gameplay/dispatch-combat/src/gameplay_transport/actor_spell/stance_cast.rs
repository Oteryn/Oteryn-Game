//! Durable stance casting joins the existing Character writer to the actual
//! Channel-owned player state. One retained occurrence survives unknown outcomes.

use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::spell::stance_execution::PreparedStance;
use crate::spell::{Execution, SpellDefinition};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static STANCE_READBACK_PAUSE: std::sync::Arc<(tokio::sync::Notify, tokio::sync::Notify)>;
}

pub fn stance_spell(spell: &SpellDefinition) -> bool {
    matches!(&spell.execution, Execution::NativeProfile(profile)
        if profile.spell()["execution"]["native_behavior"]["key"] == "stance_toggle")
}

pub fn current_owner(
    runtime: &ChannelRuntimeV1,
    fence: &CurrentCharacterGameplayFence,
    actor: ExactActorRef,
    session: GameSessionId,
) -> bool {
    let binding = runtime.binding();
    fence.game_session_id == session
        && fence.runtime_scope == binding.runtime_scope()
        && fence.scope_ownership_generation == binding.scope_generation()
        && runtime
            .player_control_facts(actor, session)
            .is_ok_and(|facts| facts.control_loss.is_none())
}

pub fn pending(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> Option<PreparedStance> {
    states
        .get(runtime, actor, session)?
        .pending_stance()
        .cloned()
}
