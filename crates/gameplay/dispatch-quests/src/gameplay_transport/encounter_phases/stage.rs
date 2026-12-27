//! What a room fight reads from the world around its runtime, and what it publishes.

use crate::foundation::ChannelRuntimeV1;
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::encounter_phases::stage::{
    Cue, bundle, local, mirror_at, tile,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::paced_movement::special_movement::tile_entries;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_world::map::boot::BundleCollisionIndexExt;
use oteryn_gameplay_world::map::view::MapFacts;

/// Hide the object of the map with one of these looks, together with its collision.
pub fn take_away(map: &BundleMap, at: Position, ids: [u16; 4]) -> Option<bool> {
    let (key, facts) = tile_entries(map, local(at))?
        .entries
        .into_iter()
        .find(|(_, facts)| ids.contains(&facts.appearance_id))?;
    let revision = map.facts.object_revision(key);
    Some(
        map.facts
            .apply_quest_callback(key, revision, facts, &[key], &[], false, None),
    )
}

/// Show the hidden object of the map again that had this look first.
pub fn bring_back(map: &BundleMap, at: Position, appearance: u16) -> Option<bool> {
    let pos = tile(local(at))?;
    let stack = map.overlay.base().tile(pos.x, pos.y, pos.floor)?;
    let objects = stack.ids().iter().zip(stack.depths());
    for (ordinal, (&id, _)) in (0_u8..).zip(objects.filter(|(_, depth)| **depth == 0)) {
        let key = crate::map::view::placement_key(pos, ordinal)?;
        if map.facts.base_hidden(key)
            && map.facts.quest_callback_base_appearance(pos, ordinal, id) == Some(appearance)
        {
            let now = map.facts.base_entry(pos, ordinal, id)?;
            let facts = if now.appearance_id == appearance {
                now
            } else {
                map.facts.movement_item_facts(appearance)?
            };
            let revision = map.facts.object_revision(key);
            return Some(map.facts.apply_quest_callback(
                key,
                revision,
                facts,
                &[key],
                &[],
                true,
                None,
            ));
        }
    }
    None
}

pub fn publish(
    cells: &crate::content::NativeEntryMovementCells,
    runtime: &ChannelRuntimeV1,
    owner: u64,
    cues: Vec<Cue>,
) {
    if let Some(map) = bundle(cells) {
        publish_map(map, runtime, owner, cues);
    }
}

pub fn publish_map(map: &BundleMap, runtime: &ChannelRuntimeV1, owner: u64, cues: Vec<Cue>) {
    for cue in cues {
        // Presentation is best effort: a refused cue never stops the fight.
        match cue {
            Cue::Say(speaker, talk, text) => {
                if let Some(line) =
                    crate::map::facts::MovementSpeech::capture_monster(runtime, speaker, talk, text)
                {
                    map.facts.emit_movement_speech(line);
                }
            }
            Cue::Cry(speaker, at, talk_type, text) => {
                if let Some(position) = tile(at) {
                    map.facts
                        .emit_movement_speech(crate::map::facts::MovementSpeech {
                            speaker,
                            position,
                            talk_type,
                            text: text.into(),
                            captured_name: None,
                        });
                }
            }
            Cue::Effect(at, effect) => {
                if let Some(at) = tile(at) {
                    map.facts.emit_movement_effect(at, effect);
                }
            }
            Cue::Item {
                at,
                appearance,
                remove,
            } => {
                if let Some(at) = tile(at) {
                    map.facts
                        .project_encounter_item(owner, at, appearance, false, remove);
                }
            }
            Cue::Ground { at, appearance } => {
                if let Some(&(key, _)) = tile_entries(map, local(at))
                    .as_ref()
                    .and_then(|tile| tile.entries.first())
                {
                    map.facts.transform_movement_item(key, appearance);
                }
            }
            Cue::Mirror {
                at,
                ids,
                appearance,
            } => {
                if ids[0] == 0 {
                    bring_back(map, at, appearance);
                } else if appearance == 0 {
                    take_away(map, at, ids);
                } else if let Some((key, _)) = mirror_at(map, at, ids) {
                    map.facts.transform_movement_item(key, appearance);
                }
            }
        }
    }
}
