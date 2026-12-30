//! Fandom /Spoiler, Joining the Explorers and Missions for a Novice.
//! Take the mine pickaxe alternative to Uzgod's errand. The existing field
//! course covers the brooch route, which selects a different ice callback.
use super::{
    TestResult,
    classic_quests_fixtures::{install, talk, talk_expecting},
    m39_bone_journey_fixtures::{carried, stage},
    quest_world_callbacks_fixtures::{input_item, scenario::quest_npc_scenario},
};
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition::Rejected;
use std::time::Instant;

const ANGUS: &str = "oteryn:npc.angus";

fn approach() -> TestResult<Position> {
    let placements: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/npc-placements/placements-00000-00055.json"
    ))?;
    let npc = placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|row| &row["declaration"])
        .find(|row| row["npc"] == ANGUS)
        .ok_or("Angus")?;
    let cell = &npc["cell"];
    Ok(Position {
        x: serde_json::from_value(cell["x"].clone())?,
        y: serde_json::from_value::<u16>(cell["y"].clone())? - 1,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    })
}

#[test]
fn explorer_society_mine_pickaxe_to_novice_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = "explorer-society-mine-pickaxe";
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        || {
            quest_npc_scenario(approach()?, Some(80), true, 16, |owner, player, h| {
                Box::pin(async move {
                    let bindings: serde_json::Value = serde_json::from_str(include_str!(
                        "../../../../../../content/quests/authored-bindings/the-explorer-society.json"
                    ))?;
                    let tracks = bindings["quests"][0]["tracks"]
                        .as_array()
                        .ok_or("Society tracks")?;
                    let track = |suffix: &str| {
                        tracks
                            .iter()
                            .filter_map(|row| row["key"].as_str())
                            .find(|key| key.ends_with(suffix))
                            .ok_or("mission track")
                    };
                    let joining = track("/joining_the_explorers")?;
                    let line = track("/quest_line")?;
                    let ice = track("/the_ice_delivery")?;
                    let plants = track("/the_plant_collection")?;
                    let [angus] = install(owner, player, [ANGUS]).await?;
                    talk(owner, player, angus, 1, "hi").await?;
                    talk_expecting(owner, player, angus, 2, "plant collection", Rejected).await?;
                    assert_eq!(stage(h, plants).await?, None);
                    assert_eq!(carried(h, 4867).await?, 0);
                    let question = talk(owner, player, angus, 3, "join").await?;
                    assert_eq!(question, ["Do you want to join the explorer society?"]);
                    assert_eq!(stage(h, joining).await?, None);
                    talk(owner, player, angus, 4, "yes").await?;
                    assert_eq!(stage(h, joining).await?, None);
                    talk(owner, player, angus, 5, "yes").await?;
                    assert_eq!(stage(h, joining).await?, Some(1));
                    assert_eq!(stage(h, line).await?, Some(1));
                    talk(owner, player, angus, 6, "pickaxe").await?;
                    talk_expecting(owner, player, angus, 7, "yes", Rejected).await?;
                    assert_eq!(stage(h, joining).await?, Some(1));
                    let fence = owner
                        .current_quest_fence(player.game_session_id)
                        .await
                        .map_err(|_| "quest fence")?
                        .ok_or("quest fence")?;
                    input_item(
                        owner,
                        fence.item_fence(),
                        &Offering {
                            position: approach()?,
                            item: "oteryn:item.tibia.i4845".into(),
                            count: 1,
                        },
                        80,
                        true,
                    )
                    .await?;
                    assert_eq!(carried(h, 4845).await?, 1);
                    // Angus keeps the confirmation open after a missing item.
                    let welcome = talk(owner, player, angus, 8, "yes").await?;
                    assert!(welcome.iter().any(|s| s.contains("Novice")), "{welcome:?}");
                    assert_eq!(carried(h, 4845).await?, 0);
                    assert_eq!(stage(h, joining).await?, Some(5));
                    assert_eq!(stage(h, line).await?, Some(5));
                    let menu = talk(owner, player, angus, 9, "mission").await?;
                    assert_eq!(
                        menu,
                        [
                            "The missions available for your rank are the butterfly hunt, plant collection and ice delivery."
                        ]
                    );
                    talk(owner, player, angus, 10, "ice delivery").await?;
                    talk(owner, player, angus, 11, "yes").await?;
                    assert_eq!(stage(h, ice).await?, Some(6));
                    assert_eq!(stage(h, line).await?, Some(6));
                    assert_eq!(carried(h, 4872).await?, 1);
                    // Angus has no line for this keyword while the ice is out: he stays silent.
                    let silent = talk(owner, player, angus, 12, "ice delivery").await?;
                    assert_eq!(silent, Vec::<String>::new());
                    assert_eq!(stage(h, ice).await?, Some(6));
                    assert_eq!(carried(h, 4872).await?, 1);
                    assert_eq!(carried(h, 9605).await?, 0);
                    // Both optional finds are marketable. Prepare one of each,
                    // then a second skull to distinguish replay from missing input.
                    let callbacks: serde_json::Value = serde_json::from_str(include_str!(
                        "../../../../../../content/quests/npc-callbacks/explorer-society.json"
                    ))?;
                    for (id, item, words, suffix) in [
                        (13, 3207, "skull of ratha", "/ratha-hand-in"),
                        (15, 3208, "giant smithhammer", "/hammer-hand-in"),
                        (17, 3207, "skull of ratha", "/ratha-hand-in"),
                    ] {
                        let row = callbacks["callbacks"]
                            .as_array()
                            .ok_or("Society callbacks")?
                            .iter()
                            .find(|r| {
                                r["npc"] == ANGUS
                                    && r["key"].as_str().is_some_and(|k| k.ends_with(suffix))
                            })
                            .ok_or("optional hand-in")?;
                        let progress =
                            row["storage"][0]["track"].as_str().ok_or("hand-in track")?;
                        let fence = owner
                            .current_quest_fence(player.game_session_id)
                            .await
                            .map_err(|_| "quest fence")?
                            .ok_or("quest fence")?;
                        input_item(
                            owner,
                            fence.item_fence(),
                            &Offering {
                                position: approach()?,
                                item: format!("oteryn:item.tibia.i{item}"),
                                count: 1,
                            },
                            80 + id,
                            true,
                        )
                        .await?;
                        assert_eq!(carried(h, item).await?, 1);
                        if id == 17 {
                            // Speech succeeds, but Angus offers no repeat transaction.
                            let receipts = "SELECT count(*) FROM game_character_quest_receipts";
                            let before: i64 =
                                sqlx::query_scalar(receipts).fetch_one(&h.pool).await?;
                            let reply = talk(owner, player, angus, id, words).await?;
                            assert!(reply.is_empty(), "second skull offer {reply:?}");
                            let after: i64 =
                                sqlx::query_scalar(receipts).fetch_one(&h.pool).await?;
                            assert_eq!(after, before);
                            assert_eq!(carried(h, item).await?, 1);
                        } else {
                            talk(owner, player, angus, id, words).await?;
                            talk(owner, player, angus, id + 1, "yes").await?;
                            assert_eq!(carried(h, item).await?, 0);
                        }
                        assert_eq!(stage(h, progress).await?, Some(2));
                        assert_eq!(carried(h, 3035).await?, 2);
                        assert_eq!(carried(h, 3031).await?, 50);
                        assert_eq!(stage(h, line).await?, Some(6));
                    }
                    // Collect both kits before finishing either mission or cutting the ice.
                    for (cmd, keyword, tool) in
                        [(18, "plant collection", 4867), (20, "butterfly hunt", 4863)]
                    {
                        talk(owner, player, angus, cmd, keyword).await?;
                        talk(owner, player, angus, cmd + 1, "yes").await?;
                        assert_eq!(carried(h, tool).await?, 1);
                    }
                    assert_eq!(stage(h, plants).await?, Some(18));
                    assert_eq!(stage(h, track("/the_butterfly_hunt")?).await?, Some(9));
                    assert_eq!(stage(h, line).await?, Some(18));
                    talk_expecting(owner, player, angus, 22, "plant collection", Rejected).await?;
                    for tool in [4867, 4863, 4872] {
                        assert_eq!(carried(h, tool).await?, 1);
                    }
                    assert_eq!(talk(owner, player, angus, 23, "mission").await?, menu);
                    assert_eq!(stage(h, line).await?, Some(18));
                    eprintln!(
                        "POSTGRES_EXECUTED mine pickaxe, Novice, plant gate, single ice pick, Ratha 250 gp, hammer and refused skull replay"
                    );
                    Ok(())
                })
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}
