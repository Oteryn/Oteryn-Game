//! HOUSE-1b: admitted connection bytes, native mutation, World job and durable reload.
use super::fixture::{self, Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::durability::{house_disposition::HouseDispositionError, sqlstate_codes::SqlstateKind};
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use crate::gameplay_transport::{ComposedFreshAdmission, item_fence_of};
use oteryn_protocol_oteryn::house_move_out::*;
use oteryn_protocol_oteryn::refusal_detail::{
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
    split_command_refusal_detail,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use tokio::io::AsyncWriteExt;
const HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
const WORLD: u8 = 42;

#[path = "house_move_out/sale.rs"]
mod sale;
#[path = "house_move_out/fixture.rs"]
mod seed;

#[test]
fn house_move_out_postgres_real_dispatch() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "house move-out E2E panicked")??;
    Ok(())
}

#[test]
fn house_move_out_uses_live_named_house_connection() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| named_house_scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "named House move-out thread panicked")??;
    Ok(())
}

#[test]
fn named_house_move_out_recovers_lost_ack_postgres() -> TestResult {
    super::item_look_fixtures::large_stack(|| named_house_scenario_with_fault(true))
}

#[test]
fn channel_move_out_recovers_lost_ack_postgres() -> TestResult {
    super::item_look_fixtures::large_stack(|| scenario_with_move_out_fault(false, false, true))
}

fn named_house_scenario() -> TestResult {
    named_house_scenario_with_fault(false)
}

fn named_house_scenario_with_fault(lose_ack: bool) -> TestResult {
    use super::house_transfer_fixtures::{
        RecoverySource, initialize_transfer_source, prepare_owned_session, prepare_transfer_scene,
    };
    run(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "house_move_out_named_scope", true, false)
                .await?;
        let evidence = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let (controller, cells, deps) = prepare_transfer_scene(&h).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = controller.active();
        owner.movement_cells = (&cells).into();
        owner.evidence = &evidence.evidence;
        use crate::gameplay_transport::capabilities::OfferedCapability;
        use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
        use oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1;
        use oteryn_protocol_oteryn::refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1_REQUIRES;
        const OFFERS: &[OfferedCapability] = &[
            OfferedCapability {
                id: CAPABILITY_HOUSE_MOVE_OUT_V1,
                requires: &[],
            },
            OfferedCapability {
                id: CAPABILITY_REFUSAL_DETAIL_V1,
                requires: &[],
            },
            OfferedCapability {
                id: CAPABILITY_HOUSE_TRANSFER_V1,
                requires: &[],
            },
            OfferedCapability {
                id: CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
                requires: CAPABILITY_COMMAND_REFUSAL_DETAIL_V1_REQUIRES,
            },
        ];
        owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
            &[],
            crate::foundation::RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id),
            1,
            "policy-1",
            OFFERS,
        )
        .map_err(debug)?;
        let mut source =
            initialize_transfer_source(&h, &owner, &deps, cells.scope().generation_digest).await?;
        source.continuity.selected_capabilities = owner
            .required_capabilities
            .authenticate_support(&[
                CAPABILITY_HOUSE_MOVE_OUT_V1,
                CAPABILITY_REFUSAL_DETAIL_V1,
                CAPABILITY_HOUSE_TRANSFER_V1,
                CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
            ])
            .map_err(debug)?
            .selected();
        let mut transfer = vec![8, 1, 18, u8::try_from(HOUSE.len())?];
        transfer.extend_from_slice(HOUSE.as_bytes());
        let (destination, bytes) = owner
            .house_transfer(source, 1, &transfer)
            .await
            .into_result()
            .map_err(|_| "house transfer")?;
        let mut destination =
            destination.ok_or_else(|| format!("named House destination: {bytes:?}"))?;
        let first = destination.continuity.next_command_id;
        let query = encode_house_move_out_request(&HouseMoveOutRequest {
            house: HOUSE.into(),
            action: 0,
            due_at_unix_ms: 0,
        })
        .map_err(debug)?;
        let named = owner
            .house_move_out_command(
                destination,
                first,
                COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY,
                &query,
            )
            .await;
        let crate::gameplay_transport::house_move_out::HouseMoveOutReply::Payload(payload) = named
        else {
            return Err(format!("named House owner query: {named:?}").into());
        };
        assert_eq!(decode_house_move_out_reply(&payload).map_err(debug)?.state, 0);
        assert_eq!(
            command(&owner, &mut destination, first, 0, 0).await?.state,
            0
        );
        let now: i64 =
            sqlx::query_scalar("SELECT game_house_calendar_milliseconds(clock_timestamp())")
                .fetch_one(&h.pool)
                .await?;
        let due = now + 2 * 86_400_000;
        let next = destination.continuity.next_command_id;
        if lose_ack {
            assert_lost_notice(&h, &owner, destination, due).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        let noticed = command(&owner, &mut destination, next, 1, due).await?;
        assert_eq!(noticed.state, 1);
        assert_eq!(
            replayed(&owner, &mut destination, next, 1, due).await?,
            noticed
        );
        let next = destination.continuity.next_command_id;
        let cancelled = command(&owner, &mut destination, next, 2, 0).await?;
        assert_eq!(cancelled.operation, noticed.operation);
        assert_eq!(cancelled.state, 4);
        let audits: i64 =
            sqlx::query_scalar("SELECT count(*) FROM game_house_disposition_audit_outbox")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(audits, 2);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let before = *admitted;
    let (mut server, mut client) = tokio::io::duplex(1024);
    let serving = async move {
        let ended = serve_admitted(&mut server, before, owner, IDLE_LIVENESS).await;
        drop(server);
        ended
    };
    let driving = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        write_frame(
            &mut client,
            &encode_client_command(
                before.continuity.connection_generation,
                &ClientCommandValue {
                    command_id: id,
                    command_type: kind,
                    payload,
                },
            )
            .map_err(debug)?,
        )
        .await?;
        let reply = loop {
            let frame = read_frame(&mut client).await?;
            let env = decode_wire_envelope(&frame).map_err(debug)?;
            if env.message_type() == MessageType::CommandResult {
                let r = decode_command_result(env.payload()).map_err(debug)?;
                assert_eq!(r.command_id, id);
                break (r.status, r.payload.to_vec());
            }
        };
        client.shutdown().await?;
        Ok(reply)
    };
    let (ended, result): (_, TestResult<(CommandStatus, Vec<u8>)>) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        fixture::join_two(serving, driving),
    )
    .await?;
    match &ended {
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(current)
        | crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenClosed(current, _) => {
            *admitted = *current
        }
        _ => {}
    }
    result.map_err(|error| format!("house command {id}/{kind} ended {ended:?}: {error}").into())
}
async fn command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    action: u8,
    due: i64,
) -> TestResult<HouseMoveOutReply> {
    reply(owner, admitted, id, action, due, CommandStatus::Accepted).await
}
/// SESSION-INGRESS-1: a reserved ID on this GameSession's command stream replays the
/// retained result instead of reaching the House family again.
async fn replayed(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    action: u8,
    due: i64,
) -> TestResult<HouseMoveOutReply> {
    reply(
        owner,
        admitted,
        id,
        action,
        due,
        CommandStatus::DuplicateReplay,
    )
    .await
}
async fn reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    action: u8,
    due: i64,
    expected: CommandStatus,
) -> TestResult<HouseMoveOutReply> {
    let request = HouseMoveOutRequest {
        house: HOUSE.into(),
        action,
        due_at_unix_ms: due,
    };
    let (status, bytes) = exchange(
        owner,
        admitted,
        id,
        if action == 0 {
            COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY
        } else {
            COMMAND_TYPE_HOUSE_MOVE_OUT
        },
        &encode_house_move_out_request(&request).map_err(debug)?,
    )
    .await?;
    assert_eq!(status, expected, "command {id}");
    decode_house_move_out_reply(&bytes).map_err(debug)
}
fn scenario() -> TestResult {
    scenario_contents(true)
}

#[test]
fn t135_unbound_contents_go_to_seller_not_depositor() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_contents(false).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "T135 disposition thread failed")??;
    Ok(())
}
fn scenario_contents(bound: bool) -> TestResult {
    scenario_with_furniture(bound, false)
}

#[test]
fn t135_move_out_wraps_furniture_before_depot_delivery() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario_with_furniture(false, true).map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "T135 wrapping thread failed")??;
    Ok(())
}
fn scenario_with_furniture(bound: bool, wrap: bool) -> TestResult {
    scenario_with_move_out_fault(bound, wrap, false)
}

async fn assert_lost_notice(
    h: &Harness, owner: &ComposedFreshAdmission<'_, '_, '_>, admitted: AdmittedSession, due: i64,
) -> TestResult {
    let wire = encode_house_move_out_request(&HouseMoveOutRequest {
        house: HOUSE.into(), action: 1, due_at_unix_ms: due,
    }).map_err(debug)?;
    let reply = super::guild_wire_fixtures::lost_ack(owner, admitted, COMMAND_TYPE_HOUSE_MOVE_OUT, &wire, &h.pool, "game_house_disposition_commands").await?;
    let reply = decode_house_move_out_reply(&reply).map_err(debug)?;
    assert_eq!((reply.state, reply.due_at_unix_ms), (1, due));
    let audits: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_disposition_audit_outbox")
        .fetch_one(&h.pool).await?;
    assert_eq!(audits, 1);
    Ok(())
}

fn scenario_with_move_out_fault(bound: bool, wrap: bool, lose_ack: bool) -> TestResult {
    run(async |admin| {
        reset();
        let mut h =
            Harness::create_with_admission_seed(admin.clone(), "house_move_out_wire", true, false)
                .await
                .map_err(|e| format!("harness: {e:?}"))?;
        prepare_current_session(&h)
            .await
            .map_err(|e| format!("prepare session: {e}"))?;
        let now: i64 =
            sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
                .fetch_one(&h.pool)
                .await?;
        let recipient = seed::reclaim_character(&h, 60, 70, WORLD, now).await?;
        seed::house_and_items(&h, *recipient.as_bytes(), 101).await?;
        if bound {
            seed::bind_fixture_items(&h).await?;
        }
        let furniture = if wrap {
            Some(seed::furniture_item(&h).await?)
        } else {
            None
        };
        seed::assert_unproven_removal_closed(&h).await?;
        h.root = seed::runtime_root(&h, &admin).await?;
        let deps = Dependencies::new()?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(admitted.game_session_id)
                .await?
                .0;
        admitted.item_fence = item_fence_of(current);
        let original = admitted;
        let mut commands = {
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(&h, &authority);
            deps.initialize(&owner).await;
            owner
                .runtime
                .lock()
                .await
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[CAPABILITY_HOUSE_MOVE_OUT_V1],
            )
            .ok_or("selection")?;
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_HOUSE_MOVE_OUT_V1)
            );
            let query = command(&owner, &mut admitted, 1, 0, 0).await?;
            assert_eq!(query.state, 0);
            let before_notice = admitted;
            let due = now * 1000 + 2 * 86_400_000;
            if lose_ack {
                assert_lost_notice(&h, &owner, admitted, due).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let noticed = command(&owner, &mut admitted, 2, 1, due).await?;
            assert_eq!(noticed.state, 1);
            assert_eq!(noticed.due_at_unix_ms, due);
            assert_eq!(replayed(&owner, &mut admitted, 2, 1, due).await?, noticed);
            let bytes = encode_house_move_out_request(&HouseMoveOutRequest {
                house: HOUSE.into(),
                action: 1,
                due_at_unix_ms: due + 1,
            })
            .map_err(debug)?;
            // FND-02 §13.4: replacement bytes under a reserved ID are not a new House intent.
            let (status, replay) = exchange(
                &owner,
                &mut admitted,
                2,
                COMMAND_TYPE_HOUSE_MOVE_OUT,
                &bytes,
            )
            .await?;
            assert_eq!(status, CommandStatus::DuplicateReplay);
            assert_eq!(
                decode_house_move_out_reply(&replay).map_err(debug)?,
                noticed
            );
            // The native House receipt still refuses changed input under the committed ID.
            assert!(matches!(
                owner
                    .house_move_out_command(before_notice, 2, COMMAND_TYPE_HOUSE_MOVE_OUT, &bytes)
                    .await,
                crate::gameplay_transport::house_move_out::HouseMoveOutReply::Rejected(
                    RefusalDetail::ReplayConflict
                )
            ));
            let cancel_before = admitted;
            let cancelled = command(&owner, &mut admitted, 3, 2, 0).await?;
            assert_eq!(cancelled.state, 4);
            assert_eq!(cancelled.operation, noticed.operation);
            assert_eq!(replayed(&owner, &mut admitted, 3, 2, 0).await?, cancelled);
            let second = command(&owner, &mut admitted, 4, 1, due).await?;
            assert_ne!(second.operation, noticed.operation);
            // Once a newer command retires the stream's retained result, the native receipt
            // still answers the earlier cancel.
            let cancel = encode_house_move_out_request(&HouseMoveOutRequest {
                house: HOUSE.into(),
                action: 2,
                due_at_unix_ms: 0,
            })
            .map_err(debug)?;
            let crate::gameplay_transport::house_move_out::HouseMoveOutReply::Payload(receipt) =
                owner
                    .house_move_out_command(cancel_before, 3, COMMAND_TYPE_HOUSE_MOVE_OUT, &cancel)
                    .await
            else {
                return Err("cancel receipt".into());
            };
            assert_eq!(
                decode_house_move_out_reply(&receipt).map_err(debug)?,
                cancelled
            );
            assert_eq!(
                command(&owner, &mut admitted, 5, 0, 0).await?.operation,
                second.operation
            );
            let last_cancelled = command(&owner, &mut admitted, 6, 2, 0).await?;
            // Check the mechanic's stale lease rejection directly: connection bootstrap also
            // independently disconnects a stale lease during Bank reconciliation.
            let mut stale = admitted;
            stale
                .item_fence
                .as_mut()
                .ok_or("fence")?
                .character_lease_generation += 1;
            let bytes = encode_house_move_out_request(&HouseMoveOutRequest {
                house: HOUSE.into(),
                action: 1,
                due_at_unix_ms: due,
            })
            .map_err(debug)?;
            assert!(matches!(
                owner
                    .house_move_out_command(stale, 7, COMMAND_TYPE_HOUSE_MOVE_OUT, &bytes)
                    .await,
                crate::gameplay_transport::house_move_out::HouseMoveOutReply::Rejected(
                    RefusalDetail::AuthorityChanged
                )
            ));
            // No capability, malformed payload, invalid deadlines and wrong owner.
            for (mut session, kind, bytes) in seed::invalid_commands(original, admitted, due)? {
                // Every connection resumes this GameSession's command stream; keep the
                // case's capability selection.
                let selected = session.continuity.selected_capabilities;
                session.continuity = admitted.continuity;
                session.continuity.selected_capabilities = selected;
                let next = session.continuity.next_command_id;
                assert_eq!(
                    exchange(&owner, &mut session, next, kind, &bytes).await?.0,
                    CommandStatus::Rejected
                );
                let selected = admitted.continuity.selected_capabilities;
                admitted.continuity = session.continuity;
                admitted.continuity.selected_capabilities = selected;
            }
            let legacy = admitted.continuity.selected_capabilities;
            let counters =
                || async {
                    sqlx::query_as::<_, (i64, String)>(
                    "SELECT (SELECT count(*) FROM game_house_disposition_commands), revision::text
                     FROM game_house_properties WHERE house_key=$1",
                ).bind(HOUSE).fetch_one(&h.pool).await
                };
            let before = counters().await?;
            let encode = |house: &str, action, due_at_unix_ms| {
                encode_house_move_out_request(&HouseMoveOutRequest {
                    house: house.into(),
                    action,
                    due_at_unix_ms,
                })
                .map_err(debug)
            };
            let invalid = encode(HOUSE, 1, 1)?;
            let legacy_detail = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[CAPABILITY_HOUSE_MOVE_OUT_V1, CAPABILITY_REFUSAL_DETAIL_V1],
            )
            .ok_or("move-out legacy selection")?;
            admitted.continuity.selected_capabilities = legacy_detail;
            let next = admitted.continuity.next_command_id;
            assert_eq!(
                exchange(
                    &owner,
                    &mut admitted,
                    next,
                    COMMAND_TYPE_HOUSE_MOVE_OUT,
                    &invalid
                )
                .await?,
                (CommandStatus::Rejected, vec![])
            );
            admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                BUNDLE_WORLD_OFFERED_CAPABILITIES,
                &[
                    CAPABILITY_HOUSE_MOVE_OUT_V1,
                    CAPABILITY_REFUSAL_DETAIL_V1,
                    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
                ],
            )
            .ok_or("move-out refusal selection")?;
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_COMMAND_REFUSAL_DETAIL_V1)
            );
            for (kind, request, expected) in [
                (
                    COMMAND_TYPE_HOUSE_MOVE_OUT,
                    invalid,
                    RefusalDetail::InvalidNoticeWindow,
                ),
                (
                    COMMAND_TYPE_HOUSE_MOVE_OUT,
                    encode(HOUSE, 2, 0)?,
                    RefusalDetail::NoCancellableNotice,
                ),
                (
                    COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY,
                    encode("oteryn:content.house.other", 0, 0)?,
                    RefusalDetail::NotHouseOwner,
                ),
                (
                    COMMAND_TYPE_HOUSE_MOVE_OUT,
                    Vec::new(),
                    RefusalDetail::InvalidRequest,
                ),
            ] {
                let next = admitted.continuity.next_command_id;
                let (status, detailed) =
                    exchange(&owner, &mut admitted, next, kind, &request).await?;
                assert_eq!(status, CommandStatus::Rejected);
                assert_eq!(
                    split_command_refusal_detail(&detailed).map_err(debug)?,
                    (&[][..], Some(expected))
                );
                assert_eq!(
                    exchange(&owner, &mut admitted, next, kind, &request).await?,
                    (CommandStatus::DuplicateReplay, detailed)
                );
            }
            assert_eq!(
                counters().await?,
                before,
                "refusals create neither receipts nor property revisions"
            );
            let next = admitted.continuity.next_command_id;
            let (status, selected) = exchange(
                &owner,
                &mut admitted,
                next,
                COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY,
                &encode(HOUSE, 0, 0)?,
            )
            .await?;
            assert_eq!(status, CommandStatus::Accepted);
            assert_eq!(
                selected,
                encode_house_move_out_reply(&last_cancelled).map_err(debug)?
            );
            admitted.continuity.selected_capabilities = legacy;
            std::mem::take(
                &mut std::sync::Arc::get_mut(&mut owner.states)
                    .expect("W02: isolated fixture state")
                    .command_ingress,
            )
        };
        // An earlier-day NOTICE is historical DATA only; no current authority is derived from it.
        seed::overdue(&h).await?;
        seed::prepare_entrant(&h).await?;
        seed::assert_unproven_checkpoint_closed(&h).await?;
        for (phase, count, state) in [(0, 0, 2), (1, 100, 2), (2, 101, 3), (3, 101, 3)] {
            // Fresh Root and composed owner after every committed boundary, including DRAINED.
            h.root = seed::runtime_root(&h, &admin).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            // The Channel keeps each GameSession's command stream (SESSION-INGRESS-1).
            let mut owner = deps.owner(&h, &authority);
            std::sync::Arc::get_mut(&mut owner.states)
                .expect("W02: isolated fixture state")
                .command_ingress = std::mem::take(&mut commands);
            owner
                .drain_source_house_dispositions()
                .await
                .map_err(|e| format!("phase {phase} drain: {e:?}"))?;
            let next = admitted.continuity.next_command_id;
            if phase < 2 {
                let result = command(&owner, &mut admitted, next, 0, 0).await?;
                assert_eq!(
                    (result.state, result.census_count, result.delivered),
                    (state, 101, count)
                );
                assert!(
                    !sqlx::query_scalar::<_, bool>(
                        "SELECT game_house_move_out_release(operation_id) FROM game_house_dispositions WHERE house_key=$1 AND state<>4",
                    )
                    .bind(HOUSE)
                    .fetch_one(&h.pool)
                    .await?
                );
            } else {
                // Atomic release revokes the former owner's projection permission.
                let bytes = encode_house_move_out_request(&HouseMoveOutRequest {
                    house: HOUSE.into(),
                    action: 0,
                    due_at_unix_ms: 0,
                })
                .map_err(debug)?;
                assert_eq!(
                    exchange(
                        &owner,
                        &mut admitted,
                        next,
                        COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY,
                        &bytes
                    )
                    .await?
                    .0,
                    CommandStatus::Rejected
                );
            }
            let persisted: (i16, i32, i64) = sqlx::query_as(
                "SELECT state,census_count,(SELECT count(*) FROM game_house_disposition_steps s WHERE s.operation_id=d.operation_id) FROM game_house_dispositions d WHERE house_key=$1 AND state<>4",
            )
            .bind(HOUSE)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(persisted, (i16::from(state), 101, i64::from(count)));
            if phase == 0 {
                seed::assert_frozen(&h).await?;
                seed::blocked_steps_rollback(&h, &owner).await?;
            }
            commands = std::mem::take(
                &mut std::sync::Arc::get_mut(&mut owner.states)
                    .expect("W02: isolated fixture state")
                    .command_ingress,
            );
            drop(owner);
            drop(authority);
            if phase >= 2 {
                // Observe both final commit and replay using a newly recovered Root.
                h.root = seed::runtime_root(&h, &admin).await?;
                seed::assert_final(&h, *recipient.as_bytes(), bound).await?;
                if let Some(item) = furniture {
                    seed::assert_wrapped(&h, item).await?;
                }
            }
        }
        seed::assert_runtime_privileges(&h).await?;
        h.cleanup().await
    })
}

#[test]
fn house_move_out_postgres_pending_eviction_releases_channel_mutex() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            run(async |admin| {
                reset();
                let h = Harness::create_with_admission_seed(admin, "eviction_pending", true, false)
                    .await?;
                prepare_current_session(&h).await?;
                seed::house_and_items(&h, id(41), 0).await?;
                let mut tx = h.pool.begin().await?;
                sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
                sqlx::query("DELETE FROM game_house_acl_entries WHERE house_key=$1")
                    .bind(HOUSE).execute(&mut *tx).await?;
                sqlx::query("INSERT INTO game_house_dispositions(world_id,house_key,owner_character_id,ownership_revision,state,noticed_at,due_at,cause)
                     SELECT world_id,house_key,owner_character_id,ownership_revision,1,1,1,'EVICTION'
                     FROM game_house_ownership WHERE house_key=$1")
                    .bind(HOUSE).execute(&mut *tx).await?;
                tx.commit().await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
                let deps = Dependencies::new()?;
                let owner = deps.owner(&h, &authority);
                owner.drain_source_house_dispositions().await.map_err(debug)?;

                let result = pending_eviction_leaves_runtime_available(&h, &owner).await;
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
                assert!(result?, "a PostgreSQL-blocked eviction holds the Channel runtime mutex");
                Ok(())
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "pending eviction worker failed")??;
    Ok(())
}

async fn pending_eviction_leaves_runtime_available(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<bool> {
    use std::time::Duration;

    let mut blocker = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_house_acl_entries IN SHARE MODE")
        .execute(&mut *blocker)
        .await?;
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *blocker)
        .await?;
    let drain = owner.background_turn(
        "party-deadlines",
        1,
        owner.drain_source_house_dispositions(),
    );
    tokio::pin!(drain);
    let runtime_available = tokio::select! {
        result = &mut drain => return Err(format!("eviction completed before reaching the SQL lock: {result:?}").into()),
        result = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let blocked: bool = sqlx::query_scalar(
                    "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE relation='game_house_acl_entries'::regclass
                     AND NOT granted AND $1=ANY(pg_blocking_pids(pid)))",
                ).bind(pid).fetch_one(&h.pool).await?;
                if blocked {
                    return Ok::<_, sqlx::Error>(owner.runtime.try_lock().is_ok());
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }) => result??,
    };
    blocker.rollback().await?;
    drain.await.map_err(debug)?;
    Ok(runtime_available)
}

#[test]
fn house_move_out_postgres_oversized_census() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| {
            run(async |admin| {
                reset();
                let h = Harness::create_with_admission_seed(
                    admin,
                    "house_move_out_oversized",
                    true,
                    false,
                )
                .await?;
                prepare_current_session(&h).await?;
                seed::oversized_house(&h).await?;
                seed::overdue(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let deps = Dependencies::new()?;
                let owner = deps.owner(&h, &authority);
                assert!(owner.drain_source_house_dispositions().await.is_err());
                assert_eq!(
                    sqlx::query_scalar::<_, i16>("SELECT state FROM game_house_dispositions")
                        .fetch_one(&h.pool)
                        .await?,
                    1
                );
                assert_eq!(
                    sqlx::query_scalar::<_, i64>(
                        "SELECT count(*) FROM game_house_disposition_census"
                    )
                    .fetch_one(&h.pool)
                    .await?,
                    0
                );
                assert_eq!(
                    sqlx::query_scalar::<_, i64>(
                        "SELECT count(*) FROM game_item_house_interior_locations"
                    )
                    .fetch_one(&h.pool)
                    .await?,
                    2001
                );
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await
            })
            .map_err(|e| e.to_string())
        })?
        .join()
        .map_err(|_| "oversized census panicked")??;
    Ok(())
}

#[test]
fn dr710_reclaim_custody_for_retired_bazaar_refused_and_corrupt_cross_world() -> TestResult {
    dr710_house_thread(|| {
        run(async |admin| {
            // Retirement and a refused Bazaar lock both leave the owner as the reclaim
            // recipient. Corrupt cross-World custody tests InboxWorldMismatch (#710 F29).
            for (label, retire, attempt_bazaar_lock, world) in [
                ("retired", true, false, WORLD),
                ("bazaar_lock_refused", false, true, WORLD),
                ("corrupt_cross_world", false, false, WORLD + 1),
            ] {
                let (mut h, recipient) =
                    dr710_house(&admin, label, 1, retire || attempt_bazaar_lock, world).await?;
                if retire {
                    // Deletion requires a Character without housing obligations.
                    // Keep the real placement receipts and model the historical
                    // retired ownership only after the lifecycle writer succeeds.
                    seed::set_historical_house_owner(&h, id(41)).await?;
                    seed::retire_recipient(&h, recipient).await?;
                    seed::set_historical_house_owner(&h, recipient).await?;
                }
                if world != WORLD {
                    // This binding deliberately routes the corrupt provenance to the other
                    // World. The lifecycle cases leave items unbound and route to the owner.
                    seed::bind_fixture_items(&h).await?;
                }
                let original = dr710_house_snapshot(&h).await?;
                assert_eq!(original.len(), 1, "{label}");
                seed::overdue(&h).await?;
                if attempt_bazaar_lock {
                    seed::assert_bazaar_owner_lock_refused(&h, recipient).await?;
                }
                let matching_recipients: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM game_character_roots
                     WHERE lifecycle=$1 AND world_id=encode($2,'hex')::uuid
                       AND character_id=encode($3,'hex')::uuid",
                )
                .bind(if retire { 4_i16 } else { 1_i16 })
                .bind(id(world).as_slice())
                .bind(recipient.as_slice())
                .fetch_one(&h.pool)
                .await?;
                assert_eq!(matching_recipients, 1, "{label}");

                if attempt_bazaar_lock {
                    let pending: i16 = sqlx::query_scalar(
                        "SELECT state FROM game_house_dispositions WHERE house_key=$1",
                    )
                    .bind(HOUSE)
                    .fetch_one(&h.pool)
                    .await?;
                    assert_eq!(pending, 1, "{label}");
                    assert_eq!(dr710_house_snapshot(&h).await?, original, "{label}");
                    assert!(dr710_delivered_ids(&h, recipient).await?.is_empty(), "{label}");
                    for (table, query) in [
                        (
                            "game_house_disposition_census",
                            "SELECT count(*) FROM game_house_disposition_census",
                        ),
                        (
                            "game_house_disposition_tree_members",
                            "SELECT count(*) FROM game_house_disposition_tree_members",
                        ),
                    ] {
                        let rows: i64 = sqlx::query_scalar(query).fetch_one(&h.pool).await?;
                        assert_eq!(rows, 0, "{label}: {table}");
                    }
                }
                h.root = seed::runtime_root(&h, &admin).await?;
                let deps = Dependencies::new()?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(|error| format!("{label}: open_character_authority: {error:?}"))?;
                let owner = deps.owner(&h, &authority);
                deps.initialize(&owner).await;
                owner
                    .drain_source_house_dispositions()
                    .await
                    .map_err(|error| format!("{label}: first drain: {error:?}"))?;
                let delivery = owner.drain_source_house_dispositions().await;
                let state: i16 = sqlx::query_scalar(
                    "SELECT state FROM game_house_dispositions WHERE house_key=$1",
                )
                .bind(HOUSE)
                .fetch_one(&h.pool)
                .await?;
                let inbox = dr710_delivered_ids(&h, recipient).await?;
                if world != WORLD {
                    assert!(
                        matches!(&delivery, Err(HouseDispositionError::Unavailable(error))
                            if error.sqlstate() == Some(SqlstateKind::InboxWorldMismatch)),
                        "{label}: expected InboxWorldMismatch, got {delivery:?}"
                    );
                    assert_eq!(state, 2, "{label}: the operation must remain pending");
                    assert_eq!(dr710_house_snapshot(&h).await?, original, "{label}");
                    assert!(inbox.is_empty(), "{label}");
                    let steps: i64 =
                        sqlx::query_scalar("SELECT count(*) FROM game_house_disposition_steps")
                            .fetch_one(&h.pool)
                            .await?;
                    assert_eq!(steps, 0, "{label}");
                } else {
                    delivery.map_err(|error| format!("{label}: {error:?}"))?;
                    assert_eq!(state, 3, "{label}");
                    assert!(dr710_house_snapshot(&h).await?.is_empty(), "{label}");
                    assert_eq!(inbox, [original[0].0.clone()], "{label}");
                }
                drop(owner);
                drop(authority);
                drop(seal);
                h.cleanup().await?;
            }
            Ok(())
        })
    })
}

#[test]
fn dr710_nested_house_evacuation_conserves_ids_across_abort_and_retry() -> TestResult {
    dr710_house_thread(|| {
        run(async |admin| {
            let (mut h, _) = dr710_house(&admin, "nested", 4, false, WORLD).await?;
            let wrapped = seed::furniture_item(&h).await?;
            // The remaining three seeded identities form one two-level container tree.
            // Reparent the placed items to supply the historical nested custody for evacuation.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "UPDATE game_item_instances SET definition_production_key='oteryn:item.tibia.i2854', definition_revision_ref='definition-r1' WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_house_interior_locations WHERE item_instance_id<>encode($1,'hex')::uuid ORDER BY item_instance_id LIMIT 2)",
            ).bind(wrapped.as_slice()).execute(&mut *tx).await?;
            sqlx::query(
                "WITH ordered AS (
                    SELECT item_instance_id,world_id,lag(item_instance_id) OVER(ORDER BY item_instance_id) AS parent,placed_transaction_id
                    FROM game_item_house_interior_locations WHERE item_instance_id<>encode($1,'hex')::uuid
                 )
                 INSERT INTO game_item_nested_entries
                 SELECT item_instance_id,world_id,parent,1,placed_transaction_id FROM ordered WHERE parent IS NOT NULL",
            ).bind(wrapped.as_slice()).execute(&mut *tx).await?;
            sqlx::query(
                "INSERT INTO game_house_nested_reclaim_provenance
                 SELECT p.item_instance_id,p.world_id,p.house_key,p.reclaim_subject_character_id,n.placed_transaction_id
                 FROM game_item_house_reclaim_provenance p JOIN game_item_nested_entries n USING(item_instance_id)",
            ).execute(&mut *tx).await?;
            sqlx::query("DELETE FROM game_item_house_reclaim_provenance WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_nested_entries)")
                .execute(&mut *tx).await?;
            sqlx::query("DELETE FROM game_item_house_interior_locations WHERE item_instance_id IN (SELECT item_instance_id FROM game_item_nested_entries)")
                .execute(&mut *tx).await?;
            tx.commit().await?;

            let original = dr710_house_snapshot(&h).await?;
            assert_eq!(original.len(), 4);
            let ids: Vec<_> = original.iter().map(|(id, _)| id.clone()).collect();
            let world_items = dr710_world_item_ids(&h).await?;
            seed::overdue(&h).await?;
            h.root = seed::runtime_root(&h, &admin).await?;
            let deps = Dependencies::new()?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let owner = deps.owner(&h, &authority);
            deps.initialize(&owner).await;
            owner
                .drain_source_house_dispositions()
                .await
                .map_err(debug)?;

            sqlx::raw_sql("
                CREATE SEQUENCE dr710_second_delivery_attempt;
                CREATE FUNCTION dr710_abort_second_delivery() RETURNS trigger LANGUAGE plpgsql AS $$
                BEGIN
                    IF EXISTS (SELECT 1 FROM game_character_inbox_deliveries
                        WHERE cause_kind='HOUSE_DISPOSITION' AND cause_ref=NEW.cause_ref) THEN
                        PERFORM nextval('dr710_second_delivery_attempt');
                        RAISE EXCEPTION 'DR710 second delivery refused' USING ERRCODE='23514';
                    END IF;
                    RETURN NEW;
                END $$;
                CREATE TRIGGER dr710_abort_second_delivery BEFORE INSERT ON game_character_inbox_deliveries
                    FOR EACH ROW EXECUTE FUNCTION dr710_abort_second_delivery();
            ").execute(&h.pool).await?;
            assert!(owner.drain_source_house_dispositions().await.is_err());
            // Sequence state survives a transaction rollback and only the deliberate refusal advances it.
            assert!(sqlx::query_scalar::<_, bool>(
                "SELECT is_called FROM dr710_second_delivery_attempt",
            ).fetch_one(&h.pool).await?);
            assert_eq!(dr710_house_snapshot(&h).await?, original);
            assert!(dr710_delivered_ids(&h, id(41)).await?.is_empty());
            let retained: (i16, i64) = sqlx::query_as(
                "SELECT state,(SELECT count(*) FROM game_house_disposition_steps) FROM game_house_dispositions WHERE house_key=$1",
            ).bind(HOUSE).fetch_one(&h.pool).await?;
            assert_eq!(retained, (2, 0));
            sqlx::query(
                "DROP TRIGGER dr710_abort_second_delivery ON game_character_inbox_deliveries",
            )
            .execute(&h.pool)
            .await?;

            owner
                .drain_source_house_dispositions()
                .await
                .map_err(debug)?;
            assert!(dr710_house_snapshot(&h).await?.is_empty());
            assert_eq!(dr710_delivered_ids(&h, id(41)).await?, ids);
            assert_eq!(dr710_world_item_ids(&h).await?, world_items);
            seed::assert_wrapped(&h, wrapped).await?;
            let done: (i16, i32, i64) = sqlx::query_as(
                "SELECT state,census_count,(SELECT sum(c.tree_count)::bigint FROM game_house_disposition_census c JOIN game_house_disposition_steps s USING(operation_id,item_instance_id) WHERE c.operation_id=d.operation_id) FROM game_house_dispositions d WHERE house_key=$1",
            ).bind(HOUSE).fetch_one(&h.pool).await?;
            assert_eq!(done, (3, 4, 4));
            drop(owner);
            drop(authority);
            drop(seal);
            h.cleanup().await
        })
    })
}

fn dr710_house_thread(scenario: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "DR710 house disposition scenario panicked")??;
    Ok(())
}

async fn dr710_house(
    admin: &str,
    label: &str,
    count: i32,
    recipient_owns_house: bool,
    world: u8,
) -> TestResult<(Harness, [u8; 16])> {
    reset();
    let h = Harness::create_with_admission_seed(admin.to_owned(), label, true, false).await?;
    prepare_current_session(&h).await?;
    if world != WORLD {
        seed::assign_recipient_world(&h, world).await?;
    }
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let recipient = seed::reclaim_character(&h, 60, 70, world, now).await?;
    let recipient = *recipient.as_bytes();
    seed::house_and_items_for_recipient(&h, recipient, count, recipient_owns_house, world != WORLD)
        .await?;
    Ok((h, recipient))
}

async fn dr710_house_snapshot(h: &Harness) -> TestResult<Vec<(Vec<u8>, String)>> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE source(item_instance_id,depth,location,provenance) AS (
            SELECT l.item_instance_id,0,to_jsonb(l),to_jsonb(p)
            FROM game_item_house_interior_locations l
            LEFT JOIN game_item_house_reclaim_provenance p USING(item_instance_id)
            WHERE l.world_id=encode($1,'hex')::uuid AND l.house_key=$2
            UNION ALL
            SELECT n.item_instance_id,s.depth+1,to_jsonb(n),to_jsonb(p)
            FROM source s JOIN game_item_nested_entries n ON n.parent_item_instance_id=s.item_instance_id
            LEFT JOIN game_house_nested_reclaim_provenance p ON p.item_instance_id=n.item_instance_id
            WHERE s.depth<8
         )
         SELECT uuid_send(s.item_instance_id),jsonb_build_array(s.location,s.provenance,to_jsonb(i))::text
         FROM source s LEFT JOIN game_item_instances i USING(item_instance_id)
         ORDER BY uuid_send(s.item_instance_id)",
    ).bind(id(WORLD).as_slice()).bind(HOUSE).fetch_all(&h.pool).await?)
}

async fn dr710_world_item_ids(h: &Harness) -> TestResult<Vec<Vec<u8>>> {
    Ok(sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE world_id=encode($1,'hex')::uuid ORDER BY item_instance_id",
    ).bind(id(WORLD).as_slice()).fetch_all(&h.pool).await?)
}

async fn dr710_delivered_ids(h: &Harness, recipient: [u8; 16]) -> TestResult<Vec<Vec<u8>>> {
    let rows: Vec<(Vec<u8>, bool)> = sqlx::query_as(
        "WITH RECURSIVE moved(item_instance_id,depth,character_id,world_id) AS (
            SELECT l.item_instance_id,0,l.character_id,l.world_id FROM game_item_character_inbox_locations l
            JOIN game_character_inbox_deliveries d USING(item_instance_id,world_id,character_id,ordinal)
            WHERE d.cause_kind='HOUSE_DISPOSITION'
            UNION ALL
            SELECT n.item_instance_id,m.depth+1,m.character_id,n.world_id FROM moved m
            JOIN game_item_nested_entries n ON n.parent_item_instance_id=m.item_instance_id WHERE m.depth<8
         )
         SELECT uuid_send(m.item_instance_id),coalesce(
            i.lifecycle=1 AND i.quantity=1 AND i.world_id=m.world_id
            AND m.world_id=encode($1,'hex')::uuid AND m.character_id=encode($2,'hex')::uuid,false)
         FROM moved m LEFT JOIN game_item_instances i USING(item_instance_id)
         ORDER BY uuid_send(m.item_instance_id)",
    ).bind(id(WORLD).as_slice()).bind(recipient.as_slice()).fetch_all(&h.pool).await?;
    assert!(
        rows.iter().all(|(_, legal)| *legal),
        "unexpected Inbox custody: {rows:?}"
    );
    Ok(rows.into_iter().map(|(id, _)| id).collect())
}
