use std::time::Duration;

use super::super::{
    TestResult,
    fixture::{Harness, debug},
    kill_reward_e2e_fixtures,
};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::{
    COMMAND_HOLDER_WINDOW, ComposedFreshAdmission, actor_spell::TrainingSave,
    connection::FreshAdmissionAuthority, kill_reward::DrainOutcome,
};
use oteryn_gameplay_progression::hit_training::SkillFamily;
use oteryn_gameplay_quests::quest::task_board::full::{
    BountyBoard, BountyStatus, BountyTask, TaskBoardData,
};
use oteryn_protocol_oteryn::{attack::AttackIntentDisposition, world_spatial_entities::EntityRef};

#[test]
fn p04_training_holder_busy_does_not_block_combat_or_lose_bounty_credit() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    kill_reward_e2e_fixtures::scenario_thread::run(
        "p04-training-holder",
        super::training_holder_contention_scenario,
    )
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    harness: &Harness,
    (actor, session): (ExactActorRef, GameSessionId),
    (rat, rat_actor): (EntityRef, ExactActorRef),
) -> TestResult {
    let data = TaskBoardData {
        bounty: BountyBoard {
            state: BountyStatus::Active,
            active: Some(BountyTask {
                content_generation: None,
                rarity_bonus_raised_grade: None,
                elite: false,
                dust: 0,
                race: "oteryn:creature.rat".into(),
                required: 30,
                current: 0,
                experience: 1850,
                points: 25,
                grade: 0,
                difficulty: 0,
                slot: 0,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("active fence")?;
    let mut tx = harness.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    // A stored board always carries a committed revision (2 or later). The progression guard
    // counts one receipt for every revision after the first, so the raise brings its own.
    sqlx::query("INSERT INTO game_character_hazard(character_id) VALUES(encode($1,'hex')::uuid) ON CONFLICT DO NOTHING")
        .bind(fence.character_id.as_bytes().as_slice())
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_hazard_receipts(character_id,command_session_id,connection_generation,command_id,selected_requested,result,original_character_revision,committed_character_revision,level_before,level_after,experience_before,experience_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision) SELECT character_id,encode($2,'hex')::uuid,1,900,1,decode('0101','hex'),character_revision,character_revision+1,level,level,total_experience,total_experience,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(session.as_bytes().as_slice())
        .execute(&mut *tx).await?;
    for table in ["game_character_roots", "game_character_progression_state"] {
        let sql = format!(
            "UPDATE {table} SET character_revision=character_revision+1 WHERE character_id=encode($1,'hex')::uuid"
        );
        let updated = sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(fence.character_id.as_bytes().as_slice())
            .execute(&mut *tx)
            .await?;
        assert_eq!(updated.rows_affected(), 1);
    }
    sqlx::query("INSERT INTO game_character_task_boards(character_id,world_id,body,committed_character_revision,cause_id,cause_ordinal) SELECT character_id,encode($2,'hex')::uuid,$3,character_revision,encode($4,'hex')::uuid,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(owner.world_id.as_bytes().as_slice())
        .bind(serde_json::to_value(data)?)
        .bind(session.as_bytes().as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    let formula = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("active training formula")?;
    let now = owner.owner_now();
    {
        // Ensure the kill's swing meets the same eager checkpoint condition that
        // used to await the training-session holder inline.
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states
            .get_mut(&runtime, actor, session)
            .ok_or("live player")?;
        let mut skills = [(10, 0); 7];
        skills[0] = (1_000, 0);
        let magic_level = state.character_facts().magic_level.try_into()?;
        let build = crate::durability::character_build::DurableBuildState::new(
            "monk",
            (magic_level, 0),
            skills,
        )
        .map_err(debug)?;
        state
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
        let banked = state
            .train_skill(SkillFamily::Club, now.get(), formula, |_| 10_000)
            .map_err(debug)?;
        assert!(banked.checkpoint_due);
    }
    assert_eq!(
        owner.attack_target(actor, session, 1, Some(rat)).await,
        AttackIntentDisposition::Ok
    );
    // A swing accepts its weapon read for one attack interval (2 s), and no read runs while
    // the holder is out: date the read at the first swing below.
    owner
        .refresh_attack_weapon_at(actor, session, now.checked_add(3_000_000).map_err(debug)?)
        .await;
    let busy = crate::gameplay_transport::fixture_checkout(owner.root.checkout_semantic_pass())?;
    let attempt = owner.run_training_checkpoint_attempt(actor, session);
    let combat = async {
        for swing in 1..=8 {
            // The optional Talisman read has its own existing holder budget.
            // Allow that wait while detecting a second, inline training wait.
            tokio::time::timeout(
                COMMAND_HOLDER_WINDOW + Duration::from_millis(500),
                owner.drain_auto_attacks_at(now.checked_add(swing * 3_000_000).map_err(debug)?),
            )
            .await?;
            if !owner.runtime.lock().await.contains_live_creature(rat_actor) {
                break;
            }
        }
        assert!(
            !owner.runtime.lock().await.contains_live_creature(rat_actor),
            "the rat survived the drain swings"
        );
        assert_eq!(
            owner.drain_kill_rewards(session).await,
            DrainOutcome::Deferred
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    // No SQL can run while the only holder is checked out. Keep the deadline
    // comparison independent of the machine's wall-clock scheduling.
    tokio::time::pause();
    let (saved, combat) = tokio::join!(attempt, combat);
    tokio::time::resume();
    combat?;
    assert_eq!(
        saved,
        TrainingSave::Unknown,
        "training_session must exhaust its holder wait"
    );
    busy.run(|_, _| Box::pin(async { Ok(()) })).await?;
    for _ in 0..8 {
        if owner.drain_kill_rewards(session).await == DrainOutcome::Drained {
            break;
        }
        owner.root.maintain_ready_once().await?;
    }
    let (current, receipts): (i32, i64) = sqlx::query_as(
        "SELECT (body #>> '{bounty,active,current}')::integer, \
         (SELECT count(*) FROM game_task_board_receipts WHERE cause_kind='creature_death' AND refusal = 'null'::jsonb) \
         FROM game_character_task_boards"
    ).fetch_one(&harness.pool).await?;
    // The setup exercised one inactive death. Only the contested physical kill moved this board.
    assert_eq!((current, receipts), (1, 2));
    println!("POSTGRES_CASE_COMPLETED p04_training_holder_busy");
    Ok(())
}
