use super::*;
use crate::play::mailbox::logout::{
    ExchangeCommand, ExchangeReduction, ExchangeReply, ExchangeSlot,
};

fn lock_test<T>(state: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug)]
struct Consumer {
    owner: Owner,
    child: Option<ExchangeRequest>,
    reads: Vec<ExchangeRequest<ExchangeCommand>>,
    slot: Option<ExchangeSlot>,
    expected_carried: Option<oteryn_session::ItemEntry>,
    refusal: Arc<Mutex<Option<u32>>>,
}

impl ExchangeProjection for Consumer {
    fn slot(&self) -> Option<ExchangeSlot> {
        self.slot
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, id: ExchangeId) -> bool {
        self.owner.reserve(mailbox, id)
    }

    fn current(&self, mailbox: &Mailbox, id: ExchangeId) -> bool {
        self.owner.current(mailbox, id)
    }

    fn revoke_action(&mut self, mailbox: &mut Mailbox, id: ExchangeId) {
        self.owner.revoke_action(mailbox, id);
    }

    fn reduce(
        &mut self,
        mailbox: &mut Mailbox,
        reply: ExchangeReply,
        current: bool,
    ) -> ExchangeReduction {
        match reply {
            ExchangeReply::Feature(reply) => {
                self.owner.apply(mailbox, reply, current);
                if self.slot == Some(ExchangeSlot::Gift) {
                    mailbox.store.gift.receipt = "Gift settled".into();
                }
                if self.slot == Some(ExchangeSlot::HouseTransfer) {
                    mailbox.properties.house_transfer.summary = "House transfer settled".into();
                    return ExchangeReduction::Terminal(TerminalDisposition::Handoff);
                }
            }
            ExchangeReply::CommandRefused { code, .. } => {
                *lock_test(&self.refusal) = Some(code);
            }
            _ => {}
        }
        if let Some(item) = self.expected_carried {
            assert!(mailbox.stash.carried.contains(&item));
        }
        if !self.reads.is_empty() {
            return ExchangeReduction::ReadContinuations(std::mem::take(&mut self.reads));
        }
        self.child
            .take()
            .map_or(ExchangeReduction::Applied, |request| {
                ExchangeReduction::Continue(request.into())
            })
    }

    fn carry_reservation(
        &mut self,
        source: &mut Mailbox,
        destination: &mut Mailbox,
        _id: ExchangeId,
    ) {
        if self.slot == Some(ExchangeSlot::Proficiency) {
            destination.weapon_proficiency.pending =
                std::mem::take(&mut source.weapon_proficiency.pending);
        }
    }

    fn resolved(&mut self, mailbox: &mut Mailbox, id: ExchangeId, outcome: ExchangeOutcome) {
        self.owner.resolved(mailbox, id, outcome);
    }
}

fn request(
    kind: ExchangeKind,
    capability: u32,
    command: u32,
) -> (ExchangeRequest, Arc<Mutex<Projection>>) {
    let state = Arc::new(Mutex::new(Projection::default()));
    let request = ExchangeRequest {
        kind,
        command: FeatureCommand {
            capability,
            kind: command,
            payload: vec![0, 1],
        },
        stamp: None,
        recovery: None,
        projection: Box::new(Owner {
            projection: Arc::clone(&state),
            terminal: None,
        }),
    };
    (request, state)
}

fn consumer(
    state: &Arc<Mutex<Projection>>,
    child: Option<ExchangeRequest>,
    slot: Option<ExchangeSlot>,
) -> Consumer {
    Consumer {
        owner: Owner {
            projection: Arc::clone(state),
            terminal: None,
        },
        child,
        reads: Vec::new(),
        slot,
        expected_carried: None,
        refusal: Arc::default(),
    }
}

#[test]
fn a0_read_locked_registration_rolls_back_closed_queue() {
    let (link, commands, outbox) = play_channel();
    let (request, state) = request(ExchangeKind::Read, 147, 170);
    drop(commands);
    let mut mailbox = lock(&outbox.0);
    assert!(mailbox.register_exchange(&link.commands, request).is_none());
    assert_eq!(
        projection_lock(&state).outcomes,
        [ExchangeOutcome::Released(Release::QueueClosed)]
    );
}

#[test]
fn h0_receipt_lookup_worker_registration_waits_for_destination() -> Result<(), WireError> {
    let (_link, _commands, outbox) = play_channel();
    let (mut request, state) = request(ExchangeKind::ReceiptLookup, 736, 6476);
    request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::Proficiency)));
    let id = outbox
        .register_worker_exchange(request)
        .ok_or("admission receipt")?;
    let destination = Some([7; 16]);
    {
        let mut mailbox = lock(&outbox.0);
        mailbox.weapon_proficiency.pending = true;
        assert!(mailbox.commit_exchange_handoff(destination));
        mailbox.reset_scope_state();
        assert!(mailbox.weapon_proficiency.pending);
    }
    assert!(outbox.next_exchange().is_none());
    let new_id = match projection_lock(&state).outcomes.as_slice() {
        [ExchangeOutcome::Transferred(id)] => *id,
        _ => return Err("receipt transfer".into()),
    };
    assert_ne!(new_id, id);
    lock(&outbox.0).present_exchange_destination(destination);
    lock(&outbox.0).scope_initialize = false;
    assert_eq!(
        outbox.next_exchange().ok_or("destination wire attempt")?.id,
        new_id
    );
    Ok(())
}

#[test]
fn f_read_preserves_registry_owned_cleanup_slots() -> Result<(), WireError> {
    for slot in [
        ExchangeSlot::AccountAchievements,
        ExchangeSlot::CharacterAchievements,
        ExchangeSlot::Highscores,
        ExchangeSlot::Party,
        ExchangeSlot::Proficiency,
        ExchangeSlot::Stash,
    ] {
        let (link, _commands, outbox) = play_channel();
        let (mut request, state) = request(ExchangeKind::Read, 147, 170);
        request.projection = Box::new(consumer(&state, None, Some(slot)));
        link.register_exchange(request).ok_or("read")?;
        {
            let mut mailbox = lock(&outbox.0);
            mailbox.achievements.pending = Some(3);
            mailbox.highscores.pending = true;
            mailbox.cyclopedia_character.achievement_pending = true;
            mailbox.weapon_proficiency.pending = true;
            mailbox.stash.pending = true;
            let mailbox = &mut *mailbox;
            mailbox.party.selected = true;
            oteryn_client_ui::party_membership_notices::observed(
                &mailbox.party,
                &mut mailbox.party_notice_refresh,
                1,
            );
            assert!(oteryn_client_ui::party_membership_notices::take_refresh(
                &mailbox.party,
                &mut mailbox.party_notice_refresh,
                std::time::Instant::now()
            ));
        }
        link.request_logout();
        outbox.logout_refused(None);
        let mailbox = lock(&outbox.0);
        assert_eq!(
            mailbox.achievements.pending,
            (slot == ExchangeSlot::AccountAchievements).then_some(3)
        );
        assert_eq!(mailbox.highscores.pending, slot == ExchangeSlot::Highscores);
        assert_eq!(
            mailbox.cyclopedia_character.achievement_pending,
            slot == ExchangeSlot::CharacterAchievements
        );
        assert_eq!(
            mailbox.weapon_proficiency.pending,
            slot == ExchangeSlot::Proficiency
        );
        assert_eq!(mailbox.stash.pending, slot == ExchangeSlot::Stash);
        assert_eq!(
            mailbox.party_notice_refresh.automatic_pending(),
            slot == ExchangeSlot::Party
        );
        assert!(matches!(
            projection_lock(&state).outcomes.as_slice(),
            [ExchangeOutcome::Rearmed(_)]
        ));
    }
    Ok(())
}

#[test]
fn a2_action_continuation_takes_the_next_command_id() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[147]).await?;
        let (mut probe, probe_state) = request(ExchangeKind::Read, 147, 170);
        let (mut child, child_state) = request(ExchangeKind::ActionContinuation, 147, 170);
        child.command.payload = vec![0, 2];
        child.recovery = Some(FeatureCommand {
            capability: 736,
            kind: 6476,
            payload: vec![7; 41],
        });
        probe.projection = Box::new(consumer(&probe_state, Some(child), None));
        link.register_exchange(probe).ok_or("probe")?;
        let (probe_id, _) = peer.request(170).await?;
        let (unrelated, _) = request(ExchangeKind::Read, 147, 170);
        link.register_exchange(unrelated).ok_or("queued read")?;
        peer.reply(probe_id, CommandStatus::Accepted, &[2]).await?;
        let (child_id, payload) = peer.request(170).await?;
        assert_eq!(payload, [0, 2]);
        assert_eq!(child_id, probe_id + 1);
        assert!(projection_lock(&child_state).pending.is_some());
        Ok(())
    })
}

#[test]
fn f_read_continuation_rearms_but_action_does_not() -> Result<(), WireError> {
    wire_test(async {
        for kind in [
            ExchangeKind::ReadContinuation,
            ExchangeKind::ActionContinuation,
        ] {
            let (link, mut peer) = fixture(&[147]).await?;
            let (mut source, source_state) = request(ExchangeKind::Read, 147, 170);
            let (child, child_state) = request(kind, 147, 170);
            source.projection = Box::new(consumer(&source_state, Some(child), None));
            link.register_exchange(source).ok_or("source")?;
            let (id, _) = peer.request(170).await?;
            link.request_logout();
            peer.reply(id, CommandStatus::Accepted, &[2]).await?;
            peer.refuse_logout().await?;
            refusal(&link).await;
            assert_eq!(projection_lock(&source_state).confirmed, 2);
            assert_eq!(
                projection_lock(&child_state).pending.is_some(),
                kind == ExchangeKind::ReadContinuation
            );
            if kind == ExchangeKind::ReadContinuation {
                peer.request(170).await?;
            }
        }
        Ok(())
    })
}

#[test]
fn f_read_holds_typed_refusal_until_registry_retirement() -> Result<(), WireError> {
    wire_test(async {
        let (session, stream) = wire_admission(1, &[6, 21, 147], None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, _commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        let (mut request, state) = request(ExchangeKind::Read, 147, 170);
        let owner = consumer(&state, None, None);
        let code = Arc::clone(&owner.refusal);
        request.projection = Box::new(owner);
        let id = link.register_exchange(request).ok_or("read")?;
        // No sent attempt yet. Even a typed refusal must have a first-write ID.
        outbox.hold_exchange_reply(id, Err(SessionError::CommandRefused { code: 8 }))?;
        assert!(!outbox.publish_exchange_reply(id));
        assert_eq!(*lock_test(&code), None);
        let attempt = outbox.next_exchange().ok_or("attempt")?;
        reply_to_attempt(
            &mut session,
            &mut peer,
            &attempt,
            1,
            CommandStatus::Rejected,
            || {
                link.request_logout();
            },
        )
        .await?;
        outbox.hold_exchange_reply(id, Err(SessionError::CommandRefused { code: 42 }))?;
        assert!(!outbox.publish_exchange_reply(id));
        assert_eq!(*lock_test(&code), None);
        outbox.logout_refused(None);
        assert_eq!(*lock_test(&code), Some(42));
        Ok(())
    })
}

#[test]
fn a0_terminal_locked_registration_releases_unsent_latch() -> Result<(), WireError> {
    let (link, _commands, outbox) = play_channel();
    let (request, state) = request(ExchangeKind::Terminal, 450, 737);
    let id = lock(&outbox.0)
        .register_exchange_locked(true, request)
        .ok_or("modal answer")?;
    assert_eq!(projection_lock(&state).pending, Some(id));
    link.request_logout();
    assert!(outbox.next_exchange().is_none());
    assert_eq!(
        projection_lock(&state).outcomes,
        [ExchangeOutcome::Released(Release::Revoked)]
    );
    assert!(!projection_lock(&state).latch);
    Ok(())
}

#[test]
fn a1_read_account_achievements_preserves_typed_refusals() -> Result<(), WireError> {
    use oteryn_session::{
        FoundationProtocolError,
        account_achievements::{AchievementCompletion, Response},
    };
    wire_test(async {
        for (completion, kind, code, expected) in [
            (
                None,
                10,
                FoundationProtocolError::PayloadLimitExceeded,
                Response::PayloadLimitExceeded,
            ),
            (
                Some(AchievementCompletion::Completed),
                6387,
                FoundationProtocolError::AccountDataIntegrity,
                Response::AccountDataIntegrity,
            ),
        ] {
            let caps = if completion.is_some() {
                vec![6, 21, 612]
            } else {
                vec![6, 21]
            };
            let (session, stream) = wire_admission(1, &caps, None).await?;
            let mut session = session?;
            let mut peer = Peer(stream);
            let (link, _commands, outbox) = play_channel();
            session.set_logout_gate(lock(&outbox.0).logout_gate());
            let (request, _) = request(ExchangeKind::Read, 0, 10);
            let id = link
                .register_exchange(request.with_command(ExchangeCommand::AccountAchievements {
                    page: 1,
                    completion,
                }))
                .ok_or("account query")?;
            let attempt = outbox.next_registered_exchange().ok_or("wire query")?;
            let (result, sent) = tokio::join!(
                session.account_achievements_exchange(1, completion, &attempt.progress),
                async {
                    let (id, _) = peer.request(kind).await?;
                    link.request_logout();
                    let frame = wire::encode_command_error_result(1, id + 34, id, code)?;
                    oteryn_session::write_frame(&mut peer.0, &frame).await?;
                    Ok::<_, WireError>(id)
                }
            );
            let (command_id, response) = result?;
            assert_eq!(command_id, sent?);
            assert_eq!(response, expected);
            outbox.hold_registered_reply(
                id,
                Ok(ExchangeReply::AccountAchievements {
                    command_id,
                    response,
                }),
            )?;
            assert!(!outbox.publish_exchange_reply(id));
            outbox.logout_refused(None);
        }
        Ok(())
    })
}

#[test]
fn a1_action_continuation_item_move_returns_typed_result_while_closed() -> Result<(), WireError> {
    use oteryn_session::{ItemMoveDestination, ItemMoveOutcome, item_movement::MoveRequest};
    wire_test(async {
        let (session, stream) = wire_admission(1, &[4, 6, 12, 14, 21, 61], None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, _commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        let movement = MoveRequest {
            source: std::num::NonZeroU64::MIN,
            destination: ItemMoveDestination::MainBackpack,
            count: Some(7),
        };
        let (request, _) = request(ExchangeKind::ActionContinuation, 4, 9);
        link.register_exchange(request.with_command(ExchangeCommand::ItemMove(movement)))
            .ok_or("item move")?;
        let attempt = outbox.next_registered_exchange().ok_or("wire move")?;
        let (reply, sent) = tokio::join!(
            session.move_item_exchange(movement, &attempt.progress),
            async {
                let (id, payload) = peer.request(9).await?;
                assert!(payload.ends_with(&[0x30, 7]));
                link.request_logout();
                peer.reply(
                    id,
                    CommandStatus::Accepted,
                    &wire::item_view::encode_item_move_result(ItemMoveOutcome::Moved)
                        .map_err(SessionError::ItemView)?,
                )
                .await?;
                Ok::<_, WireError>(id)
            },
        );
        let (id, reply) = reply?;
        assert_eq!(id, sent?);
        assert_eq!(reply.outcome, ItemMoveOutcome::Moved);
        Ok(())
    })
}

#[test]
fn a0_action_continuation_paced_step_is_revocable_while_delayed() -> Result<(), WireError> {
    let (link, _commands, outbox) = play_channel();
    let (request, state) = request(ExchangeKind::ActionContinuation, 0, 1);
    link.register_exchange(request.with_command(ExchangeCommand::Step {
        direction: oteryn_session::StepDirection::North,
        not_before: Some(tokio::time::Instant::now() + Duration::from_secs(1)),
    }))
    .ok_or("paced retry")?;
    assert!(outbox.next_registered_exchange().is_none());
    assert!(projection_lock(&state).pending.is_some());
    link.request_logout();
    outbox.logout_refused(None);
    assert!(outbox.next_registered_exchange().is_none());
    assert_eq!(
        projection_lock(&state).outcomes,
        [ExchangeOutcome::Released(Release::Revoked)]
    );
    Ok(())
}

#[test]
fn f_read_continuation_queues_independent_enrichment() -> Result<(), WireError> {
    wire_test(async {
        let (link, mut peer) = fixture(&[147]).await?;
        let (mut primary, state) = request(ExchangeKind::Read, 147, 170);
        let mut owner = consumer(&state, None, Some(ExchangeSlot::Spellbook));
        for tag in [3, 4] {
            let (mut read, _) = request(ExchangeKind::ReadContinuation, 147, 170);
            read.command.payload = vec![tag];
            owner.reads.push(read.into());
        }
        primary.projection = Box::new(owner);
        link.register_exchange(primary).ok_or("spellbook read")?;
        let (id, _) = peer.request(170).await?;
        link.request_logout();
        peer.reply(id, CommandStatus::Accepted, &[2]).await?;
        peer.refuse_logout().await?;
        for tag in [3, 4] {
            let (id, payload) = peer.request(170).await?;
            assert_eq!(payload, [tag]);
            peer.reply(id, CommandStatus::Accepted, &[2]).await?;
        }
        Ok(())
    })
}

#[test]
fn h0_receipt_lookup_gift_preserves_pending_and_confirmation() -> Result<(), WireError> {
    let (link, _commands, outbox) = play_channel();
    let (mut request, state) = request(ExchangeKind::ReceiptLookup, 736, 6476);
    request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::Gift)));
    link.register_exchange(request).ok_or("gift lookup")?;
    let mut mailbox = lock(&outbox.0);
    let confirmation = oteryn_client_runtime::coin_transfer::Request {
        recipient: "Test Recipient".into(),
        amount: 25,
        ..Default::default()
    };
    mailbox.store.gift.pending = Some(confirmation.clone());
    mailbox.store.gift.confirmed = Some(confirmation.clone());
    assert!(mailbox.commit_exchange_handoff(Some([7; 16])));
    mailbox.reset_scope_state();
    mailbox.initialize_store_gift();
    assert_eq!(mailbox.store.gift.pending, Some(confirmation.clone()));
    assert_eq!(mailbox.store.gift.confirmed, Some(confirmation));
    assert!(matches!(
        projection_lock(&state).outcomes.as_slice(),
        [ExchangeOutcome::Transferred(_)]
    ));
    Ok(())
}

#[test]
fn h1_mutation_gift_preserves_settled_receipt() -> Result<(), WireError> {
    wire_test(async {
        let (session, stream) = wire_admission(1, &[6, 21, 147], None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, _commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        let (mut request, state) = request(ExchangeKind::Mutation, 147, 170);
        request.projection = Box::new(consumer(&state, None, Some(ExchangeSlot::Gift)));
        let id = link.register_exchange(request).ok_or("gift confirmation")?;
        let attempt = outbox.next_exchange().ok_or("wire gift")?;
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
        let mut mailbox = lock(&outbox.0);
        assert!(mailbox.commit_exchange_handoff(Some([7; 16])));
        mailbox.reset_scope_state();
        mailbox.initialize_store_gift();
        assert_eq!(mailbox.store.gift.receipt, "Gift settled");
        assert_eq!(projection_lock(&state).outcomes, [ExchangeOutcome::Applied]);
        drop(mailbox);
        outbox.begin_exchange_admission();
        let mut mailbox = lock(&outbox.0);
        mailbox.initialize_store_gift();
        assert!(mailbox.store.gift.receipt.is_empty());
        Ok(())
    })
}

#[test]
fn a1_action_continuation_step_preserves_claimed_delta() -> Result<(), WireError> {
    wire_test(async {
        let (session, stream) = wire_admission(1, &[6, 21], None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, _commands, outbox) = play_channel();
        session.set_legacy_logout_gate(lock(&outbox.0).logout_gate());
        let (mut request, state) = request(ExchangeKind::ActionContinuation, 0, 1);
        request.projection = Box::new(consumer(&state, None, None));
        let exchange_id = link
            .register_exchange(request.with_command(ExchangeCommand::Step {
                direction: StepDirection::East,
                not_before: None,
            }))
            .ok_or("step")?;
        let attempt = outbox.next_registered_exchange().ok_or("wire step")?;
        let position = ActorPosition {
            x: 101,
            y: 200,
            floor: 7,
        };
        let (reply, sent) = tokio::join!(
            session.step_exchange(StepDirection::East, &attempt.progress),
            async {
                let (id, _) = peer.request(1).await?;
                link.request_logout();
                let payload = wire::world_spatial::encode_step_result(
                    wire::world_spatial::StepDisposition::Moved,
                );
                peer.reply(id, CommandStatus::Accepted, &payload).await?;
                let spatial = wire::world_spatial_entities::encode_world_spatial_entities_delta(
                    &wire::world_spatial_entities::WorldSpatialEntitiesDelta {
                        content_generation: [1; 32],
                        actor_position: position,
                        enter: Vec::new(),
                        update: Vec::new(),
                        leave: Vec::new(),
                    },
                )
                .map_err(SessionError::WorldSpatial)?;
                let delta = wire::encode_state_delta(1, id + 35, 1, 1, 2, 2, &spatial)?;
                oteryn_session::write_frame(&mut peer.0, &delta).await?;
                Ok::<_, WireError>(id)
            }
        );
        let reply = reply?;
        assert_eq!(reply.command_id, sent?);
        assert_eq!(
            reply
                .world_spatial_delta
                .as_ref()
                .map(|delta| delta.value.actor_position),
            Some(position)
        );
        outbox.hold_registered_reply(
            exchange_id,
            Ok(ExchangeReply::Step {
                outcome: reply,
                detail: None,
            }),
        )?;
        outbox.logout_refused(None);
        assert_eq!(projection_lock(&state).outcomes, [ExchangeOutcome::Applied]);
        Ok(())
    })
}

#[test]
fn a2_action_continuation_reads_post_reply_carried_items() -> Result<(), WireError> {
    use std::num::{NonZeroU32, NonZeroU64};
    wire_test(async {
        let (link, mut peer) = fixture(&[4, 147]).await?;
        let (mut source, state) = request(ExchangeKind::Read, 147, 170);
        let (child, _) = request(ExchangeKind::ActionContinuation, 147, 170);
        let mut owner = consumer(&state, Some(child), Some(ExchangeSlot::Stash));
        let item = oteryn_session::ItemEntry {
            appearance_id: 0,
            handle: NonZeroU64::MIN,
            item_definition_ref: NonZeroU32::MIN,
            count: NonZeroU32::MIN,
            sub_type: 0,
        };
        owner.expected_carried = Some(item);
        source.projection = Box::new(owner);
        link.register_exchange(source).ok_or("stash preflight")?;
        let (id, _) = peer.request(170).await?;
        let inventory =
            wire::item_view::encode_character_inventory(&wire::item_view::CharacterInventory {
                main_backpack: Some(item),
                ..Default::default()
            })
            .map_err(SessionError::ItemView)?;
        let delta = wire::encode_state_delta(1, id + 34, 9, 1, 2, 1, &inventory)?;
        oteryn_session::write_frame(&mut peer.0, &delta).await?;
        let reply = wire::encode_command_result(1, id + 35, id, CommandStatus::Accepted, &[2])?;
        oteryn_session::write_frame(&mut peer.0, &reply).await?;
        assert_eq!(peer.request(170).await?.0, id + 1);
        Ok(())
    })
}

#[test]
fn h1_mutation_settles_without_its_source_read_continuation() -> Result<(), WireError> {
    wire_test(async {
        let (session, stream) = wire_admission(1, &[6, 21, 147], None).await?;
        let mut session = session?;
        let mut peer = Peer(stream);
        let (link, _commands, outbox) = play_channel();
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        let (mut mutation, state) = request(ExchangeKind::Mutation, 147, 170);
        let (child, child_state) = request(ExchangeKind::ReadContinuation, 147, 170);
        mutation.projection = Box::new(consumer(&state, Some(child), Some(ExchangeSlot::Stash)));
        let id = link.register_exchange(mutation).ok_or("mutation")?;
        let attempt = outbox.next_exchange().ok_or("attempt")?;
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
        assert!(lock(&outbox.0).commit_exchange_handoff(Some([7; 16])));
        assert_eq!(projection_lock(&state).confirmed, 2);
        assert!(projection_lock(&child_state).pending.is_none());
        assert!(outbox.next_exchange().is_none());
        Ok(())
    })
}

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
