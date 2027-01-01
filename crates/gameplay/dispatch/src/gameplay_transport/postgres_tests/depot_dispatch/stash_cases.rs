use super::super::TestResult;
use super::super::fixture::{debug, id, join_two};
use super::SCENARIO_LIVENESS;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::ExactActorRef;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, FreshAdmissionAuthority, UseCommand, serve_admitted,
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
        let handle: [u8; 16] = sqlx::query_scalar::<_, Vec<u8>>("SELECT uuid_send(uuidv7())")
            .fetch_one(&mut *tx)
            .await?
            .try_into()
            .map_err(|_| "invalid stash fixture handle")?;
        sqlx::query("INSERT INTO game_character_stash_balances(character_id,world_id,definition_key,definition_revision,quantity,last_entry_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,$5,encode($6,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(42).as_slice())
            .bind(&item.definition.production_key).bind(&item.definition.revision_ref)
            .bind(i64::from(excessive)).bind(handle.as_slice()).execute(&mut *tx).await?;
        // Seed the historical head as well, so the first real withdrawal can
        // advance its FK-backed balance chain under the normal runtime role.
        sqlx::query("INSERT INTO game_character_stash_entries(entry_id,transaction_id,character_id,world_id,definition_key,definition_revision,amount,quantity_before,quantity_after)
            SELECT last_entry_id,uuidv7(),character_id,world_id,definition_key,definition_revision,quantity,0,quantity
            FROM game_character_stash_balances WHERE last_entry_id=encode($1,'hex')::uuid")
            .bind(handle.as_slice()).execute(&mut *tx).await?;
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
            // Five hundred output slots are needed and the fixture already carries items.
            assert_eq!(at_limit.outcome, StashOutcome::NoRoom);
            assert_eq!(at_limit.rows, opened.rows);
        }
        // Cross the twenty-line audit boundary and verify both placement
        // tables, the exact balance delta and the chained receipts.
        let (handle,maximum,before)=cases[0];
        let amount=20*maximum+1;
        let reply=conversion_result(client,8,StashAction::Withdraw{row:handle,amount},CommandStatus::Accepted).await?;
        assert_eq!(reply.outcome,StashOutcome::Committed);
        assert!(reply.rows.iter().any(|row|row.handle!=handle && row.quantity==before-amount));
        let (chunks,lines,nested,total):(i64,i64,i64,i64)=sqlx::query_as(
            "SELECT count(DISTINCT r.transaction_id),count(*),count(n.item_instance_id),sum(l.quantity)::bigint
             FROM game_character_stash_operations r JOIN game_character_stash_item_lines l USING(transaction_id)
             LEFT JOIN game_item_nested_entries n ON n.item_instance_id=l.item_instance_id
             WHERE r.command_id=8 AND r.action=3 AND r.outcome=2")
             .fetch_one(pool).await?;
        assert_eq!((chunks,lines,total),(2,21,i64::from(amount)));
        assert!(nested>0);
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
        SelectedCapabilities::select(owner.offered_capabilities(), selected)
            .ok_or("stash capability")?;
    let initial = admitted;
    let fault = std::sync::Arc::new(CommitFault::default());
    let mut observed = None;
    let exchange = fault.scope(exchange(owner, &mut admitted, async |client| {
        let _ = conversion_result(client, 1, StashAction::Browse, CommandStatus::Accepted).await?;
        stash_delta(client).await?;
        let stowed = conversion_result(
            client,
            2,
            StashAction::Stow(source),
            CommandStatus::Accepted,
        )
        .await?;
        assert_eq!(stowed.outcome, StashOutcome::Committed);
        stash_delta(client).await?;
        observed = Some(
            stash_commit_loss::withdraw(
                owner,
                pool,
                &fault,
                client,
                initial,
                (3, stowed.rows[0].handle),
                read_fails,
            )
            .await?,
        );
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
    )
    .execute(&harness.pool)
    .await?;
    let mut barrier = harness.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(3807)")
        .execute(&mut *barrier)
        .await?;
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
                )
                .fetch_optional(&harness.pool)
                .await?;
                if let Some(writer) = writer {
                    return Ok::<_, sqlx::Error>(writer);
                }
                tokio::task::yield_now().await;
            }
        })
        .await??;
        let row: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(last_entry_id) FROM game_character_stash_balances
              WHERE definition_key='oteryn:item.tibia.i3028'",
        )
        .fetch_one(&harness.pool)
        .await?;
        let wire = encode_stash_intent(StashIntent {
            page: 0,
            action: StashAction::Withdraw {
                row: row.try_into().map_err(|_| "stash row width")?,
                amount: 37,
            },
        })
        .map_err(debug)?;
        let release = async {
            let blocked = tokio::time::timeout(Duration::from_secs(1), async {
                loop {
                    let blocked: bool = sqlx::query_scalar(
                        "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                          WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
                    )
                    .bind(writer)
                    .fetch_one(&harness.pool)
                    .await?;
                    if blocked {
                        return Ok::<_, sqlx::Error>(());
                    }
                    tokio::task::yield_now().await;
                }
            })
            .await;
            barrier.commit().await?;
            blocked??;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (receipt, released) = tokio::join!(
            reader.probe_stash_receipt(
                ReceiptKey {
                    command,
                    command_type: COMMAND_TYPE_STASH_INTENT,
                    payload: &wire
                },
                admitted.item_fence.ok_or("item fence")?,
            ),
            release,
        );
        released?;
        assert!(
            matches!(receipt?, Some(CommandReceipt::Stash(receipt)) if receipt.outcome == StashOutcome::Committed)
        );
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
    use crate::gameplay_transport::connection::ControlLossResult;
    use crate::gameplay_transport::{stash::commit_fault::CommitFault, tcp_tls::read_frame};
    use oteryn_protocol_oteryn::depot_search as depot;

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[4, 6, 18, 37, 62, 63, 98, 153, CAPABILITY_STASH_ACTIONS_V1],
    )
    .ok_or("stash capability")?;
    let fault = std::sync::Arc::new(CommitFault::default());
    let mut wire = Vec::new();
    let kind = match rollback {
        Rollback::Withdraw => COMMAND_TYPE_STASH_INTENT,
        Rollback::LootAdd => COMMAND_TYPE_STASH_ROW_ACTION,
        Rollback::Retrieve => depot::COMMAND_TYPE_DEPOT_SEARCH,
    };
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .command_selected(kind)
    );
    let exchange = fault.scope(exchange(owner, &mut admitted, async |client| {
        let _ = conversion_result(client, 1, StashAction::Browse, CommandStatus::Accepted).await?;
        stash_delta(client).await?;
        let stowed = conversion_result(
            client,
            2,
            StashAction::Stow(source),
            CommandStatus::Accepted,
        )
        .await?;
        assert_eq!(stowed.outcome, StashOutcome::Committed);
        stash_delta(client).await?;
        let row = stowed.rows[0].handle;
        wire = match rollback {
            Rollback::Withdraw => encode_stash_intent(StashIntent {
                page: 0,
                action: StashAction::Withdraw { row, amount: 37 },
            })
            .map_err(debug)?,
            Rollback::LootAdd => encode_stash_row_intent(StashRowIntent {
                action: StashRowAction::LootAdd,
                row,
            })
            .map_err(debug)?,
            Rollback::Retrieve => depot::encode_request(depot::Request::Retrieve {
                client_id: 3028,
                all: true,
            })
            .map_err(debug)?,
        };
        fault.arm_rollback(3);
        send_bytes(client, 3, kind, &wire).await?;
        fault.reached().await?;
        loop {
            match read_frame(client).await {
                Ok(frame) => assert_ne!(
                    oteryn_protocol_oteryn::decode_wire_envelope(&frame)
                        .map_err(debug)?
                        .message_type(),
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
    assert!(
        owner
            .states
            .command_ingress
            .pending_reconciliation(original)
    );
    maintain_ready(owner.root).await?;
    assert_eq!(
        owner
            .lose_control_for_cause(admitted, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded,
    );
    let (mut successor, reply) = resume_replay_command(
        owner,
        admitted,
        original,
        kind,
        &wire,
        admitted.continuity.server_sequence,
    )
    .await?;
    match rollback {
        Rollback::Withdraw => assert_eq!(
            decode_stash_reply(&reply).map_err(debug)?.outcome,
            StashOutcome::Rejected
        ),
        Rollback::LootAdd => {
            assert!(reply.is_empty());
            assert_eq!(
                sqlx::query_scalar::<_, i64>(
                    "SELECT count(*) FROM game_character_quick_loot_filters"
                )
                .fetch_one(pool)
                .await?,
                0
            );
        }
        Rollback::Retrieve => assert_eq!(
            depot::decode_reply(&reply).map_err(debug)?.outcome,
            depot::Outcome::Rejected
        ),
    }
    assert!(owner.states.command_ingress.original_terminalized(original));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_stash_entries")
            .fetch_one(pool)
            .await?,
        1
    );
    let generation = successor.continuity.connection_generation;
    super::write_text_depot_session::exchange(owner, &mut successor, async |client| {
        let browse = encode_stash_intent(StashIntent {
            page: 0,
            action: StashAction::Browse,
        })
        .map_err(debug)?;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: 4,
                command_type: COMMAND_TYPE_STASH_INTENT,
                payload: &browse,
            },
        )
        .map_err(debug)?;
        crate::gameplay_transport::tcp_tls::write_frame(client, &frame).await?;
        let opened = decode_stash_reply(&raw_result(client, 4, CommandStatus::Accepted).await?)
            .map_err(debug)?;
        assert_eq!(opened.rows[0].quantity, 100);
        stash_delta(client).await?;
        Ok(())
    })
    .await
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
    let seeded = owner
        .stash_filtered(
            actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 1,
                item_fence: admitted.item_fence,
            },
            stow,
            None,
            Some(crate::gameplay_transport::item_view::ItemKey::Instance(
                instance,
            )),
            true,
        )
        .await?;
    assert_eq!(seeded.outcome, StashOutcome::Committed);
    let committed = seeded.transaction.ok_or("original stash receipt")?;
    let command_streams = owner
        .session_commands()
        .ok_or("stash command stream owner")?;
    let original = encode_stash_intent(stow).map_err(debug)?;
    let changed = encode_stash_query(stow, Some(&StashFilter::default())).map_err(debug)?;
    command_streams.forget(admitted.game_session_id);
    let mut retry = admitted;
    exchange(owner, &mut retry, async |client| {
        send_bytes(client, 1, COMMAND_TYPE_STASH_INTENT, &changed).await?;
        let reply = decode_stash_reply(&raw_result(client, 1, CommandStatus::Rejected).await?)
            .map_err(debug)?;
        assert_eq!(
            (reply.outcome, reply.transaction),
            (StashOutcome::Rejected, None)
        );
        assert!(reply.rows.is_empty());
        assert_eq!(stash_delta(client).await?, reply);
        Ok(())
    })
    .await?;

    command_streams.forget(admitted.game_session_id);
    let mut retry = admitted;
    exchange(owner, &mut retry, async |client| {
        send_bytes(client, 1, COMMAND_TYPE_STASH_INTENT, &original).await?;
        let reply = decode_stash_reply(&raw_result(client, 1, CommandStatus::Accepted).await?)
            .map_err(debug)?;
        assert_eq!(reply.transaction, Some(committed));
        assert_eq!(reply.stowed_quantity, 100);
        assert!(
            reply.rows.is_empty(),
            "the early receipt cannot grant page access"
        );
        Ok(())
    })
    .await?;

    let fence = admitted.item_fence.ok_or("stash item fence")?;
    command_streams.forget(admitted.game_session_id);
    let mut wrong_fence = admitted;
    wrong_fence.item_fence = Some(CurrentCharacterItemFence {
        character_lease_generation: fence.character_lease_generation + 1,
        ..fence
    });
    // A stale lease generation cannot join, so no command reaches the wire under it: the join
    // ends at its item observation with one join refusal, and the receipt probe the command
    // routes use is asked directly.
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        let end = serve_admitted(&mut server, wrong_fence, owner, SCENARIO_LIVENESS).await;
        drop(server);
        end
    };
    let reading = async move {
        let mut sent = Vec::new();
        client.read_to_end(&mut sent).await?;
        Ok::<_, std::io::Error>(sent)
    };
    let (end, sent) = join_two(Box::pin(serving), Box::pin(reading)).await;
    let refusal = oteryn_protocol_oteryn::encode_protocol_error(
        oteryn_protocol_oteryn::FoundationProtocolError::SessionJoinUnavailable,
        wrong_fence.continuity.connection_generation,
    )
    .map_err(debug)?;
    let sent = sent?;
    let mut reader = sent.as_slice();
    let frame = crate::gameplay_transport::tcp_tls::read_frame(&mut reader).await?;
    assert_eq!(frame, refusal, "a stale item fence is refused at the join");
    assert!(reader.is_empty(), "nothing follows the join refusal");
    assert!(
        matches!(
            &end,
            ConnectionEnd::AdmittedThenDisconnected(ended)
                if ended.game_session_id == admitted.game_session_id
                    && ended.item_fence == wrong_fence.item_fence
        ),
        "a stale item fence cannot join: {end:?}"
    );
    let probe = owner
        .root
        .probe_stash_receipt(
            crate::durability::command_replay::ReceiptKey {
                command: crate::foundation::CommandRef::new(
                    admitted.game_session_id,
                    crate::foundation::CommandId::new(1).map_err(debug)?,
                ),
                command_type: COMMAND_TYPE_STASH_INTENT,
                payload: &original,
            },
            wrong_fence.item_fence.ok_or("wrong item fence")?,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(
        probe,
        Some(crate::durability::command_replay::CommandReceipt::Stale)
    ));

    let mut tx = pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let update = sqlx::query("UPDATE game_character_stash_operations SET original_fence=NULL, wire_intent=NULL, command_type=NULL WHERE transaction_id=encode($1,'hex')::uuid")
        .bind(committed.as_slice()).execute(&mut *tx).await?;
    assert_eq!(update.rows_affected(), 1);
    tx.commit().await?;
    command_streams.forget(admitted.game_session_id);
    let mut retry = admitted;
    exchange(owner, &mut retry, async |client| {
        send_bytes(client, 1, COMMAND_TYPE_STASH_INTENT, &original).await?;
        let reply = decode_stash_reply(&raw_result(client, 1, CommandStatus::Rejected).await?)
            .map_err(debug)?;
        assert_eq!(
            (reply.outcome, reply.transaction),
            (StashOutcome::Rejected, None)
        );
        assert!(reply.rows.is_empty());
        Ok(())
    })
    .await?;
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

include!("stash_exercise.rs");
include!("stash_actions.rs");
