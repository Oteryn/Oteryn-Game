//! Framed USE_WITH against House item handles through the live custody owner.
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{
    RecoverySource, create_other_house_owner, prepare_owned_session,
};
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::house_scope_handoff::{
    HouseId, HouseScopeAssignmentCommand, HouseScopeAssignmentRequest,
};
use crate::durability::runtime_scope_assignment::{ControlActor, OperationKey};
use crate::foundation::{
    ChannelContentPin, CharacterId, CharacterLease, MessageType, MovementLocalPosition,
    RuntimeScopeRefV1, decode_wire_envelope,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS,
    serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk,
    encode_client_command, item_view, world_map,
};
use std::time::Duration;
use tokio::io::{AsyncWriteExt, DuplexStream};

const HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
const WEAPON: &str = "oteryn:item.tibia.i3280";
const FURNITURE: &str = "oteryn:item.tibia.i2295";
const RUNE: &str = "oteryn:item.tibia.i3197";
const UNSUPPORTED_FURNITURE: &str = "oteryn:item.tibia.i2358";

#[derive(Clone, Copy, Debug)]
enum Case {
    Owner,
    Subowner,
    NonResident,
    Rune,
    RunePosition,
    UnsupportedFurniture,
    StaleHandle,
}

const OFFERS: &[OfferedCapability] = &[
    OfferedCapability {
        id: 4,
        requires: &[6],
    },
    OfferedCapability {
        id: 6,
        requires: &[],
    },
    OfferedCapability {
        id: 11,
        requires: &[15, 18],
    },
    OfferedCapability {
        id: 15,
        requires: &[4],
    },
    OfferedCapability {
        id: 18,
        requires: &[4, 6],
    },
    OfferedCapability {
        id: 22,
        requires: &[15],
    },
    OfferedCapability {
        id: 49,
        requires: &[],
    },
    OfferedCapability {
        id: 86,
        requires: &[],
    },
];

#[test]
fn house_destroy_use_with_passes_soulpit_postgres() -> TestResult {
    run_case(Case::Owner)
}

#[test]
fn house_destroy_subowner_commits_postgres() -> TestResult {
    run_case(Case::Subowner)
}

#[test]
fn house_destroy_non_resident_is_refused_postgres() -> TestResult {
    run_case(Case::NonResident)
}

#[test]
fn house_destroy_rune_use_is_terminal_postgres() -> TestResult {
    run_case(Case::Rune)
}

#[test]
fn house_destroy_position_rune_is_refused_postgres() -> TestResult {
    run_case(Case::RunePosition)
}

#[test]
fn house_destroy_unsupported_furniture_is_terminal_postgres() -> TestResult {
    run_case(Case::UnsupportedFurniture)
}

#[test]
fn house_destroy_stale_handle_is_terminal_postgres() -> TestResult {
    run_case(Case::StaleHandle)
}

fn run_case(case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(
                    admin,
                    "house_destroy_soulpit",
                    true,
                    false,
                )
                .await?;
                let result = scenario(&h, case).await;
                h.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "House destroy routing thread panicked")??;
    Ok(())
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
    let base = Dependencies::new()?;
    let world_id = base.admitted.world_id;
    let channel_id = base.admitted.channel_id;
    let world = super::house_wrap_fixtures::walkable_house_bundle(world_id, channel_id)?;
    let (controller, native_pin) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world_id, None);
    let active = controller.active().ok_or("active House content")?;
    let room = native_pin.qualified_room().clone();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        active.identity().server_artifact_digest(),
        native_pin.identity().client_artifact_digest(),
        native_pin.frame_binding().digest(),
        native_pin.qualified_room().map_revision_digest(),
        (32309, 32805, 7),
    );
    let deps = Dependencies::with_content(pin, room, base.spells)?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    owner.required_capabilities =
        crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            &[11, 18], RuntimeScopeRefV1::channel(world_id, channel_id), 1, "policy-1", OFFERS,
        ).map_err(debug)?;
    deps.initialize(&owner).await;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 32309,
                    y: 32805,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }

    let house_owner = if matches!(case, Case::Subowner | Case::NonResident) {
        create_other_house_owner(h, &authority, &evidence.evidence).await?
    } else {
        id(41)
    };
    sqlx::query(include_str!(
        "../../../../../../apps/game-server/tests/support/owned_house_fixture.sql"
    ))
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(house_owner.as_slice())
    .execute(&h.pool)
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_house_properties SET content_digest=$3 WHERE world_id=encode($1,'hex')::uuid AND house_key=$2")
        .bind(id(42).as_slice()).bind(HOUSE).bind(active.identity().server_artifact_digest().as_slice())
        .execute(&mut *tx).await?;
    let list = match case {
        Case::Subowner => Some("subowner"),
        Case::NonResident => Some("guest"),
        _ => None,
    };
    if let Some(list) = list {
        sqlx::query(
            "INSERT INTO game_house_acl_entries VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid)",
        )
        .bind(id(42).as_slice())
        .bind(HOUSE)
        .bind(list)
        .bind(id(41).as_slice())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    sqlx::query("INSERT INTO game_control_house_scope_grants SELECT session_user,encode($1,'hex')::uuid,$2,1")
        .bind(id(42).as_slice()).bind(HOUSE).execute(&h.pool).await?;
    let house = HouseId::new(world_id, HOUSE).ok_or("House")?;
    h.root
        .assign_house_scope(HouseScopeAssignmentRequest {
            operation_key: OperationKey::from_bytes([82; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            actor_role: "oteryn_test_admin".into(),
            command: HouseScopeAssignmentCommand::Assign {
                house: house.clone(),
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;

    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(deps.admitted.game_session_id)
        .await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 11, 15, 18, 22, 49, 86],
    )
    .ok_or("House destroy capability selection")?;
    let source = if matches!(case, Case::Rune | Case::RunePosition) {
        RUNE
    } else {
        WEAPON
    };
    let furniture = if matches!(case, Case::UnsupportedFurniture) {
        UNSUPPORTED_FURNITURE
    } else {
        FURNITURE
    };
    super::item_look_fixtures::seed_main_backpack(h, &[(source, 1), (furniture, 1)]).await?;
    let mut transfer = vec![8, 1, 18, u8::try_from(HOUSE.len())?];
    transfer.extend(HOUSE.as_bytes());
    let (inside, reply) = owner
        .transfer_house(admitted, 2, &transfer)
        .await
        .ok_or("House transfer")?;
    let admitted = inside.ok_or_else(|| format!("House admission refused: {reply:?}"))?;
    assert_eq!(
        admitted.item_fence.ok_or("House item fence")?.runtime_scope,
        house.runtime_scope().map_err(debug)?
    );
    place_furniture(h).await?;
    exchange(h, &owner, admitted, case, source, furniture).await
}

async fn place_furniture(h: &Harness) -> TestResult {
    // Seed pre-existing House custody to exercise its projected item handle.
    let position = [32310_i32, 32804, 7].map(i32::to_be_bytes).concat();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING",
    )
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(&position)
    .execute(&mut *tx)
    .await?;
    let removed = sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(72).as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(removed.rows_affected(), 1);
    sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid)")
        .bind(id(72).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(&position).bind(id(74).as_slice())
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)")
        .bind(id(72).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).bind(id(74).as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}

async fn exchange(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    case: Case,
    source_key: &str,
    furniture_key: &str,
) -> TestResult {
    let index = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("native House item index")?;
    let source_definition = index
        .definition_ref("Item", source_key, "definition-r1")
        .ok_or("source definition")?;
    let furniture = index
        .definition_ref("Item", furniture_key, "definition-r1")
        .ok_or("furniture definition")?;
    let command_id = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let driving = async {
        let mut source = None;
        let mut target = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotChunk {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            item_view::decode_character_inventory(domain.payload).map_err(debug)?;
                        source = inventory
                            .entries
                            .into_iter()
                            .find(|entry| entry.item_definition_ref == source_definition)
                            .map(|entry| entry.handle)
                            .or(source);
                    } else if domain.domain_id == world_map::STATE_DOMAIN_WORLD_MAP_VIEW {
                        let map =
                            world_map::decode_world_map_snapshot(domain.payload).map_err(debug)?;
                        target = map
                            .tiles
                            .into_iter()
                            .flat_map(|tile| tile.items)
                            .find_map(|item| match (item.definition, item.origin) {
                                (
                                    world_map::MapDefinition::Item(definition),
                                    world_map::MapOrigin::Handle(handle),
                                ) if definition == furniture => Some(handle),
                                _ => None,
                            })
                            .or(target);
                    }
                }
            }
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        let furniture_handle = target.ok_or("snapshot House furniture handle")?;
        let target = if matches!(case, Case::StaleHandle) {
            item_view::ItemHandle::new(u64::MAX).ok_or("stale handle")?
        } else {
            furniture_handle
        };
        if matches!(case, Case::NonResident) {
            // Let the visitor see the fixture, then revoke access before the destroy write.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            let removed = sqlx::query(
                "DELETE FROM game_house_acl_entries
                 WHERE world_id=encode($1,'hex')::uuid AND house_key=$2
                   AND list_key='guest' AND character_id=encode($3,'hex')::uuid",
            )
            .bind(id(42).as_slice())
            .bind(HOUSE)
            .bind(id(41).as_slice())
            .execute(&mut *tx)
            .await?;
            assert_eq!(removed.rows_affected(), 1);
            tx.commit().await?;
        }
        let mut intent = UseIntent {
            target: UseTarget::Item(source.ok_or("snapshot source handle")?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(target)),
            use_with_position: None,
        };
        if matches!(case, Case::RunePosition) {
            assert!(admitted.continuity.selected_capabilities.contains(22));
            intent.use_with_map_item = None;
            intent.use_with_position =
                Some(oteryn_protocol_oteryn::actor_spell::SpellTargetPosition {
                    x: 32310,
                    y: 32804,
                    floor: 7,
                });
        }
        let payload = encode_item_use_intent(&intent).map_err(debug)?;
        let success = matches!(case, Case::Owner | Case::Subowner);
        if success || matches!(case, Case::NonResident) {
            let first = observe_destroy_use(h, &mut client, admitted, command_id, &payload).await?;
            if success {
                // Failed weapon rolls are accepted and receipted too. Keep sending
                // fresh command IDs until the furniture is actually destroyed.
                let mut reply = first;
                for next in command_id..command_id + 32 {
                    assert_eq!(
                        reply,
                        (CommandStatus::Accepted, UseDisposition::Committed),
                        "{case:?}"
                    );
                    let outcome = destroy_receipt(h, admitted, next)
                        .await?
                        .ok_or("bound destroy receipt")?;
                    if outcome == "COMMITTED" {
                        break;
                    }
                    assert_eq!(outcome, "FAILED_ROLL");
                    if next + 1 == command_id + 32 {
                        return Err("fixture never rolled a successful destroy".into());
                    }
                    reply = send_use(&mut client, admitted, next + 1, &payload).await?;
                }
            } else {
                assert_eq!(first, (CommandStatus::Rejected, UseDisposition::Rejected));
                assert!(destroy_receipt(h, admitted, command_id).await?.is_none());
            }
        } else {
            for next in command_id..=command_id + 1 {
                let reply = send_use(&mut client, admitted, next, &payload)
                    .await
                    .map_err(|error| {
                        format!("{case:?} USE command {next} had no result: {error}")
                    })?;
                assert_eq!(
                    reply,
                    (CommandStatus::Rejected, UseDisposition::Rejected),
                    "{case:?}"
                );
            }
        }
        let item_in_house: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM game_item_house_interior_locations
             WHERE item_instance_id=encode($1,'hex')::uuid)",
        )
        .bind(id(72).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(item_in_house, !success, "{case:?}");
        client.shutdown().await?;
        eprintln!("POSTGRES_CASE_COMPLETED House destroy USE_WITH {case:?}");
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, driven) = tokio::time::timeout(
        Duration::from_secs(30),
        super::fixture::join_two(
            async {
                let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
                drop(server);
                end
            },
            driving,
        ),
    )
    .await?;
    driven?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn destroy_receipt(
    h: &Harness,
    admitted: AdmittedSession,
    command_id: u64,
) -> TestResult<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT r.outcome FROM game_house_furniture_destroy_receipts r
         JOIN game_item_instances i ON i.item_instance_id=r.target
         WHERE r.game_session_id=encode($1,'hex')::uuid AND r.command_id=$2::text::numeric
           AND r.character_id=encode($3,'hex')::uuid AND r.house_key=$4
           AND r.source=encode($5,'hex')::uuid AND r.target=encode($6,'hex')::uuid
           AND (r.outcome='FAILED_ROLL' OR
                (i.lifecycle=2 AND i.last_transaction_id=r.transaction_id))",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .bind(command_id.to_string())
    .bind(id(41).as_slice())
    .bind(HOUSE)
    .bind(id(71).as_slice())
    .bind(id(72).as_slice())
    .fetch_optional(&h.pool)
    .await?)
}

async fn send_use(
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
) -> TestResult<(CommandStatus, UseDisposition)> {
    let command = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_USE_INTENT,
            payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &command).await?;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            if result.command_id == command_id {
                return Ok((
                    result.status,
                    decode_use_result(result.payload).map_err(debug)?,
                ));
            }
        }
    }
}

async fn observe_destroy_use(
    h: &Harness,
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    payload: &[u8],
) -> TestResult<(CommandStatus, UseDisposition)> {
    // The observation references this table. Block it to prove the wire USE
    // reached the House destroy owner even when a later gate refuses.
    let mut lock = h.pool.begin().await?;
    let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *lock)
        .await?;
    sqlx::query("LOCK TABLE game_house_furniture_destroy_receipts IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *lock)
        .await?;
    let mut reply = std::pin::pin!(send_use(client, admitted, command_id, payload));
    tokio::select! {
        result = &mut reply => {
            Err(format!("USE_WITH returned {:?} before House destroy", result?).into())
        }
        result = observe_destroy(h, blocker) => {
            result?;
            lock.rollback().await?;
            reply.await
        }
    }
}

async fn observe_destroy(h: &Harness, blocker: i32) -> TestResult {
    let mut poll = tokio::time::interval(Duration::from_millis(20));
    loop {
        poll.tick().await;
        let blocked: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
             WHERE $1 = ANY(pg_blocking_pids(pid))
             AND query LIKE 'SELECT s.definition_family,%game_house_furniture_destroy_receipts%')",
        )
        .bind(blocker)
        .fetch_one(&h.pool)
        .await?;
        if blocked {
            return Ok(());
        }
    }
}
