//! Dreamer puzzle checks against the live World.
use super::*;
use oteryn_gameplay_quests::quest::dreamer_puzzles as puzzle;

pub(super) fn matches_source(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
    appearance: u16,
) -> bool {
    let (unique, action) = if callback.key == "oteryn:quest-callback/m07/dreamer-riddle-exit" {
        (Some(50147), None)
    } else if callback
        .key
        .starts_with("oteryn:quest-callback/m07/dreamer-riddle-row-")
    {
        (None, Some(2245))
    } else if callback
        .key
        .starts_with("oteryn:quest-callback/m07/dreamer-riddle-column-")
    {
        (None, Some(2246))
    } else {
        return false;
    };
    callback.effects.ground_scene.is_some()
        && !map.facts.base_hidden(key)
        && map
            .facts
            .quest_callback_matches(key, unique, action, Some(appearance))
}

pub(super) fn walls_open(map: &BundleMap, content: &[Callback]) -> bool {
    let callbacks: Vec<&Callback> = content
        .iter()
        .filter(|c| {
            c.key
                .starts_with("oteryn:quest-callback/m07/dreamer-lever-")
        })
        .collect();
    puzzle::WALL_CONTROLS.iter().all(|&(x, y)| {
        let pos = TilePos { x, y, floor: -14 };
        // The walls can return a second before their levers. Require the
        // actual source walls to be hidden independently of lever appearance.
        callbacks.iter().any(|lever| {
            lever.selector.position.is_some_and(|p| tile(p) == pos)
                && !lever.passages.is_empty()
                && lever.passages.iter().all(|passage| {
                    let at = tile(passage.position);
                    let Some(base) = map.overlay.base().tile(at.x, at.y, at.floor) else {
                        return false;
                    };
                    let mut walls = base
                        .ids()
                        .iter()
                        .zip(base.depths())
                        .filter(|(_, depth)| **depth == 0)
                        .enumerate()
                        .filter_map(|(ordinal, (id, _))| {
                            let ordinal = u8::try_from(ordinal).ok()?;
                            (map.facts.quest_callback_base_appearance(at, ordinal, *id)?
                                == passage.appearance)
                                .then(|| placement_key(at, ordinal))
                                .flatten()
                        });
                    match walls.next() {
                        Some(key) => map.facts.base_hidden(key) && walls.next().is_none(),
                        None => passage.if_present,
                    }
                })
        })
    })
}
