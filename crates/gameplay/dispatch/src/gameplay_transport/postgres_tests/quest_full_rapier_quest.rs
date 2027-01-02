//! Fandom Rapier Quest/Spoiler. Only the surface start and starter backpack are prepared.
use super::TestResult;
use super::classic_quest_native_fixtures::{use_object, walk_to};
use super::fixture::id;
use super::quest_journey_document_fixtures::{self as journey, Action};
use super::source_map_walk_fixtures::{Place, Walk, tile, walk};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use std::time::Instant;

const NAME: &str = "rapier_quest";
// region-z08-x125-y125.b3 has opening 369 over ladder 1948 on z09.
// Follow the document's surface walk. The grate by the Fandom marker
// drops onto a separate island behind the Torch Quest bridge.
const WEST: Position = Position {
    x: 32086,
    y: 32197,
    floor: -8,
};

#[test]
fn rapier_from_rookgaard_sewer_to_chest() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let start = document()?.start;
    let start = tile(start.x, start.y, start.floor);
    let place = Place {
        start,
        from: tile(WEST.x, WEST.y, WEST.floor - 1),
        to: start,
    };
    walk(NAME, place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

fn document() -> TestResult<journey::Document> {
    journey::parse(
        NAME,
        &serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../tools/content-schema/quest-authoring/journeys/rapier_quest.json"
        )))?,
    )
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let doc = document()?;
    let claim = doc.steps.last().ok_or("chest step")?;
    let Action::Claim(chest, ordinal) = claim.action else {
        return Err("expected chest claim".into());
    };
    let [gift] = claim.gives.as_slice() else {
        return Err("expected one rapier".into());
    };
    let track = doc.tracks.keys().next().ok_or("chest track")?;
    w.admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        w.owner.offered_capabilities(),
        &[
            4,
            6,
            11,
            CAPABILITY_PACED_MOVEMENT_V1,
            15,
            18,
            CAPABILITY_DIAGONAL_MOVEMENT_V1,
        ],
    )
    .ok_or("movement capabilities")?;
    let before = inventory(w).await?;
    assert_eq!(
        use_object(w.owner, w.admitted, chest, ordinal).await?,
        UseDisposition::TooFar
    );
    assert_eq!(inventory(w).await?, before);
    assert!(!completed(w, &doc.quest).await?);
    assert_eq!(w.track(track).await?, None);

    // Resolve the first descent on the source map and stop beside the western
    // opening before crossing floors again. walk_to asserts every STEP landing.
    walk_to(w.owner, w.admitted, WEST, 1).await?;
    assert_eq!(w.track(track).await?, None);
    assert_eq!(w.shows(tile(WEST.x, WEST.y, WEST.floor), 0), Some(369));
    let landing = Position {
        floor: chest.floor,
        ..WEST
    };
    walk_to(w.owner, w.admitted, landing, 0).await?;
    assert!(w.is_at(tile(landing.x, landing.y, landing.floor)).await?);
    assert_eq!(
        w.shows(tile(landing.x, landing.y, landing.floor), 1),
        Some(1948)
    );
    walk_to(w.owner, w.admitted, chest, 1).await?;
    assert_eq!(inventory(w).await?, before);
    assert!(!completed(w, &doc.quest).await?);
    assert_eq!(w.track(track).await?, None);

    let mut expected = before;
    expected.push((gift.item.clone(), gift.quantity));
    expected.sort();
    for answer in [UseDisposition::Committed, UseDisposition::Rejected] {
        assert_eq!(
            use_object(w.owner, w.admitted, chest, ordinal).await?,
            answer
        );
        assert_eq!(inventory(w).await?, expected);
        assert_eq!(w.track(track).await?, Some(doc.tracks[track]));
        assert!(completed(w, &doc.quest).await?);
    }
    Ok(())
}

async fn inventory(w: &Walk<'_, '_, '_, '_>) -> TestResult<Vec<(String, i64)>> {
    Ok(sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint
         FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 ORDER BY 1,2",
    )
    .bind(id(41).as_slice())
    .fetch_all(&w.h.pool)
    .await?)
}

async fn completed(w: &Walk<'_, '_, '_, '_>, quest: &str) -> TestResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_character_quest_states
         WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2
         AND completed_character_revision IS NOT NULL)",
    )
    .bind(id(41).as_slice())
    .bind(quest)
    .fetch_one(&w.h.pool)
    .await?)
}
