//! W18 explicit730 protocol -> selected capability -> composed owner -> PostgreSQL.
use super::*;
use oteryn_protocol_oteryn::house_rotation as rotation;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;

pub(super) async fn scenario(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
    case: Case,
    before: &Value,
) -> TestResult {
    use super::scenario::{custody, item, receipts};
    let after_id = match case {
        Case::Decoration(_, after) => after,
        Case::NativeNoop(source) => source,
        _ => return Err("not rotation case".into()),
    };
    let old_custody = custody(h).await?;
    let before_graph = if matches!(case, Case::Decoration(34278, _)) {
        stock_cupboard(owner, admitted).await?;
        Some(cupboard_graph(h).await?)
    } else {
        None
    };
    let (next, query, _) = exchange(owner, admitted, 1, rotation::Request::Query(0)).await?;
    admitted = next;
    let rotation::Reply::Catalogue(catalogue) = query else {
        return Err("native rotation catalogue".into());
    };
    let target = catalogue
        .entries
        .iter()
        .find(|entry| matches!(&entry.target,rotation::Target::Item{item,..} if *item==id(71)))
        .ok_or("actual nearby House furniture")?;
    assert!(!target.label.contains("oteryn:"));
    assert_eq!(
        target.target,
        rotation::Target::Item {
            item: id(71),
            expected_revision: 1
        }
    );
    let request = rotation::Request::Rotate(target.target.clone());
    let (next, reply, status) = exchange(owner, admitted, 2, request.clone()).await?;
    admitted = next;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(reply, rotation::Reply::Applied(UseDisposition::Committed));
    let after = item(h).await?;
    assert_eq!(
        after["definition_production_key"],
        format!("oteryn:item.tibia.i{after_id}")
    );
    let unchanged = matches!(case, Case::NativeNoop(_));
    assert_eq!(after["state_revision"], if unchanged { 1 } else { 2 });
    assert_eq!(
        after["minted_transaction_id"],
        before["minted_transaction_id"]
    );
    assert_eq!(custody(h).await?, old_custody);
    assert_eq!(receipts(h).await?, if unchanged { 0 } else { 1 });
    if unchanged {
        assert_eq!(after, *before);
    }
    let (next, replay, status) = exchange(owner, admitted, 2, request.clone()).await?;
    admitted = next;
    assert_eq!(status, CommandStatus::DuplicateReplay);
    assert_eq!(replay, reply);
    assert_eq!(item(h).await?, after);
    assert_eq!(receipts(h).await?, if unchanged { 0 } else { 1 });
    let (next, query, _) = exchange(owner, admitted, 3, rotation::Request::Query(0)).await?;
    admitted = next;
    let rotation::Reply::Catalogue(catalogue) = query else {
        return Err("refreshed rotation catalogue".into());
    };
    let target = catalogue
        .entries
        .iter()
        .find(|entry| matches!(&entry.target,rotation::Target::Item{item,..} if *item==id(71)))
        .ok_or("refreshed House furniture")?;
    assert_eq!(
        target.target,
        rotation::Target::Item {
            item: id(71),
            expected_revision: if unchanged { 1 } else { 2 }
        }
    );
    let stale_request = rotation::Request::Rotate(rotation::Target::Item {
        item: id(71),
        expected_revision: if unchanged { 2 } else { 1 },
    });
    let (next, stale, status) = exchange(owner, admitted, 4, stale_request).await?;
    admitted = next;
    assert_eq!(status, CommandStatus::Accepted);
    assert_eq!(stale, rotation::Reply::Applied(UseDisposition::StaleState));
    assert_eq!(item(h).await?, after);
    assert_eq!(receipts(h).await?, if unchanged { 0 } else { 1 });
    // The real durable owner independently replays history even if ingress has
    // lost its transient reply directory and the session has a new controller.
    let context = {
        let runtime = owner.runtime.lock().await;
        crate::durability::consume_transform::HouseActionContext::from_native_owner(
            &runtime,
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            admitted.item_fence.ok_or("fence")?,
        )
        .map_err(debug)?
    }
    .with_rotation(1);
    let mut intent = rotation::COMMAND.to_be_bytes().to_vec();
    intent.extend(request.encode().ok_or("rotation encode")?);
    let command = crate::durability::consume_transform::ConsumeTransformRequest {
        command: crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(2).map_err(debug)?,
        ),
        source: id(71),
        target: None,
        intent,
    };
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let replay = if unchanged {
        owner
            .root
            .consume_transform_in_house(owner.holder, context, command, native)
            .await?
    } else {
        let original = context.fence();
        super::super::set_receipt_replay_generation(
            &h.pool,
            original,
            original.connection_generation.get() + 1,
        )
        .await?;
        let blocker = super::super::lock_character_root(&h.pool).await?;
        let probe = owner
            .root
            .reconcile_house_item_action(owner.holder, context.fence(), context.house(), &command)
            .await;
        let replay = owner
            .root
            .consume_transform_in_house(owner.holder, context, command, native)
            .await;
        blocker.rollback().await?;
        super::super::set_receipt_replay_generation(
            &h.pool,
            original,
            original.connection_generation.get(),
        )
        .await?;
        assert_eq!(
            probe?.ok_or("committed House USE receipt")?.disposition,
            UseDisposition::Committed
        );
        replay?
    };
    assert_eq!(replay.disposition, UseDisposition::Committed);
    assert!(!replay.fresh);
    assert_eq!(item(h).await?, after);
    if let Some((mut root, edges)) = before_graph {
        root["definition_production_key"] = after["definition_production_key"].clone();
        assert_eq!(
            cupboard_graph(h).await?,
            (root, edges),
            "rotation and replay preserve the capacity, child edges and reclaim provenance"
        );
    }
    if matches!(case, Case::Decoration(2358, _)) {
        instance_receipts(owner, h, admitted).await?;
    }
    if !unchanged {
        let actor = admitted.runtime_actor.ok_or("House actor")?;
        owner.runtime.lock().await.record_house_control_loss(
            actor, admitted.game_session_id, crate::foundation::ControlLossMark {
                epoch: 1, grace_deadline: i64::MAX,
            },
        ).map_err(debug)?;
        assert_eq!(
            crate::gameplay_transport::house_rotation::execute(owner, admitted, 2, request).await,
            Some(rotation::Reply::Applied(UseDisposition::Committed)),
            "the committed receipt precedes the live House control check",
        );
    }
    eprintln!(
        "W18 POSTGRES_CASE_COMPLETED explicit730 real_catalogue_route_mutation_duplicate_and_durable_replay source={after_id}"
    );
    Ok(())
}

async fn instance_receipts(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: AdmittedSession,
) -> TestResult {
    use super::super::item_mutation_receipt::{fail_recovery_read, recover, reserve};
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::command_write::with_lost_use_ack;
    use crate::gameplay_transport::item_rotate::{Target, execute};
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::{item_rotate, world_object};
    let request = rotation::Request::Rotate(rotation::Target::Item {
        item: id(71),
        expected_revision: 2,
    });
    let wire = request.encode().ok_or("House rotation wire")?;
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
    );
    let before = super::scenario::receipts(h).await?;
    let commands = [(rotation::COMMAND, wire)];
    let replies = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        with_lost_use_ack(super::super::store_fixtures::serve(
            owner,
            &mut admitted,
            &commands,
        )),
    )
    .await??;
    assert_eq!(
        super::scenario::receipts(h).await?,
        before + 1,
        "the actual rotation writer must commit"
    );
    assert!(
        replies.is_empty(),
        "the original rotation must stay pending for receipt recovery"
    );
    fail_recovery_read(owner, &admitted, reference).await?;
    let (admitted, payload) = recover(owner, admitted, reference).await?;
    assert_eq!(
        rotation::Reply::decode(&payload),
        Some(rotation::Reply::Applied(UseDisposition::Committed))
    );

    let (admitted, reply, status) =
        exchange_with_holder(owner, admitted, reference.command_id().get(), request, true).await?;
    assert_eq!(status, CommandStatus::DuplicateReplay);
    assert_eq!(reply, rotation::Reply::Applied(UseDisposition::Committed));

    owner.root.await_ready().await?;
    let wire = item_rotate::encode(&world_object::UseTarget::Item(std::num::NonZeroU64::MIN))
        .map_err(debug)?;
    let (stream, reference) = reserve(owner, &admitted, &wire)?;
    assert_eq!(
        execute(
            owner,
            admitted,
            reference.command_id().get(),
            Target::Item(ItemKey::Instance(id(71))),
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
    Ok(())
}

async fn stock_cupboard(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_move::{LoopMove, LoopMoveResult, LoopTarget};
    use crate::gameplay_transport::item_view::ItemKey;

    let actor = admitted.runtime_actor.ok_or("House actor")?;
    for (child, parent, command_id) in [(72, 71, 100), (73, 72, 101)] {
        assert_eq!(
            owner
                .move_loop_item(
                    actor,
                    UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id,
                        item_fence: admitted.item_fence,
                    },
                    LoopMove {
                        item: ItemKey::Instance(id(child)),
                        count: None,
                        target: LoopTarget::Container(ItemKey::Instance(id(parent))),
                        slot: None,
                    },
                )
                .await,
            LoopMoveResult::Committed
        );
    }
    Ok(())
}

async fn cupboard_graph(h: &Harness) -> TestResult<(Value, Vec<Value>)> {
    let root: Value = sqlx::query_scalar(
        "SELECT to_jsonb(r) FROM game_house_container_roots r
         WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .fetch_one(&h.pool)
    .await?;
    let edges: Vec<Value> = sqlx::query_scalar(
        "SELECT jsonb_build_object('edge',to_jsonb(n),'item',to_jsonb(i),'reclaim',to_jsonb(p))
         FROM game_item_nested_entries n JOIN game_item_instances i USING(item_instance_id,world_id)
         JOIN game_house_nested_reclaim_provenance p USING(item_instance_id,world_id)
         WHERE n.item_instance_id IN (encode($1,'hex')::uuid,encode($2,'hex')::uuid)
         ORDER BY n.item_instance_id",
    )
    .bind(id(72).as_slice())
    .bind(id(73).as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(edges.len(), 2);
    Ok((root, edges))
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: rotation::Request,
) -> TestResult<(AdmittedSession, rotation::Reply, CommandStatus)> {
    exchange_with_holder(owner, admitted, id, request, false).await
}

async fn exchange_with_holder(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: rotation::Request,
    hold_holder: bool,
) -> TestResult<(AdmittedSession, rotation::Reply, CommandStatus)> {
    let (admitted, result) =
        exchange_wire(owner, admitted, id, request, hold_holder, false).await?;
    let (reply, status) = result.ok_or("missing rotation reply")?;
    Ok((admitted, reply, status))
}

async fn exchange_wire(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    request: rotation::Request,
    hold_holder: bool,
    lose_ack: bool,
) -> TestResult<(AdmittedSession, Option<(rotation::Reply, CommandStatus)>)> {
    let payload = request.encode().ok_or("request encode")?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let generation = admitted.continuity.connection_generation;
    let client_task = async {
        loop {
            let bytes = super::super::item_look_fixtures::read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let _holder = if hold_holder {
            Some(owner.root.issue_ready_semantic_pass().await.map_err(debug)?)
        } else {
            None
        };
        let bytes = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id: id,
                command_type: rotation::COMMAND,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        client.write_u32(u32::try_from(bytes.len())?).await?;
        client.write_all(&bytes).await?;
        if !lose_ack {
            client.shutdown().await?;
        }
        let mut reply = None;
        loop {
            let length = match client.read_u32().await {
                Ok(length) => usize::try_from(length)?,
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            };
            let mut bytes = vec![0; length];
            client.read_exact(&mut bytes).await?;
            let envelope = decode_wire_envelope(&bytes).map_err(debug)?;
            if envelope.message_type() == MessageType::CommandResult {
                let response = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(response.command_id, id);
                reply = Some((
                    rotation::Reply::decode(response.payload)
                        .ok_or("decoded native rotation reply")?,
                    response.status,
                ));
                if lose_ack {
                    client.shutdown().await?;
                }
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(reply)
    };
    let serving = async {
        let serve = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
        let end = if lose_ack {
            crate::gameplay_transport::command_write::with_lost_use_ack(serve).await
        } else {
            serve.await
        };
        drop(server);
        end
    };
    use std::future::Future;
    use std::task::Poll;
    let mut serving = std::pin::pin!(serving);
    let mut client_task = std::pin::pin!(client_task);
    let (mut end, mut result) = (None, None);
    tokio::time::timeout(
        std::time::Duration::from_secs(30),
        std::future::poll_fn(|context| {
            if end.is_none()
                && let Poll::Ready(value) = serving.as_mut().poll(context)
            {
                end = Some(value);
            }
            if result.is_none()
                && let Poll::Ready(value) = client_task.as_mut().poll(context)
            {
                result = Some(value);
            }
            if end.is_some() && result.is_some() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        }),
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(admitted) = end.ok_or("server ended")? else {
        return Err("rotation server admission lost".into());
    };
    let reply = result.ok_or("rotation client ended")??;
    Ok((admitted, reply))
}
