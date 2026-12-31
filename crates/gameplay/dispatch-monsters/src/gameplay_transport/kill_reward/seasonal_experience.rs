//! Freeze the active hatch bonus at death, before other XP modifiers and party sharing.
use super::ChannelRuntimeV1;

pub(super) fn apply(runtime: &ChannelRuntimeV1, creature: &str, base: i64) -> Option<i64> {
    let Some(event) = oteryn_gameplay_world_change::owner::timed_hatch::events()
        .iter()
        .find(|event| {
            event.hatch.creature == creature && runtime.seasonal_event_active(&event.key)
        })
    else {
        return Some(base);
    };
    let percent = i128::from(event.hatch.experience_bonus_percent);
    i64::try_from(i128::from(base) * (100 + percent) / 100).ok()
}
