//! Fixed personal Elvenbane exploration from the accepted authored recipe.
//! Exact source region hashes/selectors: questpc2 CONTRACT-NOTES.md.
use super::world_callbacks::Callback;
use super::{QuestStateCatalogue, QuestTrack, kill_objectives as rules};
use crate::quest::rule_bindings::WORLD;

pub const POISON: &str = WORLD.elvenbane_poison;
pub const CROSS_POISON: &str = WORLD.elvenbane_cross_poison;
pub const DRAGON_FLOOR: &str = WORLD.elvenbane_dragon_floor;

pub(super) fn extend(catalogue: QuestStateCatalogue) -> Result<QuestStateCatalogue, String> {
    let mut tracks = catalogue.tracks.into_values().collect::<Vec<_>>();
    tracks.push(QuestTrack {
        key: POISON.into(),
        quest: rules::QUEST.into(),
        initial: 0,
        min: 0,
        max: 1,
    });
    QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks,
        catalogue.transitions.into_values().collect(),
    )
    .map_err(|error| format!("Elvenbane exploration catalogue: {error:?}"))
}

pub(crate) fn callbacks() -> Vec<Callback> {
    // Preserve the infallible callback API and reject partial or reordered pairs.
    #[allow(clippy::expect_used)]
    let rows: [Callback; 2] = serde_json::from_str(include_str!(
        "../../../../../content/quests/elvenbane-steps.json"
    ))
    .expect("invalid Elvenbane steps");
    for (row, key) in rows.iter().zip([CROSS_POISON, DRAGON_FLOOR]) {
        assert!(
            row.key == key
                && row.quest == rules::QUEST
                && matches!(&row.storage[..], [phase, poison] if phase.track == rules::PHASE && poison.track == POISON)
        );
    }
    rows.into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn steps_round_trip_in_source_order() -> Result<(), serde_json::Error> {
        let rows = super::callbacks();
        assert_eq!(
            serde_json::to_value(rows)?,
            serde_json::from_str::<serde_json::Value>(include_str!(
                "../../../../../content/quests/elvenbane-steps.json"
            ))?
        );
        Ok(())
    }
}
