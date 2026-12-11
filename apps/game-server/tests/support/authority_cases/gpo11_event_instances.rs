use crate::bestiary_postgres_harness as fixture;
use crate::durability::runtime_scope_assignment::{BootstrapSecret, NodeIncarnationProof};
use crate::foundation::{ChannelId, RuntimeScopeRefV1, ScopeOwnershipGeneration};

#[test]
fn gpo11_observation_uses_committed_scheduler_state_and_current_channel_authority()
-> fixture::TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime()
                .map_err(fixture::debug)?
                .block_on(async {
                    let harness = fixture::Harness::create(admin, "gpo11_events", false).await?;
                    eprintln!("gpo11 observation PostgreSQL ready");
                    let outcome = observe(&harness).await;
                    harness.cleanup().await?;
                    outcome
                })
                .map_err(fixture::debug)
        })?
        .join()
        .map_err(|_| "event instance observation thread failed")??;
    Ok(())
}

async fn observe(h: &fixture::Harness) -> fixture::TestResult {
    let scope = fixture::scope()?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(fixture::debug)?;
    let stale_generation = ScopeOwnershipGeneration::new(2).map_err(fixture::debug)?;
    let world = scope.world_id();
    let channel = scope.channel_id().ok_or("expected a Channel test scope")?;
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/gpo-11/observation-active.json"
    ))?;
    let instance = fixture["active_instances"][0]["event_instance_id"]
        .as_str()
        .ok_or("missing fixture instance")?;
    let definition = fixture["active_instances"][0]["event_definition_id"]
        .as_str()
        .ok_or("missing fixture definition")?;

    let sample = || h.root.observe_event_instances(scope, &h.node, generation);
    assert!(sample().await?.is_none(), "uninitialized reset is unknown");
    sqlx::query(
        "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
         VALUES(encode($1,'hex')::uuid,1,$2,'map-1',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,clock_timestamp(),to_char(clock_timestamp() AT TIME ZONE 'Europe/Berlin','YYYY-MM'))",
    )
    .bind(world.as_bytes().as_slice())
    .bind([7u8; 32].as_slice())
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
        .bind(world.as_bytes().as_slice())
        .execute(&h.pool)
        .await?;

    let empty = sample().await?.ok_or("missing ready empty snapshot")?;
    assert!(empty.active_instances.is_empty());
    assert_eq!(empty.reset_epoch, "1");
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_world_raid_schedules(world_id,raid_key,revision,reset_epoch,check_ordinal,next_firing_ordinal,next_check_at_ms,retired)
         VALUES(encode($1,'hex')::uuid,$2,1,1,1,2,floor(extract(epoch FROM clock_timestamp())*1000)::bigint+60000,false)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(definition)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_raid_firings(world_id,raid_key,ordinal,firing_id,reset_epoch,fired_at_ms,deadline_ms,bundle_digest,state)
         SELECT encode($1,'hex')::uuid,$2,1,$3::text::uuid,1,now_ms-1000,now_ms+60000,decode($4,'hex'),1
         FROM (SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint AS now_ms) stamp",
    )
    .bind(world.as_bytes().as_slice())
    .bind(definition)
    .bind(instance)
    .bind(fixture["active_instances"][0]["bundle_digest"].as_str().ok_or("missing fixture bundle digest")?)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_world_raid_targets(firing_id,channel_id,owner_generation)
         VALUES($1::text::uuid,encode($2,'hex')::uuid,1)",
    )
    .bind(instance)
    .bind(channel.as_bytes().as_slice())
    .execute(&mut *tx)
    .await?;
    assert!(
        sample()
            .await?
            .ok_or("ready during transaction")?
            .active_instances
            .is_empty()
    );
    tx.commit().await?;

    let observed = sample().await?.ok_or("missing ready active snapshot")?;
    assert_eq!(observed.active_instances.len(), 1);
    assert_eq!(observed.active_instances[0].event_instance_id, instance);
    assert_eq!(observed.active_instances[0].event_definition_id, definition);
    assert_eq!(
        observed.active_instances[0].bundle_digest,
        fixture["active_instances"][0]["bundle_digest"]
    );
    assert!(
        h.root
            .observe_event_instances(scope, &h.node, stale_generation)
            .await?
            .is_none()
    );

    let wrong_secret =
        NodeIncarnationProof::new(h.node.fact(), BootstrapSecret::from_bytes([0; 32]));
    assert!(
        h.root
            .observe_event_instances(scope, &wrong_secret, generation)
            .await?
            .is_none()
    );

    let other_channel = ChannelId::decode(&fixture::id(88)).map_err(fixture::debug)?;
    assert!(
        h.root
            .observe_event_instances(
                RuntimeScopeRefV1::channel(world, other_channel),
                &h.node,
                generation
            )
            .await?
            .is_none()
    );

    sqlx::query("UPDATE game_world_raid_firings SET state=2 WHERE firing_id=$1::text::uuid")
        .bind(instance)
        .execute(&h.pool)
        .await?;
    assert!(
        sample()
            .await?
            .ok_or("missing terminal snapshot")?
            .active_instances
            .is_empty()
    );
    Ok(())
}
