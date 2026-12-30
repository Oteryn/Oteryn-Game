//! The light vessels use the same World light visible to the native client.

use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::world_clock::{
    DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, NIGHT_LIGHT_LEVEL, WorldClockSource, light_level,
};
use oteryn_gameplay_quests::quest::threatened_dreams::is_light_use;
use oteryn_gameplay_quests::quest::threatened_dreams::light_needs_night;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static LIGHT_TEST_TIME: u64;
}

pub fn publish_gathering_cues(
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
                    oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile(
                        Position {
                            x,
                            y,
                            floor: from.floor,
                        },
                    ),
                    effect,
                );
            }
        }
    }
    true
}

pub async fn report_swan_cooldown(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    session: crate::foundation::GameSessionId,
    callback: &Callback,
) {
    use oteryn_gameplay_quests::quest::reward_callbacks::StateCondition;
    use oteryn_gameplay_quests::quest::reward_callbacks::StateOperation;
    if callback.quest != SWAN_POND.quest || !callback.key.starts_with(SWAN_POND.prefix) {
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
            &SWAN_POND
                .cooldown
                .replacen("{}", &(remaining / 3600).to_string(), 1)
                .replacen("{}", &(remaining % 3600 / 60).to_string(), 1),
        );
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwanPond<'a> {
    pub quest: &'a str,
    pub prefix: &'a str,
    pub cooldown: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static SWAN_POND: std::sync::LazyLock<SwanPond<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/swan-pond.json"
    ))
    .expect("invalid swan-pond content")
});

#[test]
pub fn loads_swan_pond() {
    assert!(SWAN_POND.cooldown.matches("{}").count() == 2);
}

pub async fn admits_step(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    session: crate::foundation::GameSessionId,
    callback: &Callback,
) -> bool {
    if callback.quest != SWAN_POND.quest || !callback.key.starts_with(SWAN_POND.prefix) {
        return true;
    }
    if !matches_light(owner, false) {
        return false;
    }
    report_swan_cooldown(owner, session, callback).await;
    true
}

pub fn admits_light(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    callback: &Callback,
) -> bool {
    let Some(expect_night) = light_needs_night(callback) else {
        return true;
    };
    matches_light(owner, expect_night)
}

fn matches_light(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    expect_night: bool,
) -> bool {
    #[cfg(any(test, feature = "test-support"))]
    let now = LIGHT_TEST_TIME.try_with(|now| *now).ok();
    #[cfg(not(any(test, feature = "test-support")))]
    let now = None;
    let utc = now.or_else(|| owner.host.world_clock_utc_ms());
    // Crystal data/libs/functions/functions.lua:33–40 treats world light 40 as
    // night and any brighter level, including twilight, as day.
    utc.and_then(|now| WorldClockSource::new(DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS).tibian_minute(now))
        .is_some_and(|minute| (light_level(minute) == NIGHT_LIGHT_LEVEL) == expect_night)
}
