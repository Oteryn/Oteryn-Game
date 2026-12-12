use super::*;
use crate::combat_input::CombatCommand;
use crate::play::play_channel;
use oteryn_session::{EntityRef, StepDirection, item_movement::MoveRequest};
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

type TestError = Box<dyn std::error::Error>;

#[derive(Debug, Default)]
struct Settlements(Mutex<Vec<ExchangeOutcome>>);

impl Settlements {
    fn snapshot(&self) -> Vec<ExchangeOutcome> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[derive(Debug, Default)]
struct Projection {
    id: Option<ExchangeId>,
    settlements: Arc<Settlements>,
    decoder: Option<ExchangeReplyDecoder>,
}

impl ExchangeProjection for Projection {
    fn reply_decoder(&self) -> Option<ExchangeReplyDecoder> {
        self.decoder
    }

    fn reserve(&mut self, _: &mut Mailbox, id: ExchangeId) -> bool {
        self.id = Some(id);
        true
    }

    fn current(&self, _: &Mailbox, id: ExchangeId) -> bool {
        self.id == Some(id)
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn resolved(&mut self, _: &mut Mailbox, id: ExchangeId, outcome: ExchangeOutcome, _: bool) {
        assert_eq!(self.id.take(), Some(id));
        if let ExchangeOutcome::Rearmed(new) | ExchangeOutcome::Transferred(new) = outcome {
            self.id = Some(new);
        }
        self.settlements
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(outcome);
    }
}

fn step(direction: StepDirection) -> ExchangeRequest<ExchangeCommand> {
    ExchangeRequest {
        kind: ExchangeKind::ActionContinuation,
        command: ExchangeCommand::Step {
            direction,
            not_before: None,
        },
        stamp: None,
        recovery: None,
        projection: Box::<Projection>::default(),
    }
}

#[test]
fn fifo_step_cannot_overtake_earlier_cast_attack_and_bulk_commands()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    let cast = PlayCommand::Combat(CombatCommand::Cast(NonZeroU32::MIN));
    let attack = PlayCommand::Combat(CombatCommand::Attack(EntityRef {
        identity: [1; 16],
        generation: 1,
    }));
    let bulk = MoveRequest {
        source: NonZeroU64::MIN,
        destination: oteryn_session::ItemMoveDestination::MainBackpack,
        count: None,
    };
    for command in [&cast, &attack] {
        link.commands.send(command.clone())?;
    }
    let bulk_id = lock(&link.mailbox)
        .register_fifo_exchange(
            &link.commands,
            ExchangeRequest {
                kind: ExchangeKind::ActionContinuation,
                command: ExchangeCommand::ItemMove(bulk),
                stamp: None,
                recovery: None,
                projection: Box::<Projection>::default(),
            },
        )
        .ok_or("reserve earlier bulk marker")?;
    let step_id = register(&link, step(StepDirection::East)).ok_or("reserve step")?;
    assert!(
        outbox.next_registered_exchange().is_none(),
        "step dispatched ahead of the earlier shell commands"
    );
    assert_eq!(commands.try_recv()?, cast);
    assert_eq!(commands.try_recv()?, attack);
    let earlier = take(&outbox, commands.try_recv()?).ok_or("dequeue earlier bulk")?;
    assert_eq!(earlier.id, bulk_id);
    assert!(matches!(earlier.command, ExchangeCommand::ItemMove(request) if request == bulk));
    let wire = take(&outbox, commands.try_recv()?).ok_or("dequeue step")?;
    assert_eq!(wire.id, step_id);
    assert!(matches!(
        wire.command,
        ExchangeCommand::Step {
            direction: StepDirection::East,
            ..
        }
    ));
    assert!(commands.is_empty());
    Ok(())
}

#[test]
fn ordered_container_bulk_finishes_both_moves_before_later_cast() -> Result<(), TestError> {
    use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews, ItemEntry};
    use oteryn_client_runtime::inventory::{ItemMoveDestination, ItemMoveOutcome, MoveResponse};

    let (link, mut commands, outbox) = play_channel();
    let sources = [
        NonZeroU64::new(1).ok_or("first handle")?,
        NonZeroU64::new(2).ok_or("second handle")?,
    ];
    let destination = NonZeroU64::new(200).ok_or("destination handle")?;
    outbox.container_initialize(Some(ContainerViews {
        views: vec![
            ContainerView {
                view_id: 0,
                container_handle: NonZeroU64::new(100).ok_or("source container")?,
                parent_handle: None,
                capacity: 20,
                entries: sources
                    .into_iter()
                    .map(|handle| ItemEntry {
                        handle,
                        item_definition_ref: NonZeroU32::MIN,
                        appearance_id: 0,
                        count: NonZeroU32::MIN,
                        sub_type: 0,
                    })
                    .collect(),
                browse: None,
            },
            ContainerView {
                view_id: 1,
                container_handle: destination,
                parent_handle: None,
                capacity: 20,
                entries: vec![],
                browse: None,
            },
        ],
    }));
    assert!(link.container_move_all(1));
    let cast = CombatCommand::Cast(NonZeroU32::MIN);
    link.request_combat(cast);
    let mut attempt = take(&outbox, commands.try_recv()?).ok_or("first container move")?;
    for (index, source) in sources.into_iter().enumerate() {
        assert!(matches!(attempt.command, ExchangeCommand::ItemMove(request)
        if request == (MoveRequest {
            source,
            destination: ItemMoveDestination::Container(destination, None),
            count: None,
        })));
        let command_id = u64::try_from(index)? + 1;
        assert!(attempt.progress.fixture_first_write(
            oteryn_protocol_oteryn::item_view::COMMAND_TYPE_ITEM_MOVE_INTENT,
            command_id,
        ));
        outbox.hold_registered_reply(
            attempt.id,
            Ok(ExchangeReply::ItemMove {
                command_id,
                response: MoveResponse {
                    outcome: ItemMoveOutcome::Moved,
                    detail: None,
                },
            }),
        )?;
        let (ended, next) = outbox.publish_exchange_reply_and_next(attempt.id);
        assert!(!ended);
        assert_eq!(link.container_panel().bulk.completed, index + 1);
        if index == 0 {
            attempt = next.ok_or("second move must dispatch before reading the later cast")?;
        } else {
            assert!(next.is_none());
        }
    }
    assert!(!link.container_panel().bulk.pending);
    assert_eq!(commands.try_recv()?, PlayCommand::Combat(cast));
    assert!(commands.is_empty());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn ordered_ready_step_refused_too_early_retries_behind_later_cast() -> Result<(), TestError> {
    use oteryn_session::{CommandStatus, StepDisposition, StepOutcome};

    let (link, mut commands, outbox) = play_channel();
    link.request(crate::input::StepDir::East);
    let first = take(&outbox, commands.try_recv()?).ok_or("ready step")?;
    assert!(matches!(
        first.command,
        ExchangeCommand::Step {
            direction: StepDirection::East,
            not_before: None,
        }
    ));
    assert!(first.progress.fixture_first_write(
        oteryn_protocol_oteryn::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        1,
    ));
    outbox.hold_registered_reply(
        first.id,
        Ok(ExchangeReply::Step {
            outcome: StepOutcome {
                disposition: StepDisposition::TooEarly,
                status: CommandStatus::Rejected,
                step_wait_ms: 0,
                command_id: 1,
                result_server_sequence: 1,
                world_spatial_delta: None,
                world_object_overlay_delta: None,
                gate_message_id: None,
            },
            detail: None,
        }),
    )?;
    let (ended, next) = outbox.publish_exchange_reply_and_next(first.id);
    assert!(!ended);
    assert!(next.is_none());
    assert!(commands.is_empty());
    let cast = CombatCommand::Cast(NonZeroU32::MIN);
    link.request_combat(cast);
    tokio::time::advance(oteryn_session::STEP_RETRY_INITIAL_BACKOFF).await;
    outbox.enqueue_eligible_ordered_exchange();
    assert_eq!(commands.try_recv()?, PlayCommand::Combat(cast));
    let retry = take(&outbox, commands.try_recv()?).ok_or("eligible retry at FIFO tail")?;
    assert_ne!(retry.id, first.id);
    assert!(matches!(
        retry.command,
        ExchangeCommand::Step {
            direction: StepDirection::East,
            ..
        }
    ));
    assert!(commands.is_empty());
    Ok(())
}

fn register(link: &PlayLink, request: ExchangeRequest<ExchangeCommand>) -> Option<ExchangeId> {
    lock(&link.mailbox).register_ordered_exchange(&link.commands, request)
}

fn take(outbox: &Outbox, marker: PlayCommand) -> Option<WireExchange<ExchangeCommand>> {
    match marker {
        PlayCommand::RegisteredExchange { epoch, serial } => {
            outbox.take_ordered_exchange(epoch, serial)
        }
        _ => None,
    }
}

fn observed_step(
    not_before: Option<tokio::time::Instant>,
) -> (ExchangeRequest<ExchangeCommand>, Arc<Settlements>) {
    let projection = Projection::default();
    let settlements = Arc::clone(&projection.settlements);
    let mut request = step(StepDirection::East);
    request.command = ExchangeCommand::Step {
        direction: StepDirection::East,
        not_before,
    };
    request.projection = Box::new(projection);
    (request, settlements)
}

#[test]
fn ordered_reserve_rolls_back_closed_queue_and_retired_marker_is_inert() -> Result<(), TestError> {
    let (link, commands, _outbox) = play_channel();
    drop(commands);
    let (request, settlements) = observed_step(None);
    assert!(register(&link, request).is_none());
    assert_eq!(
        settlements.snapshot(),
        [ExchangeOutcome::Released(Release::QueueClosed)]
    );

    let (link, mut commands, outbox) = play_channel();
    let (request, settlements) = observed_step(None);
    let _ordered = register(&link, request).ok_or("reserve step")?;
    let marker = commands
        .try_recv()
        .map_err(|_| "live reservation has no FIFO marker")?;
    link.request_logout();
    assert!(take(&outbox, marker.clone()).is_none());
    assert!(take(&outbox, marker).is_none());
    assert!(outbox.next_registered_exchange().is_none());
    assert_eq!(commands.try_recv()?, PlayCommand::Logout);
    assert_eq!(
        settlements.snapshot(),
        [ExchangeOutcome::Released(Release::Revoked)]
    );
    Ok(())
}

#[test]
fn ordered_bulk_and_paced_step_share_one_live_reservation() -> Result<(), TestError> {
    let (link, mut commands, outbox) = play_channel();
    let (request, settlements) =
        observed_step(Some(tokio::time::Instant::now() + Duration::from_secs(1)));
    register(&link, request).ok_or("reserve paced step")?;
    let bulk = ExchangeCommand::ItemMove(MoveRequest {
        source: NonZeroU64::MIN,
        destination: oteryn_session::ItemMoveDestination::MainBackpack,
        count: None,
    });
    assert!(
        register(&link, step(StepDirection::East).with_command(bulk.clone())).is_none(),
        "a second continuation obtained a live reservation"
    );
    assert!(commands.is_empty());
    link.request_logout();
    assert_eq!(commands.try_recv()?, PlayCommand::Logout);
    outbox.logout_refused(None);
    assert_eq!(
        settlements.snapshot(),
        [ExchangeOutcome::Released(Release::Revoked)]
    );
    let bulk_id = register(&link, step(StepDirection::East).with_command(bulk))
        .ok_or("bulk can reserve after the retired retry")?;
    assert_eq!(commands.len(), 1);
    assert_eq!(
        take(&outbox, commands.try_recv()?).map(|attempt| attempt.id),
        Some(bulk_id)
    );
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn paced_step_follows_commands_enqueued_during_delay() -> Result<(), TestError> {
    let (link, mut commands, outbox) = play_channel();
    let delay = Duration::from_millis(100);
    let (request, _) = observed_step(Some(tokio::time::Instant::now() + delay));
    let id = register(&link, request).ok_or("reserve paced step")?;
    assert!(commands.is_empty(), "retry marker must wait until eligible");
    let cast = PlayCommand::Combat(CombatCommand::Cast(NonZeroU32::MIN));
    link.commands.send(cast.clone())?;
    tokio::time::advance(delay).await;
    assert!(
        outbox.next_registered_exchange().is_none(),
        "eligible retry overtook a command sent during backoff"
    );
    outbox.enqueue_eligible_ordered_exchange();
    assert_eq!(commands.try_recv()?, cast);
    assert_eq!(
        take(&outbox, commands.try_recv()?).map(|attempt| attempt.id),
        Some(id)
    );
    assert!(commands.is_empty());
    Ok(())
}

#[tokio::test(start_paused = true)]
async fn logout_at_paced_retry_boundary_releases_queued_marker_and_services_logout()
-> Result<(), TestError> {
    let (link, mut commands, outbox) = play_channel();
    let delay = Duration::from_millis(100);
    let (request, settlements) = observed_step(Some(tokio::time::Instant::now() + delay));
    let _step = register(&link, request).ok_or("reserve paced step")?;
    assert!(commands.is_empty(), "retry marker must wait until eligible");
    tokio::time::advance(delay).await;
    outbox.enqueue_eligible_ordered_exchange();
    assert_eq!(commands.len(), 1, "eligible retry did not queue its marker");
    link.request_logout();
    assert!(outbox.next_registered_exchange().is_none());
    assert_eq!(
        lock(&outbox.0).receive_logout(&mut commands)?,
        PlayCommand::Logout
    );
    assert!(commands.is_empty());
    assert_eq!(
        settlements.snapshot(),
        [ExchangeOutcome::Released(Release::Revoked)]
    );
    Ok(())
}

#[test]
fn f_fifo_read_rearms_with_a_fresh_marker_after_refusal() -> Result<(), TestError> {
    let (link, mut commands, outbox) = play_channel();
    let (mut read, settlements) = observed_step(None);
    read.kind = ExchangeKind::Read;
    let id = lock(&link.mailbox)
        .register_fifo_exchange(&link.commands, read)
        .ok_or("reserve FIFO read")?;
    let marker = commands.try_recv()?;
    link.request_logout();
    assert_eq!(commands.try_recv()?, PlayCommand::Logout);
    outbox.logout_refused(None);
    assert!(take(&outbox, marker).is_none());
    assert!(outbox.next_registered_exchange().is_none());
    let fresh = take(&outbox, commands.try_recv()?).ok_or("dequeue rearmed read")?;
    assert_ne!(fresh.id, id);
    assert_eq!(settlements.snapshot(), [ExchangeOutcome::Rearmed(fresh.id)]);
    Ok(())
}

#[test]
fn feature_decoders_preserve_exchange_alignment_after_arbitrary_and_duplicate_replies()
-> Result<(), TestError> {
    use ExchangeSlot as Slot;
    use oteryn_session::CommandStatus;
    use proptest::{
        collection::vec,
        prelude::*,
        test_runner::{Config, TestRunner},
    };

    let slots = [
        Slot::Stash,
        Slot::Party,
        Slot::Gift,
        Slot::Highscores,
        Slot::ServerInfo,
        Slot::Returner,
        Slot::CyclopediaMap,
        Slot::Subarea,
        Slot::Modal,
        Slot::ChannelSwitch,
        Slot::Training,
        Slot::House,
        Slot::Spellbook,
        Slot::Proficiency,
        Slot::CharacterAchievements,
        #[cfg(bevy_shell)]
        Slot::ManagedMove,
    ];
    let decoders = slots
        .into_iter()
        .map(|slot| {
            feature_decoders::for_slot(slot)
                .map(|decoder| (format!("{slot:?}"), decoder))
                .ok_or("missing registered decoder")
        })
        .chain([Ok((
            "Support".into(),
            feature_decoders::support_ack as ExchangeReplyDecoder,
        ))])
        .collect::<Result<Vec<_>, _>>()?;
    let mut runner = TestRunner::new(Config {
        cases: 64,
        failure_persistence: None,
        ..Config::default()
    });
    runner.run(&(any::<u8>(), vec(any::<u8>(), 0..256), any::<bool>()), |(selector, bytes, selected)| {
        for (name, decoder) in &decoders {
            let result = (|| -> Result<(), TestError> {
                let (link, mut commands, outbox) = play_channel();
                let command = FeatureCommand {
                    capability: if name == "Stash" { oteryn_client_runtime::stash::stash::CAPABILITY_STASH_V1 } else { 42 },
                    kind: match name.as_str() {
                        "Stash" => oteryn_client_runtime::stash::stash::COMMAND_TYPE_STASH_INTENT,
                        "Party" => oteryn_session::party::COMMAND_TYPE_PARTY_QUERY,
                        "Subarea" => oteryn_session::COMMAND_TYPE_SUBAREA_QUERY,
                        "Returner" => oteryn_session::daily_reward::returner::QUERY,
                        "Spellbook" => oteryn_client_runtime::spell_catalog::spellbook_details::COMMAND_TYPE_SPELLBOOK_QUERY,
                        "Proficiency" => oteryn_session::weapon_proficiency::COMMAND_TYPE_PROFICIENCY_BROWSE,
                        _ => u32::from(selector),
                    },
                    payload: vec![],
                };
                let settlements = Arc::new(Settlements::default());
                for (id, status, payload) in [
                    (1, CommandStatus::Accepted, bytes.clone()),
                    (2, CommandStatus::DuplicateReplay, bytes.clone()),
                    (3, CommandStatus::Rejected, vec![1]),
                ] {
                    let projection = Projection {
                        decoder: (id != 3).then_some(*decoder),
                        settlements: Arc::clone(&settlements),
                        ..Projection::default()
                    };
                    let exchange_id = lock(&link.mailbox).register_fifo_exchange(&link.commands, ExchangeRequest {
                        kind: ExchangeKind::Read,
                        command: ExchangeCommand::Feature(command.clone()),
                        stamp: None,
                        recovery: None,
                        projection: Box::new(projection),
                    }).ok_or("reserve feature exchange")?;
                    let exchange = take(&outbox, commands.try_recv()?).ok_or("take feature exchange")?;
                    assert_eq!(exchange.id, exchange_id);
                    assert!(exchange.progress.fixture_first_write(command.kind, id));
                    let reply = GatedCommandResult { command_id: id, server_sequence: id, status, payload };
                    let decoded = exchange.decode_feature_reply(&command, reply.clone(), &|_| selected);
                    outbox.hold_registered_reply(exchange_id, Ok(decoded))?;
                    let (ended, child) = outbox.publish_exchange_reply_and_next(exchange_id);
                    assert!(!ended && child.is_none());
                    let duplicate = exchange.decode_feature_reply(&command, reply, &|_| selected);
                    outbox.hold_registered_reply(exchange_id, Ok(duplicate))?;
                    assert_eq!(settlements.snapshot().len(), id as usize);
                }
                Ok(())
            })();
            prop_assert!(result.is_ok(), "{name}: {result:?}");
        }
        Ok(())
    }).map_err(|error| format!("{error}"))?;
    Ok(())
}
