use super::fixture::{Harness, debug, id, run};
use super::tutorial_vitals_fixture::admit;
use super::{Dependencies, TestResult, prepare_current_session};

#[test]
fn bed_wake_consumes_only_whole_food_periods_even_at_the_vitals_caps() -> TestResult {
    const NAME: &str = "bed_wake_consumes_only_whole_food_periods_even_at_the_vitals_caps";
    super::kill_reward_e2e_fixtures::scenario_thread::run(NAME, || {
        run(async |admin| {
            // Crystal 201189f8 src/items/bed.cpp:262-285 charges food before
            // applying capped health and mana, and restores soul independently.
            for (index, (seconds, food, before, after)) in [
                (29, 31_567, [149, 54, 99], [149, 54, 99, 31_567]),
                (30, 29_999, [149, 54, 99], [149, 54, 99, 29_999]),
                (30, 31_567, [149, 54, 99], [150, 55, 99, 1_567]),
                (900, 61_567, [150, 54, 99], [150, 55, 100, 1_567]),
                (900, 30_000, [150, 55, 100], [150, 55, 100, 0]),
                (900, 0, [149, 54, 99], [149, 54, 100, 0]),
                (1_201, 1_200_000, [27, 9, 5], [67, 49, 6, 0]),
            ]
            .into_iter()
            .enumerate()
            {
                let h = Harness::create_with_admission_seed(
                    admin.clone(),
                    &format!("s07_regen_{index}"),
                    false,
                    false,
                )
                .await?;
                let request = prepare_current_session(&h).await?;
                seed_sleep_history(&h, seconds, food, before).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let deps = Dependencies::new()?;
                let owner = deps.owner(&h, &authority);
                for _ in 0..2 {
                    admit(&owner, &deps, &request).await?;
                    let stored: (i32, i32, Vec<i32>, i64, i64) = sqlx::query_as(
                        "SELECT health,mana,rest,
                        (SELECT count(*) FROM game_bed_regen_receipts),
                        (SELECT count(*) FROM game_house_bed_sleepers)
                        FROM game_character_last_positions WHERE character_id=encode($1,'hex')::uuid",
                    )
                    .bind(id(41).as_slice())
                    .fetch_one(&h.pool)
                    .await?;
                    let [hp, mana, soul, food] = after;
                    assert_eq!(
                        stored,
                        (hp, mana, vec![soul, food, 1234, 567], 1, 0),
                        "sleep {seconds}s, starting pools {before:?}"
                    );
                }
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
            }
            eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
            Ok(())
        })
    })
}

async fn seed_sleep_history(h: &Harness, seconds: i64, food: i32, pools: [i32; 3]) -> TestResult {
    let wake: i64 = sqlx::query_scalar(
        "SELECT admitted_at FROM game_bed_admission_times WHERE game_session_id=encode($1,'hex')::uuid",
    )
    .bind(id(50).as_slice())
    .fetch_one(&h.pool)
    .await?;
    let slept = wake - seconds * 1000;
    sqlx::query(
        "INSERT INTO game_durability_reconnect_sessions(
            game_session_id,account_id,character_id,world_id,runtime_scope_kind,
            runtime_scope_world_id,runtime_scope_channel_id,control_loss_epoch,
            original_grace_deadline,predecessor_generation,character_lease_generation,
            scope_ownership_generation,current_generation,session_state)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,
            encode($4,'hex')::uuid,1,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1,999999,1,1,1,1,3)",
    )
    .bind(id(49).as_slice())
    .bind(id(40).as_slice())
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(id(43).as_slice())
    .execute(&h.pool)
    .await?;
    const HOUSE: &str = "oteryn:content.house.bed_regen";
    sqlx::query(include_str!(
        "../../../../../../apps/game-server/tests/support/owned_house_fixture.sql"
    ))
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(id(41).as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_house_bed_sleepers
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,100,200,-7,1,'male',$4,NULL,NULL)",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(slept)
    .execute(&h.pool)
    .await?;
    sqlx::query(
        "INSERT INTO game_house_bed_sleep_receipts
         VALUES(encode($1,'hex')::uuid,1,jsonb_build_array(encode($2,'hex')::uuid,
           encode($3,'hex')::uuid,$4::text,1,1,1,'transport',100,200,-7,'male',6),$5)",
    )
    .bind(id(49).as_slice())
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(slept)
    .execute(&h.pool)
    .await?;
    let [hp, mana, soul] = pools;
    sqlx::query(
        "INSERT INTO game_character_last_positions(
           character_id,world_id,tile_x,tile_y,tile_floor,coordinate_frame_digest,
           map_revision_digest,server_artifact_digest,character_lease_generation,
           write_sequence,health,mana,rest)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,100,200,7,$3,$3,$3,1,1,$4,$5,$6)",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind([0u8; 32].as_slice())
    .bind(hp)
    .bind(mana)
    .bind([soul, food, 1234, 567].as_slice())
    .execute(&h.pool)
    .await?;
    Ok(())
}
mod replay {
    use super::super::bed_sleep_fixture::{fixture, presence, request};
    use super::super::kill_reward_e2e_fixtures::scenario_thread;
    use crate::bestiary_postgres_harness::{TestResult, configured_admin, debug, runtime};
    use crate::durability::{
        DurabilityError,
        bed_sleep::{BedSleepOutcome, BedSleepOwner},
        with_stalled_commit_response,
    };

    #[test]
    fn bed_sleep_lost_commit_ack_replays_without_reserving_again() -> TestResult {
        const NAME: &str = "bed_sleep_lost_commit_ack_replays_without_reserving_again";
        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        scenario_thread::run(NAME, move || {
            runtime()?.block_on(async {
            let h = fixture("s07_lost_sleep_ack", &admin).await?;
            let original = request()?;
            let presence = presence()?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
            let owner = |request| BedSleepOwner {
                root: &h.root,
                recovery: &authority,
                node: &h.node,
                presence: &presence,
                request,
            };
            let (result, stalled) =
                with_stalled_commit_response(owner(original.clone()).commit()).await;
            assert!(stalled, "the sleep COMMIT reached the acknowledgment boundary");
            assert!(matches!(result, Err(DurabilityError::CommitOutcomeUnknown)));

            let snapshot = || {
                sqlx::query_as::<_, (i16, Vec<serde_json::Value>, Vec<serde_json::Value>)>(
                    "SELECT session_state,
                        ARRAY(SELECT to_jsonb(s) FROM game_house_bed_sleepers s WHERE freed_at IS NULL),
                        ARRAY(SELECT to_jsonb(r) FROM game_house_bed_sleep_receipts r)
                     FROM game_durability_reconnect_sessions
                     WHERE game_session_id=encode($1,'hex')::uuid",
                )
                .bind(original.fence.game_session_id.as_bytes().as_slice())
                .fetch_one(&h.pool)
            };
            let committed = snapshot().await?;
            assert_eq!((committed.0, committed.1.len(), committed.2.len()), (3, 1, 1));
            if h.root.has_ready_demand() {
                assert!(h.root.maintain_ready_once().await.map_err(debug)?);
            }
            assert_eq!(
                owner(original.clone()).commit().await.map_err(debug)?,
                BedSleepOutcome::Slept
            );
            let mut altered = original.clone();
            altered.skill = 5;
            assert_eq!(
                owner(altered).commit().await.map_err(debug)?,
                BedSleepOutcome::Conflict
            );
            let mut predecessor = original.clone();
            predecessor.command_id += 1;
            assert_eq!(
                owner(predecessor).commit().await.map_err(debug)?,
                BedSleepOutcome::Stale
            );
            assert_eq!(snapshot().await?, committed);
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
            Ok(())
        })
        })
    }
    #[test]
    fn wake_hands_the_reserved_pair_to_a_waiting_sleep_without_overlap() -> TestResult {
        use crate::bestiary_postgres_harness::id;
        use std::time::Duration;

        const NAME: &str = "wake_hands_the_reserved_pair_to_a_waiting_sleep_without_overlap";
        let Some(admin) = configured_admin() else {
            return Ok(());
        };
        scenario_thread::run(NAME, move || {
            runtime()?.block_on(async {
                let h = fixture("s07_concurrent_wake_sleep", &admin).await?;
                let request = request()?;
                let other = id(81);
                let waking_session = id(82);
                let waking_account = id(83);
                sqlx::query("INSERT INTO game_character_account_guards VALUES (encode($1,'hex')::uuid)")
                    .bind(waking_account.as_slice())
                    .execute(&h.pool)
                    .await?;
                sqlx::query(
                    "INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,
                       character_revision,profile_revision,ruleset_revision,content_revision,
                       starter_template_revision,name)
                     SELECT encode($1,'hex')::uuid,encode($3,'hex')::uuid,world_id,1,1,profile_revision,
                       ruleset_revision,content_revision,starter_template_revision,'Waking Sleeper'
                     FROM game_character_roots WHERE character_id=encode($2,'hex')::uuid",
                )
                .bind(other.as_slice())
                .bind(request.fence.character_id.as_bytes().as_slice())
                .bind(waking_account.as_slice())
                .execute(&h.pool)
                .await?;
                sqlx::query(
                    "INSERT INTO game_house_bed_sleepers(character_id,world_id,house_key,bed_x,bed_y,
                       bed_z,lease_generation,occupied_variant,slept_at)
                     VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,$6,1,'male',1000)",
                )
                .bind(other.as_slice())
                .bind(request.house.world_id().as_bytes().as_slice())
                .bind(request.house.house_key())
                .bind(request.head.x)
                .bind(request.head.y)
                .bind(request.head.z)
                .execute(&h.pool)
                .await?;
                // The older sleeper has no saved vitals. Qualify the reservation
                // handoff while a Channel wake is settling its historical row.
                sqlx::query(
                    "INSERT INTO game_durability_reconnect_sessions(game_session_id,account_id,
                       character_id,world_id,runtime_scope_kind,runtime_scope_world_id,
                       runtime_scope_channel_id,control_loss_epoch,original_grace_deadline,
                       predecessor_generation,character_lease_generation,scope_ownership_generation,
                       current_generation,session_state)
                     SELECT encode($1,'hex')::uuid,account_id,character_id,world_id,1,world_id,
                       encode($2,'hex')::uuid,1,999999,1,2,1,1,1
                     FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid",
                )
                .bind(waking_session.as_slice())
                .bind(id(43).as_slice())
                .bind(other.as_slice())
                .execute(&h.pool)
                .await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let presence = presence()?;
                let owner = BedSleepOwner {
                    root: &h.root,
                    recovery: &authority,
                    node: &h.node,
                    presence: &presence,
                    request,
                };
                let mut wake = h.pool.begin().await?;
                let wake_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
                    .fetch_one(&mut *wake)
                    .await?;
                sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
                    .execute(&mut *wake).await?;
                // Hold the actual wake transaction open after it retires the
                // reservation. The real sleep owner must wait on that writer.
                sqlx::query("SELECT game_bed_regen_finish(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,2)")
                    .bind(waking_session.as_slice())
                    .bind(other.as_slice())
                    .execute(&mut *wake)
                    .await?;
                let mut sleep = Box::pin(owner.commit());
                let wait_for_sleep_lock = async {
                    loop {
                        let blocked: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE NOT granted AND $1=ANY(pg_blocking_pids(pid)))",
                        )
                        .bind(wake_pid)
                        .fetch_one(&h.pool)
                        .await?;
                        if blocked {
                            return Ok::<(), sqlx::Error>(());
                        }
                        tokio::task::yield_now().await;
                    }
                };
                tokio::select! {
                    outcome = sleep.as_mut() => return Err(format!("sleep did not wait for wake: {outcome:?}").into()),
                    result = tokio::time::timeout(Duration::from_secs(5), wait_for_sleep_lock) => result??,
                }
                let incumbent: Vec<bool> = sqlx::query_scalar(
                    "SELECT character_id=encode($1,'hex')::uuid FROM game_house_bed_sleepers
                     WHERE freed_at IS NULL LIMIT 2",
                )
                .bind(other.as_slice())
                .fetch_all(&h.pool)
                .await?;
                assert_eq!(incumbent, [true]);
                wake.commit().await?;
                assert_eq!(sleep.await.map_err(debug)?, BedSleepOutcome::Slept);
                let successor: Vec<bool> = sqlx::query_scalar(
                    "SELECT character_id=encode($1,'hex')::uuid FROM game_house_bed_sleepers
                     WHERE freed_at IS NULL LIMIT 2",
                )
                .bind(id(41).as_slice())
                .fetch_all(&h.pool)
                .await?;
                assert_eq!(successor, [true]);
                assert_eq!(h.count("game_bed_regen_receipts").await?, 1);
                assert_eq!(h.count("game_house_bed_sleep_receipts").await?, 1);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
                Ok(())
            })
        })
    }
}
