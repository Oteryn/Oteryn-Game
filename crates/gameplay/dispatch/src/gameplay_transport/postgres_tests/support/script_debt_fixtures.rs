//! One quest row whose credit a script may owe, and what the store has of it.
use super::TestResult;
use super::fixture::{Harness, debug};
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, QuestTrack, authored_bindings::Bindings};
use std::sync::Arc;

pub(super) const QUEST: &str = "oteryn:quest.script_debt_fixture";
pub(super) const TRACK: &str = "oteryn:quest-progress/script-debt-fixture/pump";
pub(super) const ROW: &str = "oteryn:quest-callback/script-debt-fixture/pump";

pub(super) fn pump() -> serde_json::Value {
    serde_json::json!({
        "key": ROW, "quest": QUEST, "trigger": "use",
        "selector": {
            "position": {"x": 34033, "y": 32000, "floor": -14},
            "native": {"position": {"x": 34033, "y": 32000, "floor": -14},
                "appearance": 27500, "ordinal": 1}
        },
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [{"track": TRACK, "minimum": 0, "maximum": 1, "set": 1, "at_least": true}],
        "effects": {"credit_radius": 5}, "offerings": [], "return_on_failure": false,
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/dangerous_depth/actions_crude_lava_pump.lua:1-84"]
    })
}

/// The catalogue of `content-1` with this one row.
pub(super) fn catalogue(row: serde_json::Value) -> TestResult<Arc<QuestStateCatalogue>> {
    let bindings =
        Bindings::parse(super::m01c_collection_fixtures::BINDING.as_bytes()).map_err(debug)?;
    let base = QuestStateCatalogue::empty("content-1").ok_or("content revision")?;
    let track = QuestTrack {
        key: TRACK.into(),
        quest: QUEST.into(),
        initial: 0,
        min: 0,
        max: 1,
    };
    Ok(Arc::new(
        bindings
            .attach(&base)
            .map_err(debug)?
            .with_fixture_world_callback(track, serde_json::from_value(row)?)?,
    ))
}

/// The receipts of the row, and the value of its track.
pub(super) async fn paid(h: &Harness, row: &str) -> TestResult<(i64, Option<i64>)> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1),
                (SELECT value FROM game_character_quest_tracks WHERE track_key=$2)",
    )
    .bind(row)
    .bind(TRACK)
    .fetch_one(&h.pool)
    .await?)
}
