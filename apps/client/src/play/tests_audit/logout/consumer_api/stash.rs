use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StashAttemptKind {
    Browse,
    Mutation,
    Probe,
}

async fn stash_deliver(
    session: &mut oteryn_session::Session<tokio::io::DuplexStream>,
    peer: &mut Peer,
    attempt: &WireExchange<ExchangeCommand>,
    response: oteryn_session::stash::StashReply,
    after_write: impl FnOnce(),
) -> Result<ExchangeReply, WireError> {
    use oteryn_session::stash;
    let (reply, write_id) = tokio::join!(
        crate::play::session_loop::registered_exchange(session, attempt),
        async {
            let (id, _) = peer.request(stash::COMMAND_TYPE_STASH_INTENT).await?;
            after_write();
            let payload =
                stash::encode_stash_reply(&response).map_err(|error| format!("{error:?}"))?;
            peer.reply(id, CommandStatus::Accepted, &payload).await?;
            Ok::<_, WireError>(id)
        },
    );
    assert_eq!(attempt.progress.command_id(), Some(write_id?));
    Ok(reply?)
}

fn stash_case(row: StashRowCase, kind: StashAttemptKind) -> Result<(), WireError> {
    use oteryn_client_ui::stash::Intent;
    use oteryn_session::stash;
    wire_test(async move {
        let (session, stream) =
            wire_admission(1, &[6, 21, stash::CAPABILITY_STASH_V1], None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, mut commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        let item = stash::StashRow {
            handle: [2; 16],
            definition_key: "stash-matrix".into(),
            definition_revision: "r1".into(),
            quantity: 5,
            migration_required: false,
            marketable: None,
            stack_maximum: None,
        };
        {
            let mut mailbox = lock(&outbox.0);
            mailbox.stash.selected = true;
            mailbox.stash.open = true;
            mailbox.stash.reverse = kind == StashAttemptKind::Probe;
            if kind == StashAttemptKind::Mutation {
                mailbox.stash.rows.push(item.clone());
            }
        }
        link.stash_request(if kind == StashAttemptKind::Mutation {
            Intent::Withdraw { row: 0, amount: 1 }
        } else {
            Intent::Refresh
        });
        assert!(
            lock(&outbox.0).owns_exchange_slot(ExchangeSlot::Stash),
            "stash {row:?}/{kind:?} must reserve the registry before wire dispatch"
        );
        let PlayCommand::RegisteredExchange { epoch, serial } = commands.try_recv()? else {
            return Err("missing FIFO marker".into());
        };
        let mut attempt = outbox
            .take_ordered_exchange(epoch, serial)
            .ok_or("initial attempt")?;
        if kind != StashAttemptKind::Browse {
            let id = attempt.id;
            let opened = stash::StashReply {
                outcome: stash::StashOutcome::Opened,
                stowed_quantity: 0,
                transaction: None,
                page: 0,
                has_more: kind == StashAttemptKind::Probe,
                rows: vec![item.clone()],
            };
            let response = stash_deliver(&mut session, &mut peer, &attempt, opened, || {}).await?;
            outbox.hold_registered_reply(id, Ok(response))?;
            let (_, child) = outbox.publish_exchange_reply_and_next(id);
            attempt = child.ok_or("registered stash continuation")?;
            assert_ne!(attempt.id, id);
        }
        assert!(attempt.progress.command_id().is_none());
        if row == StashRowCase::A0 {
            link.request_logout();
            let response =
                crate::play::session_loop::registered_exchange(&mut session, &attempt).await;
            assert!(matches!(
                response,
                Err(oteryn_session::SessionError::LogoutInterrupted { sent: false })
            ));
            assert!(attempt.progress.command_id().is_none());
            assert_eq!(
                lock(&outbox.0).stash.pending,
                kind != StashAttemptKind::Mutation
            );
            return Ok(());
        }
        let expected_page = u32::from(kind == StashAttemptKind::Probe);
        let response = stash::StashReply {
            outcome: if kind == StashAttemptKind::Mutation {
                stash::StashOutcome::Committed
            } else {
                stash::StashOutcome::Opened
            },
            stowed_quantity: 0,
            transaction: None,
            page: expected_page,
            has_more: false,
            rows: vec![item],
        };
        let reply = stash_deliver(&mut session, &mut peer, &attempt, response, || {
            if row == StashRowCase::A1 {
                link.request_logout();
            }
        })
        .await?;
        outbox.hold_registered_reply(attempt.id, Ok(reply))?;
        if matches!(
            row,
            StashRowCase::A2 | StashRowCase::F | StashRowCase::E | StashRowCase::H1
        ) {
            link.request_logout();
        }
        match row {
            StashRowCase::A1 | StashRowCase::A2 => {
                assert!(!outbox.publish_exchange_reply(attempt.id));
                assert!(lock(&outbox.0).stash.pending);
                assert!(!lock(&outbox.0).stash.server_filtered);
            }
            StashRowCase::F => {
                outbox.logout_refused(None);
                assert!(!outbox.logout_pending());
                assert!(lock(&outbox.0).stash.server_filtered);
                assert!(!lock(&outbox.0).stash.pending);
            }
            StashRowCase::E => {
                outbox.accepted_logout_request();
                assert!(outbox.logout_pending());
                assert!(!lock(&outbox.0).owns_exchange_slot(ExchangeSlot::Stash));
                assert!(outbox.next_registered_exchange().is_none());
            }
            StashRowCase::H0 | StashRowCase::H1 => {
                let mut mailbox = lock(&outbox.0);
                assert!(mailbox.commit_exchange_handoff(Some([7; 16])));
                assert_eq!(
                    mailbox.stash.server_filtered,
                    kind == StashAttemptKind::Mutation
                );
                assert!(!mailbox.owns_exchange_slot(ExchangeSlot::Stash));
                assert!(!mailbox.stash.pending);
            }
            StashRowCase::A0 => return Err("unsent case already resolved".into()),
        }
        Ok(())
    })
}

macro_rules! stash_rows {
    ($($test:ident: $row:ident, $kind:ident;)*) => {$(
        #[test]
        fn $test() -> Result<(), WireError> {
            stash_case(StashRowCase::$row, StashAttemptKind::$kind)
        }
    )*};
}

stash_rows! {
    stash_a0_browse: A0, Browse;
    stash_a0_mutation: A0, Mutation;
    stash_a0_probe: A0, Probe;
    stash_a1_browse: A1, Browse;
    stash_a1_mutation: A1, Mutation;
    stash_a1_probe: A1, Probe;
    stash_a2_browse: A2, Browse;
    stash_a2_mutation: A2, Mutation;
    stash_a2_probe: A2, Probe;
    stash_f_browse: F, Browse;
    stash_f_mutation: F, Mutation;
    stash_f_probe: F, Probe;
    stash_e_browse: E, Browse;
    stash_e_mutation: E, Mutation;
    stash_e_probe: E, Probe;
    stash_h0_browse: H0, Browse;
    stash_h0_mutation: H0, Mutation;
    stash_h0_probe: H0, Probe;
    stash_h1_browse: H1, Browse;
    stash_h1_mutation: H1, Mutation;
    stash_h1_probe: H1, Probe;
}
