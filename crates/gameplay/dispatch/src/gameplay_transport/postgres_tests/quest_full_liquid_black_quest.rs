//! Premium and travel between regions are prepared. All Visitor progress and
//! the notes come from game commands against the published world placements.
use super::TestResult;
use super::the_way_of_the_monk_journey_fixtures::{self as journey, Journey};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::UseDisposition::{Committed, Rejected},
    world_spatial::StepDirection::{North, South},
};

#[derive(serde::Deserialize)]
struct Facts<'a> {
    liquid_black_quest: &'a str,
    scrutinon: &'a str,
    spectulus: &'a str,
    quirefang_word: &'a str,
    visitor_word: &'a str,
    machine_word: &'a str,
    yes_word: &'a str,
}

fn placement(key: &str) -> TestResult<Position> {
    let row = super::npc_placement_fixtures::published(key)?.ok_or("published NPC")?;
    let mut p: Position = serde_json::from_value(row["cell"].clone())?;
    p.floor = -p.floor;
    Ok(p)
}

async fn stage(j: &Journey<'_, '_, '_>, value: i64) -> TestResult {
    let data: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/journals/r4_liquid_black.json"
    )))?;
    let mission = &data["journals"][0]["missions"][0];
    let expected = mission["stages"]
        .as_array()
        .ok_or("Visitor stages")?
        .iter()
        .find(|row| row["value"] == value)
        .ok_or("Visitor stage")?;
    let line = j.journal().await?.ok_or("Visitor log")?;
    assert_eq!(line.missions.len(), 1);
    assert_eq!(mission["name"], line.missions[0].name);
    assert_eq!(expected["text"], line.missions[0].text);
    assert_eq!(line.completed, mission["end_value"] == value);
    Ok(())
}

#[test]
fn liquid_black_visitor_unlocks_the_fiehonja_shortcut() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let facts: Facts<'static> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/mechanic-facts/liquid-black.json"
    )))?;
    let quest = facts.liquid_black_quest;
    let scrutinon = placement(facts.scrutinon)?;
    let spectulus = placement(facts.spectulus)?;
    let state = load_embedded_quest_state("content-1").map_err(super::fixture::debug)?;
    let callbacks = world_callbacks::resolved_callbacks(state.catalogue())?;
    let find = |suffix: &str| {
        callbacks
            .iter()
            .find(|row| row.quest == quest && row.key.ends_with(suffix))
            .ok_or("Liquid Black callback")
    };
    let site = |suffix: &str| {
        find(suffix)?
            .selector
            .native
            .clone()
            .ok_or("native placement")
    };
    let chest = site("liquid-black-coordinates-notes")?;
    let reward = find("liquid-black-coordinates-notes")?
        .item_reward
        .as_ref()
        .ok_or("notes")?;
    let notes = vec![(reward.item.clone(), i64::from(reward.count))];
    let chair = site("liquid-black-spectulus-chair")?;
    let stairs = site("liquid-black-stairs-33511")?.position;
    let exit = site("liquid-black-shortcut")?.position;
    let entry = site("authored-liquid-black-quick-access")?.position;
    let destination = |suffix: &str| find(suffix)?.teleport.ok_or("teleport destination");
    let tower = destination("liquid-black-spectulus-chair")?;
    let lower = destination("liquid-black-stairs-33511")?;
    let beach = destination("liquid-black-shortcut")?;
    let statue = destination("authored-liquid-black-quick-access")?;
    let areas = [
        scrutinon,
        spectulus,
        chest.position,
        chair.position,
        stairs,
        exit,
        entry,
        tower,
        lower,
        beach,
        statue,
    ]
    .map(|p| (p.x, p.y));
    journey::run(
        "liquid_black_visitor_unlocks_the_fiehonja_shortcut",
        quest,
        areas.to_vec(),
        async move |j| {
            let [guide, inventor] = super::questl2_fixture::install_at(
                &j.owner,
                &j.admitted,
                [facts.scrutinon, facts.spectulus],
                [scrutinon, spectulus],
            )
            .await?;
            assert!(j.journal().await?.is_none());
            assert!(j.inventory().await?.is_empty());
            j.seat(Position {
                y: scrutinon.y + 1,
                ..scrutinon
            })
            .await?;
            assert_eq!(
                j.talk(guide, &["hi", facts.quirefang_word, facts.visitor_word])
                    .await?,
                NpcIntentDisposition::Ok
            );
            stage(j, 1).await?;

            // Crystal movements_ladder.lua returns an unequipped player to the approach.
            let approach = Position {
                y: stairs.y - 1,
                ..stairs
            };
            j.seat(approach).await?;
            j.step(South).await?;
            assert_eq!(j.position().await?, approach);
            stage(j, 1).await?;
            assert!(j.inventory().await?.is_empty());

            // The machine cannot be used before acquiring the notes.
            let cave = Position {
                x: chair.position.x + 1,
                y: chair.position.y + 1,
                ..chair.position
            };
            j.seat(cave).await?;
            j.use_at(chair.position, chair.ordinal, Rejected).await?;
            assert_eq!(j.position().await?, cave);
            stage(j, 1).await?;
            j.use_at(chest.position, chest.ordinal, Committed).await?;
            stage(j, 2).await?;
            assert_eq!(j.inventory().await?, notes);
            j.use_at(chest.position, chest.ordinal, Rejected).await?;
            assert_eq!(j.inventory().await?, notes);
            stage(j, 2).await?;
            j.use_at(chair.position, chair.ordinal, Committed).await?;
            assert_eq!(j.position().await?, tower);
            stage(j, 3).await?;

            let yes = facts.yes_word;
            assert_eq!(
                j.talk(inventor, &["hi", facts.machine_word, yes, yes])
                    .await?,
                NpcIntentDisposition::Ok
            );
            stage(j, 3).await?;
            // Each talk opens a new conversation, so the third yes needs the first two again.
            assert_eq!(
                j.talk(inventor, &["hi", facts.machine_word, yes, yes, yes])
                    .await?,
                NpcIntentDisposition::Ok
            );
            stage(j, 4).await?;
            j.seat(approach).await?;
            j.step(South).await?;
            assert_eq!(j.position().await?, lower);
            stage(j, 4).await?;
            j.seat(Position {
                y: exit.y + 1,
                ..exit
            })
            .await?;
            j.step(North).await?;
            assert_eq!(j.position().await?, beach);
            stage(j, 5).await?;
            j.step(North).await?;
            assert_eq!(
                j.position().await?,
                Position {
                    y: entry.y + 1,
                    ..entry
                }
            );
            j.step(North).await?;
            assert_eq!(j.position().await?, statue);
            stage(j, 5).await?;
            j.assert_completed_log_on_wire().await
        },
    )
}
