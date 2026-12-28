//! Crystal 201189f8 a_sweaty_cyclops.lua:66-149 and uzgod.lua:60-76.
//! Fandom Obsidian Knife Quest/Spoiler: repeatable after twenty hours.
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::Harness;
use super::m39_bone_journey_fixtures::carried;
use super::quest_world_callbacks_fixtures::npc_scenario;
use super::questpc7_friends_fixtures::mint;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use std::time::Instant;

#[test]
fn obsidian_knife_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    // Ordinary NPC staging cell used by orc_king_greeting. Both visits are in reach.
    let at = Position {
        x: 33294,
        y: 31677,
        floor: -15,
    };
    let start = Instant::now();
    let name = "obsidian_knife_quest";
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        name,
        256 << 20,
        move || {
            npc_scenario(at, |owner, admitted, h| {
                Box::pin(journey(owner, admitted, h))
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

async fn stage(h: &Harness, track: &str) -> TestResult<Option<i64>> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(track)
            .fetch_optional(&h.pool)
            .await?,
    )
}

async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let offers: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/npc-offers/qc-programmes.json"
    ))?;
    let steel = offers["offers"]
        .as_array()
        .ok_or("offers")?
        .iter()
        .find(|o| o["keywords"][0] == "uth'lokr" && o["storage"][0]["minimum"] == 1)
        .ok_or("unlocked steel quote")?;
    let track = steel["storage"][0]["track"]
        .as_str()
        .ok_or("favour track")?;
    let exchanges: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/item-exchanges.json"
    ))?;
    let knife = &exchanges["knife"];
    let smith = knife["npc"].as_str().ok_or("knife smith")?;
    let [cyclops, uzgod] = install(
        owner,
        admitted,
        [steel["npc"].as_str().ok_or("cyclops")?, smith],
    )
    .await?;

    // Buy two shields and two lances so even the refused repeat is fully funded.
    for (nonce, item) in [(7101, 3416), (7102, 3313), (7103, 3416), (7104, 3313)] {
        mint(owner, admitted, item, 1, nonce).await?;
    }
    let quote = steel["reply"][0].as_str().ok_or("steel prompt")?;
    talk(owner, admitted, cyclops, 1, "hi").await?;
    assert_eq!(
        talk(owner, admitted, cyclops, 2, "uth'lokr").await?,
        [quote]
    );
    assert_eq!(
        talk(owner, admitted, cyclops, 3, "yes").await?,
        ["Wait. Me work no cheap is. Do favour for me first, yes?"]
    );
    assert_eq!(stage(h, track).await?, None);
    talk(owner, admitted, cyclops, 4, "yes").await?;
    assert_eq!(stage(h, track).await?, Some(0));
    assert_eq!(
        talk(owner, admitted, cyclops, 5, "uth'lokr").await?,
        ["Lil' one bring three bast skirts."]
    );
    talk_expecting(
        owner,
        admitted,
        cyclops,
        6,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(stage(h, track).await?, Some(0));
    assert_eq!(carried(h, 3416).await?, 2);
    assert_eq!(carried(h, 5889).await?, 0);

    for nonce in 7201..=7203 {
        mint(owner, admitted, 3560, 1, nonce).await?;
    }
    talk(owner, admitted, cyclops, 7, "uth'lokr").await?;
    assert_eq!(carried(h, 3560).await?, 3);
    assert_eq!(
        talk(owner, admitted, cyclops, 8, "yes").await?,
        ["Good good! Woman happy will be. Now me happy too and help you."]
    );
    assert_eq!(carried(h, 3560).await?, 0);
    assert_eq!(stage(h, track).await?, Some(1));
    for (id, made) in [(9, 1), (11, 2)] {
        assert_eq!(
            talk(owner, admitted, cyclops, id, "uth'lokr").await?,
            [quote]
        );
        assert_eq!(carried(h, 3416).await?, 3 - made);
        assert_eq!(
            talk(owner, admitted, cyclops, id + 1, "yes").await?,
            ["Cling clang!"]
        );
        assert_eq!(carried(h, 3416).await?, 2 - made);
        assert_eq!(carried(h, 5889).await?, made);
        assert_eq!(stage(h, track).await?, Some(1));
    }

    talk(owner, admitted, uzgod, 13, "hi").await?;
    for (id, keyword) in [(14, "piece of draconian steel"), (16, "draconian steel")] {
        assert_eq!(
            talk(owner, admitted, uzgod, id, keyword).await?,
            [knife["prompt"].as_str().ok_or("knife prompt")?]
        );
        if id == 14 {
            assert_eq!(carried(h, 5889).await?, 2);
            assert_eq!(carried(h, 3313).await?, 2);
            assert_eq!(carried(h, 5908).await?, 0);
            assert_eq!(
                talk(owner, admitted, uzgod, id + 1, "yes").await?,
                ["Here you have it."]
            );
        } else {
            talk_expecting(
                owner,
                admitted,
                uzgod,
                id + 1,
                "yes",
                NpcIntentDisposition::Rejected,
            )
            .await?;
        }
        assert_eq!(carried(h, 5889).await?, 1);
        assert_eq!(carried(h, 3313).await?, 1);
        assert_eq!(carried(h, 5908).await?, 1);
        let trades: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_npc_trades WHERE side=3 AND npc_key=$1")
                .bind(smith)
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(trades, 1);
    }
    Ok(())
}
