//! Mirror of `gameplay_transport::actor_spell` in `oteryn-gameplay-dispatch`.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use crate::spell::cast::PlayerSpellState;
use oteryn_simulation_determinism::SemanticTimeMicros;
pub mod native_combat_cast;
pub mod player_field;
pub mod world_item_cast;

pub fn cast_condition_gate(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    game_session_id: GameSessionId,
    state: &PlayerSpellState,
    spell: &crate::spell::SpellDefinition,
    now: SemanticTimeMicros,
) -> Option<oteryn_gameplay_domain::domain::condition::ConditionGate> {
    let slot = runtime
        .actor_conditions(actor, Some(game_session_id))
        .ok()
        .and_then(|store| crate::spell::cast::store_condition_gate(store, spell, now).err());
    let own = crate::spell::cast::condition_gate(state, spell, now).err();
    let cargo_crate = cargo_disguise_cast_gate(state, now);
    own.into_iter().chain(slot).chain(cargo_crate).min()
}

pub fn cargo_disguise_cast_gate(
    state: &PlayerSpellState,
    now: SemanticTimeMicros,
) -> Option<oteryn_gameplay_domain::domain::condition::ConditionGate> {
    use oteryn_gameplay_domain::domain::condition::ConditionGate;
    use oteryn_gameplay_domain::domain::condition::ConflictKey;

    let gate = ConditionGate::Powerless;
    state
        .owned_conditions()
        .active_at(ConflictKey::Gate(gate), now.get())
        .filter(|effect| effect.definition().key() == oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::make_believe::CARGO_CRATE_DISGUISE)
        .map(|_| gate)
}
