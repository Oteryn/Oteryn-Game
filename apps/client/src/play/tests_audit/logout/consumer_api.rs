use super::*;
use crate::play::mailbox::logout::{
    ExchangeCommand, ExchangeReduction, ExchangeReply, ExchangeSlot,
};

fn lock_test<T>(state: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, PartialEq, Eq)]
enum StashObservation {
    Decoded(u64, Option<u32>),
    DecodeFailed(u64),
}

#[derive(Debug)]
struct Consumer {
    owner: Owner,
    child: Option<ExchangeRequest>,
    reads: Vec<ExchangeRequest<ExchangeCommand>>,
    slot: Option<ExchangeSlot>,
    expected_carried: Option<oteryn_session::ItemEntry>,
    reverse_probe: bool,
    refusal: Arc<Mutex<Option<u32>>>,
    stash_observation: Arc<Mutex<Option<StashObservation>>>,
}

impl ExchangeProjection for Consumer {
    fn slot(&self) -> Option<ExchangeSlot> {
        self.slot
    }

    fn recover_stash_reverse_probe_decode(&self) -> bool {
        self.reverse_probe
    }

    fn reserve(&mut self, mailbox: &mut Mailbox, id: ExchangeId) -> bool {
        self.owner.reserve(mailbox, id)
    }

    fn current(&self, mailbox: &Mailbox, id: ExchangeId) -> bool {
        self.owner.current(mailbox, id)
            && (self.slot != Some(ExchangeSlot::ItemMove) || mailbox.item_movement.pending)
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
                if self.slot != Some(ExchangeSlot::ItemMove) || current {
                    self.owner.apply(mailbox, reply, current);
                }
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
            ExchangeReply::Stash {
                command_id,
                response,
            } => {
                let maximum = response
                    .reply
                    .rows
                    .first()
                    .and_then(|row| row.stack_maximum);
                *lock_test(&self.stash_observation) =
                    Some(StashObservation::Decoded(command_id, maximum));
            }
            ExchangeReply::DecodeFailed { command_id, .. } => {
                *lock_test(&self.stash_observation) =
                    Some(StashObservation::DecodeFailed(command_id));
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

    fn resolved(
        &mut self,
        mailbox: &mut Mailbox,
        id: ExchangeId,
        outcome: ExchangeOutcome,
        sent: bool,
    ) {
        self.owner.resolved(mailbox, id, outcome, sent);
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
        reverse_probe: false,
        refusal: Arc::default(),
        stash_observation: Arc::default(),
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StashRowCase {
    A0,
    A1,
    A2,
    F,
    E,
    H0,
    H1,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdmissionConsumer {
    Returner,
    ServerInfo,
    Highscores,
    Support,
}

fn adm_case(row: StashRowCase, consumer: AdmissionConsumer) -> Result<(), WireError> {
    wire_test(async move {
        use crate::play::feature_0011_world_interaction::protocol::use_receipts::identity;
        use oteryn_client_runtime::support_intake;
        use oteryn_session::{daily_reward::returner, server_info};
        let (link, mut commands, outbox) = play_channel();
        let approval = tempfile::tempdir()?;
        let file = approval.path().join("approved-crash.txt");
        let (capability, kind, payload) = match consumer {
            AdmissionConsumer::Returner => {
                outbox.daily_reward_initialize(true, false);
                link.returner_reward_request(false);
                (
                    182,
                    returner::QUERY,
                    returner::Reply {
                        state: 1,
                        id: Some(identity(9)),
                    }
                    .encode()?,
                )
            }
            AdmissionConsumer::ServerInfo => {
                outbox.server_info_initialize(true);
                link.server_info_request(server_info::Query::Quests);
                (
                    500,
                    server_info::COMMAND_TYPE_SERVER_INFO_QUERY,
                    server_info::Reply::Quests(Vec::new())
                        .encode()
                        .ok_or("quest titles")?,
                )
            }
            AdmissionConsumer::Highscores => {
                outbox.highscores_initialize(true, false, false);
                link.highscores_request(oteryn_client_ui::highscores::Action::Refresh);
                (9, 14, Vec::new())
            }
            AdmissionConsumer::Support => {
                std::fs::write(&file, "Reference: approved report")?;
                link.queue_support_at(approval.path());
                (
                    support_intake::CAPABILITY_SUPPORT_INTAKE_V1,
                    support_intake::CRASH,
                    vec![1],
                )
            }
        };
        let marker = commands.try_recv()?;
        assert!(
            matches!(marker, PlayCommand::RegisteredExchange { .. }),
            "adm {row:?}/{consumer:?} must enter the registered FIFO"
        );
        let PlayCommand::RegisteredExchange { epoch, serial } = marker else {
            return Err("missing registered marker".into());
        };
        let attempt = outbox
            .take_ordered_exchange(epoch, serial)
            .ok_or("registered admission attempt")?;
        let mut caps = [6, 21, capability];
        caps.sort_unstable();
        let (session, stream) = wire_admission(1, &caps, None).await?;
        let mut session = session?;
        session.set_logout_gate(lock(&outbox.0).logout_gate());
        let mut peer = Peer(stream);
        if row == StashRowCase::A0 {
            link.request_logout();
            let reply =
                crate::play::session_loop::registered_exchange(&mut session, &attempt).await;
            assert!(matches!(
                reply,
                Err(SessionError::LogoutInterrupted { sent: false })
            ));
            assert!(attempt.progress.command_id().is_none());
            assert!(outbox.logout_pending());
            return Ok(());
        }
        let (result, id) = tokio::join!(
            crate::play::session_loop::registered_exchange(&mut session, &attempt),
            async {
                let (id, _) = peer.request(kind).await?;
                if row == StashRowCase::A1 {
                    link.request_logout();
                }
                let status = if consumer == AdmissionConsumer::Highscores {
                    CommandStatus::Rejected
                } else {
                    CommandStatus::Accepted
                };
                peer.reply(id, status, &payload).await?;
                Ok::<_, WireError>(id)
            },
        );
        assert_eq!(attempt.progress.command_id(), Some(id?));
        outbox.hold_registered_reply(attempt.id, result)?;
        if matches!(
            row,
            StashRowCase::A2 | StashRowCase::F | StashRowCase::E | StashRowCase::H1
        ) {
            link.request_logout();
        }
        match row {
            StashRowCase::A1 | StashRowCase::A2 => {
                assert!(!outbox.publish_exchange_reply(attempt.id));
                let mailbox = lock(&outbox.0);
                match consumer {
                    AdmissionConsumer::Returner => assert!(mailbox.daily_reward.returner.pending),
                    AdmissionConsumer::ServerInfo => {
                        assert!(!mailbox.server_info.pending.is_empty())
                    }
                    AdmissionConsumer::Highscores => assert!(mailbox.highscores.pending),
                    AdmissionConsumer::Support => assert!(file.exists()),
                }
            }
            StashRowCase::F => {
                outbox.logout_refused(None);
                assert!(!outbox.logout_pending());
                let mailbox = lock(&outbox.0);
                match consumer {
                    AdmissionConsumer::Returner => {
                        assert_eq!(mailbox.daily_reward.returner_notified, Some(identity(9)))
                    }
                    AdmissionConsumer::ServerInfo => {
                        assert!(mailbox.server_info.pending.is_empty())
                    }
                    AdmissionConsumer::Highscores => assert!(!mailbox.highscores.pending),
                    AdmissionConsumer::Support => assert!(!file.exists()),
                }
            }
            StashRowCase::E => {
                outbox.accepted_logout_request();
                assert!(outbox.logout_pending());
                assert!(outbox.next_registered_exchange().is_none());
                if consumer == AdmissionConsumer::Support {
                    assert!(!file.exists());
                }
            }
            StashRowCase::H0 | StashRowCase::H1 => {
                {
                    let mut mailbox = lock(&outbox.0);
                    assert!(mailbox.commit_exchange_handoff(Some([7; 16])));
                    match consumer {
                        AdmissionConsumer::Returner => {
                            assert!(!mailbox.daily_reward.returner.pending);
                            assert_eq!(mailbox.daily_reward.returner_notified, None);
                        }
                        AdmissionConsumer::ServerInfo => {
                            assert!(mailbox.server_info.pending.is_empty())
                        }
                        AdmissionConsumer::Highscores => assert!(!mailbox.highscores.pending),
                        AdmissionConsumer::Support => assert!(file.exists()),
                    }
                }
                outbox.flush_support_settlements();
                if consumer == AdmissionConsumer::Support {
                    assert!(!file.exists());
                }
            }
            StashRowCase::A0 => return Err("unsent row already resolved".into()),
        }
        Ok(())
    })
}

macro_rules! adm_rows {
    ($($test:ident: $row:ident, $kind:ident;)*) => {$(
        #[test]
        fn $test() -> Result<(), WireError> {
            adm_case(StashRowCase::$row, AdmissionConsumer::$kind)
        }
    )*};
}

adm_rows! {
    adm_a0_returner: A0, Returner;
    adm_a0_server_info: A0, ServerInfo;
    adm_a0_highscores: A0, Highscores;
    adm_a0_support: A0, Support;
    adm_a1_returner: A1, Returner;
    adm_a1_server_info: A1, ServerInfo;
    adm_a1_highscores: A1, Highscores;
    adm_a1_support: A1, Support;
    adm_a2_returner: A2, Returner;
    adm_a2_server_info: A2, ServerInfo;
    adm_a2_highscores: A2, Highscores;
    adm_a2_support: A2, Support;
    adm_f_returner: F, Returner;
    adm_f_server_info: F, ServerInfo;
    adm_f_highscores: F, Highscores;
    adm_f_support: F, Support;
    adm_e_returner: E, Returner;
    adm_e_server_info: E, ServerInfo;
    adm_e_highscores: E, Highscores;
    adm_e_support: E, Support;
    adm_h0_returner: H0, Returner;
    adm_h0_server_info: H0, ServerInfo;
    adm_h0_highscores: H0, Highscores;
    adm_h0_support: H0, Support;
    adm_h1_returner: H1, Returner;
    adm_h1_server_info: H1, ServerInfo;
    adm_h1_highscores: H1, Highscores;
    adm_h1_support: H1, Support;
}
