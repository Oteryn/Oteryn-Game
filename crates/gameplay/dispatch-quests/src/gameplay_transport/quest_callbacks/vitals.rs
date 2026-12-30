//! Life and mana effects of quest objects, through the existing player health owner.

use crate::foundation::{ChannelRuntimeV1, CommandId, ExactActorRef, GameSessionId};
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::vitals::{
    draw, hurt, take_life,
};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, PlayerVitals};

/// Publishes the life and mana effect of one fresh commit.
pub fn publish(
    map: &BundleMap,
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    (actor, session): (ExactActorRef, GameSessionId),
    callback: &Callback,
    (command, now_us): (CommandId, u64),
) {
    let at = runtime.read_actor_position(actor).ok();
    let (struck, effect) = match callback.effects.vitals {
        None => return,
        Some(PlayerVitals::Refill(_)) => {
            let _ = states.apply_health_gain(runtime, actor, session, u64::MAX);
            let _ = states.apply_mana_gain(runtime, actor, session, u64::MAX);
            return;
        }
        Some(PlayerVitals::Harm(harm)) => {
            let struck = hurt(
                states,
                runtime,
                (actor, session),
                &harm,
                &command.get().to_be_bytes(),
                now_us,
            );
            (struck, harm.effect)
        }
        Some(PlayerVitals::HarmCurrent(share)) => {
            let damage = states
                .get(runtime, actor, session)
                .map_or(0, |state| share.of(state.health));
            let struck = damage > 0
                && take_life(
                    states,
                    runtime,
                    (actor, session),
                    share.element,
                    damage,
                    now_us,
                );
            (struck, share.effect)
        }
    };
    if struck
        && let Some(effect) = effect
        && let Some(at) = at.and_then(|at| native(at.position()))
    {
        map.facts.emit_movement_effect(at, effect);
    }
}

/// Keeps the drawn outcome when the rows of one source are bands of one draw. A repeated
/// command draws the same band. A draw outside every band leaves no row.
pub fn choose_band(
    runtime: &ChannelRuntimeV1,
    selected: &mut Vec<&Callback>,
    (session, command): (GameSessionId, u64),
    source: u64,
    #[cfg(any(test, feature = "test-support"))] fixture: u8,
) {
    let Some(of) = selected
        .iter()
        .find_map(|row| row.effects.chance_band.map(|band| band.of))
    else {
        return;
    };
    let sample = draw(
        runtime,
        session,
        &[&command.to_be_bytes(), &source.to_be_bytes(), b"band"],
        (1, i64::from(of)),
    )
    .and_then(|sample| u8::try_from(sample).ok());
    #[cfg(any(test, feature = "test-support"))]
    let sample = if fixture == 0 { sample } else { Some(fixture) };
    selected.retain(|row| {
        row.effects
            .chance_band
            .is_none_or(|band| sample.is_some_and(|sample| band.of == of && band.contains(sample)))
    });
}
