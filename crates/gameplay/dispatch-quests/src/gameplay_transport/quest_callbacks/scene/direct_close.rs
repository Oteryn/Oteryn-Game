//! Direct USE must target the exact live door. Reuse the lever's authored
//! close edit so collision, appearance and both revisions publish together.
use super::*;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::matches;

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    pub fn close_scene_door(
        &self,
        map: &BundleMap,
        door: u64,
        expected: u64,
        occupied: impl FnOnce() -> bool,
    ) -> Option<UseDisposition> {
        let (position, _) = crate::map::view::placement_of(door)?;
        let callback =
            self.host.callback_content().iter().find(|callback| {
                callback.effects.scene.as_ref().is_some_and(|scene| scene.direct_close
                && matches!(scene.close.as_slice(), [edit] if tile(edit.position) == position))
            })?;
        let (_, entry) = super::super::callback_source_entry(map, callback, door)?;
        let edit = callback.effects.scene.as_ref()?.close.first()?;
        if Some(entry.appearance_id) == edit.create {
            return Some(UseDisposition::NothingToUse);
        }
        if Some(entry.appearance_id) != edit.remove {
            return None;
        }
        if occupied() {
            return Some(UseDisposition::Occupied);
        }
        let key = placement_key(
            tile(callback.selector.position?),
            u8::try_from(callback.selector.ordinal?).ok()?,
        )?;
        let [resting, thrown] = callback.lever?;
        let revision = map.facts.object_revision(key);
        let (_, mut lever) = super::super::callback_source_entry(map, callback, key)?;
        if !matches(map, callback, key) || lever.appearance_id != thrown {
            return Some(UseDisposition::StaleState);
        }
        let Ok(Some(projection)) = self.prepare_quest_scene(map, callback, true) else {
            return Some(UseDisposition::StaleState);
        };
        if !matches!(&projection, QuestCallbackProjection::Scene { mutations, .. }
            if matches!(mutations.as_slice(), [QuestSceneMutation::Replace { key, revision, passable: false, .. }] if *key == door && *revision == expected))
        {
            return Some(UseDisposition::StaleState);
        }
        lever.appearance_id = resting;
        Some(
            if map.facts.apply_quest_callback(
                key,
                revision,
                lever,
                &[],
                &[],
                true,
                Some(&projection),
            ) {
                UseDisposition::Committed
            } else {
                UseDisposition::StaleState
            },
        )
    }
}
