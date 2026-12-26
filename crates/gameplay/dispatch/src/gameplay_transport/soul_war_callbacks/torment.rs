//! Crystal soul_war.lua1398–1452: one shared wall-second gate and a captured
//! Player-only cohort. Retrying an owner turn never repeats completed recipients.
use super::*;
use crate::gameplay_transport::raid_notices::ServerMessageHub;

use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::torment::{PendingPulse, binding, source_parameters};
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_core::gameplay_transport::soul_war_callbacks::torment::PreparedPulse;

#[allow(clippy::too_many_arguments)]
pub(super) async fn drive(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    map: &mut CurrentMonsterMap<'_, '_>,
    occurrences: &[ThinkOccurrence],
    messages: &ServerMessageHub,
    now: u64,
    execution_now: u64,
) -> Result<(), ()> {
    use crate::content::bosses::activity_template::PinnedActivitySourceRoom as Role;
    if !matches!(
        room.pinned_activity_source_room(),
        Some(Role::GoshnarsHatred | Role::GoshnarsMegalomania)
    ) {
        return Ok(());
    }
    if !qualifies_source(runtime, native)
        || runtime.content_pin().frame_binding_digest() != room.frame_binding().digest()
        || runtime.map_revision_digest() != room.map_revision_digest()
        || !map.validate_transaction(runtime).await
    {
        return Err(());
    }
    if states
        .soul_war_callbacks
        .torment
        .binding
        .is_some_and(|old| old != binding(runtime))
    {
        return Err(());
    }
    states.soul_war_callbacks.torment.binding = Some(binding(runtime));
    finish_pending(runtime, states, room, native, messages, execution_now)?;
    for &occurrence in occurrences {
        if states
            .soul_war_callbacks
            .torment
            .last
            .iter()
            .any(|(actor, sequence)| *actor == occurrence.actor && *sequence >= occurrence.sequence)
        {
            continue;
        }
        let Some(key) = source_actor(runtime, native, occurrence.actor) else {
            continue;
        };
        let Some((_, _, interval)) = source_parameters(&key) else {
            continue;
        };
        if !runtime
            .companion_snapshot(occurrence.actor)
            .is_ok_and(|s| s.health > 0)
        {
            continue;
        }
        states
            .soul_war_callbacks
            .torment
            .reserve_source(runtime, occurrence.actor)?;
        // State is retained in ChannelSpellStates across the awaited current
        // clock read. Cancellation cannot discard the prior cohort/cadence.
        let wall_ms = map
            .source_observed_seconds(runtime)
            .await
            .ok_or(())?
            .checked_mul(1000)
            .ok_or(())?;
        let mut clock = states.soul_war_callbacks.torment.clock;
        if !clock.claim(wall_ms, interval) {
            states.soul_war_callbacks.torment.complete(occurrence)?;
            continue;
        }
        let pulse = PreparedPulse::capture(runtime, native, occurrence.actor, now).ok_or(())?;
        states.soul_war_callbacks.torment.pending = Some(PendingPulse {
            occurrence,
            pulse,
            cursor: 0,
        });
        states.soul_war_callbacks.torment.clock = clock;
        finish_pending(runtime, states, room, native, messages, execution_now)?;
    }
    Ok(())
}

fn finish_pending(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    messages: &ServerMessageHub,
    execution_now: u64,
) -> Result<(), ()> {
    // This temporary extraction contains no await or early return before restore.
    let mut owner = std::mem::take(&mut states.soul_war_callbacks.torment);
    let result = owner.finish(runtime, states, room, native, messages, execution_now);
    states.soul_war_callbacks.torment = owner;
    result
}
