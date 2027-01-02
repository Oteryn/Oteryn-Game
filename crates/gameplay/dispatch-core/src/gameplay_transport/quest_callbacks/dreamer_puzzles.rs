//! Core part of `gameplay_transport::quest_callbacks::dreamer_puzzles`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::MapFacts;
use super::*;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RiddleControls<'a> {
    pub floor: i8,
    pub exit: &'a str,
    pub row: &'a str,
    pub column: &'a str,
    pub lever: &'a str,
    pub unique: u16,
    pub row_action: u16,
    pub column_action: u16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static RIDDLE_CONTROLS: std::sync::LazyLock<RiddleControls<'static>> =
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
