use super::explorer_brooch_journey_fixtures::{
    Route, assert_at, cell, chest, claims, hidden_log, relog, rewards, run, step_expect, use_expect,
};
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
};
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse, TooFar};
use oteryn_protocol_oteryn::world_spatial::{StepDirection::North, StepDisposition::Moved};

use super::{
    classic_quests_fixtures::{install_with_offsets, talk},
    m39_bone_journey_fixtures::carried,
};

const CLAIM: &str = "oteryn:reward-claim.kv.explorerbrooch";

#[test]
fn sewer_rat_to_mortimers_fifty_gold() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    #[derive(serde::Deserialize)]
    struct Program {
        quest: &'static str,
    }
    let program: Program = serde_json::from_str(include_str!(
        "../../../../../../content/dialogues/quest-rules/quest-batch3-explorer-brooch.json"
    ))?;
    let catalogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/interactions/reward_claims/reward-claims-00000-00099.json"
    ))?;
    let corpse = catalogue["records"]
        .as_array()
        .ok_or("claims")?
        .iter()
        .find(|r| r["definition"]["identity"]["key"] == CLAIM)
        .ok_or("explorer")?;
    let at = &corpse["definition"]["placements"][0]["source_binding"]["project_position"];
    let x = u16::try_from(at["x"].as_u64().ok_or("x")?)?;
    let y = u16::try_from(at["y"].as_u64().ok_or("y")?)?;
    let z = i8::try_from(at["z"].as_i64().ok_or("z")?)?;
    // The grate is one tile east and one storey up. The real spawn is
    // immediately east of its landing (spawns-32000-33999.json).
    let landing = cell(x + 1, y, z);
    let grate = cell(x + 1, y, z - 1);
    run(
        "explorer-brooch-return",
        Route {
            quest: program.quest,
            start: cell(grate.x, grate.y + 2, z - 1),
            spawn: Some(("oteryn:creature.rat", cell(x + 2, y, z))),
        },
        async move |owner, h, mut player, index| {
            // Bring a rope as listed in the walkthrough. Descent uses the grate.
            super::quest_world_callbacks_fixtures::input_item(
                owner,
                player.item_fence.ok_or("item fence")?,
                &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                    position: super::classic_quest_native_fixtures::p(grate.x, grate.y + 2, z - 1),
                    item: "oteryn:item.tibia.i3003".into(),
                    count: 1,
                },
                900,
                true,
            )
            .await?;
            assert_eq!(carried(h, 3003).await?, 1);
            let corpse = chest(owner, CLAIM)?;
            let grate =
                super::questpc8_authored_programmes_fixtures::object_target(owner, grate, 1)?;
            hidden_log(owner, &mut player, index).await?;
            claims(h, &player, &[], 0).await?;
            assert!(rewards(h, &player).await?.is_empty());
            use_expect(owner, &mut player, &corpse, TooFar).await?;
            step_expect(owner, &mut player, North, Moved).await?;
            use_expect(owner, &mut player, &grate, Committed).await?;

            assert_at(owner, &player, landing).await?;
            hidden_log(owner, &mut player, index).await?;
            claims(h, &player, &[], 0).await?;
            kill_rat(owner, &mut player).await?;
            hidden_log(owner, &mut player, index).await?;
            claims(h, &player, &[], 0).await?;
            assert_rat_experience(h, &player).await?;

            // Search from the adjacent landing. The corpse tile itself forbids logout.
            assert_at(owner, &player, landing).await?;
            use_expect(owner, &mut player, &corpse, Committed).await?;
            hidden_log(owner, &mut player, index).await?;
            claims(h, &player, &[CLAIM], 0).await?;

            let inventory = rewards(h, &player).await?;
            let [(claim, item, quantity, key, _)] = inventory.as_slice() else {
                return Err("expected exactly one carried Explorer Brooch".into());
            };
            assert_eq!(
                (claim.as_str(), item.as_str(), *quantity, *key),
                (CLAIM, "oteryn:item.tibia.i4871", 1, None)
            );

            use_expect(owner, &mut player, &corpse, NothingToUse).await?;
            assert_eq!(rewards(h, &player).await?, inventory);
            let mut player = relog(owner, h, player, landing).await?;
            assert_rat_experience(h, &player).await?;
            hidden_log(owner, &mut player, index).await?;
            claims(h, &player, &[CLAIM], 0).await?;
            assert_eq!(rewards(h, &player).await?, inventory);
            use_expect(owner, &mut player, &corpse, NothingToUse).await?;
            claims(h, &player, &[CLAIM], 0).await?;
            assert_eq!(rewards(h, &player).await?, inventory);

            // Stand in for the distant Northport stop by bringing the real NPC
            // alongside the player in the sewer map crop after relog.
            let [mortimer] =
                install_with_offsets(owner, &player, ["oteryn:npc.mortimer"], Some([(1, 0)]))
                    .await?;
            let before = carried(h, 3031).await?;
            talk(owner, &player, mortimer, 501, "hi").await?;
            let offer = talk(owner, &player, mortimer, 502, "brooch").await?;
            assert_eq!(
                offer,
                [
                    "Our members travel to far away places and cross dangerous areas, many fall prey to enemies or the land ...",
                    "Sometimes the personal explorer brooches can be recovered. That way we learn about the fate of our members ...",
                    "We offer a reward for each brooch returned to us. Have you found an explorer brooch?"
                ]
            );
            assert_eq!(rewards(h, &player).await?, inventory);
            assert_eq!(carried(h, 3031).await?, before);
            let thanks = talk(owner, &player, mortimer, 503, "yes").await?;
            assert_eq!(
                thanks,
                [
                    "It's always a sad day when we learn about the death of a member. But at least we learnt about his fate. Thank you, here is your reward."
                ]
            );
            assert_eq!(carried(h, 4871).await?, 0);
            assert_eq!(carried(h, 3031).await?, before + 50);
            use_expect(owner, &mut player, &corpse, NothingToUse).await?;
            let payout = rewards(h, &player).await?;
            let [(receipt, coin, amount, None, _)] = payout.as_slice() else {
                return Err("expected only Mortimer's gold".into());
            };
            assert!(receipt.starts_with("oteryn:reward-claim.npc-program."));
            assert_eq!((coin.as_str(), *amount), ("oteryn:item.tibia.i3031", 50));
            claims(h, &player, &[CLAIM, receipt], 0).await?;
            assert_eq!(
                super::quest_collect_owed_fixtures::track(
                    h,
                    "oteryn:quest-progress/quest/u7_6/explorer_society/explorer_brooch"
                )
                .await?,
                2
            );
            hidden_log(owner, &mut player, index).await?;
            assert_rat_experience(h, &player).await
        },
    )
}

async fn kill_rat(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    player: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::kill_reward::DrainOutcome;
    use oteryn_protocol_oteryn::attack::{
        COMMAND_TYPE_ATTACK_TARGET_INTENT, encode_attack_target_intent,
    };
    use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
    let rat = {
        let runtime = owner.runtime.lock().await;
        runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|row| runtime.matches_live_creature_identity(row.actor, b"oteryn:creature.rat"))
            .ok_or("live Jolly Axeman sewer rat")?
    };
    let target = EntityRef {
        identity: rat.actor.placement_identity(),
        generation: rat.generation,
    };
    super::annihilator_combat::command(
        owner,
        player,
        COMMAND_TYPE_ATTACK_TARGET_INTENT,
        encode_attack_target_intent(Some(&target)).map_err(debug)?,
    )
    .await?;
    let session = player.game_session_id;
    let actor = player.runtime_actor.ok_or("fighting actor")?;
    for _ in 0..64 {
        owner.clock_origin -= std::time::Duration::from_secs(3);
        owner.refresh_attack_weapon(actor, session).await;
        owner.drain_auto_attacks().await;
        if owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session)
        {
            break;
        }
    }
    assert!(
        owner
            .states
            .attack
            .lock()
            .await
            .kills()
            .has_session(session),
        "source rat must die to normal player swings"
    );
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            owner.root.await_ready().await?;
            if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await??;
    Ok(())
}

async fn assert_rat_experience(h: &Harness, player: &AdmittedSession) -> TestResult {
    let fence = player.item_fence.ok_or("experience owner")?;
    let (receipts, experience): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_xp_receipts
                 WHERE character_id = encode($1,'hex')::uuid),
                total_experience::bigint FROM game_character_progression_state
         WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    // The source rat awards five XP and the fresh level-one character has the
    // Global low-level bonus. The permanent Explorer Brooch claim adds no XP.
    assert_eq!((receipts, experience), (1, 10));
    Ok(())
}
