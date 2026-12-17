use super::explorer_brooch_journey_fixtures::{
    Route, assert_at, cell, chest, claims, hidden_log, relog, rewards, run, step_expect, use_expect,
};
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
};
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, NothingToUse, TooFar};
use oteryn_protocol_oteryn::world_spatial::{StepDirection::North, StepDisposition::Moved};

const QUEST: &str = "oteryn:quest.explorer_brooch_quest";
const CLAIM: &str = "oteryn:reward-claim.kv.explorerbrooch";

#[test]
fn explorer_brooch_from_sewer_through_dead_explorer() -> TestResult {
    run(
        "explorer-brooch-journey",
        Route {
            quest: QUEST,
            start: cell(32637, 31875, 9),
            spawn: Some(("oteryn:creature.rat", cell(32638, 31873, 10))),
        },
        play,
    )
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut player: AdmittedSession,
    index: Option<usize>,
) -> TestResult {
    let corpse = chest(owner, CLAIM)?;
    let grate = super::questpc8_authored_programmes_fixtures::object_target(
        owner,
        cell(32637, 31873, 9),
        1,
    )?;
    hidden_log(owner, &mut player, index).await?;
    claims(h, &player, &[], 0).await?;
    assert!(rewards(h, &player).await?.is_empty());
    use_expect(owner, &mut player, &corpse, TooFar).await?;
    step_expect(owner, &mut player, North, Moved).await?;
    use_expect(owner, &mut player, &grate, Committed).await?;
    let landing = cell(32637, 31873, 10);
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
    assert_no_tracks(h, &player).await?;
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
    assert_no_tracks(h, &player).await?;
    assert_rat_experience(h, &player).await
}

async fn assert_no_tracks(h: &Harness, player: &AdmittedSession) -> TestResult {
    let fence = player.item_fence.ok_or("quest owner")?;
    let tracked: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM game_character_quest_tracks
             WHERE character_id = encode($1,'hex')::uuid AND quest_key = $2
        )",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert!(
        !tracked,
        "the standalone brooch claim writes no quest tracks"
    );
    Ok(())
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
