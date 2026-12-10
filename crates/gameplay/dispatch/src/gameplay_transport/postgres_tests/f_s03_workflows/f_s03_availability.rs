use super::super::fixture::{Harness, debug, run};
use super::super::guild_bank_fixtures::bank_seed;
use super::super::{Dependencies, TestResult, maintain_ready, prepare_current_session, reset};
use crate::durability::{fresh_admission::FreshAdmissionStore, guild_chat_fixture::sid};
use crate::foundation::{CommandId, CommandRef, MessageType, decode_wire_envelope};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{
        ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
    },
    item_fence_of,
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, encode_client_command,
    guild_bank as bank,
};

#[test]
fn unavailable_guild_bank_read_is_rejected_and_write_stays_unresolved() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "guild bank availability scenario panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED unavailable_guild_bank_read_is_rejected_and_write_stays_unresolved"
    );
    Ok(())
}

fn scenario() -> TestResult {
    run(async move |admin| {
        reset();
        let h =
            Harness::create_with_admission_seed(admin, "s03_bank_unavailable", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(deps.admitted.game_session_id)
            .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(current);
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[bank::CAPABILITY_GUILD_BANK_V1],
        )
        .ok_or("bank capability")?;
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(bank::CAPABILITY_GUILD_BANK_V1)
        );

        let guild = sid(80, 3);
        let query = bank::encode_guild_bank_query(&bank::GuildBankQuery {
            guild: Some(guild),
            before: None,
            after_claim: None,
        })
        .map_err(debug)?;
        let deposit = bank::encode_guild_bank_intent(&bank::GuildBankIntent {
            guild,
            action: bank::GuildBankAction::Deposit(5),
        })
        .map_err(debug)?;
        let finance = bank_seed::financial_snapshot(&h).await?;
        let generation = admitted.continuity.connection_generation;
        let first = admitted.continuity.next_command_id;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            drop(server);
            end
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
            // Both native owners resolve the guild in this relation after taking the actor fence.
            sqlx::query("ALTER TABLE game_guilds RENAME TO unavailable_game_guilds")
                .execute(&h.pool)
                .await?;
            let frame = encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id: first,
                    command_type: bank::COMMAND_TYPE_GUILD_BANK_QUERY,
                    payload: &query,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &frame).await?;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() == MessageType::CommandResult {
                    let reply = decode_command_result(envelope.payload()).map_err(debug)?;
                    assert_eq!(
                        (reply.command_id, reply.status, reply.payload),
                        (first, CommandStatus::Rejected, &[][..])
                    );
                    break;
                }
            }
            maintain_ready(&h.root).await?;
            let frame = encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id: first + 1,
                    command_type: bank::COMMAND_TYPE_GUILD_BANK_INTENT,
                    payload: &deposit,
                },
            )
            .map_err(debug)?;
            write_frame(&mut client, &frame).await?;
            loop {
                match read_frame(&mut client).await {
                    Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                    Err(error) => return Err(error.into()),
                    Ok(frame) => {
                        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                        assert_ne!(
                            envelope.message_type(),
                            MessageType::CommandResult,
                            "an unknown write has no result"
                        );
                    }
                }
            }
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (end, outcome) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
            tokio::join!(Box::pin(serving), driving)
        })
        .await?;
        outcome?;
        let ConnectionEnd::AdmittedThenDisconnected(current) = end else {
            return Err(format!("unresolved write ended as {end:?}").into());
        };
        let reference = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(first + 1).map_err(debug)?,
        );
        assert_eq!(current.continuity.next_command_id, first + 2);
        assert!(
            owner
                .states
                .command_ingress
                .pending_reconciliation(reference)
        );
        assert!(!owner.states.command_ingress.resumable(&current));
        sqlx::query("ALTER TABLE unavailable_game_guilds RENAME TO game_guilds")
            .execute(&h.pool)
            .await?;
        let (_, reply) =
            super::super::item_mutation_receipt::recover(&owner, current, reference).await?;
        assert!(
            reply.is_empty(),
            "the reconciled write has no committed bank result"
        );
        assert_eq!(bank_seed::financial_snapshot(&h).await?, finance);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
