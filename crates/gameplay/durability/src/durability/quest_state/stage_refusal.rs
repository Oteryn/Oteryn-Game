//! Names the stored stages behind a refused quest USE.

use oteryn_error_codes::{FieldValue, Level, Line};
use oteryn_gameplay_quests::quest::QuestTransition;
use std::collections::BTreeMap;

/// More tracks than this are not needed to find the one that refused.
const MOST_TRACKS: usize = 4;

/// One line for each track of the transition: the locked value and the stage it had to have.
pub(super) fn log(transition: &QuestTransition, stored: &BTreeMap<String, i64>) {
    for effect in transition.effects.iter().take(MOST_TRACKS) {
        let value = stored
            .get(&effect.track)
            .map_or_else(|| "none".to_owned(), i64::to_string);
        oteryn_error_codes::emit(
            "oteryn-game-server",
            &Line::new(Level::Info, "durability", "quest_stage_refused")
                .field("key", FieldValue::Owned(transition.key.clone()))
                .field("track", FieldValue::Owned(effect.track.clone()))
                .field("value", FieldValue::Owned(value))
                .field("wanted", FieldValue::Owned(format!("{:?}", effect.from))),
        );
    }
}
