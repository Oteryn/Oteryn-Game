//! The teleport cycle of a named boss plans the callbacks of its portals.
use super::*;
use crate::gameplay_transport::host::rotten_blood_callbacks::advanced::portals::Pending;

pub(super) fn plan(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    now: u64,
) -> Result<(), ()> {
    plan_through(runtime, states, room, native, now, now, false)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn plan_through(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    native: &NativeGameplayState,
    through: u64,
    now: u64,
    one: bool,
) -> Result<(), ()> {
    let census = runtime
        .source_registered_creature_census()
        .map_err(|_| ())?;
    let advanced = &mut states.rotten_blood_callbacks.advanced;
    let selected = one
        .then(|| {
            advanced
                .bosses
                .iter()
                .filter_map(|boss| {
                    boss.teleport
                        .next_at_ms()
                        .and_then(|due| due.checked_mul(1000))
                        .filter(|due| *due <= through && *due <= now)
                        .map(|due| (due, boss.actor))
                })
                .min_by_key(|(due, _)| *due)
                .map(|(_, actor)| actor)
        })
        .flatten();
    for boss in &mut advanced.bosses {
        let Some(original_due) = boss
            .teleport
            .next_at_ms()
            .and_then(|due| due.checked_mul(1000))
        else {
            continue;
        };
        if original_due > now || original_due > through || (one && selected != Some(boss.actor)) {
            continue;
        }
        let centre = center(&boss.key);
        let current = census.iter().find_map(|(actor, at)| {
            let at = at.position();
            if at.floor != centre.floor
                || at.x.abs_diff(centre.x) > ROTTEN_ROOMS.radius
                || at.y.abs_diff(centre.y) > ROTTEN_ROOMS.radius
            {
                return None;
            }
            let snapshot = runtime.companion_snapshot_including_dead(*actor).ok()?;
            (snapshot.state.policy.definition_key == boss.key).then_some(*actor)
        });
        let jaw = census.iter().any(|(actor, at)| {
            let at = at.position();
            at.floor == centre.floor
                && at.x.abs_diff(centre.x) <= ROTTEN_ROOMS.radius
                && at.y.abs_diff(centre.y) <= ROTTEN_ROOMS.radius
                && runtime
                    .companion_snapshot_including_dead(*actor)
                    .is_ok_and(|s| s.state.policy.definition_key == ROTTEN_ROOMS.elder_bloodjaw)
        });
        let mut preview = boss.teleport;
        if preview
            .due(now / 1000, current.is_some(), boss.paused, jaw)
            .is_some()
        {
            if advanced.portals.len() >= 32 {
                return Err(());
            }
            let ordinal = boss.portal_ordinal.checked_add(1).ok_or(())?;
            let callback = boss
                .portal_source
                .from_current_named_boss(runtime, room, native, current.ok_or(())?, ordinal, now)
                .map_err(|_| ())?;
            advanced.portals.push(Pending {
                original_due,
                callback: Arc::new(callback),
            });
            boss.portal_ordinal = ordinal;
        }
        boss.teleport = preview;
    }
    Ok(())
}
