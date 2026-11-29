use super::TestResult;

use super::fixture::{Harness, debug};

use crate::durability::item_decay_retire::CorpseDecayFence;

use crate::durability::item_mint::{
    GroundPlacement, ItemMintCause, ItemMintOutcome, ItemMintRequest, TypedDefinitionRef,
};

use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};

use std::time::Duration;

pub(super) async fn qualify(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    first_open: Option<AdmittedSession>,
    children: i64,
    reconcile: bool,
) -> TestResult {
    let corpse = owner
        .runtime
        .lock()
        .await
        .visible_corpses()
        .into_iter()
        .next()
        .ok_or("the committed kill has a visible corpse")?;
    if let Some(admitted) = first_open {
        assert_first_corpse_open(owner, admitted, corpse.identity, usize::try_from(children)?).await?;
    }
    let generation = owner
        .runtime
        .lock()
        .await
        .owner_fence()
        .map_err(debug)?
        .generation();
    // An unrelated ordinary item on a neighboring tile in the same scope, through MINT.
    let ground = {
        let mut candidate = h
            .root
            .freeze_item_mint(
                owner.character,
                &h.node,
                ItemMintRequest {
                    cause: ItemMintCause::for_test(
                        owner.world_id,
                        owner.channel_id,
                        generation,
                        1_000,
                        1,
                        TypedDefinitionRef {
                            family: "LootTable".into(),
                            production_key: "fixture:loot.corpse-decay-control".into(),
                            revision_ref: "definition-r1".into(),
                        },
                        "fixture:purpose.corpse-decay-control".into(),
                        0,
                    ),
                    item: TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: "oteryn:item.tibia.i3031".into(),
                        revision_ref: "definition-r1".into(),
                    },
                    quantity: 1,
                    ground: GroundPlacement {
                        spatial_position:
                            crate::durability::map_item_mint_audit::map_item_spatial_position(
                                corpse
                                    .position
                                    .x
                                    .checked_add(1)
                                    .ok_or("Ground x")?
                                    .try_into()?,
                                corpse.position.y.try_into()?,
                                corpse.position.floor.try_into()?,
                            ),
                        corpse_ref: vec![3; 16],
                        map_revision: "map-1".into(),
                        content_revision: "content-1".into(),
                        native_room_placement_context: vec![6; 16],
                    },
                    content_revision: "content-1".into(),
                    ruleset_revision: "ruleset-1".into(),
                    sim_revision: "sim-1".into(),
                },
            )
            .await
            .map_err(|error| format!("ordinary Ground MINT freeze: {error:?}"))?;
        let permit = owner.spell_lane_permit().await.ok_or("item lane")?;
        match h
            .root
            .commit_item_mint(&permit, owner.character, &h.node, &mut candidate)
            .await
            .map_err(|error| format!("ordinary Ground MINT commit: {error:?}"))?
        {
            ItemMintOutcome::Committed(item) => item.item_instance_id,
            other => return Err(debug(other)),
        }
    };
    owner.tick_timed_items().await;
    assert_eq!(
        retire_count(h).await?,
        0,
        "a young corpse never retires early"
    );
    assert_eq!(
        owner.runtime.lock().await.visible_corpses(),
        vec![corpse.clone()]
    );

    // Move only the fixture's durable clock anchor, using the same maintenance technique as
    // corpse_decay_postgres_cases. The production deadline checks and writer stay enabled.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_item_mint_receipts SET materialized_at = floor(extract(epoch FROM clock_timestamp())*1000)::bigint - 61000 WHERE item_instance_id = encode($1,'hex')::uuid")
        .bind(corpse.item.item_instance_id.as_slice())
        .execute(&mut *tx).await?;
    // Ordinary Ground has no materialization deadline column: age its creation receipt only.
    sqlx::query("UPDATE game_item_mint_receipts SET occurred_at = floor(extract(epoch FROM clock_timestamp())*1000)::bigint - 61000 WHERE item_instance_id = encode($1,'hex')::uuid")
        .bind(ground.as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;

    if reconcile {
        let permit = owner.spell_lane_permit().await.ok_or("item lane")?;
        h.root
            .retire_decayed_corpse(
                &permit,
                owner.character,
                &h.node,
                CorpseDecayFence {
                    // W02 keeps this pinned Channel fixture in its exact tagged scope.
                    runtime_scope: crate::foundation::RuntimeScopeRefV1::channel(
                        owner.world_id,
                        owner.channel_id,
                    ),
                    scope_ownership_generation: generation,
                },
                corpse.item.item_instance_id,
            )
            .await
            .map_err(debug)?;
        assert_eq!(owner.runtime.lock().await.visible_corpses().len(), 1);
    }
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    // Run the same timer loop serve_gameplay polls, with no client packet or connection tick.
    let stop = oteryn_foundation::CancellationToken::new();
    let observe = async {
        loop {
            if retire_count(h).await? == children + 1
                && owner.runtime.lock().await.visible_corpses().is_empty()
            {
                stop.cancel();
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(15), async {
        let (_, result) =
            super::fixture::join_two(owner.run_source_owner_cycles(&stop), observe).await;
        result
    })
    .await??;
    assert_eq!(retire_count(h).await?, children + 1);
    let remaining: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_item_corpse_container_entries")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(remaining, 0, "no loot is spilled to Ground");
    let grounds: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_ground_locations")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(grounds, 1, "only the ordinary Ground item remains");
    let retired: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_instances WHERE lifecycle = 2 AND quantity = 0",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(retired, children + 1);
    let ordinary: (i16, i64) = sqlx::query_as("SELECT i.lifecycle, i.quantity FROM game_item_instances i JOIN game_item_ground_locations g USING(item_instance_id) WHERE i.item_instance_id = encode($1,'hex')::uuid")
        .bind(ground.as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        ordinary,
        (1, 1),
        "ordinary Ground survives the same elapsed time"
    );
    assert!(
        owner
            .runtime
            .lock()
            .await
            .bound_corpse(corpse.identity)
            .is_none()
    );
    // A subsequent item clock pass cannot emit another retirement for any of these items.
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    owner.tick_timed_items().await;
    assert_eq!(retire_count(h).await?, children + 1);
    Ok(())
}

async fn retire_count(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_decay_retire_receipts")
            .fetch_one(&h.pool)
            .await?,
    )
}

pub(super) async fn assert_first_corpse_open(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    identity: [u8; 16],
    children: usize,
) -> TestResult {
    use super::autowalk_fixtures::{read, send};
    use crate::durability::item_transfer::with_refused_first_corpse_read;
    use crate::gameplay_transport::{
        capabilities::SelectedCapabilities,
        connection::{
            ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
        },
    };
    use oteryn_protocol_oteryn::{
        CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk,
        decode_state_delta, decode_wire_envelope,
        item_view::{CAPABILITY_ITEM_VIEW_MOVE_V1, STATE_DOMAIN_OPEN_CONTAINER, decode_open_container},
        world_object::{
            COMMAND_TYPE_USE_INTENT, UseDisposition, decode_use_result, encode_use_item_intent,
        },
        world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
        world_spatial_entities::{
            CAPABILITY_WORLD_SPATIAL_ENTITIES, EntityDetail,
            decode_world_spatial_entities_snapshot_with_item_handles,
        },
    };
    use tokio::io::AsyncWriteExt;

    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[CAPABILITY_ITEM_VIEW_MOVE_V1, CAPABILITY_WORLD_SPATIAL_ENTITIES],
    )
    .ok_or("corpse view capabilities")?;
    let command_id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let drive = async {
        let mut handle = None;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            match envelope.message_type() {
                MessageType::SnapshotChunk => {
                    for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                        if domain.domain_id == STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY {
                            let snapshot = decode_world_spatial_entities_snapshot_with_item_handles(
                                domain.payload,
                            )
                            .map_err(debug)?;
                            handle = snapshot.entities.iter().find_map(|entry| match entry.detail {
                                EntityDetail::Object { item_handle, .. }
                                    if entry.entity.identity == identity =>
                                {
                                    item_handle
                                }
                                _ => None,
                            });
                        }
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let handle = handle.ok_or("published corpse handle")?;
        send(
            &mut client,
            command_id,
            COMMAND_TYPE_USE_INTENT,
            &encode_use_item_intent(handle),
        )
        .await?;
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(envelope.payload())?;
                assert_eq!(reply.command_id, command_id);
                assert_eq!(reply.status, CommandStatus::Accepted);
                assert_eq!(
                    decode_use_result(reply.payload).map_err(debug)?,
                    UseDisposition::Committed,
                    "the first USE must open the corpse"
                );
                break;
            }
        }
        loop {
            let frame = read(&mut client).await?;
            let envelope = decode_wire_envelope(&frame)?;
            if envelope.message_type() == MessageType::StateDelta {
                let delta = decode_state_delta(envelope.payload())?;
                if delta.domain_id == STATE_DOMAIN_OPEN_CONTAINER {
                    let opened = decode_open_container(delta.payload).map_err(debug)?;
                    assert_eq!(opened.container_handle, Some(handle));
                    assert_eq!(opened.entries.len(), children);
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let serving = with_refused_first_corpse_read(Box::pin(serve_admitted(
        &mut server, admitted, owner, IDLE_LIVENESS,
    )));
    let ((end, injected), result) =
        tokio::time::timeout(Duration::from_secs(30), super::fixture::join_two(serving, drive))
            .await?;
    result?;
    assert!(matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)));
    assert!(injected, "the first issued corpse read returned the transient failure");
    Ok(())
}
