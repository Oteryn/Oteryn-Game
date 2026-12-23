//! First house entry on a cold Channel command stream.
use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, assert_on_house_entry_threshold,
    create_other_house_owner, house_transfer_imbuement_remaining, initialize_transfer_source,
    initialize_transfer_source_for_owner, prepare_owned_session, prepare_transfer_scene,
    seed_house_transfer_imbuement,
};
use crate::foundation::{GameSessionId, MessageType, decode_wire_envelope};
use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::house_transfer::{
    HOUSE_CHECKOUT_BARRIER, HOUSE_CLOCK_BARRIER, HOUSE_TRANSFER_COMMIT_UNKNOWN,
    HOUSE_TRANSFER_LOST_RESPONSES, HouseCheckoutBarrier, HouseTransferLostResponses,
};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::house_transfer::{self as wire, COMMAND_TYPE_HOUSE_TRANSFER};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
};
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn house_entry_first_attempt_admits_owner_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(admin, EntryCase::BusyHolder)
}

#[test]
fn house_entry_rejection_carries_reason_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(admin, EntryCase::NoAccess)
}

#[test]
fn house_entry_refusal_with_failed_source_readback_sequences_unavailable_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(admin, EntryCase::NoAccessReadFailed)
}

#[test]
fn house_transfer_commit_unknown_with_current_source_sequences_unavailable_postgres()
-> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(admin, EntryCase::CommitUnknown)
}

#[test]
fn house_transfer_rolled_back_with_unreadable_source_settles_on_resume_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(admin, EntryCase::RolledBack)
}

#[test]
fn house_exit_rolled_back_with_unreadable_source_settles_on_resume_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario(admin, EntryCase::ExitRolledBack)
}

#[test]
fn house_entry_timed_clock_waits_for_a_returned_holder_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    clock_scenario(admin, true)
}

#[test]
fn house_entry_timed_clock_past_the_window_answers_busy_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    clock_scenario(admin, false)
}

fn clock_scenario(admin: String, released: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "house-entry-timed-clock",
        64 << 20,
        move || {
            let runtime = crate::bestiary_postgres_harness::runtime()?;
            runtime.block_on(async {
                let h = Harness::create_with_admission_seed(
                    admin,
                    "house_entry_timed_clock",
                    true,
                    false,
                )
                .await?;
                let result = Box::pin(timed_clock_entry(&h, released)).await;
                h.cleanup().await?;
                result
            })
        },
    )
}

/// The entry checkpoints a live imbuement clock before anything moves. A holder returned
/// within the command window lets the entry succeed; one held past it gets the retryable
/// Busy refusal and leaves the source session as it was.
async fn timed_clock_entry(h: &Harness, released: bool) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = controller.active();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    let mut admitted =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    admitted.continuity.house_input_pending = Some(false);
    let source = admitted.game_session_id;

    // A live clock: an imbuement on the worn backpack with two seconds not yet charged.
    seed_house_transfer_imbuement(h).await?;
    let fence = owner
        .current_quest_fence(source)
        .await
        .map_err(|()| "source gameplay fence")?
        .ok_or("source gameplay fence")?;
    let permit = owner
        .optional_spell_lane_permit()
        .await
        .ok_or("source spell lane")?;
    assert!(
        owner
            .checkpoint_imbuement_equipment(deps.actor, source, fence)
            .await
    );
    drop(permit);
    owner.clock_origin -= Duration::from_secs(2);
    assert!(
        owner
            .states
            .timed_items
            .imbuement_clocks()
            .contains_key(&source)
    );

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let barrier = Arc::new(HouseCheckoutBarrier::default());
    let serving = async {
        let end = HOUSE_CLOCK_BARRIER
            .scope(
                Arc::clone(&barrier),
                Box::pin(serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS)),
            )
            .await;
        drop(server);
        Ok(end)
    };
    let driving = async {
        read_message(&mut client, MessageType::SnapshotCommit).await?;
        let generation = admitted.continuity.connection_generation;
        let entry = entry_status(&mut client, generation, 1);
        let (status, payload) = if released {
            let contention = async {
                barrier.ready.notified().await;
                let held =
                    crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
                barrier.attempt.notify_one();
                // Three refused checkouts span two retry backoffs.
                for _ in 0..3 {
                    barrier.busy.notified().await;
                }
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            tokio::try_join!(entry, contention)?.0
        } else {
            // The entry future borrows the client; it ends with this block.
            let (held, remaining, (status, payload)) = {
                let mut entry = std::pin::pin!(entry);
                let (held, remaining) = tokio::select! {
                    result = &mut entry => {
                        return Err(Box::<dyn std::error::Error>::from(format!(
                            "entry ended before the clock checkpoint: {result:?}"
                        )));
                    }
                    taken = async {
                        barrier.ready.notified().await;
                        let remaining = house_transfer_imbuement_remaining(h).await?;
                        let held = crate::gameplay_transport::fixture_checkout(
                            h.root.checkout_semantic_pass(),
                        )?;
                        barrier.attempt.notify_one();
                        Ok::<_, Box<dyn std::error::Error>>((held, remaining))
                    } => taken?,
                };
                (held, remaining, entry.await?)
            };
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                wire::decode_house_transfer_refusal(&payload),
                Some(wire::HouseTransferRefusal::Busy)
            );
            // The holder is still out, and nothing of the source session has moved.
            assert!(!h.root.is_ready());
            assert!(
                owner
                    .runtime
                    .lock()
                    .await
                    .unfenced_player_lease(deps.actor, source)
                    .map_err(debug)?
                    .is_some()
            );
            assert!(
                owner
                    .states
                    .timed_items
                    .imbuement_clocks()
                    .contains_key(&source)
            );
            assert_eq!(house_transfer_imbuement_remaining(h).await?, remaining);
            // Read on the test's own pool: the live connection takes the holder once it returns.
            let receipt: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT FROM game_house_transfer_receipts
                 WHERE source_game_session_id=encode($1,'hex')::uuid)",
            )
            .bind(source.as_bytes().as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert!(!receipt, "a refused entry wrote a transfer receipt");
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;

            // The same connection enters on its next command once the holder is back.
            let retry = entry_status(&mut client, generation, 2);
            let go = async {
                barrier.ready.notified().await;
                barrier.attempt.notify_one();
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            tokio::try_join!(retry, go)?.0
        };
        assert_eq!(
            status,
            CommandStatus::Accepted,
            "refusal payload {payload:?}"
        );
        read_message(&mut client, MessageType::SnapshotCommit).await?;
        let recovery = h
            .root
            .house_transfer_recovery(source)
            .await?
            .ok_or("committed house entry")?;
        let destination = GameSessionId::decode(&recovery.ack.session).map_err(debug)?;
        let inside = owner
            .runtime
            .lock()
            .await
            .house_actor_state(deps.actor, destination)
            .map_err(debug)?;
        assert_eq!(inside.house, HOUSE);
        assert!(house_transfer_imbuement_remaining(h).await? < 72_000_000);
        assert!(
            owner
                .states
                .timed_items
                .imbuement_clocks()
                .contains_key(&destination)
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    eprintln!("HOUSE_TIMED_CLOCK_ENTRY_POSTGRES_COMPLETED released={released}");
    Ok(())
}

#[derive(Clone, Copy)]
enum EntryCase {
    BusyHolder,
    NoAccess,
    NoAccessReadFailed,
    CommitUnknown,
    RolledBack,
    ExitRolledBack,
}

fn scenario(admin: String, case: EntryCase) -> TestResult {
    let stack = if matches!(case, EntryCase::ExitRolledBack) {
        256 << 20
    } else {
        64 << 20
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack("house-entry-first-attempt", stack, move || {
        let runtime = crate::bestiary_postgres_harness::runtime()?;
        runtime.block_on(async {
            let h = Harness::create_with_admission_seed(
                admin,
                "house_entry_first_attempt",
                true,
                false,
            )
            .await?;
            let result = exercise(&h, case).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness, case: EntryCase) -> TestResult {
    let is_owner = !matches!(case, EntryCase::NoAccess | EntryCase::NoAccessReadFailed);
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let house_owner = if is_owner {
        id(41)
    } else {
        create_other_house_owner(h, &authority, &evidence.evidence).await?
    };
    let (controller, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = controller.active();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    // An owned house with no ACL grant for this character exercises the real access read.
    let mut admitted = initialize_transfer_source_for_owner(
        h,
        &owner,
        &deps,
        cells.scope().generation_digest,
        house_owner,
    )
    .await?;
    admitted.continuity.house_input_pending = Some(false);
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(admitted.world_id.as_bytes().as_slice())
    .bind(HOUSE)
    .bind(id(41).as_slice())
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(role.as_deref(), is_owner.then_some("OWNER"));
    if matches!(case, EntryCase::RolledBack | EntryCase::ExitRolledBack) {
        let exit = matches!(case, EntryCase::ExitRolledBack);
        if exit {
            admitted = tokio::time::timeout(
                Duration::from_secs(20),
                Box::pin(enter_house(&owner, admitted)),
            )
            .await??;
            assert_on_house_entry_threshold(&owner, admitted).await?;
        }
        return Box::pin(resume_rolled_back_transfer(h, &owner, admitted, exit)).await;
    }

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let barrier = Arc::new(HouseCheckoutBarrier::default());
    let source_read = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let serving = async {
        let serve = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS);
        let end = match case {
            EntryCase::BusyHolder => {
                HOUSE_CHECKOUT_BARRIER
                    .scope(Arc::clone(&barrier), serve)
                    .await
            }
            EntryCase::NoAccess | EntryCase::RolledBack | EntryCase::ExitRolledBack => serve.await,
            EntryCase::NoAccessReadFailed => {
                HOUSE_TRANSFER_LOST_RESPONSES
                    .scope(
                        HouseTransferLostResponses {
                            commit: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                            source_read: Arc::clone(&source_read),
                        },
                        serve,
                    )
                    .await
            }
            EntryCase::CommitUnknown => {
                HOUSE_TRANSFER_COMMIT_UNKNOWN
                    .scope(std::cell::Cell::new(true), serve)
                    .await
            }
        };
        drop(server);
        Ok(end)
    };
    let commands = async {
        read_message(&mut client, MessageType::SnapshotCommit).await?;
        let generation = admitted.continuity.connection_generation;
        let command_id = if matches!(case, EntryCase::CommitUnknown | EntryCase::NoAccessReadFailed) {
            let (status, payload) = entry_status(&mut client, generation, 1).await?;
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                wire::decode_house_transfer_refusal(&payload),
                Some(wire::HouseTransferRefusal::Unavailable)
            );
            if matches!(case, EntryCase::NoAccessReadFailed) {
                assert!(
                    !source_read.load(std::sync::atomic::Ordering::Acquire),
                    "the semantic refusal must reach the injected source read failure"
                );
            }
            // The next ordinal must still dispatch on the same connection.
            2
        } else {
            1
        };
        let command = entry_status(&mut client, generation, command_id);
        let (status, payload) = if matches!(case, EntryCase::BusyHolder) {
            // Force a single real checkout failure after the account publication,
            // checkpoints and the exact entrance check have all completed.
            let contention = async {
                barrier.ready.notified().await;
                let held = crate::gameplay_transport::fixture_checkout(h.root.checkout_semantic_pass())?;
                barrier.attempt.notify_one();
                barrier.busy.notified().await;
                held.run(|_, _| Box::pin(async { Ok(()) })).await?;
                Ok::<_, Box<dyn std::error::Error>>(())
            };
            tokio::try_join!(command, contention)?.0
        } else {
            command.await?
        };
        if is_owner {
            assert_eq!(
                status,
                CommandStatus::Accepted,
                "refusal payload {payload:?}"
            );
            read_message(&mut client, MessageType::SnapshotCommit).await?;
            let recovery = h
                .root
                .house_transfer_recovery(admitted.game_session_id)
                .await?
                .ok_or("committed house entry")?;
            let destination = GameSessionId::decode(&recovery.ack.session).map_err(debug)?;
            let inside = owner
                .runtime
                .lock()
                .await
                .house_actor_state(deps.actor, destination)
                .map_err(debug)?;
            assert_eq!(inside.house, HOUSE);
            let entry =
                crate::gameplay_transport::house_query::entrance(HOUSE).ok_or("house entrance")?;
            assert_eq!(
                inside.position,
                crate::foundation::LocalPosition {
                    x: entry.x,
                    y: entry.y - 1,
                    floor: entry.floor,
                }
            );
        } else {
            assert_eq!(status, CommandStatus::Rejected);
            assert_eq!(
                wire::decode_house_transfer_refusal(&payload),
                Some(wire::HouseTransferRefusal::NoAccess)
            );
            let position = owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            let entrance =
                crate::gameplay_transport::house_query::entrance(HOUSE).ok_or("house entrance")?;
            assert_eq!(
                (position.x, position.y, position.floor),
                (entrance.x, entrance.y, entrance.floor)
            );
        }
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(20), async {
        tokio::try_join!(serving, commands)
    })
    .await??;
    if !is_owner {
        // The live connection can still use the sole durability holder after
        // writing NoAccess. Verify the durable result after it has shut down.
        h.root.await_ready().await?;
        assert!(
            h.root
                .house_transfer_recovery(admitted.game_session_id)
                .await?
                .is_none()
        );
    }
    if !is_owner {
        // The live connection can still own the only DB holder after sending its reply.
        h.root.await_ready().await?;
        assert!(h.root.house_transfer_recovery(admitted.game_session_id).await?.is_none());
    }
    eprintln!("HOUSE_FIRST_ENTRY_POSTGRES_COMPLETED owner={is_owner}");
    Ok(())
}

async fn enter_house(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
) -> TestResult<crate::gameplay_transport::connection::AdmittedSession> {
    use crate::gameplay_transport::connection::ConnectionEnd;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS)).await;
        drop(server);
        end
    };
    let driving = async {
        read_message(&mut client, MessageType::SnapshotCommit).await?;
        let (status, _) = entry_status(
            &mut client,
            admitted.continuity.connection_generation,
            admitted.continuity.next_command_id,
        )
        .await?;
        assert_eq!(status, CommandStatus::Accepted);
        read_message(&mut client, MessageType::SnapshotCommit).await?;
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::join!(serving, driving);
    result?;
    let ConnectionEnd::AdmittedThenDisconnected(inside) = end else {
        return Err(format!("House entry ended with {end:?}").into());
    };
    assert_ne!(inside.game_session_id, admitted.game_session_id);
    Ok(inside)
}

async fn resume_rolled_back_transfer(
    h: &Harness,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    exit: bool,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::connection::{ConnectionEnd, ControlLossResult};
    use std::sync::atomic::{AtomicBool, Ordering};

    let commit = Arc::new(AtomicBool::new(true));
    let source_read = Arc::new(AtomicBool::new(true));
    let payload = transfer_intent(exit);
    let command = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = HOUSE_TRANSFER_LOST_RESPONSES
            .scope(
                HouseTransferLostResponses {
                    commit: Arc::clone(&commit),
                    source_read: Arc::clone(&source_read),
                },
                Box::pin(serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS)),
            )
            .await;
        drop(server);
        end
    };
    let driving = async {
        read_message(&mut client, MessageType::SnapshotCommit).await?;
        let frame = encode_client_command(
            admitted.continuity.connection_generation,
            &ClientCommandValue {
                command_id: command.command_id().get(),
                command_type: COMMAND_TYPE_HOUSE_TRANSFER,
                payload: &payload,
            },
        )?;
        write_frame(&mut client, &frame).await?;
        match read_message(&mut client, MessageType::CommandResult).await {
            Err(error)
                if error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|error| error.kind() == std::io::ErrorKind::UnexpectedEof) =>
            {
                Ok(())
            }
            Err(error) => Err(error),
            Ok(_) => Err("House transfer sequenced a result before its readback recovered".into()),
        }
    };
    let (end, result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, driving)
    })
    .await?;
    result?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("House transfer ended with {end:?}").into());
    };
    assert!(!commit.load(Ordering::Acquire), "transfer reached COMMIT");
    assert!(
        !source_read.load(Ordering::Acquire),
        "source readback reached its read boundary"
    );
    assert!(owner.states.command_ingress.pending_reconciliation(command));
    h.root.await_ready().await?;
    let outgoing_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM game_house_transfer_receipts
         WHERE source_game_session_id=encode($1,'hex')::uuid)",
    )
    .bind(lost.game_session_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(!outgoing_exists, "the outgoing transfer must have rolled back");
    assert_eq!(
        owner
            .lose_control_for_cause(lost, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let (successor, reply) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        command,
        COMMAND_TYPE_HOUSE_TRANSFER,
        &payload,
        lost.continuity.server_sequence,
    )
    .await?;
    assert_eq!(
        successor.continuity.next_command_id,
        command.command_id().get() + 1
    );
    assert_eq!(
        wire::decode_house_transfer_refusal(&reply),
        Some(wire::HouseTransferRefusal::Unavailable)
    );
    assert!(!owner.states.command_ingress.pending_reconciliation(command));
    if exit {
        assert_on_house_entry_threshold(owner, successor).await?;
    }
    let actor = successor.runtime_actor.ok_or("resumed actor")?;
    let runtime = owner.runtime.lock().await;
    if exit {
        let inside = runtime
            .house_actor_state(actor, successor.game_session_id)
            .map_err(debug)?;
        assert_eq!(inside.house, HOUSE);
        assert!(
            !runtime
                .house_player_writes_fenced(actor, successor.game_session_id)
                .map_err(debug)?
        );
    } else {
        assert!(
            runtime
                .unfenced_player_lease(actor, successor.game_session_id)
                .map_err(debug)?
                .is_some()
        );
    }
    Ok(())
}

fn transfer_intent(exit: bool) -> Vec<u8> {
    let mut payload = vec![8, if exit { 2 } else { 1 }, 18, HOUSE.len() as u8];
    payload.extend_from_slice(HOUSE.as_bytes());
    payload
}

async fn read_message(client: &mut DuplexStream, kind: MessageType) -> TestResult<Vec<u8>> {
    loop {
        let frame = read_frame(client).await?;
        if decode_wire_envelope(&frame)?.message_type() == kind {
            return Ok(frame);
        }
    }
}

async fn entry_status(
    client: &mut DuplexStream,
    generation: u64,
    id: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let payload = transfer_intent(false);
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id: id,
            command_type: COMMAND_TYPE_HOUSE_TRANSFER,
            payload: &payload,
        },
    )?;
    write_frame(client, &frame).await?;
    let reply = read_message(client, MessageType::CommandResult)
        .await
        .map_err(|error| format!("missing house-entry reply for command {id}: {error}"))?;
    let result = decode_command_result(decode_wire_envelope(&reply)?.payload())?;
    assert_eq!(result.command_id, id);
    Ok((result.status, result.payload.to_vec()))
}
