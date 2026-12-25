use super::adm_raid_node::{AGENT, NOW, completed, delivery, register, world_epoch};
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug};
use crate::foundation::ChannelRuntimeV1;
use crate::map::boot::tests::{floor_bundle, floor_items, floor_pins};
use crate::node::{
    dispatch_spawn_fixture, reconcile_spawn_fixture, reserve_pending_spawn_fixture, uuid_text,
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use oteryn_admin_contracts::{ErrorCode as E, NodeAdminReply as Reply, Request};
use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::Mutex;

/// A session that is taking or holds a Channel custody fence. The table lock
/// comes before the row lock, so this alone does not prove that the row is locked.
const FENCE_HELD: &str =
    "SELECT EXISTS(SELECT 1 FROM pg_locks l JOIN pg_class c ON c.oid=l.relation
     WHERE c.relname='game_runtime_scope_assignments' AND l.mode='RowShareLock'
       AND l.granted AND l.pid<>pg_backend_pid())";

/// The assignment row while no session holds a row lock on it: none while the
/// custody fence (FOR SHARE) is held. Run it in autocommit; its lock ends with it.
const UNFENCED_ROW: &str = "SELECT 1 FROM game_runtime_scope_assignments
     WHERE channel_id=$1::text::uuid FOR UPDATE SKIP LOCKED";

#[test]
fn signed_spawn_places_a_reward_free_batch_and_preserves_the_receipt() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let run = || -> TestResult {
                fixture::runtime()?.block_on(async {
                    let h = Harness::create(admin, "adm_creature_spawn", false).await?;
                    let result = exercise(&h).await;
                    h.cleanup().await?;
                    result
                })
            };
            run().map_err(debug)
        })?
        .join()
        .map_err(|_| "spawn PostgreSQL thread failed")??;
    Ok(())
}

async fn exercise(h: &Harness) -> TestResult {
    let assignment = fixture::scope()?;
    let world = assignment.world_id();
    let channel = assignment.channel_id().ok_or("test channel missing")?;
    let (bytes, pins) = floor_bundle();
    let bundle = crate::map::boot::boot(&bytes, &floor_pins(pins), world, channel, floor_items)?;
    let bundle_digest = bundle.base().digest();
    world_epoch(h, world, bundle_digest).await?;
    let (activation, pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(
            world,
            Some(include_bytes!(
                "../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            )),
        );
    let active = activation.active().ok_or("active test generation")?;
    let native = active.native_gameplay().ok_or("native test generation")?;
    let movement = bundle.movement_cells(pin.qualified_room().movement_cells())?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        4,
        ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            (2, 0, 8),
        ),
    )?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let world_text = uuid_text(world.as_bytes());
    let channel_text = uuid_text(channel.as_bytes());
    let ready: bool = sqlx::query_scalar("SELECT game_admin_set_effect_owner($1,$2,1)")
        .bind(format!("world/{world_text}"))
        .bind(AGENT)
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);
    let ready: bool = sqlx::query_scalar("SELECT game_admin_replace_effect_authority('test',1,$1)")
        .bind(
            json!([{"admin_id":"a-17","operation":"world.spawn.creature","version":1,
            "permission":"game.world.events",
            "target":{"world_id":world_text,"channel_id":channel_text,
                      "node_id":null,"account_ref":null,"character_id":null}}]),
        )
        .fetch_one(&h.pool)
        .await?;
    assert!(ready);
    let vector: Value = serde_json::from_str(include_str!(
        "../../../../../docs/contracts/admin-control/v1/fixtures/adm-g13/world.spawn.creature.json"
    ))?;
    let mut request: Request = serde_json::from_value(vector["request"].clone())?;
    let now: String = sqlx::query_scalar(NOW).fetch_one(&h.pool).await?;
    request.issued_at = now.clone();
    request.actor.step_up_at = Some(now);
    request.expires_at = sqlx::query_scalar(
        "SELECT to_char((clock_timestamp()+interval '5 minutes') AT TIME ZONE 'UTC','YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"')",
    ).fetch_one(&h.pool).await?;
    request.target.world_id = Some(world_text);
    request.params = json!({"channel_id":channel_text, "count":2,
        "creature_key":"oteryn:creature.rat", "expected_bundle_digest":URL_SAFE_NO_PAD.encode(bundle_digest),
        "position":{"x":2,"y":0,"z":8}});
    let call = async |delivery| {
        dispatch_spawn_fixture(h, &runtime, &movement, bundle_digest, delivery).await
    };

    let mut invalid = request.clone();
    invalid.dry_run = true;
    assert!(matches!(
        call(delivery(&invalid, 71)?).await?,
        Reply::NotIssued {
            code: E::AdmInvalidParams
        }
    ));
    let mut expired = request.clone();
    expired.issued_at = "2000-01-01T00:00:00Z".into();
    expired.expires_at = "2000-01-01T00:01:00Z".into();
    let expired = delivery(&expired, 72)?;
    register(h, &expired).await?;
    assert!(matches!(
        call(expired).await?,
        Reply::NotIssued {
            code: E::AdmExpired
        }
    ));
    let mut too_many = request.clone();
    too_many.params["count"] = json!(16);
    let too_many = delivery(&too_many, 73)?;
    register(h, &too_many).await?;
    assert!(matches!(
        call(too_many).await?,
        Reply::NotIssued {
            code: E::AdmPreconditionFailed
        }
    ));
    assert!(runtime.lock().await.positioned_actor_census()?.is_empty());

    let signed = delivery(&request, 74)?;
    register(h, &signed).await?;
    let first = completed(call(signed.clone()).await?)?;
    let replay = completed(call(signed.clone()).await?)?;
    assert_eq!(serde_json::to_value(&first)?, serde_json::to_value(replay)?);
    assert_eq!(serde_json::to_value(&first.result)?["result"]["count"], 2);
    let current = runtime.lock().await;
    let actors = current.positioned_actor_census()?;
    assert_eq!(actors.len(), 2);
    for (actor, _, _) in actors {
        assert_eq!(current.operator_spawn_id(actor), Some(fixture::id(98)));
    }
    drop(current);
    let count: Option<i32> = sqlx::query_scalar(
        "SELECT jsonb_array_length(positions) FROM game_adm_creature_placements p
         JOIN admin_node_receipts r ON r.operation_id=p.spawn_id",
    )
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(count, Some(2));
    let mut conflict = signed;
    conflict.request.params["count"] = json!(1);
    assert!(matches!(
        call(conflict).await?,
        Reply::NotIssued {
            code: E::AdmIdempotencyConflict
        }
    ));
    // A committed placement still pending in the runtime is published while
    // reconcile holds the Channel custody fence: an assignment move waits.
    let position = serde_json::from_value(json!({"x":2,"y":0,"z":8}))?;
    let reserved = reserve_pending_spawn_fixture(
        &mut *runtime.lock().await,
        &movement,
        fixture::id(98),
        "oteryn:creature.rat",
        position,
    )
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(reserved, 1);
    let held = runtime.lock().await;
    let fenced_channel = channel_text.clone();
    let mover = async move {
        let held = held;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL lock_timeout = '100ms'")
            .execute(&mut *tx)
            .await?;
        // Reconcile takes the fence before it waits for the Channel turn that
        // this test holds, so the fence stays held until the test releases it.
        let mut shared = false;
        for _ in 0..1000 {
            shared = sqlx::query(UNFENCED_ROW)
                .bind(&fenced_channel)
                .fetch_optional(&h.pool)
                .await?
                .is_none();
            if shared {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        let moved = sqlx::query(
            "SELECT 1 FROM game_runtime_scope_assignments
             WHERE channel_id=$1::text::uuid FOR UPDATE",
        )
        .bind(&fenced_channel)
        .execute(&mut *tx)
        .await;
        let code = moved
            .as_ref()
            .err()
            .and_then(|error| error.as_database_error())
            .and_then(|error| error.code())
            .map(|code| code.into_owned());
        drop(tx);
        drop(held);
        TestResult::Ok((shared, code))
    };
    // The Channel turn wait outlasts the whole mover, which ends well inside
    // the holder's 2 s idle-transaction limit.
    let reconcile = reconcile_spawn_fixture(
        h,
        &runtime,
        &movement,
        bundle_digest,
        fixture::id(98),
        Duration::from_millis(1500),
    );
    let (reconciled, moved) = tokio::join!(reconcile, mover);
    let (shared, code) = moved?;
    assert!(shared, "reconcile never took the custody fence");
    assert_eq!(
        code.as_deref(),
        Some("55P03"),
        "assignment moved during publication"
    );
    assert!(matches!(reconciled?, Ok(true)));
    let current = runtime.lock().await;
    assert_eq!(current.pending_operator_spawn(), None);
    assert_eq!(current.positioned_actor_census()?.len(), 3);
    drop(current);

    // A Channel turn that outlasts the holder's idle-transaction limit ends
    // the fence. Reconcile then decides nothing and the spawn stays pending.
    let position = serde_json::from_value(json!({"x":2,"y":0,"z":8}))?;
    let reserved = reserve_pending_spawn_fixture(
        &mut *runtime.lock().await,
        &movement,
        fixture::id(98),
        "oteryn:creature.rat",
        position,
    )
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(reserved, 1);
    let held = runtime.lock().await;
    let waiter = async move {
        let held = held;
        let (mut seen, mut ended) = (false, false);
        for _ in 0..1000 {
            let fenced: bool = sqlx::query_scalar(FENCE_HELD).fetch_one(&h.pool).await?;
            seen |= fenced;
            if seen && !fenced {
                ended = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        drop(held);
        TestResult::Ok((seen, ended))
    };
    let reconcile = reconcile_spawn_fixture(
        h,
        &runtime,
        &movement,
        bundle_digest,
        fixture::id(98),
        Duration::from_secs(10),
    );
    let (reconciled, waited) = tokio::join!(reconcile, waiter);
    assert_eq!(waited?, (true, true), "the server never ended the fence");
    assert!(reconciled?.is_err());
    assert_eq!(
        runtime.lock().await.pending_operator_spawn(),
        Some(fixture::id(98))
    );
    // The next pass, on a fresh fence, publishes the committed placement.
    let retried = reconcile_spawn_fixture(
        h,
        &runtime,
        &movement,
        bundle_digest,
        fixture::id(98),
        Duration::from_millis(1500),
    )
    .await?;
    assert!(matches!(retried, Ok(true)));
    let current = runtime.lock().await;
    assert_eq!(current.pending_operator_spawn(), None);
    assert_eq!(current.positioned_actor_census()?.len(), 4);
    drop(current);
    runtime.lock().await.retire_owner_cycle();
    let moved = delivery(&request, 75)?;
    register(h, &moved).await?;
    assert!(matches!(
        call(moved).await?,
        Reply::NotIssued {
            code: E::AdmTargetUnavailable
        }
    ));
    Ok(())
}
