use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case, count, exchange};
use crate::durability::character_forge_dust::ForgeCommitPhase;
use crate::gameplay_transport::{
    ComposedFreshAdmission, connection::{AdmittedSession, FreshAdmissionAuthority},
};
use oteryn_protocol_oteryn::{
    CommandStatus, item_forge as wire, refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
};

#[test]
fn client_e2e_item_forge() -> TestResult {
    support::scenario(Case::ItemForge)
}

#[test]
fn client_e2e_item_forge_replays_after_unknown_commit() -> TestResult {
    support::scenario(Case::ItemForgeCommitFault(ForgeCommitPhase::Effects, false))
}

#[test]
fn client_e2e_item_forge_recovers_original_ordinal_after_failed_receipt_read() -> TestResult {
    support::scenario(Case::ItemForgeCommitFault(ForgeCommitPhase::Effects, true))
}

#[test]
fn client_e2e_item_forge_reconciles_a_committed_reservation_without_charging_it_twice() -> TestResult {
    support::scenario(Case::ItemForgeCommitFault(ForgeCommitPhase::Reservation, false))
}

#[test]
fn client_e2e_item_forge_recovers_a_reservation_after_failed_receipt_read() -> TestResult {
    support::scenario(Case::ItemForgeCommitFault(ForgeCommitPhase::Reservation, true))
}

#[test]
fn client_e2e_item_forge_history_survives_ack_loss_without_charging_cooldown() -> TestResult {
    support::scenario(Case::ItemForgeCommitFault(ForgeCommitPhase::History, false))
}

#[test]
fn client_e2e_item_forge_cooldown_refusal_is_terminal_across_retries() -> TestResult {
    support::scenario(Case::ItemForgeCooldown)
}

#[test]
fn client_e2e_item_forge_rollback_settles_the_original_on_resume() -> TestResult {
    support::scenario(Case::ItemForgeReservationRollback(false))?;
    support::scenario(Case::ItemForgeReservationRollback(true))
}

#[test]
fn client_e2e_item_forge_live_refusal_is_typed() -> TestResult {
    support::scenario(Case::ItemForgeTypedRefusal)
}

#[test]
fn client_e2e_item_forge_receipt_read_error_is_typed() -> TestResult {
    support::scenario(Case::ItemForgeReceiptReadFailed)
}

#[test]
fn client_e2e_item_forge_mutation_requires_reach() -> TestResult {
    support::scenario(Case::ItemForgeOutOfReach)
}

#[test]
fn client_e2e_item_forge_missing_native_capability_is_typed() -> TestResult {
    support::scenario(Case::ItemForgeCapabilityUnavailable)
}

pub(super) async fn exercise_capability_unavailable(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let request = wire::Request {
        operation: wire::Operation::DustToSlivers,
        occurrence: id(111),
        first_item: None,
        second_item: None,
        boost: false,
        protect: false,
        history_limit: 0,
    };
    assert_eq!(
        owner
            .item_forge(admitted, admitted.continuity.next_command_id, request, None)
            .await,
        Some(wire::RefusalReason::CapabilityUnavailable.encode().to_vec()),
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM game_forge_reservations").await?,
        0
    );
    Ok(())
}

pub(super) async fn exercise_refusal(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    case: Case,
) -> TestResult {
    let reason = match case {
        Case::ItemForgeTypedRefusal => wire::RefusalReason::InsufficientDust,
        Case::ItemForgeReceiptReadFailed => wire::RefusalReason::Busy,
        Case::ItemForgeOutOfReach => wire::RefusalReason::NotAtForge,
        _ => return Err("unexpected Forge test case".into()),
    };
    let request = wire::Request {
        operation: wire::Operation::DustToSlivers,
        occurrence: id(111),
        first_item: None,
        second_item: None,
        boost: false,
        protect: false,
        history_limit: 0,
    };
    if matches!(case, Case::ItemForgeReceiptReadFailed) {
        // Remove the receipt relation from this disposable schema for the first probe.
        sqlx::query("ALTER TABLE game_forge_operations RENAME TO unavailable_forge_operations")
            .execute(&h.pool)
            .await?;
    }
    let result = sequenced_reply(owner, admitted, 1, request).await;
    if matches!(case, Case::ItemForgeReceiptReadFailed) {
        sqlx::query("ALTER TABLE unavailable_forge_operations RENAME TO game_forge_operations")
            .execute(&h.pool)
            .await?;
    }
    assert_eq!(result?, (CommandStatus::Rejected, reason.encode().to_vec()));
    if matches!(case, Case::ItemForgeTypedRefusal) {
        super::super::item_forge_fixtures::support::cooldown_elapsed(h).await?;
        assert_eq!(
            sequenced_reply(owner, admitted, 2, request).await?,
            (CommandStatus::Rejected, reason.encode().to_vec())
        );
        assert_eq!(
            count(h, "SELECT count(*) FROM game_forge_operations").await?,
            1
        );
        super::super::item_forge_fixtures::support::cooldown_elapsed(h).await?;
        let expired_handles = wire::Request {
            operation: wire::Operation::Fusion,
            occurrence: id(112),
            first_item: std::num::NonZeroU64::new(u64::MAX),
            second_item: std::num::NonZeroU64::new(u64::MAX - 1),
            ..request
        };
        assert_eq!(
            sequenced_reply(owner, admitted, 3, expired_handles).await?,
            (
                CommandStatus::Rejected,
                wire::RefusalReason::InvalidItemHandle.encode().to_vec()
            )
        );
        super::super::item_forge_fixtures::support::cooldown_elapsed(h).await?;
        let same_handle = wire::Request {
            occurrence: id(114),
            second_item: expired_handles.first_item,
            ..expired_handles
        };
        assert_eq!(
            sequenced_reply(owner, admitted, 4, same_handle).await?,
            (
                CommandStatus::Rejected,
                wire::RefusalReason::ItemsNotMatching.encode().to_vec()
            )
        );
    } else {
        assert_eq!(
            count(h, "SELECT count(*) FROM game_forge_reservations").await?,
            0
        );
    }
    Ok(())
}

async fn sequenced_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    id: u64,
    request: wire::Request,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let payload = request.encode().ok_or("Forge request")?;
    let before_sequence = admitted.continuity.server_sequence;
    let frame = super::super::cyclopedia_fixtures::support::exchange_frame(
        owner,
        admitted,
        id,
        wire::COMMAND_TYPE_ITEM_FORGE,
        &payload,
    )
    .await?;
    let env = crate::foundation::decode_wire_envelope(&frame).map_err(debug)?;
    let result = oteryn_protocol_oteryn::decode_command_result(env.payload()).map_err(debug)?;
    assert_eq!(result.command_id, id);
    assert!(env.server_sequence() > before_sequence);
    Ok((result.status, result.payload.to_vec()))
}

async fn seed_dust(h: &Harness) -> TestResult {
    // Seed only the resource precondition, using the native Forge fixture's chain shape.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_forge_dust(character_id,balance,dust_limit) VALUES(encode($1,'hex')::uuid,0,100)").bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_forge_dust_entries(entry_id,character_id,kind,cause,cause_occurrence_id,transaction_id,amount,lost_amount,balance_before,balance_after,dust_limit_before,dust_limit_after) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'GAIN','creature_kill',encode($3,'hex')::uuid,encode($4,'hex')::uuid,100,0,0,100,100,100)")
        .bind(id(225).as_slice()).bind(id(41).as_slice()).bind(id(226).as_slice()).bind(id(227).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "UPDATE game_character_forge_dust SET balance=100,last_entry_id=encode($1,'hex')::uuid",
    )
    .bind(id(225).as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

pub(super) async fn exercise_cooldown(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    seed_dust(h).await?;
    let first = wire::Request {
        operation: wire::Operation::DustLimit,
        occurrence: id(110),
        first_item: None,
        second_item: None,
        boost: false,
        protect: false,
        history_limit: 0,
    };
    assert_eq!(sequenced_reply(owner, admitted, 1, first).await?.0, CommandStatus::Accepted);
    let second = wire::Request {
        operation: wire::Operation::DustToSlivers,
        occurrence: id(111),
        ..first
    };
    let cooldown = wire::RefusalReason::Cooldown.encode().to_vec();
    assert_eq!(sequenced_reply(owner, admitted, 2, second).await?, (CommandStatus::Rejected, cooldown.clone()));
    assert_eq!(sequenced_reply(owner, admitted, 2, second).await?, (CommandStatus::DuplicateReplay, cooldown.clone()));
    super::super::item_forge_fixtures::support::cooldown_elapsed(h).await?;
    assert_eq!(sequenced_reply(owner, admitted, 3, second).await?, (CommandStatus::Rejected, cooldown));
    assert_eq!(
        sequenced_reply(owner, admitted, 4, wire::Request { occurrence: id(112), ..second }).await?.0,
        CommandStatus::Accepted,
    );
    assert_eq!(count(h, "SELECT count(*) FROM game_forge_operations WHERE applied").await?, 2);
    Ok(())
}

pub(super) async fn exercise_rolled_back_reservation(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    detailed: bool,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::connection::ControlLossResult;
    use super::super::{item_mutation_receipt::resume_replay_command, maintain_ready};
    seed_dust(h).await?;
    let before = super::super::item_forge_fixtures::support::balances(h).await?;
    let request = wire::Request {
        operation: wire::Operation::DustToSlivers,
        occurrence: id(110),
        first_item: None,
        second_item: None,
        boost: false,
        protect: false,
        history_limit: 0,
    };
    let wire = request.encode().ok_or("Forge request")?;
    let (reply, reached) = crate::durability::DurabilityRoot::with_forge_reservation_transport_loss(
        sequenced_reply(owner, admitted, 1, request),
    ).await;
    assert!(reached, "the reservation reached the COMMIT boundary");
    assert!(reply.is_err(), "an unknown COMMIT must not return an inline refusal");
    let original = CommandRef::new(admitted.game_session_id, CommandId::new(1)?);
    assert!(owner.states.command_ingress.pending_reconciliation(original));
    maintain_ready(owner.root).await?;
    assert_eq!(
        owner.lose_control_for_cause(*admitted, std::time::Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    let (mut successor, reply) = resume_replay_command(
        owner, *admitted, original, wire::COMMAND_TYPE_ITEM_FORGE, &wire, admitted.continuity.server_sequence,
    ).await?;
    let expected = if detailed { wire::RefusalReason::Busy.encode().to_vec() } else { Vec::new() };
    assert_eq!(reply, expected);
    assert!(owner.states.command_ingress.original_terminalized(original));
    assert_eq!(super::super::item_forge_fixtures::support::balances(h).await?, before);
    assert_eq!(count(h, "SELECT count(*) FROM game_forge_reservations").await?, 0);
    assert_eq!(sequenced_reply(owner, &mut successor, 2, request).await?.0, CommandStatus::Accepted);
    assert_eq!(count(h, "SELECT count(*) FROM game_forge_operations WHERE applied").await?, 1);
    Ok(())
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    fault: Option<(ForgeCommitPhase, bool)>,
) -> TestResult {
    seed_dust(h).await?;
    if let Some((ForgeCommitPhase::History, fail_read)) = fault {
        let request = wire::Request {
            operation: wire::Operation::QueryHistory,
            occurrence: [0; 16],
            first_item: None,
            second_item: None,
            boost: false,
            protect: false,
            history_limit: 1,
        };
        let (reply, ack_lost, probe_failed) =
            crate::durability::DurabilityRoot::with_forge_receipt_faults(
                sequenced_reply(owner, admitted, 1, request),
                ForgeCommitPhase::History,
                fail_read,
            ).await;
        assert!(ack_lost && !probe_failed);
        assert_eq!(reply?, (CommandStatus::Accepted, b"[]".to_vec()));
        assert_eq!(
            sequenced_reply(owner, admitted, 1, request).await?,
            (CommandStatus::DuplicateReplay, b"[]".to_vec()),
        );
        assert_eq!(count(h, "SELECT count(*) FROM game_forge_cooldowns").await?, 0);
        return Ok(());
    }
    let lose_receipt_read = fault.is_some_and(|(_, fail_read)| fail_read);
    let reservation = fault.is_some_and(|(phase, _)| phase == ForgeCommitPhase::Reservation);
    // Keep the DustLimit case for the legacy projection assertions below.
    let (operation, balances) = if fault == Some((ForgeCommitPhase::Effects, false)) {
        (wire::Operation::DustLimit, (75, 120, 0, 0))
    } else {
        (wire::Operation::DustToSlivers, (40, 100, 3, 0))
    };
    let request = wire::Request {
        operation,
        occurrence: id(110),
        first_item: None,
        second_item: None,
        boost: false,
        protect: false,
        history_limit: 0,
    };
    let payload = request.encode().ok_or("forge request")?;
    let detailed = admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_REFUSAL_DETAIL_V1);
    assert_eq!(detailed, fault.is_some());
    let command = super::super::cyclopedia_fixtures::support::exchange(
        owner,
        admitted,
        1,
        wire::COMMAND_TYPE_ITEM_FORGE,
        &payload,
    );
    let command_result = if let Some((phase, fail_read)) = fault {
        let (result, lost, read_failed) =
            crate::durability::DurabilityRoot::with_forge_receipt_faults(command, phase, fail_read).await;
        assert_eq!(read_failed, lose_receipt_read);
        assert!(
            lost,
            "the live forge charge committed before its acknowledgement was lost"
        );
        result
    } else {
        command.await
    };
    let first = if lose_receipt_read {
        use crate::gameplay_transport::item_forge;

        assert!(command_result.is_err(), "uncertain COMMIT returned a terminal result");
        let ledger = owner.session_commands().ok_or("session ingress")?;
        let reference = crate::foundation::CommandRef::new(
            admitted.game_session_id,
            crate::foundation::CommandId::new(1)?,
        );
        assert!(ledger.pending_reconciliation(reference));

        // Exercise the resume receipt step without a live actor or placement.
        let mut lost = *admitted;
        lost.runtime_actor = None;
        item_forge::recover_pending(owner, &lost)
            .await
            .ok_or("original Forge receipt")?;
        ledger.recover_trade_continuity(admitted).ok_or("recovered continuity")?;
        assert!(ledger.resumable(admitted));
        let (status, bytes) = super::super::cyclopedia_fixtures::support::exchange(
            owner, admitted, 1, wire::COMMAND_TYPE_ITEM_FORGE, &payload,
        ).await?;
        assert_eq!(status, CommandStatus::DuplicateReplay);
        if reservation {
            assert_eq!(bytes, wire::RefusalReason::Busy.encode());
            assert_eq!(count(h, "SELECT count(*) FROM game_forge_operations").await?, 0);
            None
        } else {
            Some((CommandStatus::Accepted, bytes))
        }
    } else {
        Some(command_result?)
    };
    if reservation {
        assert_eq!(count(h, "SELECT sum(work_units_used)::bigint FROM game_forge_reservations").await?, 1);
    }
    if fault.is_some() {
        h.root.await_ready().await?;
        super::super::item_forge_fixtures::support::cooldown_elapsed(h).await?;
    }
    // A new transport command carrying the SAME occurrence reaches durable replay.
    let replay = exchange(owner, admitted, 2, wire::COMMAND_TYPE_ITEM_FORGE, &payload).await?;
    let receipt: serde_json::Value = serde_json::from_slice(&replay)?;
    assert_eq!(receipt["succeeded"], true);
    assert_eq!(
        super::super::item_forge_fixtures::support::balances(h).await?,
        balances
    );
    assert_eq!(
        count(
            h,
            "SELECT count(*) FROM game_forge_operations WHERE applied"
        )
        .await?,
        1
    );
    if let Some(first) = first {
        assert_eq!(
            first,
            (CommandStatus::Accepted, replay.clone()),
            "an unknown effects COMMIT must return its stored receipt"
        );
    }
    let invalid = super::super::cyclopedia_fixtures::support::exchange(
        owner,
        admitted,
        3,
        wire::COMMAND_TYPE_ITEM_FORGE,
        &[],
    )
    .await?;
    assert_eq!(
        invalid,
        (
            CommandStatus::Rejected,
            if detailed {
                wire::RefusalReason::InvalidRequest.encode().to_vec()
            } else {
                Vec::new()
            }
        ),
    );
    if fault == Some((ForgeCommitPhase::Effects, true)) {
        verify_replay_after_live_gates(h, owner, *admitted, request, &replay).await?;
    }
    if operation == wire::Operation::DustLimit {
        let root = &h.root;
        let fence = admitted.item_fence.ok_or("forge fence")?;
        let command_id = crate::foundation::CommandId::new(1).map_err(debug)?;
        let key = crate::durability::command_replay::ReceiptKey {
            command: crate::foundation::CommandRef::new(admitted.game_session_id, command_id),
            command_type: wire::COMMAND_TYPE_ITEM_FORGE,
            payload: &payload,
        };
        sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid")
            .bind(admitted.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?;
        let stored = root.replay_or_fence(key, fence).await?;
        assert!(
            matches!(
                stored,
                Some(crate::durability::command_replay::CommandReceipt::Forge(Ok(result)))
                    if result.payload == receipt && result.refusal.is_none()
            ),
            "original receipt survives a newer live generation"
        );
        // A fresh ordinal carrying the original occurrence also gets its receipt
        // before any live generation, placement, or cooldown check.
        let retry_key = crate::durability::command_replay::ReceiptKey {
            command: crate::foundation::CommandRef::new(
                admitted.game_session_id,
                crate::foundation::CommandId::new(4).map_err(debug)?,
            ),
            ..key
        };
        assert!(matches!(
            root.replay_or_fence(retry_key, fence).await?,
            Some(crate::durability::command_replay::CommandReceipt::Forge(Ok(result)))
                if result.payload == receipt
        ));
        let mut conflicting_occurrence = payload;
        conflicting_occurrence[0] = wire::Operation::DustToSlivers as u8;
        assert!(matches!(
            root.replay_or_fence(
                crate::durability::command_replay::ReceiptKey {
                    payload: &conflicting_occurrence,
                    ..retry_key
                },
                fence
            )
            .await?,
            Some(crate::durability::command_replay::CommandReceipt::Forge(
                Err(wire::RefusalReason::InvalidRequest)
            ))
        ));
        let mut changed = fence;
        changed.character_lease_generation += 1;
        assert!(matches!(
            root.replay_or_fence(retry_key, changed).await?,
            Some(crate::durability::command_replay::CommandReceipt::Forge(Ok(result)))
                if result.payload == receipt
        ));
        assert!(matches!(
            root.replay_or_fence(key, changed).await?,
            Some(crate::durability::command_replay::CommandReceipt::Stale)
        ));
        let mut changed = fence;
        changed.character_id = crate::domain::CharacterId::from_bytes(id(43)).map_err(debug)?;
        assert!(matches!(
            root.replay_or_fence(key, changed).await?,
            Some(crate::durability::command_replay::CommandReceipt::Stale)
        ));
        let mut changed_payload = payload;
        changed_payload[1..17].copy_from_slice(&id(113));
        assert!(matches!(
            root.replay_or_fence(
                crate::durability::command_replay::ReceiptKey {
                    payload: &changed_payload,
                    ..key
                },
                fence
            )
            .await?,
            Some(crate::durability::command_replay::CommandReceipt::Forge(
                Err(wire::RefusalReason::InvalidRequest)
            ))
        ));
        // Simulate a pre-migration row, whose original full fence is unavailable.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE game_forge_operations SET replay_fence=NULL")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        assert!(matches!(
            root.replay_or_fence(key, fence).await?,
            Some(crate::durability::command_replay::CommandReceipt::Stale)
        ));
        assert_eq!(
            super::super::item_forge_fixtures::support::balances(h).await?,
            balances
        );
        // The same transaction also wrote the pre-P18 DustLimit projection.
        // A database with only that terminal row has duplicate evidence, with no replay fence.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM game_forge_operations")
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        assert!(matches!(
            root.replay_or_fence(key, fence).await?,
            Some(crate::durability::command_replay::CommandReceipt::Stale)
        ));
        assert_eq!(
            super::super::item_forge_fixtures::support::balances(h).await?,
            balances
        );
        eprintln!("POSTGRES_CASE_COMPLETED item_forge_unknown_commit");
    }
    Ok(())
}

async fn verify_replay_after_live_gates(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    request: wire::Request,
    receipt: &[u8],
) -> TestResult {
    use crate::gameplay_transport::actor_spell::PlayerDeath;
    let actor = admitted.runtime_actor.ok_or("Forge actor")?;
    let before = super::super::item_forge_fixtures::support::balances(h).await?;
    let ordinal = admitted.continuity.next_command_id;
    let fresh = wire::Request { occurrence: id(116), ..request };
    let cell = {
        let mut runtime = owner.runtime.lock().await;
        let before = runtime.read_actor_position(actor).map_err(debug)?;
        let mut outside = before.position();
        outside.x += 1;
        runtime.borrow_movement_position().commit_cardinal(before, outside).map_err(debug)?;
        outside
    };
    assert_eq!(
        owner.item_forge(admitted, ordinal, fresh, None).await,
        Some(wire::RefusalReason::NotAtForge.encode().to_vec())
    );
    assert_eq!(
        owner.item_forge(admitted, ordinal, request, None).await.as_deref(),
        Some(receipt),
    );
    owner.states.spell_states.lock().await.deaths.push((
        actor, admitted.game_session_id, PlayerDeath {
            public_cause: None,
            occurrence: crate::durability::character_death::PlayerDeathOccurrence::from_bytes(id(117)).map_err(debug)?,
            cell,
        }
    ));
    assert_eq!(
        owner.item_forge(admitted, ordinal + 1, fresh, None).await,
        Some(wire::RefusalReason::CharacterDead.encode().to_vec())
    );
    assert_eq!(
        owner.item_forge(admitted, ordinal + 1, request, None).await.as_deref(),
        Some(receipt),
    );

    sqlx::query("UPDATE game_durability_reconnect_sessions SET current_generation=current_generation+1 WHERE game_session_id=encode($1,'hex')::uuid")
        .bind(admitted.game_session_id.as_bytes().as_slice()).execute(&h.pool).await?;
    let (current, _) = crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(admitted.game_session_id).await?;
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("successor Forge fence")?;
    assert_eq!(fence.connection_generation.get(), admitted.continuity.connection_generation + 1);
    let mut successor = admitted;
    successor.runtime_actor = None;
    successor.item_fence = Some(fence);
    successor.continuity.connection_generation = fence.connection_generation.get();
    assert_eq!(
        owner.item_forge(successor, ordinal + 2, request, None).await.as_deref(),
        Some(receipt),
    );
    assert_eq!(super::super::item_forge_fixtures::support::balances(h).await?, before);
    Ok(())
}
