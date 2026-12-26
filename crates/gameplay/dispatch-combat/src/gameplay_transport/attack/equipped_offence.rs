//! PARITY-EQUIP-MODIFIERS-1: the worn equipment's critical hit on a drawn swing and its life and
//! mana leech on a committed creature hit.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;

/// The attacker's installed offence and the current swing's event bonus.
pub fn attacker_offence(
    states: &ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    session: GameSessionId,
) -> EquippedOffence {
    use oteryn_gameplay_foundation::scheduled_events;

    let Some(state) = states.get(runtime, actor, session) else {
        return EquippedOffence::default();
    };
    let mut offence = state.equipped_offence();
    let rates = scheduled_events::current_rates();
    offence.onslaught_bonus = rates
        .overload_profile
        .map_or(0, |event| event.onslaught_permyriad());
    offence.exaltation_overload = rates.overload_profile.is_none()
        && rates.exaltation_overload
        && runtime.read_actor_position(actor).is_ok_and(|snapshot| {
            let position = snapshot.position();
            scheduled_events::exaltation_overload_allowed_at(position.x, position.y)
        });
    let (life, mana) = crate::gameplay_transport::item_spell_augments::world_event_leech(runtime);
    offence.life_leech = offence.life_leech.saturating_add(life);
    offence.mana_leech = offence.mana_leech.saturating_add(mana);
    offence
}
