//! The light vessels use the same World light visible to the native client.
use super::{Callback, ComposedFreshAdmission};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::world_clock::{
    DEFAULT_WORLD_CLOCK_EPOCH_UTC_MS, NIGHT_LIGHT_LEVEL, WorldClockSource, light_level,
};

pub(in crate::gameplay_transport) use oteryn_gameplay_quests::quest::threatened_dreams::is_light_use;
use oteryn_gameplay_quests::quest::threatened_dreams::light_needs_night;
#[cfg(test)]
pub(in crate::gameplay_transport) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::threatened_dreams::LIGHT_TEST_TIME;
pub(super) use oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::threatened_dreams::{publish_gathering_cues};

pub(super) fn admits_light(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    callback: &Callback,
) -> bool {
    let Some(expect_night) = light_needs_night(callback) else {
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

pub(super) async fn report_swan_cooldown(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    callback: &Callback,
) {
    oteryn_gameplay_dispatch_quests::gameplay_transport::quest_callbacks::threatened_dreams::report_swan_cooldown(&owner.quests(), session, callback).await;
}
