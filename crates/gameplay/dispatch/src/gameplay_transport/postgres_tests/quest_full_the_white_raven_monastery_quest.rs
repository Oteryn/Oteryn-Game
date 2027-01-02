//! White Raven slice. Prepare NPCs at their published cells, ten gold and
//! approaches between distant sites. Recover the written diary from the backpack.
use super::{
    TestResult,
    fixture::debug,
    qc_pinned_world::ordinal,
    quest_catalogue_chests_fixtures::cases,
    quest_world_callbacks_fixtures::callback,
    the_way_of_the_monk_journey_fixtures::{self, Journey},
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition::{Ok as Accepted, Rejected},
    world_object::UseDisposition::{Committed, Locked, NothingToUse},
    world_spatial::StepDirection::{East, North},
};
use serde_json::Value;
use std::sync::OnceLock;

const NPCS: [&str; 2] = ["oteryn:npc.dalbrect", "oteryn:npc.costello"];
const SWITCHES: [&str; 2] = ["banshees-first-switch-30011", "banshees-first-switch-30010"];

fn south(p: Position) -> Position {
    Position { y: p.y + 1, ..p }
}

fn west(p: Position) -> Position {
    Position { x: p.x - 1, ..p }
}

fn cell(row: &Value) -> TestResult<Position> {
    #[derive(serde::Deserialize)]
    struct Cell {
        x: u16,
        y: u16,
        floor: i8,
    }
    let Cell { x, y, floor } = serde_json::from_value(row.clone())?;
    Ok(Position {
        x,
        y,
        floor: -floor,
    })
}

#[test]
fn white_raven_ghostlands_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let diary = callback("white-raven-monks-diary")?;
    static QUEST: OnceLock<String> = OnceLock::new();
    let quest = QUEST.get_or_init(|| diary.quest);
    let corpse = diary.selector.native.ok_or("diary corpse")?;
    let brooch = cases()?
        .into_iter()
        .find(|c| c.claim.ends_with(".family_brooch.brooch"))
        .ok_or("brooch")?;
    let (x, y, floor) = brooch.position;
    let coffin = Position { x, y, floor };
    let placements: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00000-00055.json"
    )))?;
    let site = |npc: &str| -> TestResult<Position> {
        let row = placements["records"]
            .as_array()
            .ok_or("NPCs")?
            .iter()
            .find(|r| r["declaration"]["npc"] == npc)
            .ok_or("NPC placement")?;
        cell(&row["declaration"]["cell"])
    };
    let fisher = site(NPCS[0])?;
    let abbot = site(NPCS[1])?;
    let bindings: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/world-authoring/samples/quest-door-bindings.json"
    )))?;
    let gate = bindings["bindings"]
        .as_array()
        .ok_or("doors")?
        .iter()
        .find(|r| r["action"] == 10137 && r["position"][1] == abbot.y)
        .ok_or("crypt door")?;
    let (x, y, z): (u16, u16, i8) = serde_json::from_value(gate["position"].clone())?;
    let door = Position { x, y, floor: -z };
    let routes: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../content/src/content/npc_catalogue/travel_routes.json"
    )))?;
    let route = routes
        .as_array()
        .ok_or("routes")?
        .iter()
        .find(|r| r["key"] == "oteryn:service.travel.dalbrect/isle_of_kings")
        .ok_or("passage")?;
    assert_eq!(route["price"], 10);
    assert_eq!(route["premium"], false);
    let landing = cell(route)?;
    let mut areas = vec![fisher, abbot, coffin, door, corpse.position, landing];
    for name in SWITCHES {
        areas.push(callback(name)?.selector.position.ok_or("lever")?);
    }
    the_way_of_the_monk_journey_fixtures::run(
        "white_raven_ghostlands_slice",
        quest,
        areas.iter().map(|p| (p.x, p.y)).collect(),
        async move |j| {
            let [dalbrect, costello] =
                super::questl2_fixture::install_at(&j.owner, &j.admitted, NPCS, [fisher, abbot])
                    .await?;
            assert!(j.journal().await?.is_none());
            assert!(j.inventory().await?.is_empty());
            j.seat(west(coffin)).await?;
            let tile = j
                .owner
                .bundle_map()
                .ok_or("map")?
                .overlay
                .base()
                .tile(coffin.x, coffin.y, coffin.floor)
                .ok_or("coffin")?;
            let index = ordinal(tile, brooch.appearance, None)?;
            j.use_at(coffin, index, Committed).await?;
            assert_eq!(j.claim_keys().await?, [brooch.claim]);
            assert_eq!(
                j.inventory().await?,
                [("oteryn:item.tibia.i3205".to_owned(), 1)]
            );
            j.use_at(coffin, index, NothingToUse).await?;
            j.seat(south(fisher)).await?;
            assert_eq!(
                j.talk(dalbrect, &["hi", "brooch", "yes", "yes"]).await?,
                Accepted
            );
            assert!(j.inventory().await?.is_empty());
            let log = j.journal().await?.ok_or("friendship")?;
            assert!(!log.completed);
            assert_eq!(log.missions.len(), 1);
            assert!(log.missions[0].done);
            j.talk(dalbrect, &["hi", "passage", "yes"]).await?;
            assert_eq!(j.position().await?, south(fisher));
            let fence = j
                .owner
                .current_quest_fence(j.admitted.game_session_id)
                .await
                .map_err(debug)?
                .ok_or("fence")?;
            super::quest_world_callbacks_fixtures::input_item(
                &j.owner,
                fence.item_fence(),
                &Offering {
                    position: south(fisher),
                    item: "oteryn:item.tibia.i3031".into(),
                    count: 10,
                },
                19001,
                true,
            )
            .await?;
            assert_eq!(j.talk(dalbrect, &["hi", "passage", "yes"]).await?, Accepted);
            assert_eq!(j.position().await?, landing);
            assert!(j.inventory().await?.is_empty());
            let threshold = Position {
                x: door.x + 1,
                ..door
            };
            j.seat(threshold).await?;
            j.use_at(door, 1, Locked).await?;
            j.seat(south(abbot)).await?;
            assert_eq!(j.talk(costello, &["hi", "fugio", "yes"]).await?, Accepted);
            investigation(j, false).await?;
            // Without the diary the abbot answers "Uhm, as you wish." and nothing changes.
            assert_eq!(j.talk(costello, &["hi", "diary", "yes"]).await?, Accepted);
            assert!(j.inventory().await?.is_empty());
            investigation(j, false).await?;
            j.seat(threshold).await?;
            j.use_at(door, 1, Committed).await?;
            let outside = open_walls(j).await?;
            j.seat(west(corpse.position)).await?;
            j.use_at(corpse.position, corpse.ordinal, Committed).await?;
            assert_eq!(
                j.inventory().await?,
                [("oteryn:item.tibia.i2854".to_owned(), 1)]
            );
            investigation(j, false).await?;
            // Crystal startup/tables/teleport.lua:701-706, exit 38014.
            let exits: Value = serde_json::from_str(include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/transitions/teleports-00000-00499.json"
            )))?;
            let exit = exits["records"]
                .as_array()
                .ok_or("transitions")?
                .iter()
                .map(|r| &r["declaration"])
                .find(|r| cell(&r["to"]).ok() == Some(outside))
                .ok_or("Ghostlands exit")?;
            j.seat(west(cell(&exit["from"])?)).await?;
            j.advance_clock(2)?;
            j.step(East).await?;
            assert_eq!(j.position().await?, outside);
            j.seat(south(abbot)).await?;
            j.check_monks_pack(false).await?;
            assert_eq!(j.talk(costello, &["hi", "diary", "yes"]).await?, Accepted);
            j.check_monks_pack(true).await?;
            let reward = [
                ("oteryn:item.tibia.i2854".to_owned(), 1),
                ("oteryn:item.tibia.i3214".to_owned(), 1),
            ];
            assert_eq!(j.inventory().await?, reward);
            let handed_in = j.journal().await?.ok_or("missing hand-in journal")?;
            assert!(!handed_in.completed);
            assert!(handed_in.missions[1].done);
            j.reconnect().await?;
            assert_eq!(j.talk(costello, &["hi", "diary"]).await?, Accepted);
            investigation(j, true).await?;
            let claims = j.claim_keys().await?;
            assert_eq!(claims.len(), 3, "brooch, diary and Ankh");
            assert!(claims.contains(&diary.key));
            j.reconnect().await?;
            assert_eq!(j.talk(costello, &["hi", "diary", "yes"]).await?, Rejected);
            assert_eq!(j.inventory().await?, reward);
            assert_eq!(j.claim_keys().await?, claims);
            j.check_monks_pack(true).await?;
            j.assert_completed_log_on_wire().await
        },
    )
}

async fn investigation(j: &Journey<'_, '_, '_>, done: bool) -> TestResult {
    let log = j.journal().await?.ok_or("investigation")?;
    assert_eq!(log.completed, done);
    assert_eq!(log.missions.len(), 2);
    assert!(log.missions[0].done);
    assert_eq!(log.missions[1].name, "The Investigation");
    assert_eq!(log.missions[1].done, done);
    Ok(())
}

async fn open_walls(j: &mut Journey<'_, '_, '_>) -> TestResult<Position> {
    let scripts: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/mechanic-tables/r4_the_queen_of_the_banshees.json"
    )))?;
    let mut walls = Vec::new();
    for name in SWITCHES {
        let lever = callback(name)?;
        let target = lever.selector.native.ok_or("switch")?;
        let script = scripts["rows"]
            .as_array()
            .ok_or("scripts")?
            .iter()
            .find(|r| r["on"]["callback"] == lever.key)
            .ok_or("wall script")?;
        let wall: Position =
            serde_json::from_value(script["then"][1]["do"][0]["remove"]["positions"][0].clone())?;
        assert_eq!(script["then"][2]["after_ms"], 100_000);
        let map = j.owner.bundle_map().ok_or("Ghostlands")?;
        let tile = map
            .overlay
            .base()
            .tile(wall.x, wall.y, wall.floor)
            .ok_or("wall")?;
        let key = oteryn_world_bundle::bundle::placement_key(
            wall.floor,
            wall.x,
            wall.y,
            ordinal(tile, 2129, None)?,
        )
        .ok_or("wall key")?;
        assert!(!map.facts.base_hidden(key));
        j.seat(south(target.position)).await?;
        j.use_at(target.position, target.ordinal, Committed).await?;
        walls.push((key, wall));
        let map = j.owner.bundle_map().ok_or("Ghostlands")?;
        assert!(walls.iter().all(|&(k, _)| map.facts.base_hidden(k)));
    }
    let outside = south(walls[1].1);
    j.seat(outside).await?;
    for (_, wall) in walls.into_iter().rev() {
        j.advance_clock(2)?;
        j.step(North).await?;
        assert_eq!(j.position().await?, wall);
    }
    Ok(outside)
}
