use super::*;

#[test]
fn h1_terminal_house_transfer_keeps_newly_settled_summary() -> Result<(), WireError> {
    wire_test(async {
        let caps = &[6, 21, 147];
        let (session, stream) = wire_admission(1, caps, None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, _commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        assert!(!outbox.scope_publish(&mut session));
        let (mut request, state) = request(ExchangeKind::Terminal, 147, 170);
        request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::HouseTransfer)));
        let id = link.register_exchange(request).ok_or("house transfer")?;
        let attempt = outbox.next_exchange().ok_or("terminal attempt")?;
        let reply = reply_to_attempt(
            &mut session,
            &mut peer,
            &attempt,
            1,
            CommandStatus::Accepted,
            || {},
        )
        .await?;
        outbox.hold_exchange_reply(id, Ok(reply))?;
        let (destination, _peer) = wire_admission(2, caps, None).await?;
        assert!(outbox.scope_publish(&mut destination?));
        assert_eq!(
            lock(&outbox.0).properties.house_transfer.summary,
            "House transfer settled"
        );
        assert_eq!(
            projection_lock(&state).outcomes,
            [ExchangeOutcome::Terminal(TerminalDisposition::Handoff)]
        );
        Ok(())
    })
}

#[test]
fn f_character_achievements_keeps_cyclopedia_reservation() -> Result<(), WireError> {
    let (link, _commands, outbox) = play_channel();
    let (mut request, state) = request(ExchangeKind::Read, 147, 170);
    request.projection = Box::new(consumer(
        &state,
        None,
        Some(ExchangeSlot::CharacterAchievements),
    ));
    link.register_exchange(request)
        .ok_or("register achievement")?;
    lock(&outbox.0).cyclopedia_character.pending = true;
    link.request_logout();
    outbox.logout_refused(None);
    assert!(lock(&outbox.0).cyclopedia_character.pending);
    assert!(matches!(
        projection_lock(&state).outcomes.as_slice(),
        [ExchangeOutcome::Rearmed(_)]
    ));
    Ok(())
}

#[test]
fn h0_proficiency_initialization_preserves_carried_lookup() -> Result<(), WireError> {
    let (link, _commands, outbox) = play_channel();
    let (mut request, state) = request(ExchangeKind::ReceiptLookup, 736, 6476);
    request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::Proficiency)));
    link.register_exchange(request).ok_or("register lookup")?;
    {
        let mut mailbox = lock(&outbox.0);
        mailbox.weapon_proficiency.pending = true;
        assert!(mailbox.commit_exchange_handoff(Some([7; 16])));
        mailbox.reset_scope_state();
        mailbox.weapon_proficiency.revision = 5;
        mailbox.weapon_proficiency.advancements.push(17);
    }
    outbox.weapon_proficiency_initialize(true);
    let mailbox = lock(&outbox.0);
    assert!(mailbox.weapon_proficiency.pending);
    assert!(mailbox.weapon_proficiency.selected);
    assert_eq!(mailbox.weapon_proficiency.revision, 5);
    assert!(mailbox.weapon_proficiency.advancements.is_empty());
    Ok(())
}

#[test]
fn a0_death_cleanup_keeps_registered_move_reservation() -> Result<(), WireError> {
    let (link, _commands, outbox) = play_channel();
    let (mut request, state) = request(ExchangeKind::Mutation, 147, 170);
    request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::ItemMove)));
    link.register_exchange(request).ok_or("register move")?;
    let mut mailbox = lock(&outbox.0);
    mailbox.item_movement.pending = true;
    mailbox.containers.bulk.pending = true;
    mailbox.containers.bulk.completed = 2;
    mailbox.cancel_world_gameplay_requests();
    assert!(mailbox.item_movement.pending);
    assert!(mailbox.containers.bulk.pending);
    assert_eq!(mailbox.containers.bulk.completed, 2);
    Ok(())
}

#[test]
fn e_held_item_move_settles_before_window_teardown() -> Result<(), WireError> {
    wire_test(async {
        let (session, stream) = wire_admission(1, &[6, 21, 147], None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, _commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        let (mut request, state) = request(ExchangeKind::Mutation, 147, 170);
        request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::ItemMove)));
        let id = link.register_exchange(request).ok_or("register move")?;
        lock(&outbox.0).item_movement.pending = true;
        let attempt = outbox.next_exchange().ok_or("move attempt")?;
        let reply = reply_to_attempt(
            &mut session,
            &mut peer,
            &attempt,
            1,
            CommandStatus::Accepted,
            || {},
        )
        .await?;
        outbox.hold_exchange_reply(id, Ok(reply))?;
        outbox.accepted_logout_request();
        assert_eq!(projection_lock(&state).confirmed, 2);
        assert!(!lock(&outbox.0).item_movement.pending);
        Ok(())
    })
}

#[test]
fn f_admission_reads_keep_server_info_and_returner_reservations() -> Result<(), WireError> {
    use oteryn_session::server_info::Query;
    let (link, _commands, outbox) = play_channel();
    for slot in [ExchangeSlot::ServerInfo, ExchangeSlot::Returner] {
        let (mut request, state) = request(ExchangeKind::AdmissionRead, 147, 170);
        request.projection = Box::new(consumer(&state, None, Some(slot)));
        link.register_exchange(request)
            .ok_or("register admission read")?;
    }
    {
        let mut mailbox = lock(&outbox.0);
        mailbox.server_info.pending.push(Query::Quests);
        mailbox.quest_info_revision = Some(5);
        mailbox.daily_reward.returner.pending = true;
        mailbox.daily_reward.returner_pending = Some(1);
    }
    link.request_logout();
    outbox.logout_refused(None);
    let mailbox = lock(&outbox.0);
    assert_eq!(mailbox.server_info.pending, [Query::Quests]);
    assert_eq!(mailbox.quest_info_revision, Some(5));
    assert!(mailbox.daily_reward.returner.pending);
    assert_eq!(mailbox.daily_reward.returner_pending, Some(1));
    Ok(())
}

#[test]
fn h0_party_read_reports_first_write_on_retirement() -> Result<(), WireError> {
    wire_test(async {
        for sent in [false, true] {
            let (session, stream) = wire_admission(1, &[6, 21, 147], None).await?;
            let mut session = session?;
            let mut peer = Peer(stream);
            let (link, _commands, outbox) = play_channel();
            session.set_logout_gate(lock(&outbox.0).logout_gate());
            let (mut request, state) = request(ExchangeKind::Read, 147, 170);
            request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::Party)));
            link.register_exchange(request)
                .ok_or("register Party read")?;
            if sent {
                let attempt = outbox.next_exchange().ok_or("Party attempt")?;
                reply_to_attempt(
                    &mut session,
                    &mut peer,
                    &attempt,
                    1,
                    CommandStatus::Accepted,
                    || {},
                )
                .await?;
            }
            assert!(lock(&outbox.0).commit_exchange_handoff(Some([7; 16])));
            let state = projection_lock(&state);
            assert_eq!(
                state.outcomes,
                [ExchangeOutcome::Released(Release::Retired)]
            );
            assert_eq!(state.sent, [sent]);
            assert!(!state.latch);
        }
        Ok(())
    })
}

#[test]
fn a2_stash_reply_uses_negotiation_and_holds_decode_failure() -> Result<(), WireError> {
    use oteryn_session::stash;
    wire_test(async {
        let body = stash::encode_stash_reply(&stash::StashReply {
            outcome: stash::StashOutcome::Opened,
            stowed_quantity: 0,
            transaction: None,
            page: 0,
            has_more: false,
            rows: vec![stash::StashRow {
                handle: [1; 16],
                definition_key: "test".into(),
                definition_revision: "r1".into(),
                quantity: 150,
                migration_required: false,
                marketable: None,
                stack_maximum: Some(100),
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
        for stack_maximum in [false, true] {
            let features: &[u32] = if stack_maximum { &[62, 735] } else { &[62] };
            let (link, mut peer) = fixture(features).await?;
            for malformed in [true, false] {
                let (mut request, state) = request(ExchangeKind::ReadContinuation, 62, 79);
                request.command.payload = stash::encode_stash_intent(stash::StashIntent {
                    page: 0,
                    action: stash::StashAction::Browse,
                })
                .map_err(|error| format!("{error:?}"))?;
                let mut owner = consumer(&state, None, Some(ExchangeSlot::Stash));
                owner.reverse_probe = true;
                let observation = Arc::clone(&owner.stash_observation);
                request.projection = Box::new(owner);
                link.register_exchange(request)
                    .ok_or("register Stash browse")?;
                let (id, _) = peer.request(79).await?;
                link.request_logout();
                peer.reply(
                    id,
                    CommandStatus::Accepted,
                    if malformed { &[0] } else { &body },
                )
                .await?;
                let (logout_id, _) = peer.request(23).await?;
                assert_eq!(*lock_test(&observation), None);
                let refused = wire::logout::encode_logout_result(LogoutResult::InFight {
                    retry_after_ms: 3000,
                })
                .map_err(|_| "logout refusal")?;
                peer.reply(logout_id, CommandStatus::Rejected, &refused)
                    .await?;
                refusal(&link).await;
                let expected = if malformed {
                    StashObservation::DecodeFailed(id)
                } else {
                    StashObservation::Decoded(id, stack_maximum.then_some(100))
                };
                assert_eq!(*lock_test(&observation), Some(expected));
                assert_eq!(projection_lock(&state).sent, [true]);
            }
        }
        Ok(())
    })
}

#[test]
fn h0_destination_initializers_keep_owned_panel_state() -> Result<(), WireError> {
    use oteryn_session::{
        account_achievements::AchievementCompletion,
        cyclopedia_character::achievements::Completion, server_info::Query,
    };
    wire_test(async {
        let (session, _peer) = wire_admission(1, &[6, 21], None).await?;
        let session = session?;
        let (link, _commands, outbox) = play_channel();
        for slot in [
            ExchangeSlot::AccountAchievements,
            ExchangeSlot::CharacterAchievements,
            ExchangeSlot::Gift,
            ExchangeSlot::House,
            ExchangeSlot::HouseTransfer,
            ExchangeSlot::Highscores,
            ExchangeSlot::Party,
            ExchangeSlot::ServerInfo,
            ExchangeSlot::Spellbook,
        ] {
            let (mut request, state) = request(ExchangeKind::ReceiptLookup, 736, 6476);
            request.projection = Box::new(consumer(&state, None, Some(slot)));
            link.register_exchange(request)
                .ok_or("register destination reservation")?;
        }
        {
            let mut mailbox = lock(&outbox.0);
            mailbox.achievements.completion = Some(AchievementCompletion::Completed);
            mailbox.cyclopedia_character.achievement_completion = Some(Completion::Completed);
            mailbox.store.gift.pending = Some(Default::default());
            mailbox.properties.house.activity_revision = 51;
            mailbox.properties.house_transfer.pending = true;
            mailbox.highscores.catalogue_pending = true;
            mailbox.party.pending = Some(oteryn_client_runtime::party::PartyCommand::query());
            mailbox.server_info.pending.push(Query::Quests);
            mailbox.quest_info_revision = Some(6);
            mailbox.spellbook_details.pending = Some(Default::default());
            assert!(mailbox.commit_exchange_handoff(None));
            mailbox.present_exchange_destination(None);
        }
        crate::play::session_initialize::initialize_scope(&session, &outbox)?;
        let mailbox = lock(&outbox.0);
        assert_eq!(
            mailbox.achievements.completion,
            Some(AchievementCompletion::Completed)
        );
        assert_eq!(
            mailbox.cyclopedia_character.achievement_completion,
            Some(Completion::Completed)
        );
        assert!(mailbox.store.gift.pending.is_some());
        assert_eq!(mailbox.properties.house.activity_revision, 51);
        assert!(mailbox.properties.house_transfer.pending);
        assert!(mailbox.highscores.catalogue_pending);
        assert!(mailbox.party.pending.is_some());
        assert_eq!(mailbox.server_info.pending, [Query::Quests]);
        assert_eq!(mailbox.quest_info_revision, Some(6));
        assert!(mailbox.spellbook_details.pending.is_some());
        Ok(())
    })
}

#[test]
fn h0_proficiency_receipt_capability_is_published_at_admission_and_destination()
-> Result<(), WireError> {
    use oteryn_session::GatedCommandResult;
    const RECEIPTS: u32 = GatedCommandResult::WEAPON_PROFICIENCY_RECEIPT_CAPABILITY;
    wire_test(async {
        let (admitted, _admitted_peer) =
            wire_admission(1, &[4, 6, 21, 195, 448, RECEIPTS], None).await?;
        let (destination, _destination_peer) =
            wire_admission(2, &[4, 6, 21, 195, 448], None).await?;
        let (link, _commands, outbox) = play_channel();
        crate::play::session_initialize::initialize_admission(&admitted?, &outbox)?;
        assert!(lock(&link.mailbox).connection.proficiency_receipts_selected);
        {
            let mut mailbox = lock(&link.mailbox);
            assert!(mailbox.commit_exchange_handoff(None));
            mailbox.present_exchange_destination(None);
        }
        crate::play::session_initialize::initialize_scope(&destination?, &outbox)?;
        assert!(!lock(&link.mailbox).connection.proficiency_receipts_selected);
        Ok(())
    })
}

#[test]
fn a2_malformed_registered_stash_browse_ends_session_and_retires_projection()
-> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[62]).await?;
        let (mut request, state) = request(ExchangeKind::Read, 62, 79);
        request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::Stash)));
        link.register_exchange(request)
            .ok_or("register Stash browse")?;
        let (id, _) = peer.request(79).await?;
        peer.reply(id, CommandStatus::Accepted, &[0]).await?;
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if matches!(link.poll(), Some(crate::play::PlayEvent::Ended(_))) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await?;
        assert_eq!(
            projection_lock(&state).outcomes,
            [ExchangeOutcome::Released(Release::Retired)]
        );
        assert!(!lock(&link.mailbox).owns_exchange_slot(ExchangeSlot::Stash));
        Ok(())
    })
}

#[test]
fn a2_registered_party_shared_xp_malformed_reply_poisons_and_retires() -> Result<(), WireError> {
    wire_test(async {
        let (session, peer) = wire_admission(1, &[6, 7, 21, 42], None).await?;
        let mut session = session?;
        let mut peer = Peer(peer);
        let (link, _commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        let (mut request, state) = request(ExchangeKind::Mutation, 7, 13);
        request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::Party)));
        let intent = oteryn_client_runtime::party::shared_intent(true);
        let id = link
            .register_exchange(request.with_command(ExchangeCommand::Chat(intent.clone())))
            .ok_or("register shared XP")?;
        let attempt = outbox
            .next_registered_exchange()
            .ok_or("shared XP attempt")?;
        let (reply, sent) = tokio::join!(
            crate::play::session_loop::registered_exchange(&mut session, &attempt),
            async {
                let (id, payload) = peer.request(13).await?;
                assert_eq!(
                    payload,
                    wire::chat::encode_chat_intent(&intent)
                        .map_err(|error| format!("{error:?}"))?
                );
                peer.reply(id, CommandStatus::Accepted, &[0xff]).await?;
                Ok::<(), WireError>(())
            }
        );
        sent?;
        let error = outbox
            .hold_registered_reply(id, reply)
            .err()
            .ok_or("registered shared XP accepted a malformed reply")?;
        assert!(!matches!(error, SessionError::LogoutInterrupted { .. }));
        assert!(matches!(
            session.chat(&intent).await,
            Err(SessionError::SessionUnusable)
        ));
        assert!(!lock(&outbox.0).owns_exchange_slot(ExchangeSlot::Party));
        outbox.end(crate::play::public_class(&error));
        assert!(outbox.next_registered_exchange().is_none());
        assert_eq!(
            projection_lock(&state).outcomes,
            [ExchangeOutcome::Released(Release::Uncertain)]
        );
        Ok(())
    })
}
