//! W18: static decoration owner uses the same real named-House session as item USE.

use super::TestResult;

use super::fixture::{Harness, debug, id};

use crate::gameplay_transport::ComposedFreshAdmission;

use crate::gameplay_transport::connection::AdmittedSession;

use crate::gameplay_transport::connection::UseCommand;

use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

/// A podium whose content record has no `blocks_projectile` fact.
const UNKNOWN_SIGHT_ITEM: &str = "oteryn:item.tibia.i42367";

pub(super) async fn window_scenario(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("House fence")?;
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    let context = {
        let runtime = owner.runtime.lock().await;
        crate::durability::consume_transform::HouseActionContext::from_native_owner(
            &runtime,
            actor,
            admitted.game_session_id,
            fence,
        )
        .map_err(debug)?
    };
    let position = [32310_i32, 32804, 7]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect::<Vec<_>>();
    let bundle = owner.bundle_map().ok_or("bundle")?.overlay.base().digest();
    let fact = owner.holder.fact();
    let connection = fence.connection_generation.get();
    let apply = |command: u64, expected: u64, after: &str, current_connection: u64| {
        sqlx::query_scalar::<_, String>("SELECT game_house_base_decoration_set_fenced(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4::text::numeric,$5::text::numeric,encode($6,'hex')::uuid,$7::text::numeric,encode($8,'hex')::uuid,$9,$10,$11::text::numeric,$12::text::numeric,$13::text::numeric,$14,$15,$16,$17)")
            .bind(fence.game_session_id.as_bytes().to_vec())
            .bind(fence.character_id.as_bytes().to_vec())
            .bind(current_connection.to_string())
            .bind(fence.character_lease_generation.to_string())
            .bind(fence.scope_ownership_generation.get().to_string())
            .bind(fact.node_id().as_bytes().to_vec())
            .bind(fact.registration_revision().to_string())
            .bind(context.house().world_id().as_bytes().to_vec())
            .bind(context.house().house_key().to_owned())
            .bind(bundle.to_vec())
            .bind(command.to_string()).bind(1234_u64.to_string())
            .bind(expected.to_string()).bind("oteryn:item.tibia.i5302")
            .bind(after.to_owned()).bind(vec![u8::try_from(command).unwrap_or(0)])
            .bind(position.clone())
    };
    assert_eq!(
        apply(401, 0, "oteryn:item.tibia.i6447", connection)
            .fetch_one(&h.pool)
            .await?,
        "committed"
    );
    let original = fence;
    super::set_receipt_replay_generation(
        &h.pool,
        original,
        original.connection_generation.get() + 1,
    )
    .await?;
    let blocker = super::lock_character_root(&h.pool).await?;
    let mut replay = h.pool.begin().await?;
    sqlx::query("SET LOCAL statement_timeout='1s'")
        .execute(&mut *replay)
        .await?;
    let applied = apply(401, 0, "oteryn:item.tibia.i6447", connection)
        .fetch_one(&mut *replay)
        .await;
    replay.rollback().await?;
    let intent = [0];
    let wrong_generation = apply(401, 0, "oteryn:item.tibia.i6447", connection + 1)
        .fetch_one(&h.pool)
        .await;
    let recovered = owner
        .root
        .reconcile_house_base_decoration(
            owner.holder,
            fence,
            context.house(),
            bundle,
            crate::foundation::CommandRef::new(
                admitted.game_session_id,
                crate::foundation::CommandId::new(401).map_err(debug)?,
            ),
            &intent,
        )
        .await;
    blocker.rollback().await?;
    super::set_receipt_replay_generation(&h.pool, original, original.connection_generation.get())
        .await?;
    assert_eq!(applied?, "committed");
    assert_eq!(wrong_generation?, "stale");
    assert_eq!(recovered?, Some(UseDisposition::Committed));
    assert_eq!(
        apply(402, 0, "oteryn:item.tibia.i6447", connection)
            .fetch_one(&h.pool)
            .await?,
        "stale"
    );
    let state: (String, String) = sqlx::query_as("SELECT definition_key,revision::text FROM game_house_base_decorations WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND bundle_digest=$3 AND placement_key=1234")
        .bind(context.house().world_id().as_bytes().as_slice()).bind(context.house().house_key())
        .bind(bundle.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(state, ("oteryn:item.tibia.i6447".into(), "1".into()));
    assert_eq!(
        apply(403, 1, "oteryn:item.tibia.i3031", connection)
            .fetch_one(&h.pool)
            .await?,
        "invalid"
    );
    assert_eq!(
        apply(404, 1, "oteryn:item.tibia.i6447", connection + 1)
            .fetch_one(&h.pool)
            .await?,
        "stale",
        "a replaced connection cannot write or replay the House placement"
    );
    let mut legacy = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *legacy).await?;
    sqlx::query("UPDATE game_house_base_decoration_receipts SET original_fence=NULL
        WHERE game_session_id=encode($1,'hex')::uuid AND command_id=401")
        .bind(fence.game_session_id.as_bytes().as_slice())
        .execute(&mut *legacy).await?;
    legacy.commit().await?;
    assert_eq!(
        apply(401, 0, "oteryn:item.tibia.i6447", connection + 1)
            .fetch_one(&h.pool).await?,
        "stale",
        "a legacy receipt refuses replay",
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_base_decoration_receipts WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(fence.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(count, 1, "replay and refusals write no extra receipt");

    // The production caller resolves an actual window from the admitted House bundle.
    // The window is adjacent to, rather than on, the House arrival cell.
    let window_position = [32310_i32, 32804, 7];
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(context.house().world_id().as_bytes().as_slice())
    .bind(context.house().house_key())
    .bind(
        window_position
            .into_iter()
            .flat_map(i32::to_be_bytes)
            .collect::<Vec<_>>(),
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let position = crate::map::overlay::TilePos {
        x: 32310,
        y: 32804,
        floor: -7,
    };
    let placement = crate::map::view::placement_key(position, 1).ok_or("window placement")?;
    let target = WorldObjectTarget {
        placement: bundle.into_iter().chain(placement.to_be_bytes()).collect(),
        expected_revision: 0,
    };
    use super::item_mutation_receipt::{recover, reserve};
    use oteryn_protocol_oteryn::world_object::{decode_use_result, encode_use_intent};
    let wire = encode_use_intent(&target).map_err(debug)?;
    let (stream, reference) = reserve(owner, &admitted, &wire)?;
    let command = UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: reference.command_id().get(),
        item_fence: Some(fence),
    };
    assert_eq!(
        owner
            .use_world_object(actor, command, target.clone())
            .await
            .disposition,
        UseDisposition::Committed
    );
    // Drop the transport reservation before it publishes the writer's result.
    drop(stream);
    super::item_mutation_receipt::fail_recovery_read(owner, &admitted, reference).await?;
    let (admitted, payload) = recover(owner, admitted, reference).await?;
    assert_eq!(
        decode_use_result(&payload).map_err(debug)?,
        UseDisposition::Committed
    );
    assert_eq!(
        owner
            .use_world_object(actor, command, target.clone())
            .await
            .disposition,
        UseDisposition::Committed,
        "the immutable command is replayed before comparing its old placement revision"
    );
    assert_eq!(
        owner
            .use_world_object(
                actor,
                UseCommand {
                    command_id: 406,
                    ..command
                },
                target
            )
            .await
            .disposition,
        UseDisposition::StaleState
    );

    // W18: a placed item without its own sight fact must not hide the whole House map.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let inserted = [
        sqlx::query("INSERT INTO game_item_instances SELECT (jsonb_populate_record(NULL::game_item_instances,to_jsonb(i)||jsonb_build_object('item_instance_id',encode($1,'hex')::uuid,'definition_production_key',$2))).* FROM game_item_instances i WHERE i.item_instance_id=encode($3,'hex')::uuid")
            .bind(id(150).as_slice()).bind(UNKNOWN_SIGHT_ITEM).bind(id(71).as_slice())
            .execute(&mut *tx).await?.rows_affected(),
        sqlx::query("INSERT INTO game_item_house_interior_locations SELECT encode($1,'hex')::uuid,world_id,house_key,spatial_position,$2,encode($4,'hex')::uuid FROM game_item_house_interior_locations WHERE item_instance_id=encode($3,'hex')::uuid")
            .bind(id(150).as_slice()).bind(2_i64).bind(id(71).as_slice()).bind(id(180).as_slice())
            .execute(&mut *tx).await?.rows_affected(),
        sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision,written_xact_id) SELECT encode($1,'hex')::uuid,world_id,house_key,reclaim_subject_character_id,encode($3,'hex')::uuid,provenance_revision,written_xact_id FROM game_item_house_reclaim_provenance WHERE item_instance_id=encode($2,'hex')::uuid")
            .bind(id(150).as_slice()).bind(id(71).as_slice()).bind(id(180).as_slice())
            .execute(&mut *tx).await?.rows_affected(),
    ];
    assert_eq!(inserted, [1, 1, 1]);
    tx.commit().await?;

    // Drive the real House observer, encode its native map snapshot, then decode it as
    // the client does. The changed source placement and revision survive a fresh view.
    let mut view = crate::gameplay_transport::world_map::SessionMapView::default();
    let mut items =
        crate::gameplay_transport::item_view::SessionItemView::resume(Default::default())
            .with_map_view();
    let update = owner
        .observe_house_item_map(admitted, &mut view, &mut items)
        .await
        .ok_or("House map observer")?
        .map_err(debug)?
        .ok_or("House map snapshot")?;
    let crate::gameplay_transport::world_map::MapUpdate::Snapshot(snapshot) = update else {
        return Err("expected fresh House snapshot".into());
    };
    let map = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
        .map_err(debug)?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native content")?;
    let after = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i6447", "definition-r1"))
        .ok_or("open window")?;
    let shown = map
        .tiles
        .iter()
        .find(|tile| {
            tile.position.x == 32310 && tile.position.y == 32804 && tile.position.floor == 7
        })
        .and_then(|tile| {
            tile.items.iter().find(|item| {
                item.definition == oteryn_protocol_oteryn::world_map::MapDefinition::Item(after)
            })
        })
        .ok_or("open window native projection")?;
    assert_eq!(shown.appearance_id, 6447);
    assert_eq!(
        shown.origin,
        oteryn_protocol_oteryn::world_map::MapOrigin::BaseOrdinal {
            ordinal: 1,
            object_revision: 1
        }
    );
    let facts = native
        .item_policy(UNKNOWN_SIGHT_ITEM, "definition-r1")
        .ok_or("podium policy")?
        .record();
    assert_eq!(facts.attributes.blocks_projectile, None);
    let podium = native
        .item_index()
        .and_then(|index| index.definition_ref("Item", UNKNOWN_SIGHT_ITEM, "definition-r1"))
        .ok_or("podium reference")?;
    assert!(
        map.tiles.iter().any(|tile| {
            tile.items.iter().any(|item| {
                item.definition == oteryn_protocol_oteryn::world_map::MapDefinition::Item(podium)
                    && item.appearance_id == 42367
            })
        }),
        "the item without a sight fact is shown"
    );
    // Remove the actual guest grant while the House session still holds its actor and fence.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let revoked = sqlx::query("DELETE FROM game_house_acl_entries WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND list_key='guest' AND character_id=encode($3,'hex')::uuid")
        .bind(context.house().world_id().as_bytes().as_slice())
        .bind(context.house().house_key())
        .bind(fence.character_id.as_bytes().as_slice())
        .execute(&mut *tx).await?;
    assert_eq!(revoked.rows_affected(), 1);
    tx.commit().await?;
    let denied = owner
        .use_world_object(
            actor,
            UseCommand {
                command_id: 407,
                ..command
            },
            WorldObjectTarget {
                placement: bundle.into_iter().chain(placement.to_be_bytes()).collect(),
                expected_revision: 1,
            },
        )
        .await;
    // The receipt probe no longer checks access; the fenced decoration read refuses it.
    assert_eq!(
        denied.disposition,
        UseDisposition::NotPossible,
        "the durable House fence invalidates the session's revoked guest access"
    );
    let persisted: (String, String) = sqlx::query_as("SELECT definition_key,revision::text FROM game_house_base_decorations WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 AND bundle_digest=$3 AND placement_key=$4::text::numeric")
        .bind(context.house().world_id().as_bytes().as_slice()).bind(context.house().house_key())
        .bind(bundle.as_slice()).bind(placement.to_string()).fetch_one(&h.pool).await?;
    assert_eq!(persisted, ("oteryn:item.tibia.i6447".into(), "1".into()));
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_base_decoration_receipts WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(fence.game_session_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        total, 2,
        "actual caller replay and stale input create no extra transition"
    );
    eprintln!(
        "W18_STATIC_POSTGRES_COMPLETED window_fenced_commit_replay_stale_wrong_pair_and_revoked_acl"
    );
    Ok(())
}

pub(super) async fn aqueduct_scenario(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("House fence")?;
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    let context = {
        let runtime = owner.runtime.lock().await;
        crate::durability::consume_transform::HouseActionContext::from_native_owner(
            &runtime,
            actor,
            admitted.game_session_id,
            fence,
        )
        .map_err(debug)?
    };
    let bundle = owner.bundle_map().ok_or("bundle")?.overlay.base().digest();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,0,$2,'static-fixture',$2,$2,$2,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp()-interval '201.5 seconds',to_char(game_server_save_day(statement_timestamp()-interval '201.5 seconds'),'YYYY-MM')) ON CONFLICT(world_id,reset_epoch) DO UPDATE SET target_digest=EXCLUDED.target_digest,activated_at=EXCLUDED.activated_at,reset_month=EXCLUDED.reset_month")
        .bind(context.house().world_id().as_bytes().as_slice()).bind(bundle.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,0) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=0")
        .bind(context.house().world_id().as_bytes().as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(context.house().world_id().as_bytes().as_slice())
    .bind(context.house().house_key())
    .bind(
        [32310_i32, 32804, 7]
            .into_iter()
            .flat_map(i32::to_be_bytes)
            .collect::<Vec<_>>(),
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let changes = owner
        .house_base_decoration_facts(&context, bundle)
        .await
        .ok_or("timed House materialization")?;
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0].appearance_id, 35951,
        "offline reset epoch advances through both due phases"
    );
    assert_eq!(changes[0].revision, 1);
    let advanced: serde_json::Value = sqlx::query_scalar(
        "SELECT game_house_base_decay_advance('oteryn:item.tibia.i35949',1000000,1000000 + 402000::bigint * 100000 + 1500)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(advanced["key"], "oteryn:item.tibia.i35951");
    use super::item_mutation_receipt::{recover, reserve};
    use crate::gameplay_transport::item_rotate::{Target, execute};
    use oteryn_protocol_oteryn::{house_rotation, item_rotate, world_object};
    let placement = crate::map::view::placement_key(
        crate::map::overlay::TilePos {
            x: 32310,
            y: 32804,
            floor: -7,
        },
        1,
    )
    .ok_or("aqueduct placement")?;
    let target = WorldObjectTarget {
        placement: bundle.into_iter().chain(placement.to_be_bytes()).collect(),
        expected_revision: changes[0].revision,
    };
    let request = house_rotation::Request::Rotate(house_rotation::Target::Base(target.clone()));
    let wire = request.encode().ok_or("House map rotation wire")?;
    let (stream, reference) = reserve(owner, &admitted, &wire)?;
    assert_eq!(
        crate::gameplay_transport::house_rotation::execute(
            owner,
            admitted,
            reference.command_id().get(),
            request
        )
        .await,
        Some(house_rotation::Reply::Applied(UseDisposition::Committed))
    );
    drop(stream);
    let (admitted, payload) = recover(owner, admitted, reference).await?;
    assert_eq!(
        house_rotation::Reply::decode(&payload),
        Some(house_rotation::Reply::Applied(UseDisposition::Committed))
    );

    tokio::time::sleep(crate::gameplay_transport::map_door::WORLD_ACTION_COOLDOWN).await;
    let target = WorldObjectTarget {
        expected_revision: target.expected_revision + 1,
        ..target
    };
    let wire = item_rotate::encode(&world_object::UseTarget::WorldObject(target.clone()))
        .map_err(debug)?;
    let (stream, reference) = reserve(owner, &admitted, &wire)?;
    assert_eq!(
        execute(
            owner,
            admitted,
            reference.command_id().get(),
            Target::Map(target),
            &wire
        )
        .await,
        Some(UseDisposition::Committed)
    );
    drop(stream);
    let (_, payload) = recover(owner, admitted, reference).await?;
    assert_eq!(
        world_object::decode_use_result(&payload).map_err(debug)?,
        UseDisposition::Committed
    );
    eprintln!("W18_STATIC_POSTGRES_COMPLETED aqueduct_reset_epoch_offline_catchup");
    Ok(())
}

pub(super) async fn bed_scenario(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: AdmittedSession,
    kit: u32,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
    };
    let fence = admitted.item_fence.ok_or("House fence")?;
    let actor = admitted.runtime_actor.ok_or("House actor")?;
    let context = {
        let runtime = owner.runtime.lock().await;
        crate::durability::consume_transform::HouseActionContext::from_native_owner(
            &runtime,
            actor,
            admitted.game_session_id,
            fence,
        )
        .map_err(debug)?
    };
    let bundle = owner.bundle_map().ok_or("bundle")?.overlay.base().digest();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for y in [32804, 32805] {
        sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING")
            .bind(context.house().world_id().as_bytes().as_slice()).bind(context.house().house_key())
            .bind([32310_i32,y,7].into_iter().flat_map(i32::to_be_bytes).collect::<Vec<_>>()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let placement = crate::map::view::placement_key(
        crate::map::overlay::TilePos {
            x: 32310,
            y: 32804,
            floor: -7,
        },
        1,
    )
    .ok_or("bed placement")?;
    let target = WorldObjectTarget {
        placement: bundle.into_iter().chain(placement.to_be_bytes()).collect(),
        expected_revision: 0,
    };
    let source = owner
        .active_generation
        .and_then(|a| a.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| {
            i.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{kit}"),
                "definition-r1",
            )
        })
        .ok_or("kit definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::new(1).ok_or("handle")?),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (_, outcome, _, _) = super::house_balloon_fixtures::wire::exchange(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        &payload,
        super::house_balloon_fixtures::wire::HouseExchange {
            current: Some(source),
            after: None,
            nested: None,
            foreign_after_snapshot: None,
        },
    )
    .await?;
    assert_eq!(outcome, UseDisposition::Committed);
    let keys: Vec<String> = sqlx::query_scalar("SELECT definition_key FROM game_house_base_decorations WHERE world_id=encode($1,'hex')::uuid AND house_key=$2 ORDER BY placement_key")
        .bind(context.house().world_id().as_bytes().as_slice()).bind(context.house().house_key()).fetch_all(&h.pool).await?;
    // Crystal 201189f8 bed_modification_kits.lua:1-7, south-facing pairs.
    let expected = match kit {
        831 => [734, 735],
        832 => [742, 743],
        833 => [738, 739],
        834 => [2487, 2488],
        17972 => [17917, 17918],
        _ => return Err(format!("no Crystal bed kit {kit}").into()),
    };
    assert_eq!(keys, expected.map(|id| format!("oteryn:item.tibia.i{id}")));
    eprintln!("W18_STATIC_POSTGRES_COMPLETED bed_kit_atomic_dual_part kit={kit}");
    Ok(())
}
