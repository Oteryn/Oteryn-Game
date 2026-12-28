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
                    // The storage planner refuses MapMark. Verify atomic refusal on retry.
                    for id in [26, 27] {
                        talk_expecting(owner, player, palimuth, id, "mission", Rejected).await?;
                        assert_eq!(stage(h, line).await?, Some(4));
                        assert_eq!(stage(h, mission).await?, None);
                        let marks: i64 = sqlx::query_scalar(
                            "SELECT count(*) FROM game_character_quest_map_marks",
                        )
                        .fetch_one(&h.pool)
                        .await?;
                        assert_eq!(marks, 0);
                    }
                    eprintln!(
                        "POSTGRES_EXECUTED Yalahar rank gate, refused honey exchange, Palimuth 3 -> 4 and atomic assignment refusal"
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
