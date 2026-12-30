//! Premium and travel between regions are prepared. All Visitor progress and
//! the notes come from game commands against the published world placements.
use super::TestResult;
use super::fixture::debug;
use super::the_way_of_the_monk_journey_fixtures::{self as journey, Journey};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::{
    npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent,
        decode_npc_intent_result, encode_npc_talk_intent,
    },
    quest_log::{QuestLogQuery, QuestLogView},
    world_object::{
        UseDisposition::{Committed, Rejected},
        UseIntent, UseTarget, encode_item_use_intent,
    },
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
    // movements_shortcut.lua:12 finishes Visitor alone. Guardian credit
    // and the book collection are independent of unlocking this shortcut.
    assert_eq!(line.missions[0].done, mission["end_value"] == value);
    assert!(
        !line.completed,
        "Visitor alone cannot complete Liquid Black"
    );
    Ok(())
}

async fn read_notes(j: &mut Journey<'_, '_, '_>, item: &str) -> TestResult {
    let notes = j
        .owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|index| index.definition_ref("Item", item, "definition-r1"))
        .ok_or("notes definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(notes),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    j.advance_clock(2)?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange(
        &j.owner,
        j.admitted,
        j.admitted.continuity.next_command_id,
        &payload,
        Some(notes),
    )
    .await?;
    j.admitted = next;
    assert_eq!(disposition, Committed);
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
            read_notes(j, &notes[0].0).await?;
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
            // Reopen after the interrupted conversation. Keep all three answers on
            // one connection and separate the greeting from the four mission intents.
            j.advance_clock(2)?;
            let first = j.admitted.continuity.next_command_id;
            let commands = ["hi", facts.machine_word, yes, yes, yes]
                .into_iter()
                .enumerate()
                .map(|(offset, text)| {
                    let payload = encode_npc_talk_intent(&NpcTalkIntent {
                        npc_actor: inventor,
                        text: text.into(),
                    })
                    .map_err(debug)?;
                    Ok((
                        first + u64::try_from(offset)?,
                        COMMAND_TYPE_NPC_TALK_INTENT,
                        payload,
                    ))
                })
                .collect::<TestResult<Vec<_>>>()?;
            super::questl2_fixture::wire_sequence_observed(
                &j.owner,
                &mut j.admitted,
                commands,
                async |index, payload: &[u8]| {
                    assert_eq!(
                        decode_npc_intent_result(payload).map_err(debug)?,
                        NpcIntentDisposition::Ok,
                        "Spectulus intent {index}"
                    );
                    if index == 0 {
                        tokio::time::sleep(std::time::Duration::from_micros(
                            oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS,
                        ))
                        .await;
                    }
                    Ok(())
                },
            )
            .await?;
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
            let expected = j.journal().await?.ok_or("Visitor log after return")?;
            let QuestLogView::Line(line) = super::full_world_support::journey_log(
                &j.owner,
                &mut j.admitted,
                QuestLogQuery::Quest {
                    quest_index: expected.index,
                },
            )
            .await?
            else {
                return Err("missing Liquid Black quest line".into());
            };
            assert_eq!(line.quest_index, expected.index);
            assert!(!line.completed);
            assert_eq!(line.missions.len(), 1);
            let visitor = &line.missions[0];
            assert!(visitor.done);
            assert_eq!(visitor.mission_index, expected.missions[0].index);
            assert_eq!(visitor.name, expected.missions[0].name);
            assert_eq!(visitor.text, expected.missions[0].text);
            Ok(())
        },
    )
}
