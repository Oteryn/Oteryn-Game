//! Crystal moviments_pythius_boss_teleport.lua:11-42: entering the boss room
//! removes the portal, turns the cave passage back into lava and restores the
//! steam and the pick target, so the next challenger can open the cave again.

use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use crate::map::boot::BundleMap;
use crate::map::facts::QuestCallbackProjection;
use crate::map::overlay::TilePos;
use crate::map::view::{EntryFacts, MapFacts, placement_key};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::tile;
use oteryn_gameplay_quests::quest::world_callbacks::Callback;

pub const OPEN: &str = "oteryn:quest-callback/beregar/open-pythius-portal";

pub const FIGHT: &str = "oteryn:quest-callback/beregar/fight-pythius";

impl<H: QuestHost> QuestOwner<'_, '_, '_, '_, H> {
    /// Close the cave the pick use opened. Nothing changes while the pick target
    /// is visible (no cave is open) or when the exact inverse cannot apply.
    pub fn close_pythius_portal(&self, map: &BundleMap) -> bool {
        self.host
            .callback_content()
            .iter()
            .find(|callback| callback.key == OPEN)
            .is_some_and(|open| close(map, open))
    }
}

/// One base entry at `p` that is the passage in either of its two states.
pub fn passage_entry(
    map: &BundleMap,
    p: TilePos,
    states: [Option<u16>; 2],
) -> Option<(u64, EntryFacts)> {
    let base = map.overlay.base().tile(p.x, p.y, p.floor)?;
    let candidates = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .filter_map(|(ordinal, (id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            let key = placement_key(p, ordinal)?;
            let facts = map.facts.base_entry(p, ordinal, *id)?;
            states
                .contains(&Some(facts.appearance_id))
                .then_some((key, facts))
        })
        .collect::<Vec<_>>();
    match candidates.as_slice() {
        [entry] if !map.facts.house_tile(p) => Some(*entry),
        _ => None,
    }
}

/// The exact inverse of the opening batch in execute.rs: the target and the
/// steam reappear, the six ground cells return to lava and the portal leaves.
pub fn close(map: &BundleMap, open: &Callback) -> bool {
    let (Some(native), Some(presence)) = (
        open.selector.native.as_ref(),
        open.effects.item_presence.as_ref(),
    ) else {
        return false;
    };
    let at = tile(native.position);
    let Some((key, target)) = passage_entry(map, at, [Some(native.appearance), None])
        .filter(|(key, _)| placement_key(at, native.ordinal) == Some(*key))
    else {
        return false;
    };
    let Some(portal) = map.facts.movement_item_facts(presence.appearance) else {
        return false;
    };
    if !map.facts.base_hidden(key) {
        return false;
    }
    let mut passages = vec![key];
    let mut replacements = Vec::new();
    for passage in &open.passages {
        let Some((entry, _)) = passage_entry(
            map,
            tile(passage.position),
            [Some(passage.appearance), passage.replacement],
        ) else {
            return false;
        };
        if passage.replacement.is_some() {
            let Some(lava) = map
                .facts
                .quest_callback_replacement(entry, passage.appearance)
            else {
                return false;
            };
            replacements.push((entry, lava, false));
        } else {
            passages.push(entry);
        }
    }
    map.facts.apply_quest_callback(
        key,
        map.facts.object_revision(key),
        target,
        &passages,
        &replacements,
        true,
        Some(&QuestCallbackProjection::ItemPresence {
            position: tile(presence.position),
            entry: portal,
        }),
    )
}
