//! Exercise the real wire and owner receipt after commit transport failures.
use super::{TestResult, fixture::debug, item_mutation_receipt::resume_replay_command};
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, ControlLossResult, serve::stash_recovery},
    stash::commit_fault::CommitFault,
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType, decode_command_result, decode_wire_envelope,
    encode_client_command, stash::*,
};
use tokio::io::DuplexStream;

pub(super) async fn withdraw(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    fault: &CommitFault,
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    withdrawal: (u64, [u8; 16]),
    read_fails: bool,
) -> TestResult<(Vec<u8>, [u8; 16])> {
    let (command_id, row) = withdrawal;
    let wire = encode_stash_intent(StashIntent { page: 0, action: StashAction::Withdraw { row, amount: 37 } })
        .map_err(debug)?;
    let command = encode_client_command(admitted.continuity.connection_generation, &ClientCommandValue {
        command_id, command_type: COMMAND_TYPE_STASH_INTENT, payload: &wire,
    }).map_err(debug)?;
    fault.arm(command_id);
    write_frame(client, &command).await?;
    fault.reached().await?;
    let outcome = async {
        let transaction: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(transaction_id) FROM game_character_stash_operations
             WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric",
        )
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .bind(command_id.to_string()).fetch_one(pool).await?;
        if read_fails {
            sqlx::query("ALTER TABLE game_character_stash_operations RENAME TO fixture_stash_receipts_unavailable")
                .execute(pool).await?;
        }
        super::maintain_ready(owner.root).await?;
        Ok::<_, Box<dyn std::error::Error>>(transaction.try_into().map_err(|_| "stash transaction width")?)
    }.await;
    fault.release();
    let transaction = outcome?;
    if read_fails {
        loop {
            match read_frame(client).await {
                Ok(frame) => {
                    assert_ne!(decode_wire_envelope(&frame).map_err(debug)?.message_type(),
                        MessageType::CommandResult, "receipt read failure must not terminalize the original");
                }
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
        }
    } else {
        let reply = read_result(client, command_id, CommandStatus::Accepted).await?;
        assert_committed(&reply, transaction);
        write_frame(client, &command).await?;
        assert_eq!(read_result(client, command_id, CommandStatus::DuplicateReplay).await?, reply);
    }
    Ok((wire, transaction))
}

pub(super) async fn roll_back_withdrawal(
    fault: &CommitFault,
    client: &mut DuplexStream,
    admitted: AdmittedSession,
    command_id: u64,
    row: [u8; 16],
) -> TestResult<Vec<u8>> {
    let wire = encode_stash_intent(StashIntent {
        page: 0, action: StashAction::Withdraw { row, amount: 37 },
    }).map_err(debug)?;
    let command = encode_client_command(
        admitted.continuity.connection_generation,
        &ClientCommandValue { command_id, command_type: COMMAND_TYPE_STASH_INTENT, payload: &wire },
    ).map_err(debug)?;
    fault.arm_rollback(command_id);
    write_frame(client, &command).await?;
    fault.reached().await?;
    loop {
        match read_frame(client).await {
            Ok(frame) => assert_ne!(
                decode_wire_envelope(&frame).map_err(debug)?.message_type(),
                MessageType::CommandResult,
            ),
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(wire),
            Err(error) => return Err(error.into()),
        }
    }
}

pub(super) async fn verify_rollback(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    lost: AdmittedSession,
    command_id: u64,
    wire: &[u8],
) -> TestResult {
    let original = CommandRef::new(lost.game_session_id, CommandId::new(command_id)?);
    assert!(owner.states.command_ingress.pending_reconciliation(original));
    super::maintain_ready(owner.root).await?;
    assert_eq!(
        owner.lose_control_for_cause(lost, std::time::Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    let (mut successor, payload) = resume_replay_command(
        owner, lost, original, COMMAND_TYPE_STASH_INTENT, wire, lost.continuity.server_sequence,
    ).await?;
    assert_eq!(decode_stash_reply(&payload).map_err(debug)?.outcome, StashOutcome::Rejected);
    assert!(owner.states.command_ingress.original_terminalized(original));
    let quantities: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_stash_entries),
                (SELECT quantity FROM game_character_stash_balances
                 WHERE definition_key='oteryn:item.tibia.i3028')",
    ).fetch_one(pool).await?;
    assert_eq!(quantities, (1, 100));
    let browse = encode_stash_intent(StashIntent { page: 0, action: StashAction::Browse })
        .map_err(debug)?;
    let (status, payload) = super::cyclopedia_fixtures::support::exchange(
        owner, &mut successor, command_id + 1, COMMAND_TYPE_STASH_INTENT, &browse,
    ).await?;
    assert_eq!(status, CommandStatus::Accepted);
    let page = decode_stash_reply(&payload).map_err(debug)?;
    assert_eq!(page.outcome, StashOutcome::Opened);
    assert_eq!(page.rows[0].quantity, 100);
    Ok(())
}

async fn read_result(client: &mut DuplexStream, id: u64, expected: CommandStatus) -> TestResult<StashReply> {
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload()).map_err(debug)?;
            assert_eq!((result.command_id, result.status), (id, expected));
            return decode_stash_reply(result.payload).map_err(debug);
        }
    }
}

fn assert_committed(reply: &StashReply, transaction: [u8; 16]) {
    assert_eq!(reply.outcome, StashOutcome::Committed);
    assert_eq!(reply.transaction, Some(transaction));
    assert!(reply.rows.is_empty(), "a recovered receipt confers no live page");
}

pub(super) async fn verify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    pool: &sqlx::PgPool,
    lost: AdmittedSession,
    command_id: u64,
    wire: &[u8],
    transaction: [u8; 16],
    read_fails: bool,
) -> TestResult {
    let original = CommandRef::new(lost.game_session_id, CommandId::new(command_id).map_err(debug)?);
    let commands = &owner.states.command_ingress;
    if read_fails {
        assert!(commands.pending_reconciliation(original));
        let read = stash_recovery::reconcile(owner, lost, commands).await;
        sqlx::query("ALTER TABLE fixture_stash_receipts_unavailable RENAME TO game_character_stash_operations")
            .execute(pool).await?;
        assert!(read.is_err());
        assert!(commands.pending_reconciliation(original));
        super::maintain_ready(owner.root).await?;
        assert_eq!(owner.lose_control_for_cause(lost, std::time::Duration::ZERO, None).await,
            ControlLossResult::Recorded);
        let (_, payload) = resume_replay_command(
            owner, lost, original, COMMAND_TYPE_STASH_INTENT, wire, lost.continuity.server_sequence,
        ).await?;
        assert_committed(&decode_stash_reply(&payload).map_err(debug)?, transaction);
    }
    assert!(commands.original_terminalized(original));
    let effects: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_stash_entries),
                (SELECT quantity FROM game_character_stash_balances
                 WHERE definition_key='oteryn:item.tibia.i3028')",
    ).fetch_one(pool).await?;
    assert_eq!(effects, (2, 63), "one stow and one withdrawal survive receipt loss and replay");
    Ok(())
}
