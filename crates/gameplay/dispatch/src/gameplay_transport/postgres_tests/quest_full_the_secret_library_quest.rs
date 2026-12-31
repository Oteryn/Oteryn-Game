//! High and Dry slice. Premium, level 250 and travel (including the missing
//! Charles shipwreck) are prepared. No mission state or items are supplied.
use super::{
    TestResult,
    m39_bone_journey_fixtures::{carried, stage},
    quest_world_callbacks_fixtures::callback,
    the_way_of_the_monk_journey_fixtures as journey,
};
use crate::gameplay_transport::quest_callbacks::threatened_dreams::LIGHT_TEST_TIME;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::UseDisposition::{Committed, NothingToUse, Rejected},
    world_spatial::StepDirection::East,
};

fn position(cell: &serde_json::Value) -> TestResult<Position> {
    Ok(Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell.get("z").unwrap_or(&cell["floor"]).clone())?,
    })
}

#[test]
fn dedoras_high_and_dry_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    #[derive(serde::Deserialize)]
    struct Library<'a> {
        quest: &'a str,
    }
    let library: Library<'static> = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-death-bindings/q115-secret-library.json"
    ))?;
    let npc = "oteryn:npc.dedoras";
    let site = super::npc_placement_fixtures::published(npc)?.ok_or("Dedoras")?;
    let home = position(&site["cell"])?;
    let aliases: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-reward-placement-aliases/r4_q115_secret_library.json"
    ))?;
    let scroll = &aliases["aliases"][0];
    let chest = position(&scroll["project_position"])?;
    let ordinal = serde_json::from_value(scroll["ordinal"].clone())?;
    let claims: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/interactions/reward_claims/reward-claims-00100-00199.json"
    ))?;
    let rope = claims["records"]
        .as_array()
        .ok_or("claims")?
        .iter()
        .map(|r| &r["definition"])
        .find(|r| {
            r["identity"]["key"]
                .as_str()
                .is_some_and(|k| k.ends_with(".small_islands.hawser"))
        })
        .ok_or("hawser")?;
    let heap = position(&rope["placements"][0]["source_binding"]["project_position"])?;
    let appearance = serde_json::from_value(rope["placements"][0]["appearance_tibia_id"].clone())?;
    let boat = callback("secret-library/raft-32456-departure")?;
    let raft = boat.selector.position.ok_or("raft")?;
    let landing = boat.teleport.ok_or("Fibula")?;
    let scope = callback("secret-library/telescope")?
        .selector
        .native
        .ok_or("telescope")?;
    let areas = [home, chest, heap, raft, scope.position, landing].map(|p| (p.x, p.y));
    journey::run(
        "dedoras_high_and_dry_postgres",
        library.quest,
        areas.to_vec(),
        async move |j| {
            super::questpc8_secret_library_fixtures::raise_level(&j.owner, &j.admitted, 250, 201)
                .await?;
            let [dedoras] =
                super::questl2_fixture::install_at(&j.owner, &j.admitted, [npc], [home]).await?;
            let beside = |p: Position| Position { x: p.x - 1, ..p };
            let navigation = &boat.storage[0].track;
            let isle = &boat.storage[1].track;
            j.seat(beside(home)).await?;
            assert_eq!(
                j.talk(dedoras, &["hi", "search", "isle"]).await?,
                NpcIntentDisposition::Ok
            );
            assert_eq!(stage(j.h, isle).await?, Some(1));
            j.seat(beside(chest)).await?;
            assert_eq!(carried(j.h, 28650).await?, 0);
            // World skips provisional 28828. The alias must never mint from
            // an absent target. No scroll is supplied to bypass the gap.
            let tile = j
                .owner
                .bundle_map()
                .ok_or("world")?
                .overlay
                .base()
                .tile(chest.x, chest.y, chest.floor)
                .ok_or("scroll tile")?;
            assert_eq!(tile.appearance(ordinal), None);
            j.use_at(chest, ordinal, NothingToUse).await?;
            assert_eq!(carried(j.h, 28650).await?, 0);
            assert_eq!(stage(j.h, isle).await?, Some(1));
            j.seat(beside(scope.position)).await?;
            LIGHT_TEST_TIME
                .scope(0, j.use_at(scope.position, scope.ordinal, Rejected))
                .await?;
            assert_eq!(stage(j.h, navigation).await?, None);
            j.seat(beside(heap)).await?;
            let map = j.owner.bundle_map().ok_or("world")?;
            let tile = map
                .overlay
                .base()
                .tile(heap.x, heap.y, heap.floor)
                .ok_or("rubbish")?;
            let index = super::qc_pinned_world::ordinal(tile, appearance, None)?;
            assert_eq!(carried(j.h, 28707).await?, 0);
            j.use_at(heap, index, Committed).await?;
            assert_eq!(carried(j.h, 28707).await?, 1);
            j.use_at(heap, index, NothingToUse).await?;
            assert_eq!(carried(j.h, 28707).await?, 1);
            j.seat(beside(raft)).await?;
            j.step(East).await?;
            assert_eq!(stage(j.h, navigation).await?, Some(2));
            assert_eq!(carried(j.h, 28707).await?, 0);
            j.seat(beside(scope.position)).await?;
            let noon = 720 * crate::world_clock::TIBIAN_MINUTE_MS;
            LIGHT_TEST_TIME
                .scope(noon, j.use_at(scope.position, scope.ordinal, Rejected))
                .await?;
            assert_eq!(stage(j.h, navigation).await?, Some(2));
            LIGHT_TEST_TIME
                .scope(0, j.use_at(scope.position, scope.ordinal, Committed))
                .await?;
            assert_eq!(stage(j.h, navigation).await?, Some(3));
            j.seat(beside(raft)).await?;
            j.step(East).await?;
            assert_eq!(j.position().await?, landing);
            assert_eq!(stage(j.h, isle).await?, Some(3));
            j.seat(beside(home)).await?;
            assert_eq!(
                j.talk(dedoras, &["hi", "isle"]).await?,
                NpcIntentDisposition::Ok
            );
            assert_eq!(stage(j.h, isle).await?, Some(4));
            let entry = callback("secret-library/scythe-entry")?;
            assert_eq!(stage(j.h, &entry.storage[0].track).await?, Some(1));
            Ok(())
        },
    )
}
