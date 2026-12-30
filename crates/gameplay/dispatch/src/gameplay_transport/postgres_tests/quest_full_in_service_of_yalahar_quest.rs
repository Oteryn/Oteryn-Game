//! Fandom, In Service of Yalahar Quest/Spoiler, Searoutes and Something Rotten.
//! Start in Yalahar. Wyrdin's return trip and Karith's trades are optional.
//! Crystal 201189f8 palimuth.lua:61-94,263-276 requires all four sewer flags.
use super::{
    TestResult,
    classic_quests_fixtures::{install, talk, talk_expecting},
    m39_bone_journey_fixtures::{carried, stage},
    qengine_rewards_fixtures::talk_outcome,
    quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario},
};
use oteryn_gameplay_quests::quest::npc_rules::NpcRuleDocument;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected;
use std::time::Instant;

fn start() -> TestResult<Position> {
    let placements: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/npc-placements/placements-00500-00999.json"
    ))?;
    let npc = placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|row| &row["declaration"])
        .find(|row| row["npc"] == "oteryn:npc.palimuth")
        .ok_or("Palimuth")?;
    let cell = &npc["cell"];
    Ok(Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value::<u16>(cell["y"].clone())? - 1,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    })
}

#[test]
fn searoutes_and_palimuth_sewer_assignment() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = "yalahar-searoutes-and-sewers";
    let started = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        || {
            quest_npc_scenario(start()?, Some(80), true, 16, |owner, player, h| {
                Box::pin(async move {
                    let rules: NpcRuleDocument = serde_json::from_str(include_str!(
                        "../../../../../../content/dialogues/quest-rules/quest-batch3-a-in_service_of_yalahar.json"
                    ))?;

                    let track = |suffix: &str| {
                        rules
                            .tracks
                            .iter()
                            .map(|row| row.key.as_str())
                            .find(|key| key.ends_with(suffix))
                            .ok_or("missing Yalahar track")
                    };
                    let line = track("/questline")?;
                    let mission = track("/mission01")?;
                    let counter = track("/towns_counter")?;
                    let [palimuth, karith, wyrdin] = install(
                        owner,
                        player,
                        [
                            "oteryn:npc.palimuth",
                            "oteryn:npc.karith",
                            "oteryn:npc.wyrdin",
                        ],
                    )
                    .await?;
                    // No Explorer Society rank. The academy must not issue the notes errand.
                    talk(owner, player, wyrdin, 1, "hi").await?;
                    talk_outcome(owner, player, wyrdin, 2, "mission").await?;
                    assert_eq!(stage(h, track("/the_way_to_yalahar")?).await?, None);
                    talk(owner, player, wyrdin, 3, "bye").await?;

                    // The first trade in the Fandom transcript uses Darashian sand wasp honey.
                    let fence = owner
                        .current_quest_fence(player.game_session_id)
                        .await
                        .map_err(|_| "quest fence")?
                        .ok_or("quest fence")?;
                    talk(owner, player, karith, 4, "hi").await?;
                    let offer = talk(owner, player, karith, 5, "passage").await?;
                    assert!(
                        offer.iter().any(|text| text.contains("at least five")),
                        "{offer:?}"
                    );
                    input_item(
                        owner,
                        fence.item_fence(),
                        &Offering {
                            position: start()?,
                            item: "oteryn:item.tibia.i8760".into(),
                            count: 1,
                        },
                        80,
                        true,
                    )
                    .await?;
                    let offer = talk(owner, player, karith, 6, "darashia").await?;
                    assert!(
                        offer.iter().any(|text| text.contains("pile of huts")),
                        "{offer:?}"
                    );
                    let before = stage(h, counter).await?;
                    assert_eq!(carried(h, 8760).await?, 1);
                    // item_exchange.rs rejects the mixed money and item programme.
                    talk_expecting(owner, player, karith, 7, "yes", Rejected).await?;
                    assert_eq!(carried(h, 8760).await?, 1);
                    assert_eq!(stage(h, track("/darashia")?).await?, None);
                    assert_eq!(stage(h, counter).await?, before);
                    talk(owner, player, karith, 8, "bye").await?;

                    assert_eq!(stage(h, line).await?, None);
                    talk(owner, player, palimuth, 23, "hi").await?;
                    let invitation = talk(owner, player, palimuth, 24, "mission").await?;
                    assert!(
                        invitation.iter().any(|text| text.contains("assist us")),
                        "{invitation:?}"
                    );
                    assert_eq!(stage(h, line).await?, Some(3));
                    talk(owner, player, palimuth, 25, "yes").await?;
                    assert_eq!(stage(h, line).await?, Some(4));
                    assert_eq!(stage(h, mission).await?, None);
                    // Crystal palimuth.lua:79-91 bundles four marks and both writes.
                    // The marks and both writes commit together; a repeated ask adds nothing.
                    talk(owner, player, palimuth, 26, "mission").await?;
                    assert_eq!(stage(h, line).await?, Some(5));
                    assert_eq!(stage(h, mission).await?, Some(1));
                    let marks: Vec<(i32, i32, i16, String)> = sqlx::query_as(
                        "SELECT x,y,floor,label FROM game_character_quest_map_marks ORDER BY label",
                    )
                    .fetch_all(&h.pool)
                    .await?;
                    assert_eq!(marks.len(), 4, "{marks:?}");
                    assert_eq!(marks[0], (32823, 31161, -8, "Sewer Problem 1".to_owned()));
                    assert_eq!(marks[1], (32795, 31152, -8, "Sewer Problem 2".to_owned()));
                    eprintln!(
                        "POSTGRES_EXECUTED Yalahar rank gate, refused honey exchange, Palimuth 3 -> 5 and four map marks"
                    );
                    Ok(())
                })
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

// Fandom, Wyrdin's Apprentice/Transcripts, Access to Yalahar. Stage both NPCs
// beside the player in Yalahar to exercise the handoff without simulating a sail.
#[test]
fn free_account_apprentice_password_and_research_notes() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "yalahar-apprentice",
        256 << 20,
        || {
            quest_npc_scenario(start()?, Some(80), false, 16, |owner, player, h| {
                Box::pin(async move {
                    let [apprentice, timothy] = install(
                        owner,
                        player,
                        ["oteryn:npc.wyrdins_apprentice", "oteryn:npc.timothy"],
                    )
                    .await?;
                    let password =
                        "oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/whizzkid";
                    let way =
                        "oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/the_way_to_yalahar";
                    // Carry exactly two platinum and fifty gold coins for the one-time fee.
                    for (id, count, ordinal) in [(3035, 2, 81), (3031, 50, 82)] {
                        let fence = owner
                            .current_quest_fence(player.game_session_id)
                            .await
                            .map_err(|_| "quest fence")?
                            .ok_or("quest fence")?;
                        input_item(
                            owner,
                            fence.item_fence(),
                            &Offering {
                                position: start()?,
                                item: format!("oteryn:item.tibia.i{id}"),
                                count,
                            },
                            ordinal,
                            true,
                        )
                        .await?;
                        assert_eq!(carried(h, id).await?, i64::from(count));
                    }
                    talk(owner, player, apprentice, 1, "hi").await?;
                    talk(owner, player, apprentice, 2, "yalahar").await?;
                    let price = talk(owner, player, apprentice, 3, "yes").await?;
                    assert!(
                        price.iter().any(|line| line.contains("250 gold")),
                        "{price:?}"
                    );
                    // The talk may store the unset track as 0; only 1 knows the password.
                    assert_eq!(stage(h, password).await?.unwrap_or(0), 0);
                    let receipt = talk(owner, player, apprentice, 4, "yes").await?;
                    assert!(
                        receipt.iter().any(|line| line.contains("whizzkid")),
                        "{receipt:?}"
                    );
                    assert_eq!(carried(h, 3035).await?, 0);
                    assert_eq!(carried(h, 3031).await?, 0);
                    assert_eq!(stage(h, password).await?, Some(1));
                    assert_eq!(stage(h, way).await?, Some(1));
                    talk(owner, player, apprentice, 5, "bye").await?;
                    talk(owner, player, timothy, 6, "hi").await?;
                    talk(owner, player, timothy, 7, "research notes").await?;
                    talk(owner, player, timothy, 8, "yes").await?;
                    assert_eq!(stage(h, way).await?, Some(2));
                    assert_eq!(carried(h, 9171).await?, 1);
                    Ok(())
                })
            })
        },
    )
}
