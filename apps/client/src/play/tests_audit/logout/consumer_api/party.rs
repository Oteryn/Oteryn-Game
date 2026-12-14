use super::*;
use oteryn_client_runtime::party::party;
use oteryn_client_ui::party::Intent;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartyRow {
    A0,
    A1,
    A2,
    F,
    E,
    H1,
    H0,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartyKind {
    Read,
    Mutation,
    Continuation,
}

async fn party_reply(
    session: &mut oteryn_session::Session<tokio::io::DuplexStream>,
    peer: &mut Peer,
    attempt: &WireExchange<ExchangeCommand>,
    kind: u32,
    result: &party::PartyResult,
    written: impl FnOnce(),
) -> Result<ExchangeReply, WireError> {
    let (reply, sent) = tokio::join!(
        crate::play::session_loop::registered_exchange(session, attempt),
        async {
            let (command_id, payload) = peer.request(kind).await?;
            if kind == party::COMMAND_TYPE_PARTY_INTENT {
                assert_eq!(
                    party::decode_party_intent(&payload).map_err(|_| "Party intent")?,
                    party::PartyIntent::Leave
                );
            } else {
                assert!(payload.is_empty());
            }
            written();
            let payload = party::encode_party_result(result).map_err(|_| "Party response")?;
            peer.reply(command_id, CommandStatus::Accepted, &payload)
                .await?;
            Ok::<_, WireError>(command_id)
        },
    );
    assert_eq!(attempt.progress.command_id(), Some(sent?));
    Ok(reply?)
}

fn party_case(row: PartyRow, kind: PartyKind) -> Result<(), WireError> {
    wire_test(async move {
        let (session, stream) = wire_admission(1, &[6, 21, 42], None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, mut commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        outbox.party_initialize(true, false);
        link.party_request(if kind == PartyKind::Read {
            Intent::Refresh
        } else {
            Intent::Leave
        });
        assert!(
            outbox.owns_exchange_slot(ExchangeSlot::Party),
            "Party {row:?}/{kind:?} must reserve the registry at submission"
        );
        let PlayCommand::RegisteredExchange { epoch, serial } = commands.try_recv()? else {
            return Err("Party did not enqueue a FIFO marker".into());
        };
        let mut attempt = outbox
            .take_ordered_exchange(epoch, serial)
            .ok_or("registered Party attempt")?;
        let operation = party::PartyResult::refused(party::PartyDisposition::Ok);
        if kind == PartyKind::Continuation {
            let id = attempt.id;
            let reply = party_reply(
                &mut session,
                &mut peer,
                &attempt,
                party::COMMAND_TYPE_PARTY_INTENT,
                &operation,
                || {},
            )
            .await?;
            outbox.hold_registered_reply(id, Ok(reply))?;
            attempt = outbox
                .publish_exchange_reply_and_next(id)
                .1
                .ok_or("registered Party reconciliation")?;
            assert_ne!(id, attempt.id);
            assert!(link.party_panel().pending.is_some());
        }
        if row == PartyRow::A0 {
            link.request_logout();
            let reply =
                crate::play::session_loop::registered_exchange(&mut session, &attempt).await;
            assert!(matches!(
                reply,
                Err(oteryn_session::SessionError::LogoutInterrupted { sent: false })
            ));
            assert!(attempt.progress.command_id().is_none());
            assert_eq!(
                link.party_panel().pending.is_some(),
                kind != PartyKind::Mutation
            );
            return Ok(());
        }

        let roster = party::PartyResult {
            members: vec![party::PartyEntry {
                channel: None,
                handle: 1,
                name: "Leader".into(),
                leader: true,
                expires_at: 0,
                list: vec![],
                party_spell_remaining_ms: None,
            }],
            ..operation.clone()
        };
        let (command, result) = if kind == PartyKind::Mutation {
            (party::COMMAND_TYPE_PARTY_INTENT, &operation)
        } else {
            (party::COMMAND_TYPE_PARTY_QUERY, &roster)
        };
        let reply = party_reply(&mut session, &mut peer, &attempt, command, result, || {
            if row == PartyRow::A1 {
                link.request_logout();
                assert!(link.party_panel().pending.is_some());
            }
        })
        .await?;
        outbox.hold_registered_reply(attempt.id, Ok(reply))?;
        if matches!(row, PartyRow::A2 | PartyRow::F | PartyRow::E | PartyRow::H1) {
            link.request_logout();
        }
        match row {
            PartyRow::A1 | PartyRow::A2 => {
                assert!(!outbox.publish_exchange_reply(attempt.id));
                assert!(link.party_panel().pending.is_some());
                assert!(link.party_panel().state.is_none());
            }
            PartyRow::F => {
                outbox.logout_refused(None);
                if kind == PartyKind::Mutation {
                    assert!(link.party_panel().pending.is_some());
                    assert!(link.party_panel().state.is_none());
                    assert!(outbox.next_registered_exchange().is_some());
                } else {
                    assert!(link.party_panel().pending.is_none());
                    assert_eq!(link.party_panel().state, Some(roster));
                }
            }
            PartyRow::E | PartyRow::H0 | PartyRow::H1 => {
                if row == PartyRow::E {
                    outbox.accepted_logout_request();
                } else {
                    assert!(lock(&outbox.0).commit_exchange_handoff(Some([7; 16])));
                }
                assert!(link.party_panel().pending.is_none());
                assert!(link.party_panel().state.is_none());
                assert!(outbox.next_registered_exchange().is_none());
                if kind == PartyKind::Mutation {
                    assert_eq!(
                        link.party_panel().feedback,
                        Some("The server confirmed the party request")
                    );
                }
            }
            PartyRow::A0 => return Err("unsent Party row already checked".into()),
        }
        Ok(())
    })
}

macro_rules! party_rows {
    ($($name:ident: $row:ident, $kind:ident);+ $(;)?) => {$(
        #[test]
        fn $name() -> Result<(), WireError> {
            party_case(PartyRow::$row, PartyKind::$kind)
        }
    )+};
}

party_rows! {
    party_a0_read: A0, Read;
    party_a1_read: A1, Read;
    party_a2_read: A2, Read;
    party_f_read: F, Read;
    party_e_read: E, Read;
    party_h1_read: H1, Read;
    party_h0_read: H0, Read;
    party_a0_mutation: A0, Mutation;
    party_a1_mutation: A1, Mutation;
    party_a2_mutation: A2, Mutation;
    party_f_mutation: F, Mutation;
    party_e_mutation: E, Mutation;
    party_h1_mutation: H1, Mutation;
    party_h0_mutation: H0, Mutation;
    party_a0_continuation: A0, Continuation;
    party_a1_continuation: A1, Continuation;
    party_a2_continuation: A2, Continuation;
    party_f_continuation: F, Continuation;
    party_e_continuation: E, Continuation;
    party_h1_continuation: H1, Continuation;
    party_h0_continuation: H0, Continuation;
}

#[test]
fn a2_party_caller_shared_xp_malformed_reply_poisons_and_retires() -> Result<(), WireError> {
    wire_test(async {
        let (session, stream) = wire_admission(1, &[6, 7, 21, 42], None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, mut commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        outbox.party_initialize(true, true);
        lock(&outbox.0).party.state =
            Some(party::PartyResult::refused(party::PartyDisposition::Ok));
        link.party_request(Intent::ToggleSharedExperience);
        assert!(
            outbox.owns_exchange_slot(ExchangeSlot::Party),
            "shared XP must reserve the registry at submission"
        );
        let PlayCommand::RegisteredExchange { epoch, serial } = commands.try_recv()? else {
            return Err("shared XP did not enqueue a FIFO marker".into());
        };
        let attempt = outbox
            .take_ordered_exchange(epoch, serial)
            .ok_or("registered shared XP")?;
        let (reply, command) = tokio::join!(
            crate::play::session_loop::registered_exchange(&mut session, &attempt),
            async {
                let (id, payload) = peer.request(13).await?;
                assert_eq!(
                    payload,
                    wire::chat::encode_chat_intent(&oteryn_client_runtime::party::shared_intent(
                        true
                    ))
                    .map_err(|error| format!("{error:?}"))?
                );
                peer.reply(id, CommandStatus::Accepted, &[0xff]).await?;
                Ok::<_, WireError>(id)
            },
        );
        assert_eq!(attempt.progress.command_id(), Some(command?));
        assert!(outbox.hold_registered_reply(attempt.id, reply).is_err());
        assert!(!session.is_usable());
        assert!(!outbox.owns_exchange_slot(ExchangeSlot::Party));
        assert!(link.party_panel().pending.is_none());
        assert!(outbox.next_registered_exchange().is_none());
        Ok(())
    })
}
