use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case, count, exchange};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::{
    CommandStatus, item_forge as wire, refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
};

#[test]
fn client_e2e_item_forge() -> TestResult {
    support::scenario(Case::ItemForge)
}

#[test]
fn client_e2e_item_forge_replays_after_unknown_commit() -> TestResult {
    support::scenario(Case::ItemForgeUnknownCommit)
}

#[test]
fn client_e2e_item_forge_recovers_original_ordinal_after_failed_receipt_read() -> TestResult {
    support::scenario(Case::ItemForgeUnknownCommitReadFailed)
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
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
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

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    lose_commit_ack: bool,
    lose_receipt_read: bool,
) -> TestResult {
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
    // PlayLink::item_forge_request -> item_forge::command forwards this protocol
    // Request unchanged; item_forge::apply_result retains the returned JSON bytes.
    // Raising the limit leaves enough dust to pay for another upgrade.
    let (operation, balances) = if lose_commit_ack {
        (wire::Operation::DustLimit, (75, 120, 0, 0))
    } else {
        (wire::Operation::DustToSlivers, (40, 100, 3, 0))
    };
    let payload = wire::Request {
        operation,
        occurrence: id(110),
        first_item: None,
        second_item: None,
        boost: false,
        protect: false,
        history_limit: 0,
    }
    .encode()
    .ok_or("forge request")?;
    let detailed = admitted
        .continuity
        .selected_capabilities
        .contains(CAPABILITY_REFUSAL_DETAIL_V1);
    assert_eq!(detailed, lose_commit_ack);
    let command = super::super::cyclopedia_fixtures::support::exchange(
        owner,
        admitted,
        1,
        wire::COMMAND_TYPE_ITEM_FORGE,
        &payload,
    );
    let command_result = if lose_commit_ack {
        let (result, lost, read_failed) =
            crate::durability::DurabilityRoot::with_forge_receipt_faults(command, lose_receipt_read)
                .await;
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
        use crate::gameplay_transport::{connection::FreshAdmissionAuthority, item_forge};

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
        (CommandStatus::Accepted, bytes)
    } else {
        command_result?
    };
    assert_eq!(
        super::super::item_forge_fixtures::support::balances(h).await?,
        balances
    );
    if lose_commit_ack {
        h.root.await_ready().await?;
        super::super::item_forge_fixtures::support::cooldown_elapsed(h).await?;
    }
    // A new transport command carrying the SAME occurrence reaches durable replay.
    let replay = exchange(owner, admitted, 2, wire::COMMAND_TYPE_ITEM_FORGE, &payload).await?;
    let receipt: serde_json::Value = serde_json::from_slice(&replay)?;
    if lose_commit_ack {
        assert_eq!(receipt["succeeded"], true);
    } else {
        assert_eq!(receipt["applied"], true);
    }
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
    assert_eq!(
        first,
        (CommandStatus::Accepted, replay),
        "an unknown commit must return its stored receipt"
    );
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
    if lose_commit_ack {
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
            Some(crate::durability::command_replay::CommandReceipt::Stale)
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
