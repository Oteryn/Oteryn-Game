use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, join_two, run},
    house_transfer_fixtures::prepare_owned_session,
    initialize_positioned_actor_with_lease,
};
use crate::durability::{fresh_admission::FreshAdmissionStore, with_commit_transport_loss};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{
        AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, IDLE_LIVENESS,
        serve_admitted,
    },
    tcp_tls::{FrameReader, write_frame},
};
use oteryn_protocol_oteryn::{
    self as protocol, CommandStatus, MessageType, decode_wire_envelope, vip as wire,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::io::{AsyncBufReadExt, BufReader};

#[test]
fn vip_lost_commit_reply_and_unreadable_receipt_recover_original_ordinal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_case(false)
}

#[test]
fn vip_rolled_back_commit_replays_encoded_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_case(true)
}

fn run_case(rollback: bool) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run("vip-recovery", move || {
        run(async move |admin| {
            super::reset();
            let started = std::time::Instant::now();
            let h = Harness::create_with_admission_seed(admin, "vip_recovery", true, false).await?;
            let result = scenario(&h, rollback).await;
            h.cleanup().await?;
            result?;
            eprintln!(
                "PG_MARKER vip original receipt recovered elapsed={:?}",
                started.elapsed()
            );
            Ok(())
        })
    })
}

async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: (u32, Vec<u8>),
) -> TestResult<Vec<(CommandStatus, Vec<u8>)>> {
    let current = *admitted;
    let generation = current.continuity.connection_generation;
    let (mut server, client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        let end = serve_admitted(&mut server, current, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let reading = async move {
        let input = protocol::encode_client_command(
            generation,
            &protocol::ClientCommandValue {
                command_id: current.continuity.next_command_id,
                command_type: command.0,
                payload: &command.1,
            },
        )
        .map_err(debug)?;
        let mut client = BufReader::new(client);
        let mut frames = FrameReader::default();
        while !client.fill_buf().await?.is_empty() {
            let frame = frames.next(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::SnapshotCommit => write_frame(client.get_mut(), &input).await?,
                MessageType::LivenessProbe => {
                    let probe =
                        protocol::decode_liveness_probe(envelope.payload()).map_err(debug)?;
                    let ack = protocol::encode_liveness_ack(generation, probe, 0).map_err(debug)?;
                    write_frame(client.get_mut(), &ack).await?;
                }
                MessageType::CommandResult => {
                    let reply =
                        protocol::decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(reply.command_id, current.continuity.next_command_id);
                    return Ok(vec![(reply.status, reply.payload.to_vec())]);
                }
                _ => {}
            }
        }
        Ok(Vec::new())
    };
    let (end, replies) = join_two(serving, reading).await;
    if let ConnectionEnd::AdmittedThenDisconnected(next)
    | ConnectionEnd::AdmittedThenClosed(next, _) = end
    {
        *admitted = next;
    }
    replies
}

async fn wait_for_vip_writer(pool: &sqlx::PgPool, blocker: i32) -> TestResult {
    loop {
        let waiting = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (
                SELECT 1 FROM pg_locks
                WHERE relation = 'game_account_friend_receipts'::regclass
                  AND mode = 'RowExclusiveLock' AND NOT granted
                  AND $1 = ANY(pg_blocking_pids(pid))
             )",
        )
        .bind(blocker)
        .fetch_one(pool)
        .await?;
        if waiting {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

async fn scenario(h: &Harness, rollback: bool) -> TestResult {
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let deps = Dependencies::new()?;
    let owner = deps.owner(h, &authority);
    initialize_positioned_actor_with_lease(&owner, &deps).await?;
    let mut admitted = deps.admitted;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id)
        .await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("VIP fence")?;
    admitted.item_fence = Some(fence);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[wire::CAPABILITY_VIP_V1],
    )
    .ok_or("VIP capability")?;
    let command = wire::encode_request(&wire::Request {
        operation: wire::Operation::FriendDisclosure,
        number: 1,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: vec![1],
    })
    .map_err(debug)?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .command_selected(command.0)
    );
    let reference = CommandRef::new(
        admitted.game_session_id,
        CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
    );
    let ingress = &owner.states.command_ingress;
    let serving = async {
        let _foreground = owner.root.foreground_demand()?;
        loop {
            match owner.root.await_ready().await {
                Ok(()) => break,
                Err(error) if error.is_holder_unavailable() => {
                    let now = tokio::time::Instant::now();
                    owner
                        .root
                        .wait_holder_retry(now, now + Duration::from_millis(25))
                        .await;
                }
                Err(error) => return Err(error.into()),
            }
        }

        // The preparatory read can finish with this lock held. Only the VIP
        // receipt insert waits behind it, after the disclosure write is staged.
        let mut gate = h.pool.begin().await?;
        sqlx::query("LOCK TABLE game_account_friend_receipts IN SHARE MODE")
            .execute(&mut *gate)
            .await?;
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *gate)
            .await?;
        let mut operation = std::pin::pin!(exchange(&owner, &mut admitted, command));
        tokio::select! {
            result = &mut operation => {
                return Err(format!("VIP ended before staging the receipt: {result:?}").into());
            }
            result = wait_for_vip_writer(&h.pool, blocker) => result?,
        }
        assert!(
            ingress
                .pending_use_receipt(reference.game_session_id(), Some(fence))
                .is_none(),
            "the original VIP receipt is bound to the active command"
        );

        let write = async {
            gate.rollback().await?;
            operation.await
        };
        let replies = if rollback {
            let armed = Arc::new(AtomicBool::new(true));
            let replies = with_commit_transport_loss(Arc::clone(&armed), write).await;
            assert!(
                !armed.load(Ordering::Acquire),
                "the VIP write reached COMMIT"
            );
            replies
        } else {
            let (replies, stalled) = crate::durability::with_stalled_commit_response(write).await;
            assert!(
                stalled,
                "the real VIP writer must commit before losing its reply"
            );
            replies
        };
        assert!(replies?.is_empty());
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    tokio::time::timeout(Duration::from_secs(45), serving)
        .await
        .map_err(|_| "VIP did not stage and finish the faulted write")??;
    assert!(ingress.pending_reconciliation(reference));
    owner.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let armed = Arc::new(AtomicBool::new(true));
    assert_eq!(
        with_commit_transport_loss(
            Arc::clone(&armed),
            owner.recover_pending_use_receipt(&admitted)
        )
        .await,
        None,
    );
    assert!(
        !armed.load(Ordering::Acquire),
        "exercise the actual VIP receipt read"
    );
    assert!(ingress.pending_reconciliation(reference));
    owner.root.await_ready().await?;
    let (_, payload) = super::item_mutation_receipt::recover(&owner, admitted, reference).await?;
    if rollback {
        assert_eq!(
            payload,
            wire::encode_result(10, 0, 0, 0, "").map_err(debug)?
        );
    } else {
        assert_eq!(wire::decode_result(&payload).map_err(debug)?.code, 1);
    }
    let effects: (i64, bool) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_friend_receipts),
         EXISTS(SELECT 1 FROM game_account_social_profiles WHERE public_main AND account_id =
           (SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid))",
    ).bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(effects, if rollback { (0, false) } else { (1, true) });
    Ok(())
}
