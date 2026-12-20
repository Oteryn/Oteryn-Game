use super::super::TestResult;
use super::super::fixture::{debug, id};
use super::SCENARIO_LIVENESS;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FreshAdmissionAuthority, UseCommand, serve_admitted,
};
use oteryn_protocol_oteryn::{CommandStatus, MessageType, item_view::ItemHandle, stash::*};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

fn fixture_filter() -> StashFilter {
    StashFilter {
        search: "i3028".into(),
        ..StashFilter::default()
    }
}

async fn send(client: &mut DuplexStream, command_id: u64, intent: StashIntent) -> TestResult {
    let payload = encode_stash_query(intent, Some(&fixture_filter())).map_err(debug)?;
    let frame = oteryn_protocol_oteryn::encode_client_command(
        1,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type: COMMAND_TYPE_STASH_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    client
        .write_all(&u32::try_from(frame.len())?.to_be_bytes())
        .await?;
    client.write_all(&frame).await?;
    Ok(())
}

async fn result(client: &mut DuplexStream, id: u64, deltas: &mut usize) -> TestResult<StashReply> {
    loop {
        let len = client.read_u32().await? as usize;
        assert!(len <= 1 << 20);
        let mut frame = vec![0; len];
        client.read_exact(&mut frame).await?;
        let wire = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
        if wire.message_type() == MessageType::StateDelta {
            let delta =
                oteryn_protocol_oteryn::decode_state_delta(wire.payload()).map_err(debug)?;
            if delta.domain_id == DOMAIN_STASH {
                *deltas += 1;
                assert_eq!(delta.delta_type, 1);
                decode_stash_reply(delta.payload).map_err(debug)?;
            }
        }
        if wire.message_type() == MessageType::CommandResult {
            let result =
                oteryn_protocol_oteryn::decode_command_result(wire.payload()).map_err(debug)?;
            assert_eq!(result.command_id, id);
            assert_eq!(result.status, CommandStatus::Accepted);
            return decode_stash_reply(result.payload).map_err(debug);
        }
    }
}

pub(super) async fn stack_maximum(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    pool: &sqlx::PgPool,
    items: [&crate::durability::item_transfer::ItemDefinitionFacts; 2],
) -> TestResult {
    use super::write_text_depot_session::exchange;
    use oteryn_gameplay_items::stacking::stack_maximum;

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let mut cases = Vec::new();
    for (index, item) in items.into_iter().enumerate() {
        let (maximum, stackable) = stack_maximum(item.stack).map_err(debug)?;
        assert_eq!(stackable, index == 0);
        let excessive = MAX_STASH_OUTPUTS * maximum + 1;
        let handle = id(85 + u8::try_from(index)?);
        sqlx::query("INSERT INTO game_character_stash_balances(character_id,world_id,definition_key,definition_revision,quantity,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,encode($6,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(42).as_slice())
            .bind(&item.definition.production_key).bind(&item.definition.revision_ref)
            .bind(i64::from(excessive)).bind(handle.as_slice()).execute(&mut *tx).await?;
        cases.push((handle, maximum, excessive));
    }
    tx.commit().await?;
    runtime_role(owner.root).await?;
    let browse_intent = StashIntent {
        page: 0,
        action: StashAction::Browse,
    };
    let browse = encode_stash_intent(browse_intent).map_err(debug)?;
    let mut legacy = Vec::new();
    exchange(owner, &mut admitted, async |client| {
        send_bytes(client, 1, COMMAND_TYPE_STASH_INTENT, &browse).await?;
        legacy = raw_result(client, 1, CommandStatus::Accepted).await?;
        let reply = decode_stash_reply(&legacy).map_err(debug)?;
        assert_eq!(reply.outcome, StashOutcome::Opened);
        assert_eq!(reply.rows.len(), cases.len());
        assert!(reply.rows.iter().all(|row| row.stack_maximum.is_none()));
        assert_eq!(stash_delta(client).await?, reply);
        Ok(())
    })
    .await?;

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            18,
            37,
            CAPABILITY_STASH_V1,
            CAPABILITY_STASH_STACK_MAXIMUM_V1,
        ],
    )
    .ok_or("stash maximum selection")?;
    exchange(owner, &mut admitted, async |client| {
        send_bytes(client, 2, COMMAND_TYPE_STASH_INTENT, &browse).await?;
        let payload = raw_result(client, 2, CommandStatus::Accepted).await?;
        assert_ne!(payload, legacy, "735 must extend the stash reply");
        let opened = decode_stash_reply(&payload).map_err(debug)?;
        assert_eq!(opened.outcome, StashOutcome::Opened);
        assert_eq!(stash_delta(client).await?, opened);
        let mut without_maximum = opened.clone();
        for row in &mut without_maximum.rows {
            row.stack_maximum = None;
        }
        assert_eq!(legacy, encode_stash_reply(&without_maximum).map_err(debug)?);

        let filtered =
            encode_stash_query(browse_intent, Some(&StashFilter::default())).map_err(debug)?;
        send_bytes(client, 3, COMMAND_TYPE_STASH_INTENT, &filtered).await?;
        let filtered = decode_stash_reply(&raw_result(client, 3, CommandStatus::Accepted).await?)
            .map_err(debug)?;
        assert_eq!(stash_delta(client).await?, filtered);
        for (index, &(handle, maximum, excessive)) in cases.iter().enumerate() {
            let row = filtered
                .rows
                .iter()
                .find(|row| row.handle == handle)
                .ok_or("stash row")?;
            assert_eq!(row.stack_maximum, Some(maximum));
            assert_eq!(row.withdraw_maximum(), excessive - 1);
            let command = 4 + 2 * u64::try_from(index)?;
            let refusal = conversion_result(
                client,
                command,
                StashAction::Withdraw {
                    row: handle,
                    amount: excessive,
                },
                CommandStatus::Accepted,
            )
            .await?;
            assert_eq!(refusal.outcome, StashOutcome::AmountLimit);
            assert_eq!(refusal.rows, opened.rows);
            let at_limit = conversion_result(
                client,
                command + 1,
                StashAction::Withdraw {
                    row: handle,
                    amount: row.withdraw_maximum(),
                },
                CommandStatus::Accepted,
            )
            .await?;
            // Twenty output slots are needed and the fixture already carries items.
            assert_eq!(at_limit.outcome, StashOutcome::NoRoom);
            assert_eq!(at_limit.rows, opened.rows);
        }
        eprintln!("stash stack maximum: verified both PostgreSQL balances through the wire route");
        Ok(())
    })
    .await
}

async fn stash_delta(client: &mut DuplexStream) -> TestResult<StashReply> {
    loop {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(client).await?;
        let wire = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
        if wire.message_type() == MessageType::StateDelta {
            let delta =
                oteryn_protocol_oteryn::decode_state_delta(wire.payload()).map_err(debug)?;
            if delta.domain_id == DOMAIN_STASH {
                assert_eq!(delta.delta_type, 1);
                return decode_stash_reply(delta.payload).map_err(debug);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FailureCase {
    Browse,
    Withdraw,
    Refresh,
}

pub(super) async fn read_or_write_failure(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    pool: &sqlx::PgPool,
    source: ItemHandle,
    case: FailureCase,
) -> TestResult {
    use super::write_text_depot_session::exchange;

    runtime_role(owner.root).await?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 37, 62])
            .ok_or("stash capability")?;
    exchange(owner, &mut admitted, async |client| {
        let opened = conversion_result(client, 1, StashAction::Browse, CommandStatus::Accepted).await?;
        assert_eq!(opened.outcome, StashOutcome::Opened);
        assert_eq!(stash_delta(client).await?, opened);
        let stowed = conversion_result(client, 2, StashAction::Stow(source), CommandStatus::Accepted).await?;
        assert_eq!(stowed.outcome, StashOutcome::Committed);
        assert_eq!(stowed.rows[0].quantity, 100);
        assert_eq!(stash_delta(client).await?, stowed);

        let withdraw = StashAction::Withdraw { row: stowed.rows[0].handle, amount: 37 };
        let (action, filter, status) = match case {
            FailureCase::Browse => {
                sqlx::query("REVOKE SELECT ON game_character_stash_balances FROM oteryn_game_runtime")
                    .execute(pool).await?;
                (StashAction::Browse, None, CommandStatus::Rejected)
            }
            FailureCase::Withdraw => {
                // Leave receipt reads available and fail the withdrawal writer before COMMIT.
                sqlx::query("REVOKE INSERT ON game_character_stash_operations FROM oteryn_game_runtime")
                    .execute(pool).await?;
                (withdraw, None, CommandStatus::Rejected)
            }
            FailureCase::Refresh => {
                // Only the filtered page read depends on this function in the stash path.
                sqlx::query("REVOKE EXECUTE ON FUNCTION pg_catalog.jsonb_to_recordset(jsonb) FROM PUBLIC")
                    .execute(pool).await?;
                (withdraw, Some(StashFilter::default()), CommandStatus::Accepted)
            }
        };
        let payload = encode_stash_query(StashIntent { page: 0, action }, filter.as_ref())
            .map_err(debug)?;
        send_bytes(client, 3, COMMAND_TYPE_STASH_INTENT, &payload).await?;
        let wire_reply = raw_result(client, 3, status).await;
        let transaction: Option<Vec<u8>> = sqlx::query_scalar(
            "SELECT uuid_send(transaction_id) FROM game_character_stash_operations WHERE command_id=3",
        ).fetch_optional(pool).await?;
        assert_eq!(transaction.is_some(), case == FailureCase::Refresh);
        let reply = decode_stash_reply(&wire_reply?).map_err(debug)?;
        assert_eq!(stash_delta(client).await?, reply);
        assert!(reply.rows.is_empty());
        assert!(!reply.has_more);

        match case {
            FailureCase::Browse => {
                sqlx::query("GRANT SELECT ON game_character_stash_balances TO oteryn_game_runtime")
                    .execute(pool).await?;
            }
            FailureCase::Withdraw => {
                sqlx::query("GRANT INSERT ON game_character_stash_operations TO oteryn_game_runtime")
                    .execute(pool).await?;
            }
            FailureCase::Refresh => {
                sqlx::query("GRANT EXECUTE ON FUNCTION pg_catalog.jsonb_to_recordset(jsonb) TO PUBLIC")
                    .execute(pool).await?;
            }
        }
        if case == FailureCase::Refresh {
            assert_eq!(reply.outcome, StashOutcome::Committed);
            assert_eq!(reply.transaction.ok_or("wire receipt")?.as_slice(), transaction.ok_or("durable receipt")?);
        } else {
            assert_eq!(reply.outcome, StashOutcome::Rejected);
            assert_eq!(reply.transaction, None);
            assert_eq!(transaction, None);
        }
        let reopened = conversion_result(client, 4, StashAction::Browse, CommandStatus::Accepted).await?;
        assert_eq!(reopened.outcome, StashOutcome::Opened);
        assert_eq!(reopened.rows[0].quantity, if case == FailureCase::Refresh { 63 } else { 100 });
        Ok(())
    }).await
}

pub(super) async fn lost_ack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    pool: &sqlx::PgPool,
    source: ItemHandle,
    read_fails: bool,
) -> TestResult {
    use super::super::stash_commit_loss;
    use super::write_text_depot_session::exchange;
    use crate::gameplay_transport::stash::commit_fault::CommitFault;
    let selected = &[4, 6, 18, 37, 62];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), selected).ok_or("stash capability")?;
    let initial = admitted;
    let fault = std::sync::Arc::new(CommitFault::default());
    let mut observed = None;
    let exchange = fault.scope(exchange(owner, &mut admitted, async |client| {
        let _ = conversion_result(client, 1, StashAction::Browse, CommandStatus::Accepted).await?;
        stash_delta(client).await?;
        let stowed = conversion_result(client, 2, StashAction::Stow(source), CommandStatus::Accepted).await?;
        assert_eq!(stowed.outcome, StashOutcome::Committed);
        stash_delta(client).await?;
        observed = Some(stash_commit_loss::withdraw(
            owner, pool, &fault, client, initial, (3, stowed.rows[0].handle), read_fails,
        ).await?);
        Ok(())
    }));
    tokio::time::timeout(std::time::Duration::from_secs(25), exchange).await??;
    let (wire, transaction) = observed.ok_or("post-COMMIT observation")?;
    stash_commit_loss::verify(owner, pool, admitted, 3, &wire, transaction, read_fails).await
}

pub(super) async fn receipt_waits_for_commit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    harness: &super::super::fixture::Harness,
    source: ItemHandle,
) -> TestResult {
    use crate::durability::command_replay::{CommandReceipt, ReceiptKey};
    use crate::foundation::{CommandId, CommandRef};
    use std::time::Duration;

    sqlx::raw_sql(
        "CREATE FUNCTION test_stash_commit_barrier() RETURNS trigger LANGUAGE plpgsql AS $$
          BEGIN PERFORM pg_advisory_xact_lock(3807); RETURN NEW; END $$;
         CREATE CONSTRAINT TRIGGER test_stash_commit_barrier
          AFTER INSERT ON game_character_stash_operations
          DEFERRABLE INITIALLY DEFERRED FOR EACH ROW WHEN (NEW.command_id=3)
          EXECUTE FUNCTION test_stash_commit_barrier()",
    ).execute(&harness.pool).await?;
    let mut barrier = harness.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(3807)").execute(&mut *barrier).await?;
    let reader = harness.independent_root()?;
    assert!(reader.maintain_ready_once().await?);
    let command = CommandRef::new(admitted.game_session_id, CommandId::new(3)?);
    let observed = async {
        let writer = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let writer: Option<i32> = sqlx::query_scalar(
                    "SELECT pid FROM pg_locks WHERE locktype='advisory' AND objid=3807
                       AND database=(SELECT oid FROM pg_database WHERE datname=current_database())
                       AND NOT granted LIMIT 1",
                ).fetch_optional(&harness.pool).await?;
                if let Some(writer) = writer {
                    return Ok::<_, sqlx::Error>(writer);
                }
                tokio::task::yield_now().await;
            }
        }).await??;
        let row: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(last_entry_id) FROM game_character_stash_balances
              WHERE definition_key='oteryn:item.tibia.i3028'",
        ).fetch_one(&harness.pool).await?;
        let wire = encode_stash_intent(StashIntent {
            page: 0, action: StashAction::Withdraw {
                row: row.try_into().map_err(|_| "stash row width")?, amount: 37,
            },
        }).map_err(debug)?;
        let release = async {
            let blocked = tokio::time::timeout(Duration::from_secs(1), async {
                loop {
                    let blocked: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                          WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
                    ).bind(writer).fetch_one(&harness.pool).await?;
                    if blocked {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            }).await;
            barrier.commit().await?;
            blocked??;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (receipt, released) = tokio::join!(
            reader.probe_stash_receipt(
                ReceiptKey { command, command_type: COMMAND_TYPE_STASH_INTENT, payload: &wire },
                admitted.item_fence.ok_or("item fence")?,
            ),
            release,
        );
        released?;
        assert!(matches!(receipt?, Some(CommandReceipt::Stash(receipt)) if receipt.outcome == StashOutcome::Committed));
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (original, observed) = tokio::join!(
        lost_ack(owner, admitted, &harness.pool, source, false),
        observed,
    );
    observed?;
    original
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rollback {
    Withdraw,
    LootAdd,
    Retrieve,
}

pub(super) async fn rolled_back_stash_command(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    pool: &sqlx::PgPool,
    source: ItemHandle,
    rollback: Rollback,
) -> TestResult {
    use super::super::{item_mutation_receipt::resume_replay_command, maintain_ready};
    use super::write_text_depot_session::exchange;
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_protocol_oteryn::depot_search as depot;
    use crate::gameplay_transport::connection::ControlLossResult;
    use crate::gameplay_transport::{stash::commit_fault::CommitFault, tcp_tls::read_frame};

    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 37, 62, 63, 98, 153, CAPABILITY_STASH_ACTIONS_V1])
            .ok_or("stash capability")?;
    let fault = std::sync::Arc::new(CommitFault::default());
    let mut wire = Vec::new();
    let kind = match rollback {
        Rollback::Withdraw => COMMAND_TYPE_STASH_INTENT,
        Rollback::LootAdd => COMMAND_TYPE_STASH_ROW_ACTION,
        Rollback::Retrieve => depot::COMMAND_TYPE_DEPOT_SEARCH,
    };
    assert!(admitted.continuity.selected_capabilities.command_selected(kind));
    let exchange = fault.scope(exchange(owner, &mut admitted, async |client| {
        let _ = conversion_result(client, 1, StashAction::Browse, CommandStatus::Accepted).await?;
        stash_delta(client).await?;
        let stowed = conversion_result(client, 2, StashAction::Stow(source), CommandStatus::Accepted).await?;
        assert_eq!(stowed.outcome, StashOutcome::Committed);
        stash_delta(client).await?;
        let row = stowed.rows[0].handle;
        wire = match rollback {
            Rollback::Withdraw => encode_stash_intent(StashIntent {
                page: 0, action: StashAction::Withdraw { row, amount: 37 },
            }).map_err(debug)?,
            Rollback::LootAdd => encode_stash_row_intent(StashRowIntent {
                action: StashRowAction::LootAdd, row,
            }).map_err(debug)?,
            Rollback::Retrieve => depot::encode_request(depot::Request::Retrieve {
                client_id: 3028, all: true,
            }).map_err(debug)?,
        };
        fault.arm_rollback(3);
        send_bytes(client, 3, kind, &wire).await?;
        fault.reached().await?;
        loop {
            match read_frame(client).await {
                Ok(frame) => assert_ne!(
                    oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?.message_type(),
                    MessageType::CommandResult,
                ),
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }));
    tokio::time::timeout(std::time::Duration::from_secs(25), exchange).await??;
    let original = CommandRef::new(admitted.game_session_id, CommandId::new(3)?);
    assert!(owner.states.command_ingress.pending_reconciliation(original));
    maintain_ready(owner.root).await?;
    assert_eq!(
        owner.lose_control_for_cause(admitted, std::time::Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    let (mut successor, reply) = resume_replay_command(
        owner, admitted, original, kind, &wire, admitted.continuity.server_sequence,
    ).await?;
    match rollback {
        Rollback::Withdraw => assert_eq!(decode_stash_reply(&reply).map_err(debug)?.outcome, StashOutcome::Rejected),
        Rollback::LootAdd => {
            assert!(reply.is_empty());
            assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_quick_loot_filters")
                .fetch_one(pool).await?, 0);
        }
        Rollback::Retrieve => assert_eq!(depot::decode_reply(&reply).map_err(debug)?.outcome, depot::Outcome::Rejected),
    }
    assert!(owner.states.command_ingress.original_terminalized(original));
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_stash_entries")
        .fetch_one(pool).await?, 1);
    let generation = successor.continuity.connection_generation;
    super::write_text_depot_session::exchange(owner, &mut successor, async |client| {
        let browse = encode_stash_intent(StashIntent { page: 0, action: StashAction::Browse }).map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: 4, command_type: COMMAND_TYPE_STASH_INTENT, payload: &browse,
            },
        ).map_err(debug)?;
        crate::gameplay_transport::tcp_tls::write_frame(client, &frame).await?;
        let opened = decode_stash_reply(&raw_result(client, 4, CommandStatus::Accepted).await?).map_err(debug)?;
        assert_eq!(opened.rows[0].quantity, 100);
        stash_delta(client).await?;
        Ok(())
    }).await
}

pub(super) async fn receipt_identity(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    pool: &sqlx::PgPool,
    source: ItemHandle,
    instance: [u8; 16],
) -> TestResult {
    use super::write_text_depot_session::exchange;

    runtime_role(owner.root).await?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 37, 62])
            .ok_or("stash capability")?;
    let stow = StashIntent {
        page: 0,
        action: StashAction::Stow(source),
    };
    // Seed a real conversion while the Channel command stream is still unused.
    let actor = admitted.runtime_actor.ok_or("stash actor")?;
    let seeded = owner.stash_filtered(
        actor,
        UseCommand { game_session_id: admitted.game_session_id, command_id: 1, item_fence: admitted.item_fence },
        stow, None, Some(crate::gameplay_transport::item_view::ItemKey::Instance(instance)), true,
    ).await?;
    assert_eq!(seeded.outcome, StashOutcome::Committed);
    let committed = seeded.transaction.ok_or("original stash receipt")?;
    let command_streams = owner.session_commands().ok_or("stash command stream owner")?;
    let original = encode_stash_intent(stow).map_err(debug)?;
    let changed = encode_stash_query(stow, Some(&StashFilter::default())).map_err(debug)?;
    command_streams.forget(admitted.game_session_id);
    let mut retry = admitted;
    exchange(owner, &mut retry, async |client| {
        send_bytes(client, 1, COMMAND_TYPE_STASH_INTENT, &changed).await?;
        let reply = decode_stash_reply(&raw_result(client, 1, CommandStatus::Rejected).await?).map_err(debug)?;
        assert_eq!((reply.outcome, reply.transaction), (StashOutcome::Rejected, None));
        assert!(reply.rows.is_empty());
        assert_eq!(stash_delta(client).await?, reply);
        Ok(())
    }).await?;

    command_streams.forget(admitted.game_session_id);
    let mut retry = admitted;
    exchange(owner, &mut retry, async |client| {
        send_bytes(client, 1, COMMAND_TYPE_STASH_INTENT, &original).await?;
        let reply = decode_stash_reply(&raw_result(client, 1, CommandStatus::Accepted).await?).map_err(debug)?;
        assert_eq!(reply.transaction, Some(committed));
        assert_eq!(reply.stowed_quantity, 100);
        assert!(reply.rows.is_empty(), "the early receipt cannot grant page access");
        Ok(())
    }).await?;

    let fence = admitted.item_fence.ok_or("stash item fence")?;
    command_streams.forget(admitted.game_session_id);
    let mut wrong_fence = admitted;
    wrong_fence.item_fence = Some(CurrentCharacterItemFence {
        character_lease_generation: fence.character_lease_generation + 1,
        ..fence
    });
    exchange(owner, &mut wrong_fence, async |client| {
        send_bytes(client, 1, COMMAND_TYPE_STASH_INTENT, &original).await?;
        let reply = decode_stash_reply(&raw_result(client, 1, CommandStatus::Rejected).await?).map_err(debug)?;
        assert_eq!((reply.outcome, reply.transaction), (StashOutcome::Rejected, None));
        Ok(())
    }).await?;

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    let update = sqlx::query("UPDATE game_character_stash_operations SET original_fence=NULL, wire_intent=NULL, command_type=NULL WHERE transaction_id=encode($1,'hex')::uuid")
        .bind(committed.as_slice()).execute(&mut *tx).await?;
    assert_eq!(update.rows_affected(), 1);
    tx.commit().await?;
    command_streams.forget(admitted.game_session_id);
    let mut retry = admitted;
    exchange(owner, &mut retry, async |client| {
        send_bytes(client, 1, COMMAND_TYPE_STASH_INTENT, &original).await?;
        let reply = decode_stash_reply(&raw_result(client, 1, CommandStatus::Rejected).await?).map_err(debug)?;
        assert_eq!((reply.outcome, reply.transaction), (StashOutcome::Rejected, None));
        assert!(reply.rows.is_empty());
        Ok(())
    }).await?;
    let balance: (i64, i64) = sqlx::query_as("SELECT quantity,(SELECT count(*) FROM game_character_stash_operations) FROM game_character_stash_balances")
        .fetch_one(pool).await?;
    assert_eq!(balance, (100, 1));
    Ok(())
}

pub(super) async fn stackable_only(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    pool: &sqlx::PgPool,
    nonstackable: ItemHandle,
    bag: ItemHandle,
) -> TestResult {
    use super::container_batch_cases::command;
    use super::write_text_depot_session::exchange;
    use super::write_text_ground_movement::{read_step, step};
    use oteryn_protocol_oteryn::container_batch as batch_wire;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;
    use std::num::NonZeroU64;

    runtime_role(owner.root).await?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            4,
            6,
            18,
            37,
            62,
            CAPABILITY_STASH_ACTIONS_V1,
            batch_wire::CAPABILITY_STASH_CONTAINER_V1,
        ],
    )
    .ok_or("stash actions selection")?;

    exchange(owner, &mut admitted, async |client| {
        let mut deltas = 0;
        let browse = StashIntent {
            page: 0,
            action: StashAction::Browse,
        };
        send(client, 1, browse).await?;
        assert_eq!(
            result(client, 1, &mut deltas).await?.outcome,
            StashOutcome::Opened
        );
        send(
            client,
            2,
            StashIntent {
                action: StashAction::Stow(nonstackable),
                ..browse
            },
        )
        .await?;
        assert_eq!(
            result(client, 2, &mut deltas).await?.outcome,
            StashOutcome::Unsupported
        );
        send(
            client,
            3,
            StashIntent {
                action: StashAction::StowMatching(nonstackable),
                ..browse
            },
        )
        .await?;
        let batch = result(client, 3, &mut deltas).await?;
        assert_eq!(batch.outcome, StashOutcome::Unsupported);
        assert!(batch.rows.is_empty());

        let command_type = batch_wire::COMMAND_TYPE_STASH_CONTAINER;
        let preview = batch_wire::Request::Preview {
            source: bag,
            recursive: true,
        };
        assert_eq!(
            command(client, 4, command_type, preview).await?,
            (
                CommandStatus::Accepted,
                Some(batch_wire::Reply::Preview(200))
            ),
        );
        let confirm = batch_wire::Request::Confirm {
            preview: NonZeroU64::new(4).ok_or("preview command")?,
        };
        assert_eq!(
            command(client, 5, command_type, confirm).await?,
            (
                CommandStatus::Accepted,
                Some(batch_wire::Reply::Committed(200))
            ),
        );

        send(client, 6, browse).await?;
        let local = result(client, 6, &mut deltas).await?;
        assert_eq!(local.outcome, StashOutcome::Opened);
        let [row] = local.rows.as_slice() else {
            return Err("expected one stackable stash balance".into());
        };
        assert_eq!(row.quantity, 200);

        step(client, 7, StepDirection::East).await?;
        read_step(client, 7).await?;
        send(client, 8, browse).await?;
        assert_eq!(
            result(client, 8, &mut deltas).await?.outcome,
            StashOutcome::NoLocker
        );
        step(client, 9, StepDirection::East).await?;
        read_step(client, 9).await?;
        send(client, 10, browse).await?;
        let other_town = result(client, 10, &mut deltas).await?;
        assert_eq!(other_town.outcome, StashOutcome::Opened);
        assert_eq!(other_town.rows, local.rows);

        send(
            client,
            11,
            StashIntent {
                action: StashAction::Withdraw {
                    row: row.handle,
                    amount: row.quantity,
                },
                ..browse
            },
        )
        .await?;
        let withdrawn = result(client, 11, &mut deltas).await?;
        assert_eq!(withdrawn.outcome, StashOutcome::Committed);
        assert!(withdrawn.rows.is_empty());
        Ok(())
    })
    .await?;

    let carried_armor: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_item_container_entries e
         JOIN game_item_instances i USING (item_instance_id)
         WHERE i.definition_production_key='oteryn:item.tibia.i811' AND i.lifecycle=1",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(
        carried_armor, 1,
        "stow actions preserve the armor in the backpack"
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    handle: ItemHandle,
    other_handles: &[ItemHandle],
    pool: &sqlx::PgPool,
    source: [u8; 16],
    actor: ExactActorRef,
    fence: CurrentCharacterItemFence,
    suspended: bool,
) -> TestResult {
    // Production stash writes run as the runtime role; the admin role hid a missing
    // UPDATE privilege on backpack slot rows (node boot run 79).
    runtime_role(owner.root).await?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 37, 62, 153])
            .ok_or("stash capability")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(CAPABILITY_STASH_V1)
    );
    let loss = crate::foundation::ControlLossMark {
        epoch: 1,
        grace_deadline: 100,
    };
    owner.runtime.lock().await.record_control_loss(actor, admitted.game_session_id, loss).map_err(debug)?;
    let browse = owner.stash(
        actor,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 1000,
            item_fence: Some(fence),
        },
        StashIntent { page: 0, action: StashAction::Browse },
        None,
        true,
    ).await.ok_or("control-loss stash refusal")?;
    assert_eq!(browse.outcome, StashOutcome::Rejected);
    owner.runtime.lock().await.restore_control(actor, admitted.game_session_id, 1).map_err(debug)?;

    if suspended {
        use crate::gameplay_transport::item_view::ItemKey;
        let command = |command_id| UseCommand {
            game_session_id: admitted.game_session_id, command_id, item_fence: Some(fence),
        };
        let stowed = owner.stash(actor, command(1), StashIntent {
            page: 0, action: StashAction::Stow(handle),
        }, Some(ItemKey::Instance(source)), true).await.ok_or("stow")?;
        assert_eq!(stowed.outcome, StashOutcome::Committed);
        super::super::suspended_capacity_fixture::suspend(pool, owner, admitted, true).await?;
        let withdrawn = owner.stash(actor, command(2), StashIntent {
            page: 0, action: StashAction::Withdraw { row: stowed.rows[0].handle, amount: 37 },
        }, None, true).await.ok_or("withdraw")?;
        assert_eq!(withdrawn.outcome, StashOutcome::Overweight);
        assert_eq!(withdrawn.rows[0].quantity, 100);
        return Ok(());
    }
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let server_run = serve_admitted(&mut server, admitted, owner, SCENARIO_LIVENESS);
    let client_run = async {
        let mut deltas = 0;
        send(
            &mut client,
            1,
            StashIntent {
                page: 0,
                action: StashAction::Browse,
            },
        )
        .await?;
        let opened = result(&mut client, 1, &mut deltas).await?;
        assert_eq!(opened.outcome, StashOutcome::Opened);
        assert!(opened.rows.is_empty());
        let stow = StashIntent {
            page: 0,
            action: StashAction::Stow(handle),
        };
        send(&mut client, 2, stow).await?;
        let stowed = result(&mut client, 2, &mut deltas).await?;
        assert_eq!(stowed.outcome, StashOutcome::Committed);
        assert!(stowed.transaction.is_some());
        assert_eq!(stowed.stowed_quantity, 100);
        assert_eq!(stowed.message(), "Stowed 100 objects.");
        assert_eq!(stowed.rows.len(), 1);
        assert_eq!(stowed.rows[0].quantity, 100);
        assert_eq!(stowed.rows[0].definition_key, "oteryn:item.tibia.i3028");
        assert!(!stowed.rows[0].migration_required);
        let old_row = stowed.rows[0].handle;
        let intent = |row, amount| StashIntent {
            page: 0,
            action: StashAction::Withdraw { row, amount },
        };
        send(&mut client, 3, intent(old_row, 2001)).await?;
        let limit = result(&mut client, 3, &mut deltas).await?;
        assert_eq!(limit.outcome, StashOutcome::AmountLimit);
        assert_eq!(limit.rows[0].quantity, 100);
        send(&mut client, 4, intent(old_row, 101)).await?;
        assert_eq!(
            result(&mut client, 4, &mut deltas).await?.outcome,
            StashOutcome::Insufficient
        );
        send(&mut client, 5, intent(old_row, 37)).await?;
        let withdrawn = result(&mut client, 5, &mut deltas).await?;
        assert_eq!(withdrawn.outcome, StashOutcome::Committed);
        assert_eq!(withdrawn.rows[0].quantity, 63);
        assert_ne!(withdrawn.rows[0].handle, old_row);
        send(&mut client, 6, intent(old_row, 1)).await?;
        assert_eq!(
            result(&mut client, 6, &mut deltas).await?.outcome,
            StashOutcome::Stale
        );
        let mut latest = withdrawn.rows[0].handle;
        for (i, handle) in other_handles.iter().enumerate() {
            let command_id = 7 + u64::try_from(i)?;
            send(
                &mut client,
                command_id,
                StashIntent {
                    page: 0,
                    action: StashAction::Stow(*handle),
                },
            )
            .await?;
            let added = result(&mut client, command_id, &mut deltas).await?;
            assert_eq!(added.outcome, StashOutcome::Committed);
            assert_eq!(added.rows[0].quantity, 63 + 100 * (u32::try_from(i)? + 1));
            latest = added.rows[0].handle;
        }
        send(&mut client, 9, intent(latest, 2000)).await?;
        let backpack_full = result(&mut client, 9, &mut deltas).await?;
        assert_eq!(backpack_full.outcome, StashOutcome::NoRoom);
        assert_eq!(backpack_full.rows[0].quantity, 263);
        send(&mut client, 10, intent(latest, 201)).await?;
        let multiple = result(&mut client, 10, &mut deltas).await?;
        assert_eq!(multiple.outcome, StashOutcome::Committed);
        assert_eq!(multiple.rows[0].quantity, 62);
        // The aggregate sees the same durable stash balance through the admitted wire.
        use oteryn_protocol_oteryn::depot_search as search;
        let payload =
            search::encode_request(search::Request::Search { client_id: 3028 }).map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            1,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: 11,
                command_type: search::COMMAND_TYPE_DEPOT_SEARCH,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        loop {
            let len = client.read_u32().await? as usize;
            assert!(len <= 1 << 20);
            let mut frame = vec![0; len];
            client.read_exact(&mut frame).await?;
            let wire = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
            if wire.message_type() == MessageType::CommandResult {
                let reply =
                    oteryn_protocol_oteryn::decode_command_result(wire.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, 11);
                assert_eq!(reply.status, CommandStatus::Accepted);
                let reply = search::decode_reply(reply.payload).map_err(debug)?;
                assert_eq!(reply.outcome, search::Outcome::Found);
                assert_eq!(
                    reply.results,
                    [search::SearchResult {
                        client_id: 3028,
                        depot: 0,
                        stash: 62,
                        inbox: 0,
                        locations: Vec::new(),
                        locations_truncated: false,
                        tiers: vec![search::TierCount { tier: 0, count: 62 }],
                    }]
                );
                break;
            }
        }
        // Retrieve-all from the search result reaches the production router and
        // delegates the mutation to the existing fenced stash owner.
        let payload = search::encode_request(search::Request::Retrieve {
            client_id: 3028,
            all: true,
        })
        .map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            1,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: 12,
                command_type: search::COMMAND_TYPE_DEPOT_SEARCH,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        client.write_u32(u32::try_from(frame.len())?).await?;
        client.write_all(&frame).await?;
        loop {
            let len = client.read_u32().await? as usize;
            let mut frame = vec![0; len];
            client.read_exact(&mut frame).await?;
            let wire = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
            if wire.message_type() == MessageType::CommandResult {
                let result =
                    oteryn_protocol_oteryn::decode_command_result(wire.payload()).map_err(debug)?;
                assert_eq!(result.command_id, 12);
                let reply = search::decode_reply(result.payload).map_err(debug)?;
                assert_eq!(reply.outcome, search::Outcome::Retrieved);
                assert_eq!(reply.retrieved, 62);
                break;
            }
        }
        // The committed withdrawal must become usable inventory in the same turn.
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let len = client.read_u32().await? as usize;
                assert!(len <= 1 << 20);
                let mut frame = vec![0; len];
                client.read_exact(&mut frame).await?;
                let wire = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
                if wire.message_type() == MessageType::StateDelta {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(wire.payload())
                        .map_err(debug)?;
                    if delta.domain_id
                        == oteryn_protocol_oteryn::item_view::STATE_DOMAIN_CHARACTER_INVENTORY
                    {
                        let inventory =
                            oteryn_protocol_oteryn::item_view::decode_character_inventory(
                                delta.payload,
                            )
                            .map_err(debug)?;
                        assert_eq!(
                            inventory
                                .entries
                                .iter()
                                .map(|item| item.count.get())
                                .sum::<u32>(),
                            300,
                        );
                        break;
                    }
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        })
        .await??;
        let remaining: i64 = sqlx::query_scalar(
            "SELECT quantity FROM game_character_stash_balances WHERE definition_key='oteryn:item.tibia.i3028'",
        )
        .fetch_one(pool)
        .await?;
        assert_eq!(remaining, 0);
        assert!(deltas >= 9);
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>((stowed, withdrawn, limit, stow, intent(old_row, 37)))
    };
    let mut server_run = std::pin::pin!(server_run);
    let mut client_run = std::pin::pin!(client_run);
    let mut server_end = None;
    let client_result = std::future::poll_fn(|cx| {
        use std::future::Future;
        if server_end.is_none()
            && let std::task::Poll::Ready(end) = server_run.as_mut().poll(cx)
        {
            server_end = Some(end);
        }
        match client_run.as_mut().poll(cx) {
            std::task::Poll::Pending if server_end.is_some() => {
                std::task::Poll::Ready(Err("server ended before stash client completed".into()))
            }
            state => state,
        }
    })
    .await;
    if client_result.is_ok() && server_end.is_none() {
        server_end = Some(server_run.await);
    }

    let (stowed, withdrawn, limit, stow, withdraw) = client_result?;
    let command = |n| UseCommand {
        game_session_id: admitted.game_session_id,
        command_id: n,
        item_fence: Some(fence),
    };
    let mut old = match server_end.ok_or("stash server outcome")? {
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(value) => {
            value
        }
        other => return Err(format!("stash connection: {other:?}").into()),
    };
    old.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 18, 37])
            .ok_or("old capability")?;
    let payload = encode_stash_intent(StashIntent {
        page: 0,
        action: StashAction::Browse,
    })
    .map_err(debug)?;
    let frame = oteryn_protocol_oteryn::encode_client_command(
        1,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id: old.continuity.next_command_id,
            command_type: COMMAND_TYPE_STASH_INTENT,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    let mut input = u32::try_from(frame.len())?.to_be_bytes().to_vec();
    input.extend(frame);
    let (_, output) =
        super::super::weather_wire_fixtures::fixture_access::serve_input(owner, old, &input).await?;
    let mut at = output.as_slice();
    let mut refused = 0;
    while !at.is_empty() {
        let len = u32::from_be_bytes(at[..4].try_into()?) as usize;
        let wire = oteryn_protocol_oteryn::decode_wire_envelope(&at[4..4 + len]).map_err(debug)?;
        if wire.message_type() == MessageType::CommandResult {
            assert_eq!(
                oteryn_protocol_oteryn::decode_command_result(wire.payload())
                    .map_err(debug)?
                    .status,
                CommandStatus::Rejected
            );
            refused += 1;
        }
        if wire.message_type() == MessageType::StateDelta {
            assert_ne!(
                oteryn_protocol_oteryn::decode_state_delta(wire.payload())
                    .map_err(debug)?
                    .domain_id,
                DOMAIN_STASH
            );
        }
        at = &at[4 + len..];
    }
    assert_eq!(refused, 1, "unselected stash command must be refused");
    // Lost reply/restart: the native owner probes durable history before expired view handles.
    let replay = owner
        .stash_filtered(actor, command(2), stow, Some(fixture_filter()), None, false)
        .await?;
    assert_eq!(
        (replay.transaction, replay.outcome),
        (stowed.transaction, stowed.outcome)
    );
    assert_eq!(replay.stowed_quantity, 100);
    assert_eq!(replay.message(), "Stowed 100 objects.");
    let replay = owner
        .stash_filtered(actor, command(5), withdraw, Some(fixture_filter()), None, false)
        .await?;
    assert_eq!(
        (replay.transaction, replay.outcome),
        (withdrawn.transaction, withdrawn.outcome)
    );
    let replay = owner
        .stash_filtered(
            actor,
            command(3),
            StashIntent {
                page: 0,
                action: StashAction::Withdraw {
                    row: stowed.rows[0].handle,
                    amount: 2001,
                },
            },
            Some(fixture_filter()),
            None,
            false,
        )
        .await?;
    assert_eq!(
        (replay.transaction, replay.outcome),
        (limit.transaction, limit.outcome)
    );
    let changed = owner
        .stash_filtered(
            actor,
            command(5),
            StashIntent {
                page: 1,
                ..withdraw
            },
            Some(fixture_filter()),
            None,
            false,
        )
        .await?;
    assert_eq!(changed.outcome, StashOutcome::Rejected);
    assert!(changed.transaction.is_none());
    let balance:(i64,i64)=sqlx::query_as("SELECT quantity,(SELECT count(*) FROM game_character_stash_entries) FROM game_character_stash_balances").fetch_one(pool).await?;
    assert_eq!(balance, (0, 6));
    let source_state:(i64,i16)=sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid").bind(source.as_slice()).fetch_one(pool).await?;
    assert_eq!(source_state, (0, 2));
    let (carried,outputs):(i64,i64)=sqlx::query_as("SELECT COALESCE(sum(i.quantity),0)::bigint,count(*) FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(pool).await?;
    assert_eq!((carried, outputs), (300, 5));
    let events:(i64,i64)=sqlx::query_as("SELECT count(*),min(expires_at-occurred_at) FROM game_character_stash_audit_outbox WHERE event_type_id=9 AND retention_profile_id='ECONOMY_LEDGER_RETENTION_V1'").fetch_one(pool).await?;
    assert_eq!(events, (6, 2_592_000_000));
    let wrong_row = owner
        .stash(
            actor,
            command(20),
            StashIntent {
                page: 0,
                action: StashAction::Withdraw {
                    row: id(99),
                    amount: 1,
                },
            },
            None,
            true,
        )
        .await
        .ok_or("foreign row")?;
    assert_eq!(wrong_row.outcome, StashOutcome::Stale);
    let wrong_source = owner
        .stash(
            actor,
            command(21),
            stow,
            Some(crate::gameplay_transport::item_view::ItemKey::Instance(id(
                99,
            ))),
            true,
        )
        .await
        .ok_or("foreign source")?;
    assert_eq!(wrong_source.outcome, StashOutcome::Stale);
    let mut stale = fence;
    stale.connection_generation = crate::foundation::ConnectionGeneration::new(2).map_err(debug)?;
    let stale_reply = owner
        .stash(
            actor,
            UseCommand {
                item_fence: Some(stale),
                ..command(22)
            },
            stow,
            None,
            false,
        )
        .await
        .ok_or("stale generation")?;
    assert_eq!(stale_reply.outcome, StashOutcome::Rejected);
    let no_receipt: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_stash_operations WHERE command_id=22",
    )
    .fetch_one(pool)
    .await?;
    assert_eq!(no_receipt, 0, "no authority to persist even a refusal");
    // The database rejects raw balance writes independently of the runtime planner.
    let mut tx = pool.begin().await?;
    sqlx::query("UPDATE game_character_stash_balances SET quantity=1")
        .execute(&mut *tx)
        .await
        .expect_err("raw credit cannot bypass ledger");
    tx.rollback().await?;
    // A zero balance row is retained and credits the next stow again. Altered
    // instances cannot lose their extra state through the conversion.
    let item:Vec<u8>=sqlx::query_scalar("SELECT uuid_send(i.item_instance_id) FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid AND i.quantity=37 LIMIT 1").bind(id(41).as_slice()).fetch_one(pool).await?;
    let item: [u8; 16] = item.try_into().map_err(|_| "item identity")?;
    sqlx::query(
        "INSERT INTO game_item_tiers(item_instance_id,tier) VALUES(encode($1,'hex')::uuid,1)",
    )
    .bind(item.as_slice())
    .execute(pool)
    .await?;
    let selected = Some(crate::gameplay_transport::item_view::ItemKey::Instance(
        item,
    ));
    let altered = owner
        .stash(actor, command(30), stow, selected, true)
        .await
        .ok_or("tier refusal")?;
    assert_eq!(altered.outcome, StashOutcome::Unsupported);
    sqlx::query("DELETE FROM game_item_tiers WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(item.as_slice())
        .execute(pool)
        .await?;
    let restowed = owner
        .stash(actor, command(31), stow, selected, true)
        .await
        .ok_or("restow")?;
    assert_eq!(restowed.outcome, StashOutcome::Committed);
    assert_eq!(restowed.rows[0].quantity, 37);
    let take = StashIntent {
        page: 0,
        action: StashAction::Withdraw {
            row: restowed.rows[0].handle,
            amount: 20,
        },
    };
    let mut left = std::pin::pin!(owner.stash(actor, command(32), take, None, true));
    let mut right = std::pin::pin!(owner.stash(actor, command(33), take, None, true));
    let (mut a, mut b) = (None, None);
    let (a, b) = std::future::poll_fn(|cx| {
        use std::future::Future;
        if a.is_none()
            && let std::task::Poll::Ready(result) = left.as_mut().poll(cx)
        {
            a = Some(result);
        }
        if b.is_none()
            && let std::task::Poll::Ready(result) = right.as_mut().poll(cx)
        {
            b = Some(result);
        }
        if a.is_some() && b.is_some() {
            std::task::Poll::Ready((a.take(), b.take()))
        } else {
            std::task::Poll::Pending
        }
    })
    .await;
    let (a, b) = (a.flatten(), b.flatten());
    let successes = [a.as_ref(), b.as_ref()]
        .into_iter()
        .flatten()
        .filter(|r| r.outcome == StashOutcome::Committed)
        .count();
    assert_eq!(
        successes, 1,
        "the Channel lane and root fence admit only one debit"
    );
    for reply in [a.as_ref(), b.as_ref()].into_iter().flatten() {
        assert!(matches!(
            reply.outcome,
            StashOutcome::Committed | StashOutcome::Stale
        ));
        assert_eq!(reply.rows[0].quantity, 17);
    }
    // The single native Channel lane can refuse the concurrent turn before it
    // acquires a permit. Its later retry must see the row's new version.
    if a.is_none() || b.is_none() {
        let retry = owner
            .stash(
                actor,
                command(if a.is_none() { 32 } else { 33 }),
                take,
                None,
                true,
            )
            .await
            .ok_or("concurrent retry")?;
        assert_eq!(retry.outcome, StashOutcome::Stale);
    }
    let committed = a.or(b).ok_or("concurrent receipt")?;
    owner.release_premium(id(40), admitted.game_session_id);
    assert!(
        !owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let free = owner
        .stash(
            actor,
            command(34),
            StashIntent {
                page: 0,
                action: StashAction::Withdraw {
                    row: committed.rows[0].handle,
                    amount: 17,
                },
            },
            None,
            true,
        )
        .await
        .ok_or("free withdrawal")?;
    assert_eq!(free.outcome, StashOutcome::Committed);
    assert!(free.rows.is_empty());
    let conserved:(i64,i64)=sqlx::query_as("SELECT COALESCE(sum(i.quantity),0)::bigint,(SELECT quantity FROM game_character_stash_balances) FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE e.character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(pool).await?;
    assert_eq!(conserved, (300, 0));
    {
        let mut runtime = owner.runtime.lock().await;
        let mut movement = runtime.borrow_movement_position();
        for x in (2..7).rev() {
            let snapshot = movement.read(actor).map_err(debug)?;
            movement
                .commit_cardinal(
                    snapshot,
                    crate::foundation::MovementLocalPosition { x, y: 0, floor: 7 },
                )
                .map_err(debug)?;
        }
    }
    let far = owner
        .stash(actor, command(35), stow, selected, true)
        .await
        .ok_or("locker reach")?;
    assert_eq!(far.outcome, StashOutcome::NoLocker);
    assert_eq!(far.outcome.message(), "You can't use stash right now.");
    assert!(far.rows.is_empty());
    let replay = owner
        .stash_filtered(actor, command(2), stow, Some(fixture_filter()), None, false)
        .await?;
    assert_eq!(
        (replay.transaction, replay.outcome),
        (stowed.transaction, StashOutcome::Committed)
    );
    assert!(
        replay.rows.is_empty(),
        "a historical receipt grants no locker access"
    );
    Ok(())
}

/// Run the root's only connection as `oteryn_game_runtime`, as the node does.
pub(super) async fn runtime_role(root: &crate::durability::DurabilityRoot) -> TestResult {
    let mut connection = crate::gameplay_transport::fixture_checkout(root.checkout_ready())?;
    sqlx::query("SET ROLE oteryn_game_runtime")
        .execute(&mut *connection)
        .await?;
    let role: String = sqlx::query_scalar("SELECT current_user")
        .fetch_one(&mut *connection)
        .await?;
    assert_eq!(role, "oteryn_game_runtime");
    let returned = connection
        .return_to_pool_observed_until(std::time::Instant::now() + std::time::Duration::from_secs(5))
        .await;
    assert!(matches!(
        returned,
        sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
    ));
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActionCase {
    Row,
    MarketReadFailure,
    Quantity,
    Matching,
    Contents,
}

pub(super) async fn nest_contents(pool: &sqlx::PgPool, stacks: &[[u8; 16]]) -> TestResult {
    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    for (item, ordinal) in [(stacks[0], 1_i64), (stacks[2], 2)] {
        let affected = sqlx::query("WITH source AS (
            DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid
            RETURNING item_instance_id,world_id,placed_transaction_id
          ) INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id)
            SELECT item_instance_id,world_id,encode($2,'hex')::uuid,$3,placed_transaction_id FROM source")
            .bind(item.as_slice()).bind(stacks[1].as_slice()).bind(ordinal).execute(&mut *tx).await?;
        assert_eq!(affected.rows_affected(), 1);
    }
    tx.commit().await?;
    Ok(())
}

pub(super) async fn actions(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    handle: ItemHandle,
    stacks: &[[u8; 16]],
    pool: &sqlx::PgPool,
    case: ActionCase,
) -> TestResult {
    runtime_role(owner.root).await?;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 37, 62, 63, 98, CAPABILITY_STASH_ACTIONS_V1],
    )
    .ok_or("stash action selection")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .command_selected(COMMAND_TYPE_STASH_ROW_ACTION)
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let server_run =
        async move { serve_admitted(&mut server, admitted, owner, SCENARIO_LIVENESS).await };
    let client_run = async move {
        let mut deltas = 0;
        let mut command_id = 1;
        if case == ActionCase::Row {
            use oteryn_protocol_oteryn::quick_loot as loot;
            let choose_list = loot::encode_quick_loot_request(&loot::QuickLootRequest {
                action: loot::QuickLootAction::FilterSelect,
                corpse: None,
                category: None,
                recipient: None,
                recipient_id: None,
                fallback_to_main: false,
                filter_mode: Some(loot::QuickLootFilterMode::Accept),
                filter_definition_ref: None,
            })
            .map_err(debug)?;
            send_bytes(
                &mut client,
                command_id,
                loot::COMMAND_TYPE_QUICK_LOOT,
                &choose_list,
            )
            .await?;
            let reply = raw_result(&mut client, command_id, CommandStatus::Accepted).await?;
            assert!(
                loot::decode_quick_loot_result(&reply)
                    .map_err(debug)?
                    .items
                    .is_empty()
            );
            command_id += 1;
        }
        let opened = conversion(&mut client, command_id, StashAction::Browse, &mut deltas).await?;
        assert_eq!(opened.outcome, StashOutcome::Opened);
        assert!(opened.rows.is_empty());
        command_id += 1;
        let action = match case {
            ActionCase::Row | ActionCase::MarketReadFailure => StashAction::Stow(handle),
            ActionCase::Quantity => StashAction::StowQuantity { handle, amount: 37 },
            ActionCase::Matching => StashAction::StowMatching(handle),
            ActionCase::Contents => StashAction::StowContents(handle),
        };
        let stowed = conversion(&mut client, command_id, action, &mut deltas).await?;
        assert_eq!(stowed.outcome, StashOutcome::Committed);
        if case == ActionCase::MarketReadFailure {
            let payload = encode_stash_row_intent(StashRowIntent {
                row: stowed.rows[0].handle,
                action: StashRowAction::Market,
            }).map_err(debug)?;
            sqlx::query("REVOKE SELECT ON game_character_stash_balances FROM oteryn_game_runtime")
                .execute(pool).await?;
            send_bytes(&mut client, command_id + 1, COMMAND_TYPE_STASH_ROW_ACTION, &payload).await?;
            assert!(raw_result(&mut client, command_id + 1, CommandStatus::Rejected).await?.is_empty());
            sqlx::query("GRANT SELECT ON game_character_stash_balances TO oteryn_game_runtime")
                .execute(pool).await?;
            let reopened = conversion(&mut client, command_id + 2, StashAction::Browse, &mut deltas).await?;
            assert_eq!(reopened.outcome, StashOutcome::Opened);
            assert_eq!(reopened.rows, stowed.rows);
            return Ok(());
        }
        let transaction = stowed.transaction.ok_or("conversion receipt")?;
        let expected = match case {
            ActionCase::Row | ActionCase::MarketReadFailure => 100,
            ActionCase::Quantity => 37,
            ActionCase::Matching => 300,
            ActionCase::Contents => 200,
        };
        assert_eq!(stowed.stowed_quantity, expected);
        assert_eq!(
            stowed.rows.iter().map(|row| row.quantity).sum::<u32>(),
            expected
        );
        let replay = conversion_result(
            &mut client,
            command_id,
            action,
            CommandStatus::DuplicateReplay,
        )
        .await?;
        assert_eq!(replay.transaction, Some(transaction));
        assert_eq!(replay.stowed_quantity, expected);
        let quantities = match case {
            ActionCase::Row | ActionCase::MarketReadFailure => vec![0, 100, 100],
            ActionCase::Quantity => vec![63, 100, 100],
            ActionCase::Matching => vec![0, 0, 0],
            ActionCase::Contents => vec![0, 1, 0, 100],
        };
        for (item, quantity) in stacks.iter().zip(quantities) {
            let actual: (i64,i16) = sqlx::query_as("SELECT quantity,lifecycle FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid")
                .bind(item.as_slice()).fetch_one(pool).await?;
            assert_eq!(actual, (quantity, if quantity == 0 { 2 } else { 1 }));
        }
        if case == ActionCase::Quantity {
            command_id += 1;
            let refused = conversion(
                &mut client,
                command_id,
                StashAction::StowQuantity { handle, amount: 64 },
                &mut deltas,
            )
            .await?;
            assert_eq!(refused.outcome, StashOutcome::Insufficient);
            assert_eq!(refused.rows[0].quantity, 37);
        }
        if case == ActionCase::Row {
            let row = &stowed.rows[0];
            let expected_ref = owner
                .active_generation
                .ok_or("generation")?
                .native_gameplay()
                .ok_or("native")?
                .item_index()
                .ok_or("item index")?
                .definition_ref("Item", &row.definition_key, &row.definition_revision)
                .ok_or("item reference")?;
            let mut count = 0;
            for action in [
                StashRowAction::Inspect,
                StashRowAction::Market,
                StashRowAction::LootAdd,
                StashRowAction::LootRemove,
            ] {
                command_id += 1;
                let payload = encode_stash_row_intent(StashRowIntent {
                    row: row.handle,
                    action,
                })
                .map_err(debug)?;
                send_bytes(
                    &mut client,
                    command_id,
                    COMMAND_TYPE_STASH_ROW_ACTION,
                    &payload,
                )
                .await?;
                let reply = raw_result(&mut client, command_id, CommandStatus::Accepted).await?;
                assert_eq!(
                    decode_stash_row_result(&reply).map_err(debug)?,
                    expected_ref
                );
                if action.changes_loot_list() {
                    count = i64::from(action == StashRowAction::LootAdd);
                    let original = admitted.item_fence.ok_or("stash replay fence")?;
                    super::super::set_receipt_replay_generation(
                        pool,
                        original,
                        original.connection_generation.get() + 1,
                    )
                    .await?;
                    let blocker = super::super::lock_character_root(pool).await?;
                    let replay = owner
                        .root
                        .stash_row_action(
                            &owner.optional_spell_lane_permit().await.ok_or("stash replay lane")?,
                            owner.character,
                            owner.holder,
                            admitted.item_fence.ok_or("stash fence")?,
                            crate::durability::character_stash::StashRowRequest {
                                command: crate::foundation::CommandRef::new(
                                    admitted.game_session_id,
                                    crate::foundation::CommandId::new(command_id).map_err(debug)?,
                                ),
                                intent: StashRowIntent {
                                    row: row.handle,
                                    action,
                                },
                                wire: None,
                                row_open: false,
                                locker_reachable: false,
                                steward: None,
                            },
                            owner
                                .active_generation
                                .and_then(|g| g.native_gameplay())
                                .ok_or("native")?,
                        )
                        .await;
                    blocker.rollback().await?;
                    super::super::set_receipt_replay_generation(
                        pool,
                        original,
                        original.connection_generation.get(),
                    )
                    .await?;
                    assert_eq!(replay?, Some(expected_ref));
                }
                let actual: (i64, i64) = sqlx::query_as(
                    "SELECT count(*) FILTER (WHERE accepted),
                    count(*) FILTER (WHERE NOT accepted) FROM game_character_quick_loot_filters
                    WHERE item_production_key=$1",
                )
                .bind(&row.definition_key)
                .fetch_one(pool)
                .await?;
                assert_eq!(actual, (count, 0));
            }
            command_id += 1;
            let payload = encode_stash_row_intent(StashRowIntent {
                row: id(200),
                action: StashRowAction::LootAdd,
            })
            .map_err(debug)?;
            send_bytes(
                &mut client,
                command_id,
                COMMAND_TYPE_STASH_ROW_ACTION,
                &payload,
            )
            .await?;
            assert!(
                raw_result(&mut client, command_id, CommandStatus::Rejected)
                    .await?
                    .is_empty()
            );
        }
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::super::fixture::join_two(server_run, client_run),
    )
    .await?;
    result?;
    assert!(matches!(
        end,
        crate::gameplay_transport::connection::ConnectionEnd::AdmittedThenDisconnected(_)
    ));
    Ok(())
}

async fn conversion(
    client: &mut DuplexStream,
    command_id: u64,
    action: StashAction,
    deltas: &mut usize,
) -> TestResult<StashReply> {
    let payload = encode_stash_intent(StashIntent { page: 0, action }).map_err(debug)?;
    send_bytes(client, command_id, COMMAND_TYPE_STASH_INTENT, &payload).await?;
    result(client, command_id, deltas).await
}

async fn conversion_result(
    client: &mut DuplexStream,
    command_id: u64,
    action: StashAction,
    status: CommandStatus,
) -> TestResult<StashReply> {
    let payload = encode_stash_intent(StashIntent { page: 0, action }).map_err(debug)?;
    send_bytes(client, command_id, COMMAND_TYPE_STASH_INTENT, &payload).await?;
    decode_stash_reply(&raw_result(client, command_id, status).await?).map_err(debug)
}

async fn send_bytes(
    client: &mut DuplexStream,
    command_id: u64,
    command_type: u32,
    payload: &[u8],
) -> TestResult {
    let frame = oteryn_protocol_oteryn::encode_client_command(
        1,
        &oteryn_protocol_oteryn::ClientCommandValue {
            command_id,
            command_type,
            payload,
        },
    )
    .map_err(debug)?;
    crate::gameplay_transport::tcp_tls::write_frame(client, &frame).await?;
    Ok(())
}

async fn raw_result(
    client: &mut DuplexStream,
    command_id: u64,
    status: CommandStatus,
) -> TestResult<Vec<u8>> {
    loop {
        let frame = crate::gameplay_transport::tcp_tls::read_frame(client).await?;
        let envelope = oteryn_protocol_oteryn::decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result =
                oteryn_protocol_oteryn::decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!((result.command_id, result.status), (command_id, status));
            return Ok(result.payload.to_vec());
        }
    }
}
