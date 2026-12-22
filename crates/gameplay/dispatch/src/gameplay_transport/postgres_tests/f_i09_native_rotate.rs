use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE, create_other_house_owner, initialize_transfer_source,
    initialize_transfer_source_for_owner, prepare_owned_session, prepare_transfer_scene,
};
use super::item_look_fixtures::seed_main_backpack;
use super::{TestResult, antidup, item_mutation_receipt};
use crate::durability::item_loop_move::ITEM_LOOP_DROP_REF_PREFIX;
use crate::durability::item_rotate::ChannelRotateTarget;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::item_rotate::{Target, execute};
use crate::gameplay_transport::item_view::ItemKey;
use crate::gameplay_transport::session_ingress::{ItemMutationReceipt, RotationReply};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use oteryn_protocol_oteryn::container_tree::{
    self as tree, ContainerViewIntent, ContainerViewOutcome,
};
use oteryn_protocol_oteryn::item_rotate::{self as rotate, UseDisposition};
use oteryn_protocol_oteryn::item_view::{self, ItemHandle};
use oteryn_protocol_oteryn::world_map::{self as map, MapDefinition, MapOrigin};
use oteryn_protocol_oteryn::world_object::UseTarget;
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_snapshot_chunk,
    decode_state_delta, decode_wire_envelope, encode_client_command,
};
use serde_json::Value;
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const CHAIR: &str = "oteryn:item.tibia.i2358";
const ROTATED: &str = "oteryn:item.tibia.i2359";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Ground,
    Carried,
    Unselected,
    Malformed,
    Inaccessible,
    Revoked,
    HouseDenied,
    LostReply,
    Interrupted,
}

#[test]
fn native_ground_rotate_preserves_instance_and_publishes_map_delta() -> TestResult {
    run_case(
        "native_ground_rotate_preserves_instance_and_publishes_map_delta",
        Case::Ground,
    )
}

#[test]
fn native_carried_rotate_preserves_instance_and_publishes_container_delta() -> TestResult {
    run_case(
        "native_carried_rotate_preserves_instance_and_publishes_container_delta",
        Case::Carried,
    )
}

#[test]
fn native_rotate_without_selected_capability_is_rejected_without_writing() -> TestResult {
    run_case(
        "native_rotate_without_selected_capability_is_rejected_without_writing",
        Case::Unselected,
    )
}

#[test]
fn native_rotate_with_malformed_target_is_rejected_without_writing() -> TestResult {
    run_case(
        "native_rotate_with_malformed_target_is_rejected_without_writing",
        Case::Malformed,
    )
}

#[test]
fn native_rotate_with_inaccessible_handle_is_stale_without_writing() -> TestResult {
    run_case(
        "native_rotate_with_inaccessible_handle_is_stale_without_writing",
        Case::Inaccessible,
    )
}

#[test]
fn native_rotate_with_revoked_container_view_is_stale_without_writing() -> TestResult {
    run_case(
        "native_rotate_with_revoked_container_view_is_stale_without_writing",
        Case::Revoked,
    )
}

#[test]
fn native_house_rotate_after_guest_access_is_revoked_leaves_placement_unchanged() -> TestResult {
    run_case(
        "native_house_rotate_after_guest_access_is_revoked_leaves_placement_unchanged",
        Case::HouseDenied,
    )
}

#[test]
fn native_rotate_lost_reply_replays_after_reconnect_without_rotating_twice() -> TestResult {
    run_case(
        "native_rotate_lost_reply_replays_after_reconnect_without_rotating_twice",
        Case::LostReply,
    )
}

#[test]
fn interrupted_rotation_leaves_no_orientation_or_receipt_for_the_next_session() -> TestResult {
    run_case(
        "interrupted_rotation_leaves_no_orientation_or_receipt_for_the_next_session",
        Case::Interrupted,
    )
}

fn run_case(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    antidup::run_case(name, move || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "f_i09_native", true, false).await?;
            let result = scenario(&h, case).await;
            h.cleanup().await?;
            result?;
            eprintln!("POSTGRES_CASE_COMPLETED {name}");
            Ok(())
        })
    })
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    super::reset();
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let active = controller.active().ok_or("active generation")?;
    let index = active
        .native_gameplay()
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let rotated_ref = index
        .definition_ref("Item", ROTATED, "definition-r1")
        .ok_or("rotated reference")?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    if matches!(case, Case::HouseDenied | Case::LostReply) {
        owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
            &[11, 18, 30],
            crate::foundation::RuntimeScopeRefV1::channel(
                deps.admitted.world_id,
                deps.admitted.channel_id,
            ),
            1,
            "policy-1",
            owner.offered_capabilities(),
        )
        .map_err(debug)?;
    }

    let mut admitted = if case == Case::HouseDenied {
        let house_owner = create_other_house_owner(h, &authority, &evidence.evidence).await?;
        initialize_transfer_source_for_owner(
            h,
            &owner,
            &deps,
            cells.scope().generation_digest,
            house_owner,
        )
        .await?
    } else {
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?
    };
    let mut caps = vec![4, 6, 11, 12, 14, 15, 18];
    if matches!(case, Case::HouseDenied | Case::LostReply) {
        caps.push(30);
    }
    if case == Case::HouseDenied {
        caps.extend([49, 86]);
    }
    caps.push(499);
    if case != Case::Unselected {
        caps.push(rotate::CAPABILITY_ITEM_ROTATE_V1);
    }
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &caps)
            .ok_or("Rotate capabilities")?;
    assert_eq!(admitted.continuity.selected_capabilities.as_slice(), caps);
    match case {
        Case::Ground => seed_ground(h, &owner, admitted).await?,
        Case::HouseDenied => {
            admitted = enter_house_as_guest(h, &owner, admitted).await?;
            seed_house_chair(h, &owner, admitted).await?;
        }
        _ => seed_main_backpack(h, &[(CHAIR, 1)]).await?,
    }
    let before = state(h).await?;
    assert_eq!(before.0["definition_production_key"], CHAIR);
    assert_eq!(before.0["state_revision"], 1);
    assert_eq!(before.0["quantity"], 1);
    assert!(before.1.is_object());
    assert_eq!(before.2, 0);

    match case {
        Case::LostReply | Case::Interrupted => {
            interrupted_or_lost(h, &owner, admitted, case, &before).await?;
        }
        _ => exchange(h, &owner, admitted, case, rotated_ref).await?,
    }
    let after = state(h).await?;
    if matches!(case, Case::Ground | Case::Carried | Case::LostReply) {
        let mut expected = before.0.clone();
        expected["definition_production_key"] = Value::from(ROTATED);
        expected["state_revision"] = Value::from(2);
        let receipt: (String, Value, String) = sqlx::query_as(
            "SELECT transaction_id::text,before_item,after_key FROM game_generic_item_rotate_receipts",
        ).fetch_one(&h.pool).await?;
        assert_eq!(receipt.1, before.0);
        assert_eq!(receipt.2, ROTATED);
        expected["last_transaction_id"] = Value::from(receipt.0);
        assert_eq!(after, (expected, before.1, 1));
    } else {
        assert_eq!(after, before);
    }
    Ok(())
}

type State = (Value, Value, i64);

async fn state(h: &Harness) -> TestResult<State> {
    Ok(sqlx::query_as(
        "SELECT to_jsonb(i),
            COALESCE((SELECT to_jsonb(c) FROM game_item_container_entries c WHERE c.item_instance_id=i.item_instance_id),
                     (SELECT to_jsonb(g) FROM game_item_ground_locations g WHERE g.item_instance_id=i.item_instance_id),
                     (SELECT to_jsonb(h) FROM game_item_house_interior_locations h WHERE h.item_instance_id=i.item_instance_id)),
            (SELECT count(*) FROM game_generic_item_rotate_receipts)
         FROM game_item_instances i WHERE i.item_instance_id=encode($1,'hex')::uuid",
    ).bind(id(71).as_slice()).fetch_one(&h.pool).await?)
}

async fn seed_ground(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let scope = owner.terrain_scope().ok_or("terrain scope")?;
    let fence = admitted.item_fence.ok_or("item fence")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let (at, frame_binding) = {
        let mut runtime = owner.runtime.lock().await;
        let at = crate::gameplay_transport::bundle_map_position(
            &mut runtime,
            owner.movement_cells(),
            actor,
        )
        .ok_or("map position")?
        .at;
        (at, runtime.content_pin().frame_binding_digest())
    };
    let content_revision = format!(
        "sha256:{}",
        scope
            .content_generation
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let drop_ref = [ITEM_LOOP_DROP_REF_PREFIX, id(71).as_slice()].concat();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,
            definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',1,1,encode($1,'hex')::uuid)",
    ).bind(id(71).as_slice()).bind(admitted.world_id.as_bytes().as_slice()).bind(CHAIR).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_item_ground_locations(item_instance_id,world_id,channel_id,
            runtime_scope_ownership_generation,spatial_position,corpse_ref,map_revision,content_revision,
            native_room_placement_context,stack_ordinal)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,
            int4send($5)||int4send($6)||int2send($7),$8,$9,$10,
            $11,nextval('game_item_ground_stack_ordinal_seq'))",
    ).bind(id(71).as_slice()).bind(admitted.world_id.as_bytes().as_slice())
     .bind(admitted.channel_id.as_bytes().as_slice()).bind(fence.scope_ownership_generation.get().to_string())
     .bind(at.x).bind(at.y).bind(at.floor).bind(drop_ref).bind(scope.map_revision)
     .bind(content_revision).bind(frame_binding.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn enter_house_as_guest(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<AdmittedSession> {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        // The closed entrance door admits a guest only through its own door list.
        "INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id)
         SELECT encode($1,'hex')::uuid,$2,entry,encode($3,'hex')::uuid
         FROM unnest(ARRAY['guest','door:32309:32804:-7']) AS lists(entry)",
    )
    .bind(id(42).as_slice())
    .bind(TRANSFER_TEST_HOUSE)
    .bind(id(41).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let mut request = vec![8, 1, 18, u8::try_from(TRANSFER_TEST_HOUSE.len())?];
    request.extend(TRANSFER_TEST_HOUSE.as_bytes());
    let (inside, reply) = owner
        .transfer_house(admitted, 1, &request)
        .await
        .ok_or("House handoff")?;
    inside.ok_or_else(|| format!("House guest admission refused: {reply:?}").into())
}

async fn seed_house_chair(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    seed_main_backpack(h, &[(CHAIR, 1)]).await?;
    let position = owner
        .runtime
        .lock()
        .await
        .house_actor_state(
            admitted.runtime_actor.ok_or("House actor")?,
            admitted.game_session_id,
        )
        .map_err(debug)?
        .position;
    let position: Vec<u8> = [position.x, position.y, i32::from(position.floor)]
        .into_iter()
        .flat_map(i32::to_be_bytes)
        .collect();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(id(42).as_slice())
    .bind(TRANSFER_TEST_HOUSE)
    .bind(&position)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(71).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($1,'hex')::uuid)",
    ).bind(id(71).as_slice()).bind(id(42).as_slice()).bind(TRANSFER_TEST_HOUSE).bind(&position).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision)
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($1,'hex')::uuid,1)",
    ).bind(id(71).as_slice()).bind(id(42).as_slice()).bind(TRANSFER_TEST_HOUSE).bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn interrupted_or_lost(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Case,
    before: &State,
) -> TestResult {
    let intent = rotate::encode(&UseTarget::Item(NonZeroU64::MIN)).map_err(debug)?;
    let (stream, reference) = item_mutation_receipt::reserve(owner, &admitted, &intent)?;
    if case == Case::Interrupted {
        let operation = execute(
            owner,
            admitted,
            reference.command_id().get(),
            Target::Item(ItemKey::Instance(id(71))),
            &intent,
        );
        antidup::interrupt(
            &h.pool,
            "LOCK TABLE game_generic_item_rotate_receipts IN SHARE MODE",
            operation,
        )
        .await?;
        drop(stream);
        let next = antidup::relogin(h, admitted).await?;
        assert_ne!(next, admitted.game_session_id);
        assert_eq!(&state(h).await?, before);
        assert_eq!(
            execute(
                owner,
                admitted,
                reference.command_id().get(),
                Target::Item(ItemKey::Instance(id(71))),
                &intent,
            )
            .await,
            Some(UseDisposition::StaleState)
        );
    } else {
        // Arm the write transaction, after the composed route's independent receipt probe.
        let fence = admitted.item_fence.ok_or("item fence")?;
        let native = owner
            .active_generation
            .and_then(|active| active.native_gameplay())
            .ok_or("native content")?;
        let permit = owner
            .optional_spell_lane_permit()
            .await
            .ok_or("Channel lane")?;
        owner.mark_item_mutation(
            reference,
            ItemMutationReceipt::ChannelRotation {
                map: false,
                intent: intent.clone(),
                reply: RotationReply::Generic,
            },
        );
        let operation = owner.root.rotate_channel_item(
            &permit,
            owner.character,
            owner.holder,
            fence,
            reference,
            owner.terrain_scope().ok_or("terrain scope")?,
            rotate::COMMAND_TYPE_ITEM_ROTATE,
            intent.clone(),
            ChannelRotateTarget::Instance {
                item: id(71),
                origin: (0, 0, 0),
            },
            native,
        );
        let (reply, committed) = crate::durability::with_stalled_commit_response(operation).await;
        drop(permit);
        assert!(
            committed,
            "the database accepted COMMIT before its response was lost"
        );
        assert!(
            matches!(
                reply,
                Err(crate::durability::DurabilityError::CommitOutcomeUnknown)
            ),
            "{reply:?}"
        );
        owner.states.command_ingress.wait_for_use_receipt(reference);
        drop(stream);
        assert_eq!(state(h).await?.2, 1);
        super::maintain_ready(owner.root).await?;
        assert_eq!(
            owner
                .lose_control_for_cause(admitted, Duration::ZERO, None)
                .await,
            ControlLossResult::Recorded,
        );
        let original_sequence = admitted.continuity.server_sequence;
        let (_, reply) = item_mutation_receipt::resume_replay_command(
            owner,
            admitted,
            reference,
            rotate::COMMAND_TYPE_ITEM_ROTATE,
            &intent,
            original_sequence,
        )
        .await?;
        assert_eq!(
            reply,
            rotate::encode_use_result(UseDisposition::Committed).map_err(debug)?
        );
    }
    Ok(())
}

async fn exchange(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Case,
    rotated_ref: NonZeroU32,
) -> TestResult {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS);
    let driving = async {
        let result = drive(h, &mut client, admitted, case, rotated_ref).await;
        client.shutdown().await?;
        result
    };
    let (end, result) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(serving, driving),
    )
    .await?;
    result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn send(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult {
    write_frame(
        client,
        &encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: id,
                command_type: kind,
                payload,
            },
        )
        .map_err(debug)?,
    )
    .await?;
    Ok(())
}

async fn drive(
    h: &Harness,
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    case: Case,
    rotated_ref: NonZeroU32,
) -> TestResult {
    let mut backpack = None;
    let mut binding = None;
    let mut ground = None;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotCommit {
            break;
        }
        if envelope.message_type() != MessageType::SnapshotChunk {
            continue;
        }
        let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
        for domain in domains {
            match domain.domain_id {
                item_view::STATE_DOMAIN_CHARACTER_INVENTORY => {
                    backpack = item_view::decode_character_inventory_with_appearances(
                        domain.payload,
                        true,
                        true,
                    )
                    .map_err(debug)?
                    .main_backpack
                    .map(|item| item.handle);
                }
                map::STATE_DOMAIN_WORLD_MAP_VIEW => {
                    let map = map::decode_world_map_snapshot(domain.payload).map_err(debug)?;
                    ground = map
                        .tiles
                        .iter()
                        .flat_map(|tile| &tile.items)
                        .find_map(|item| match item.origin {
                            MapOrigin::Handle(handle) if item.appearance_id == 2358 => Some(handle),
                            _ => None,
                        });
                    binding = Some(map.header);
                }
                _ => {}
            }
        }
    }

    let mut command = admitted.continuity.next_command_id;
    let handle = match case {
        Case::Ground | Case::HouseDenied => {
            ground.ok_or("map snapshot must contain the ground chair handle")?
        }
        Case::Carried | Case::Revoked | Case::Unselected => {
            let (handle, view_id) = open_chair(
                client,
                admitted,
                command,
                backpack.ok_or("backpack handle")?,
            )
            .await?;
            command += 1;
            if case == Case::Revoked {
                let close =
                    tree::encode_container_view_intent(&ContainerViewIntent::Close { view_id })
                        .map_err(debug)?;
                send(
                    client,
                    admitted,
                    command,
                    tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
                    &close,
                )
                .await?;
                loop {
                    let frame = read_frame(client).await?;
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    if envelope.message_type() == MessageType::CommandResult {
                        let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(reply.command_id, command);
                        assert_eq!(reply.status, CommandStatus::Accepted);
                        assert_eq!(
                            tree::decode_container_view_result(reply.payload).map_err(debug)?,
                            ContainerViewOutcome::Closed
                        );
                        break;
                    }
                }
                command += 1;
            }
            handle
        }
        _ => NonZeroU64::MAX,
    };
    if case == Case::HouseDenied {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let revoked = sqlx::query(
            "DELETE FROM game_house_acl_entries WHERE world_id=encode($1,'hex')::uuid
             AND house_key=$2 AND list_key='guest' AND character_id=encode($3,'hex')::uuid",
        )
        .bind(id(42).as_slice())
        .bind(TRANSFER_TEST_HOUSE)
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        assert_eq!(revoked.rows_affected(), 1);
        let access: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)
             WHERE role IN ('OWNER','SUBOWNER','GUEST') AND NOT content_fenced)",
        ).bind(id(42).as_slice()).bind(TRANSFER_TEST_HOUSE).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert!(
            !access,
            "the House access owner must observe the removed guest grant"
        );
    }
    let payload = if case == Case::Malformed {
        vec![0xff]
    } else {
        rotate::encode(&UseTarget::Item(handle)).map_err(debug)?
    };
    send(
        client,
        admitted,
        command,
        rotate::COMMAND_TYPE_ITEM_ROTATE,
        &payload,
    )
    .await?;
    let mut replied = false;
    let mut projected = false;
    let success = matches!(case, Case::Ground | Case::Carried);
    while !replied || success && !projected {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, command);
                match case {
                    Case::Unselected | Case::Malformed => {
                        assert_eq!(reply.status, CommandStatus::Rejected);
                        assert!(reply.payload.is_empty());
                    }
                    Case::HouseDenied => {
                        assert_eq!(reply.status, CommandStatus::Rejected);
                        assert_eq!(
                            rotate::decode_use_result(reply.payload),
                            Ok(UseDisposition::Rejected),
                            "House denial must carry a typed Rotate reply",
                        );
                    }
                    _ => {
                        assert_eq!(reply.status, CommandStatus::Accepted);
                        assert_eq!(
                            rotate::decode_use_result(reply.payload).map_err(debug)?,
                            match case {
                                Case::Ground | Case::Carried => UseDisposition::Committed,
                                _ => UseDisposition::StaleState,
                            }
                        );
                    }
                }
                replied = true;
            }
            MessageType::StateDelta => {
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if case == Case::Ground && delta.domain_id == map::STATE_DOMAIN_WORLD_MAP_VIEW {
                    let map =
                        map::decode_world_map_delta(&binding.ok_or("map binding")?, delta.payload)
                            .map_err(debug)?;
                    for item in map
                        .tiles
                        .iter()
                        .flat_map(|tile| &tile.items)
                        .filter(|item| item.origin == MapOrigin::Handle(handle))
                    {
                        assert_eq!(
                            (item.definition, item.appearance_id, item.count),
                            (MapDefinition::Item(rotated_ref), 2359, 1)
                        );
                        projected = true;
                    }
                }
                if case == Case::Carried && delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                    let views = tree::decode_container_views_with_appearances(
                        delta.payload,
                        false,
                        false,
                        true,
                    )
                    .map_err(debug)?;
                    for item in views
                        .views
                        .iter()
                        .flat_map(|view| &view.entries)
                        .filter(|item| item.handle == handle)
                    {
                        assert_eq!(
                            (
                                item.item_definition_ref,
                                item.appearance_id,
                                item.count.get()
                            ),
                            (rotated_ref, 2359, 1)
                        );
                        projected = true;
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

async fn open_chair(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    command: u64,
    backpack: ItemHandle,
) -> TestResult<(ItemHandle, u8)> {
    let open = tree::encode_container_view_intent(&ContainerViewIntent::Open {
        handle: backpack,
        replace_view: None,
    })
    .map_err(debug)?;
    send(
        client,
        admitted,
        command,
        tree::COMMAND_TYPE_CONTAINER_VIEW_INTENT,
        &open,
    )
    .await?;
    let mut opened = false;
    let mut chair = None;
    while !opened || chair.is_none() {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let reply = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!(reply.command_id, command);
            assert_eq!(reply.status, CommandStatus::Accepted);
            assert_eq!(
                tree::decode_container_view_result(reply.payload).map_err(debug)?,
                ContainerViewOutcome::Opened
            );
            opened = true;
        } else if envelope.message_type() == MessageType::StateDelta {
            let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
            if delta.domain_id == tree::STATE_DOMAIN_CONTAINER_VIEWS {
                let views = tree::decode_container_views_with_appearances(
                    delta.payload,
                    false,
                    false,
                    true,
                )
                .map_err(debug)?;
                chair = views.views.iter().find_map(|view| {
                    view.entries
                        .iter()
                        .find(|item| item.appearance_id == 2358)
                        .map(|item| (item.handle, view.view_id))
                });
            }
        }
    }
    chair.ok_or_else(|| "open backpack must show the chair".into())
}
