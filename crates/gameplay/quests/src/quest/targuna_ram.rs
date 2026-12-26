//! Crystal 201189f, actions_reliable_ram.lua:20-50 and emiliana.lua:169-182.
//! Emiliana atomically sets earned turnips=1 and mission=4. This callback admits
//! that real source state; after this receipt mission=5 and the mount is owned.
use super::world_callbacks::Callback;

use crate::quest::native_facts::facts;

facts! {
    "../../../../../content/quests/native-facts/targuna-ram.json",
    pub KEY: text,
    pub QUEST: text,
    pub TURNIPS: text,
    pub MISSION: text,
    pub RAM: text,
}

pub fn callback() -> Result<Callback, String> {
    let callbacks = super::world_callbacks::parse(include_str!(
        "../../../../../content/quests/targuna-ram-callback.json"
    ))?;
    let [callback]: [Callback; 1] = callbacks
        .try_into()
        .map_err(|_| "expected one Reliable Ram callback")?;
    // These identifiers are also used by the mount and arrival owners.
    if callback.key != KEY
        || callback.quest != QUEST
        || !callback
            .storage
            .iter()
            .map(|entry| entry.track.as_str())
            .eq([TURNIPS, MISSION, RAM])
    {
        return Err("Reliable Ram callback identity or track order mismatch".into());
    }
    Ok(callback)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn srv7_ram_binds_source_earned_turnips_and_map_target() -> Result<(), String> {
        let callback = callback()?;
        assert_eq!(callback.selector.appearance, Some(53439));
        let native = callback
            .selector
            .native
            .as_ref()
            .ok_or("exact native Ram counterpart")?;
        assert_eq!(
            (
                native.position.x,
                native.position.y,
                native.position.floor,
                native.ordinal,
                native.appearance
            ),
            (31926, 31896, -7, 2, 53439)
        );
        assert!(
            callback
                .item_on_target
                .as_ref()
                .is_some_and(|item| item.selected_instance)
        );
        assert_eq!(
            callback.effects.magic.as_ref().map(|effect| effect.effect),
            Some(36)
        );
        assert_eq!(callback.storage[0].track, TURNIPS);
        assert!(callback.storage[0].preserve);
        assert_eq!(
            (callback.storage[1].minimum, callback.storage[1].set),
            (4, 5)
        );
        assert_eq!(
            callback.item_on_target.as_ref().map(|i| i.item.as_str()),
            Some("oteryn:item.tibia.i53073")
        );
        let reward = callback.effects.mount_reward.as_ref().ok_or("mount")?;
        assert_eq!(
            reward.grant_key(),
            "oteryn:content.mount.reliable_ram/quest-grant"
        );
        Ok(())
    }
}
