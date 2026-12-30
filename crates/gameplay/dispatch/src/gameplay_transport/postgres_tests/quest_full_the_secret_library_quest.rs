//! High and Dry. Only unrelated travel, level, premium and fare funds are prepared.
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
    world_spatial::StepDirection::{East, North},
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
    let ordinal: u8 = serde_json::from_value(scroll["ordinal"].clone())?;
    let native = serde_json::from_value::<u16>(scroll["native_appearance"].clone())?;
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
    let passage: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/services/travel/r4_secret_library.json"
    ))?;
    let captain = passage["npc"].as_str().ok_or("captain")?;
    let port = position(
        &super::npc_placement_fixtures::published(captain)?.ok_or("captain placement")?["cell"],
    )?;
    let wreck = position(&passage["islands"][0])?;
    let fare = passage["destinations"][0]["gold"].as_i64().ok_or("fare")?;
    let town = passage["destinations"][0]["name"]
        .as_str()
        .ok_or("town")?
        .to_owned();
    let captain = captain.to_owned();
    let areas = [
        home,
        port,
        wreck,
        chest,
        heap,
        raft,
        scope.position,
        landing,
    ]
    .map(|p| (p.x, p.y));
    journey::run(
        "dedoras_high_and_dry_postgres",
        library.quest,
        areas.to_vec(),
        async move |j| {
            super::questpc8_secret_library_fixtures::raise_level(&j.owner, &j.admitted, 250, 201)
                .await?;
            let [dedoras, charles] = super::questl2_fixture::install_at(
                &j.owner,
                &j.admitted,
                [npc, &captain],
                [home, port],
            )
            .await?;
            let beside = |p: Position| Position { x: p.x - 1, ..p };
            let navigation = &boat.storage[0].track;
            let isle = &boat.storage[1].track;
            j.seat(beside(home)).await?;
            assert_eq!(
                j.talk(dedoras, &["hi", "search", "isle"]).await?,
                NpcIntentDisposition::Ok
            );
            assert_eq!(stage(j.h, isle).await?, Some(1));
            j.seat(beside(port)).await?;
            let request = ["hi", "shortcut", "yes", town.as_str()];
            let pool = j.h.pool.clone();
            let receipts = || {
                sqlx::query_scalar::<_, i64>(
                "SELECT coalesce(sum(fare_gold_units),0)::bigint FROM game_newhaven_travel_receipts"
            ).fetch_one(&pool)
            };
            j.talk(charles, &request).await?;
            assert_eq!(j.position().await?, beside(port));
            assert_eq!(receipts().await?, 0);
            let mut funds = j.h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *funds)
                .await?;
            super::npc_paid_travel_fixtures::seed_bank(&mut funds).await?;
            funds.commit().await?;
            j.talk(charles, &request).await?;
            assert_eq!(j.position().await?, wreck);
            assert_eq!(receipts().await?, fare);
            j.talk(charles, &[&town]).await?;
            assert_eq!(receipts().await?, fare);
            j.seat(beside(chest)).await?;
            assert_eq!(carried(j.h, 28650).await?, 0);
            // An absent adjacent ordinal cannot redeem the native placement alias.
            let tile = j
                .owner
                .bundle_map()
                .ok_or("world")?
                .overlay
                .base()
                .tile(chest.x, chest.y, chest.floor)
                .ok_or("scroll tile")?;
            let absent = ordinal.checked_add(1).ok_or("chest ordinal")?;
            assert_eq!(tile.appearance(absent), None);
            assert_eq!(tile.appearance(ordinal), Some(native));
            j.use_at(chest, absent, NothingToUse).await?;
            assert_eq!(carried(j.h, 28650).await?, 0);
            j.use_at(chest, ordinal, Committed).await?;
            assert_eq!(carried(j.h, 28650).await?, 1);
            j.use_at(chest, ordinal, NothingToUse).await?;
            assert_eq!(carried(j.h, 28650).await?, 1);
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

#[test]
fn secondary_island_turtle_paid_step_expires_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let config: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/services/travel/r4_secret_library.json"
    ))?;
    let turtle = &config["turtle"];
    let crossing = position(&turtle["from"])?;
    let destination = position(&turtle["to"])?;
    let item = turtle["food"].as_str().ok_or("turtle food")?.to_owned();
    let food = item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("food ID")?
        .parse()?;
    let seconds = turtle["seconds"].as_i64().ok_or("feeding duration")?;
    let npc = "oteryn:npc.dedoras";
    let site = super::npc_placement_fixtures::published(npc)?.ok_or("Dedoras")?;
    let home = position(&site["cell"])?;
    let start = Position {
        y: crossing.y + 1,
        ..crossing
    };
    journey::run(
        "secondary_island_turtle_paid_step_expires_postgres",
        "oteryn:quest.the_secret_library_quest",
        [home, crossing, destination].map(|p| (p.x, p.y)).to_vec(),
        async move |j| {
            super::questpc8_secret_library_fixtures::raise_level(&j.owner, &j.admitted, 250, 201)
                .await?;
            let [dedoras] =
                super::questl2_fixture::install_at(&j.owner, &j.admitted, [npc], [home]).await?;
            j.seat(Position {
                x: home.x - 1,
                ..home
            })
            .await?;
            assert_eq!(
                j.talk(dedoras, &["hi", "search", "isle"]).await?,
                NpcIntentDisposition::Ok
            );
            j.seat(start).await?;
            j.step(North).await?;
            assert_eq!(j.position().await?, start, "hungry turtle");
            super::worn_gear_fixtures::seed_in_the_backpack(j.h, &[(92, &item, 30)]).await?;
            assert_eq!(carried(j.h, food).await?, 1);
            let id = j.admitted.continuity.next_command_id;
            j.step(North).await?;
            assert_eq!(j.position().await?, destination);
            assert_eq!(carried(j.h, food).await?, 0);
            let pool = j.h.pool.clone();
            let lease = || {
                sqlx::query_as::<_, (i64, i64)>(
                    "SELECT opened_ms, expires_ms FROM game_quest_passage_windows",
                )
                .fetch_one(&pool)
            };
            let paid = lease().await?;
            assert_eq!(paid.1 - paid.0, seconds * 1000);
            super::m01b_explore_fixtures::koshei::step(&mut j.owner, &mut j.admitted, id, North)
                .await?;
            assert_eq!(lease().await?, paid);
            j.seat(start).await?;
            j.step(North).await?;
            assert_eq!(j.position().await?, destination);
            assert_eq!(lease().await?, paid);
            sqlx::query("UPDATE game_quest_passage_windows SET opened_ms=1, expires_ms=2")
                .execute(&pool)
                .await?;
            j.seat(start).await?;
            j.step(North).await?;
            assert_eq!(j.position().await?, start, "expired crossing");
            Ok(())
        },
    )
}
