//! The light vessels use the same World light visible to the native client.
use super::{Callback, ComposedFreshAdmission, Position};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::world_clock::{
    DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, NIGHT_LIGHT_LEVEL, WorldClockSource, light_level,
};

const LIGHT_PREFIX: &str = "oteryn:quest-callback/authored-threatened-dreams/light-";
const QUEST: &str = "oteryn:quest.threatened_dreams_quest";

fn needs_night(callback: &Callback) -> Option<bool> {
    if callback.quest != QUEST || !callback.requires_world_admission {
        return None;
    }
    let kind = callback.key.strip_prefix(LIGHT_PREFIX)?.split_once('-')?.0;
    match (kind, callback.item_on_target.as_ref()?.item.as_str()) {
        ("moon", "oteryn:item.tibia.i25729" | "oteryn:item.tibia.i25730")
        | ("star", "oteryn:item.tibia.i25731" | "oteryn:item.tibia.i25732") => Some(true),
        ("sun", "oteryn:item.tibia.i25733" | "oteryn:item.tibia.i25734") => Some(false),
        _ => None,
    }
}

pub(in crate::gameplay_transport) fn is_light_use(callback: &Callback) -> bool {
    needs_night(callback).is_some()
}

#[cfg(test)]
tokio::task_local! {
    pub(in crate::gameplay_transport) static LIGHT_TEST_TIME: u64;
}

pub(super) fn admits_light(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    callback: &Callback,
) -> bool {
    let Some(expect_night) = needs_night(callback) else {
        return true;
    };
    #[cfg(test)]
    let now = LIGHT_TEST_TIME.try_with(|now| *now).ok();
    #[cfg(not(test))]
    let now = None;
    let utc = now.or_else(|| owner.world_clock_utc_ms());
    // Crystal data/libs/functions/functions.lua:33–40 treats world light 40 as
    // night and any brighter level, including twilight, as day.
    utc.and_then(|now| WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS).tibian_minute(now))
        .is_some_and(|minute| (light_level(minute) == NIGHT_LIGHT_LEVEL) == expect_night)
}

pub(super) fn publish_gathering_cues(
    map: &crate::map::boot::BundleMap,
    callback: &Callback,
    effect: u16,
) -> bool {
    let Some([from, to]) = callback.effects.direct_use_area else {
        return false;
    };
    if !is_light_use(callback) {
        return false;
    }
    for x in from.x..=to.x {
        for y in from.y..=to.y {
            if map.overlay.base().tile(x, y, from.floor).is_some() {
                map.facts.emit_movement_effect(
                    super::tile(Position {
                        x,
                        y,
                        floor: from.floor,
                    }),
                    effect,
                );
            }
        }
    }
    true
}

pub(super) async fn report_swan_cooldown(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    callback: &Callback,
) {
    use oteryn_gameplay_quests::quest::reward_callbacks::{StateCondition, StateOperation};
    if callback.quest != QUEST
        || !callback
            .key
            .starts_with("oteryn:quest-callback/authored-threatened-dreams/swan-pond-")
    {
        return;
    }
    let [
        StateOperation {
            track,
            from: StateCondition::ElapsedAtLeast { seconds },
            ..
        },
    ] = callback.state_ops.as_slice()
    else {
        return;
    };
    if callback.effects.item_reward_cycle.as_ref() != Some(track) {
        return;
    }
    let last = owner
        .states
        .quest_sessions
        .lock()
        .ok()
        .and_then(|sessions| {
            let tracks = sessions.get(&session)?.copy.as_ref()?.tracks();
            let guard = callback.storage.first()?;
            let stage = tracks.get(&guard.track)?;
            if !(guard.minimum..=guard.maximum).contains(stage) {
                return None;
            }
            tracks.get(track).copied().filter(|time| *time >= 0)
        });
    let Some(last) = last else { return };
    let Ok(now) = owner.root.quest_clock_seconds().await else {
        return;
    };
    let remaining = last.saturating_add(i64::from(*seconds)).saturating_sub(now);
    if remaining > 0 {
        owner.states.chat.push_quest_feedback(
            session,
            &format!(
                "You have already gathered feathers at this pond. Come back in {} hours and {} minutes.",
                remaining / 3600,
                remaining % 3600 / 60
            ),
        );
    }
}
