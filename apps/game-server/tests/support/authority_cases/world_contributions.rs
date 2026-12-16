//! Checks the same durable world-change gate used by paid NPC travel.
use crate::bestiary_postgres_harness as fixture;
use crate::durability::world_event::changes::{self, ContributionWrite};
use oteryn_gameplay_world_change::owner::ContributionKind;

#[test]
fn world_contributions_steamship_gate_opens_after_shared_coal_and_save() -> fixture::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "steamship_coal", false).await?;
                    let result = steamship_saves(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "steamship gate thread failed")??;
    Ok(())
}

async fn steamship_saves(h: &fixture::Harness) -> fixture::TestResult {
    let world = fixture::scope()?.world_id();
    let foreign = crate::foundation::WorldId::decode(&fixture::id(90)).map_err(fixture::debug)?;
    let seal = h.recovery.seal_current().map_err(fixture::debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(fixture::debug)?;
    let recovery = authority.record_for(&h.root).map_err(fixture::debug)?;

    for epoch in 1..=10_i64 {
        seed_epoch(h, world, epoch).await?;
    }
    seed_epoch(h, foreign, 3).await?;
    activate(h, foreign, 3).await?;
    for epoch in 1..=2 {
        activate(h, world, epoch).await?;
        assert!(!h.root.world_change_active(world, "steamship").await?);
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
            .execute(&mut *tx)
            .await?;
        let id = [u8::try_from(epoch)?; 16];
        let amount = if epoch == 1 { 199 } else { 1 };
        assert_eq!(
            changes::contribute(
                &mut tx,
                &recovery,
                world,
                u64::try_from(epoch)?,
                id,
                ContributionKind::Coal,
                amount
            )
            .await?,
            ContributionWrite::Applied(u64::from(amount))
        );
        assert_eq!(
            changes::contribute(
                &mut tx,
                &recovery,
                world,
                u64::try_from(epoch)?,
                id,
                ContributionKind::Coal,
                amount
            )
            .await?,
            ContributionWrite::Replayed(u64::from(amount))
        );
        tx.commit().await?;
        assert!(!h.root.world_change_active(world, "steamship").await?);
    }
    activate(h, world, 3).await?;
    assert!(h.root.world_change_active(world, "steamship").await?);
    assert!(!h.root.world_change_active(foreign, "steamship").await?);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    assert_eq!(
        changes::contribute(
            &mut tx,
            &recovery,
            world,
            2,
            [29; 16],
            ContributionKind::Coal,
            200
        )
        .await?,
        ContributionWrite::Rejected
    );
    tx.rollback().await?;
    for epoch in 4..=9 {
        activate(h, world, epoch).await?;
        assert!(h.root.world_change_active(world, "steamship").await?);
    }
    activate(h, world, 10).await?;
    assert!(!h.root.world_change_active(world, "steamship").await?);
    Ok(())
}

async fn seed_epoch(
    h: &fixture::Harness,
    world: crate::foundation::WorldId,
    epoch: i64,
) -> fixture::TestResult {
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,$2,$3,'map-1',$3,$3,$3,'TIBIA_SERVER_SAVE_BERLIN_06',1,'2031-06-13T12:00:00Z'::timestamptz + $2 * interval '1 day','2031-06')")
        .bind(world.as_bytes().as_slice()).bind(epoch).bind([1u8; 32].as_slice())
        .execute(&h.pool).await?;
    Ok(())
}

async fn activate(
    h: &fixture::Harness,
    world: crate::foundation::WorldId,
    epoch: i64,
) -> fixture::TestResult {
    sqlx::query("INSERT INTO game_world_reset_active(world_id,reset_epoch) VALUES(encode($1,'hex')::uuid,$2) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=EXCLUDED.reset_epoch")
        .bind(world.as_bytes().as_slice()).bind(epoch).execute(&h.pool).await?;
    assert!(
        h.root
            .world_changes(world, u64::try_from(epoch)?)
            .await?
            .is_some()
    );
    Ok(())
}

#[test]
fn contribution_migrations_preserve_staging_resource_and_receipt_shapes() -> fixture::TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(|e| e.to_string())?
                .block_on(async {
                    let h = fixture::Harness::create(admin, "contribution_shapes", false).await?;
                    let result = insert_staging_shapes(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "contribution shapes thread failed")??;
    Ok(())
}

async fn insert_staging_shapes(h: &fixture::Harness) -> fixture::TestResult {
    let mut tx = h.pool.begin().await?;
    // LIKE copies the installed CHECKs. These inserts isolate the row shapes
    // from foreign keys and deferred gameplay proofs exercised by caller tests.
    sqlx::raw_sql(
        "CREATE TEMP TABLE tally_shapes (LIKE game_world_change_tallies INCLUDING CONSTRAINTS);
         CREATE TEMP TABLE contribution_shapes (LIKE game_world_change_contributions INCLUDING CONSTRAINTS);
         CREATE TEMP TABLE receipt_shapes (LIKE game_character_quest_receipts INCLUDING CONSTRAINTS INCLUDING DEFAULTS);
         INSERT INTO tally_shapes
         SELECT game_character_uuid_v7(), 1, resource, 1
         FROM unnest(ARRAY['coal','corpses','medicine','votes','awash_coal']) AS resource;
         INSERT INTO contribution_shapes
         SELECT world_id, reset_epoch, uuid_send(game_character_uuid_v7()), resource, 1, tally
         FROM tally_shapes;
         INSERT INTO receipt_shapes
           (character_id,cause_kind,cause_id,cause_ordinal,transition_key,quest_key,
            request_binding,pinned_content_revision,definition_hash,completes,track_keys,
            values_before,values_after,original_character_revision,committed_character_revision,
            level_before,level_after,experience_before,experience_after,profile_revision,
            ruleset_revision,content_revision,simulation_revision,evidence_revision,
            declaration_revision,policy_revision,reward_revision,committed_at)
         SELECT game_character_uuid_v7(),cause_kind,game_character_uuid_v7(),1,transition,quest,
            decode('01','hex'),'content-1',sha256(convert_to(transition,'UTF8')),completes,
            CASE WHEN tracked THEN ARRAY['oteryn:quest-progress/test/step'] ELSE ARRAY[]::text[] END,
            CASE WHEN tracked THEN ARRAY[0] ELSE ARRAY[]::bigint[] END,
            CASE WHEN tracked THEN ARRAY[1] ELSE ARRAY[]::bigint[] END,
            1,2,1,1,0,0,'r1','r1','r1','r1','r1','r1','r1','r1',0
         FROM (VALUES
            ('command','oteryn:quest-transition/test/track','oteryn:quest.test',false,true),
            ('command','oteryn:quest-transition/test/complete','oteryn:quest.test',true,false),
            ('command','oteryn:quest-reward/test/empty','oteryn:quest.test',false,false),
            ('command','oteryn:quest-transition/worldchange/benevola/handover','oteryn:quest/worldchange/benevola',false,false),
            ('use','oteryn:quest-callback/dreamers-challenge-fire-bug-ignite','oteryn:quest.dreamer_s_challenge_quest',false,false),
            ('step','oteryn:quest-callback/dreamers-challenge-carrot-entry','oteryn:quest.dreamer_s_challenge_quest',false,false),
            ('use','oteryn:quest-callback/shared-offering/test','oteryn:quest.test',false,false),
            ('use','oteryn:quest-callback/ice-islands/awaken-yakchal','oteryn:quest.the_ice_islands_quest',false,false),
            ('use','oteryn:quest-callback/authored-awash-pump-north','oteryn:quest.awash_world_change',false,false)
         ) AS kinds(cause_kind,transition,quest,completes,tracked);",
    )
    .execute(&mut *tx)
    .await?;
    let counts: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM tally_shapes),
                (SELECT count(*) FROM contribution_shapes),
                (SELECT count(*) FROM receipt_shapes)",
    )
    .fetch_one(&mut *tx)
    .await?;
    assert_eq!(counts, (5, 5, 9));
    tx.rollback().await?;
    Ok(())
}
