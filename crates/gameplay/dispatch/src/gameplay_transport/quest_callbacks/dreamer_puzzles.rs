//! Dreamer puzzle checks against the live World.
use super::*;
use oteryn_gameplay_quests::quest::dreamer_puzzles as puzzle;

pub(super) fn matches_source(
    map: &BundleMap,
    callback: &Callback,
    key: u64,
    appearance: u16,
) -> bool {
    let (unique, action) = if callback.key == RIDDLE_CONTROLS.exit {
        (Some(RIDDLE_CONTROLS.unique), None)
    } else if callback.key.starts_with(RIDDLE_CONTROLS.row) {
        (None, Some(RIDDLE_CONTROLS.row_action))
    } else if callback.key.starts_with(RIDDLE_CONTROLS.column) {
        (None, Some(RIDDLE_CONTROLS.column_action))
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
        .filter(|c| c.key.starts_with(RIDDLE_CONTROLS.lever))
        .collect();
    puzzle::WALL_CONTROLS.iter().all(|&(x, y)| {
        let pos = TilePos {
            x,
            y,
            floor: RIDDLE_CONTROLS.floor,
        };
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

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RiddleControls<'a> {
    floor: i8,
    exit: &'a str,
    row: &'a str,
    column: &'a str,
    lever: &'a str,
    unique: u16,
    row_action: u16,
    column_action: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static RIDDLE_CONTROLS: std::sync::LazyLock<RiddleControls<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../../content/quests/dreamer-riddle.json"
        ))
        .expect("invalid dreamer-riddle content")
    });

#[test]
fn loads_riddle_controls() {
    assert!(RIDDLE_CONTROLS.row_action != RIDDLE_CONTROLS.column_action);
}
