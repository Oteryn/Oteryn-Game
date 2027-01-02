//! Exact source startup selectors applied without rewriting binary map assets.
oteryn_gameplay_world_change::content_constants! {
    "../../../../../../content/movement/source-bindings.json",
    dragon_corpse_hole: (u16,u16,i8),
    flame: u16,
    draconia: [(u16,u16,i8,u16); 6],
    gate: (u16,u16,i8,u16),
    gate_action: u16,
    level_gates: [(u16,u16,i8,u16,u16,u16); 2],
}

use super::{Attrs, TilePos};
use serde::Deserialize;
use std::sync::OnceLock;

/// The retained Tombs flames are walkable magic forcefields. The WorldObject
/// collision fact for 1959 is non-solid, but the retained B3 uses Item keys.
pub(super) fn walkable_coal_basin_flame(pos: TilePos, ordinal: usize, appearance: u16) -> bool {
    appearance == FACTS.flame
        && ordinal == 1
        && oteryn_gameplay_quests::quest::world_callbacks::ground_add::moves_from(
            oteryn_gameplay_quests::quest::world_callbacks::Position {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            },
        )
}
/// Crystal items.xml:1002–1006 defines the dug Bear Cave ground's down flag.
pub(super) const DRAGON_CORPSE_HOLE: TilePos = {
    let (x, y, floor) = FACTS.dragon_corpse_hole;
    TilePos { x, y, floor }
};

#[derive(Deserialize)]
struct Capture {
    bindings: Vec<Binding>,
}
#[derive(Deserialize)]
struct Binding {
    position: [u16; 3],
    item: u16,
    attribute: String,
    value: u16,
}

/// Crystal door_key.lua:9–62 assigns the carried number to these loose silver keys.
pub(super) fn loose_draconia_key(position: TilePos, attrs: &Attrs) -> Option<u16> {
    let number = FACTS.draconia.into_iter().find_map(|(x, y, floor, n)| {
        ((x, y, floor) == (position.x, position.y, position.floor)).then_some(n)
    })?;
    (*attrs
        == Attrs {
            action: Some(number),
            ..Attrs::default()
        })
    .then_some(number)
}

pub(super) fn apply(position: TilePos, appearance: u16, house: u32, attrs: &mut Attrs) {
    static CAPTURE: OnceLock<Option<Capture>> = OnceLock::new();
    let Some(capture) = CAPTURE.get_or_init(|| {
        let mut capture: Capture = serde_json::from_str(include_str!(
            "../../../../../../tools/content-schema/world-authoring/samples/quest-access-bindings.json"
        )).ok()?;
        let key_doors: Capture = serde_json::from_str(include_str!(
            "../../../../../../tools/content-schema/world-authoring/samples/quest-key-door-bindings.json"
        )).ok()?;
        let classic_quests: Capture = serde_json::from_str(include_str!(
            "../../../../../../tools/content-schema/world-authoring/samples/classic-quest-startup.json"
        )).ok()?;
        capture.bindings.extend(classic_quests.bindings);
        capture.bindings.extend(key_doors.bindings);
        let supplemental: Capture = serde_json::from_str(include_str!(
            "../../../../../../content/movement/r4_secret_library.json"
        )).ok()?;
        capture.bindings.extend(supplemental.bindings);
        Some(capture)
    }) else {
        return;
    };
    if house != 0 {
        return;
    }
    // Crystal 201189f8 startup/tables/door_level.lua:76,105 (Koshei’s level-40 gate).
    // The retained B3 tile has the closed gate at ordinal 1 without its action.
    if (position.x, position.y, position.floor, appearance) == FACTS.gate {
        attrs.action.get_or_insert(FACTS.gate_action);
    }
    // Fandom Mal'ouquah specifies level 30 for both doors. Apply exact
    // overrides to both untagged tiles and the compiler’s donor action.
    for (x, y, floor, item, donor, action) in FACTS.level_gates {
        if (position.x, position.y, position.floor, appearance) == (x, y, floor, item)
            && attrs.action.is_none_or(|existing| existing == donor)
        {
            attrs.action = Some(action);
        }
    }
    for binding in &capture.bindings {
        if binding.item != appearance
            || binding.position[0] != position.x
            || binding.position[1] != position.y
            || i32::from(binding.position[2]) != -i32::from(position.floor)
        {
            continue;
        }
        let field = match binding.attribute.as_str() {
            "unique" => &mut attrs.unique,
            "action" => &mut attrs.action,
            _ => continue,
        };
        // Conflicting native attributes remain authoritative and cannot match this binding.
        if field.is_none() {
            *field = Some(binding.value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_routes_bind_only_the_exact_native_item() {
        for (x, y, floor, appearance, action) in [
            (32190, 32432, -8, 1631, 3940),
            (32277, 32420, -10, 1631, 3980),
            (32171, 32439, -7, 1930, 15005),
            (32172, 32439, -7, 1931, 15005),
            (32212, 32435, -10, 1648, 1050),
            (33271, 32418, -12, 5120, 1040),
        ] {
            let pos = TilePos { x, y, floor };
            let mut attrs = Attrs::default();
            apply(pos, appearance, 0, &mut attrs);
            assert_eq!(attrs.action, Some(action));
            for (position, appearance, house) in [
                (TilePos { y: y + 1, ..pos }, appearance, 0),
                (pos, appearance + 1, 0),
                (pos, appearance, 1),
            ] {
                let mut untouched = Attrs::default();
                apply(position, appearance, house, &mut untouched);
                assert_eq!(untouched.action, None);
            }
            let mut conflicting = Attrs {
                action: Some(42),
                ..Attrs::default()
            };
            apply(pos, appearance, 0, &mut conflicting);
            assert_eq!(conflicting.action, Some(42));
        }
    }

    #[test]
    fn classic_quest_startup_selectors_bind_only_the_donor_objects() {
        for (x, y, floor, item, action, unique) in [
            (31973, 32905, -11, 19387, Some(25018), None),
            (31973, 32905, -10, 19387, Some(25018), None),
            (32009, 32928, -9, 19387, Some(25018), None),
            (32009, 32928, -10, 19387, Some(25018), None),
            (32017, 32917, -10, 104, Some(25018), None),
            (32017, 32918, -10, 104, Some(25018), None),
            (31974, 32907, -8, 4285, Some(40001), None),
            (32031, 32914, -8, 4285, Some(40001), None),
            (32022, 32918, -10, 21572, Some(40002), None),
            (33050, 32622, -6, 1678, Some(1030), None),
            (33050, 32623, -6, 1678, Some(1030), None),
            (33109, 32530, -3, 1928, Some(12105), None),
            (33094, 32524, -1, 3263, None, Some(2285)),
        ] {
            let position = TilePos { x, y, floor };
            let mut attrs = Attrs::default();
            apply(position, item, 0, &mut attrs);
            assert_eq!(
                (attrs.action, attrs.unique),
                (action, unique),
                "{position:?}"
            );
            let mut unrelated = Attrs::default();
            apply(position, item + 1, 0, &mut unrelated);
            assert_eq!((unrelated.action, unrelated.unique), (None, None));
        }
    }

    #[test]
    fn pinned_selector_requires_exact_position_item_and_no_house() {
        let pos = TilePos {
            x: 32227,
            y: 32278,
            floor: -8,
        };
        let mut attrs = Attrs::default();
        apply(pos, 2772, 0, &mut attrs);
        assert_eq!(attrs.unique, Some(30004));
        apply(pos, 2772, 0, &mut attrs);
        assert_eq!(attrs.unique, Some(30004));
        for (p, item, house) in [
            (TilePos { x: 32228, ..pos }, 2772, 0),
            (pos, 2773, 0),
            (pos, 2772, 1),
        ] {
            let mut untouched = Attrs::default();
            apply(p, item, house, &mut untouched);
            assert_eq!(untouched.unique, None);
        }
    }
    #[test]
    fn level_gate_replaces_only_the_compiled_donor_action() {
        for (x, y, floor, item, donor, action) in FACTS.level_gates {
            for (before, after) in [(donor, action), (action, action), (42, 42)] {
                let mut attrs = Attrs {
                    action: Some(before),
                    ..Attrs::default()
                };
                apply(TilePos { x, y, floor }, item, 0, &mut attrs);
                assert_eq!(attrs.action, Some(after));
            }
        }
    }

    #[test]
    fn conflicting_native_selector_is_preserved() {
        let mut attrs = Attrs {
            unique: Some(42),
            ..Attrs::default()
        };
        apply(
            TilePos {
                x: 32227,
                y: 32278,
                floor: -8,
            },
            2772,
            0,
            &mut attrs,
        );
        assert_eq!(attrs.unique, Some(42));
    }
}
