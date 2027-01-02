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

/// What the player does next replaces the step that waits to be tried again.
#[tokio::test(start_paused = true)]
async fn a_step_refused_too_early_is_not_repeated_after_escape() -> Result<(), TestError> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    use oteryn_session::{CommandStatus, StepDisposition, StepOutcome};

    let (link, mut commands, outbox) = play_channel();
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 200), 7, &[])
        .map_err(|error| format!("{error:?}"))?;
    link.request(crate::input::StepDir::East);
    let first = take(&outbox, commands.try_recv()?).ok_or("ready step")?;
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
    let _ = outbox.publish_exchange_reply_and_next(first.id);
    view.target_move_input(
        &link,
        &[NormalizedInputEvent::Key {
            code: KeyCode::ESCAPE,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE,
            repeat: false,
        }],
    );
    while commands.try_recv().is_ok() {}
    tokio::time::advance(oteryn_session::STEP_RETRY_INITIAL_BACKOFF).await;
    outbox.enqueue_eligible_ordered_exchange();
    if let Ok(command) = commands.try_recv() {
        assert!(take(&outbox, command).is_none(), "the step went out again");
    }
    assert!(
        matches!(link.poll(), Some(crate::play::PlayEvent::Stepped(_))),
        "the view learns that its step is over"
    );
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
fn an_unanswered_request_is_settled_and_a_logout_still_leaves() -> Result<(), TestError> {
    for (kind, release) in [
        (ExchangeKind::Read, Release::Retired),
        (ExchangeKind::ActionContinuation, Release::Uncertain),
    ] {
        let (link, mut commands, outbox) = play_channel();
        let (mut request, settlements) = observed_step(None);
        request.kind = kind;
        let id = lock(&link.mailbox)
            .register_fifo_exchange(&link.commands, request)
            .ok_or("reserve request")?;
        take(&outbox, commands.try_recv()?).ok_or("dequeue request")?;
        assert!(matches!(
            outbox.hold_registered_reply(id, Err(SessionError::LogoutInterrupted { sent: true })),
            Err(SessionError::LogoutInterrupted { sent: true })
        ));
        assert_eq!(
            settlements.snapshot(),
            [ExchangeOutcome::Released(release)],
            "the wait was given up, so the request must not hold its reservation"
        );
        assert!(!outbox.logout_pending());
        link.request_logout();
        assert_eq!(commands.try_recv()?, PlayCommand::Logout);
    }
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

    use oteryn_client_runtime::{cyclopedia_map as map, stash::stash};
    use oteryn_session::{
        self as session, daily_reward::returner, weapon_proficiency as prof,
        weapon_proficiency_receipt as receipt, weapon_proficiency_state as state,
    };

    let mut defaults = vec![
        (Slot::Stash, stash::COMMAND_TYPE_STASH_INTENT, vec![]),
        (Slot::Party, session::party::COMMAND_TYPE_PARTY_QUERY, vec![]),
        (Slot::Party, session::party::COMMAND_TYPE_PARTY_INTENT, vec![]),
        (Slot::Party, oteryn_client_runtime::party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY, vec![]),
        (Slot::Gift, 0, vec![]),
        (Slot::Highscores, 0, vec![]),
        (Slot::Highscores, session::highscores_catalogue::COMMAND_CATALOGUE, vec![]),
        (Slot::Highscores, session::highscores_catalogue::COMMAND_BATTLEYE_CATALOGUE, vec![]),
        (Slot::ServerInfo, 0, vec![]),
        (Slot::Returner, returner::QUERY, vec![]),
        (Slot::Returner, returner::CLAIM, vec![]),
        (Slot::CyclopediaMap, map::COMMAND_TYPE_CYCLOPEDIA_QUERY, vec![]),
        (Slot::CyclopediaMap, map::COMMAND_TYPE_CYCLOPEDIA_QUERY, vec![128]),
        (Slot::CyclopediaMap, map::COMMAND_TYPE_CYCLOPEDIA_SPEED_QUERY, vec![]),
        (Slot::Subarea, session::COMMAND_TYPE_SUBAREA_QUERY, vec![]),
        (Slot::Modal, 0, vec![]),
        (Slot::ChannelSwitch, session::channel_switch::COMMAND_TYPE_CHANNEL_LOAD, vec![]),
        (Slot::ChannelSwitch, 0, vec![]),
        (Slot::Training, oteryn_client_runtime::raw_feature::loop_training::COMMAND_TYPE_OFFLINE_TRAINING_SKILLS, vec![]),
        (Slot::Training, 0, vec![]),
        (Slot::House, session::property_services::house::COMMAND_TYPE_HOUSE_AUCTION_LIST, vec![]),
        (Slot::House, session::property_services::house_sale::COMMAND, vec![]),
        (Slot::House, 0, vec![]),
        (Slot::Spellbook, oteryn_client_runtime::spell_catalog::spellbook_details::COMMAND_TYPE_SPELLBOOK_QUERY, vec![]),
        (Slot::Proficiency, prof::COMMAND_TYPE_PROFICIENCY_BROWSE, vec![]),
        (Slot::Proficiency, prof::COMMAND_TYPE_PROFICIENCY_CATALOGUE, vec![]),
        (Slot::Proficiency, state::COMMAND_TYPE_WEAPON_PROFICIENCY_STATE, vec![]),
        (Slot::Proficiency, prof::COMMAND_TYPE_PROFICIENCY_SELECT_PERK, vec![]),
        (Slot::Proficiency, receipt::COMMAND_TYPE_WEAPON_PROFICIENCY_RECEIPT, vec![]),
        (Slot::CharacterAchievements, oteryn_client_runtime::cyclopedia_character::achievements::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER, vec![]),
    ];
    let atlas = map::geometry::encode_request(map::geometry::Request {
        area: 1,
        floor: map::geometry::AREA_LIST,
        after: 0,
    })
    .map_err(|error| format!("{error:?}"))?;
    for slot in [Slot::CyclopediaMap, Slot::Subarea] {
        defaults.push((slot, map::COMMAND_TYPE_CYCLOPEDIA_QUERY, atlas.clone()));
    }
    defaults.push((
        Slot::CyclopediaMap,
        map::COMMAND_TYPE_CYCLOPEDIA_INTENT,
        vec![5, 1, 0, 0, 0, 0, 0, 0, 0],
    ));
    defaults.push((
        Slot::Proficiency,
        prof::COMMAND_TYPE_PROFICIENCY_MODIFY,
        vec![],
    ));
    {
        use session::property_services::house::{HouseAclRead, HouseAclSelector};
        let mut world = [0; 16];
        world[6] = 0x70;
        world[8] = 0x80;
        let town = "oteryn:content.area.city.fixture";
        for command in [
            oteryn_client_runtime::house::query(world, town, None)?,
            oteryn_client_runtime::house::acl_query(
                world,
                town,
                &HouseAclRead {
                    house: "oteryn:house.fixture".into(),
                    selector: HouseAclSelector::Guest,
                },
            )?,
        ] {
            defaults.push((Slot::House, command.kind, command.payload));
        }
    }
    #[cfg(bevy_shell)]
    {
        use session::container_batch::{COMMAND_TYPE_MANAGED_CONTAINER_MOVE, Request};
        for request in [
            Request::Preview {
                source: NonZeroU64::MIN,
                recursive: true,
            },
            Request::Confirm {
                preview: NonZeroU64::MIN,
            },
        ] {
            defaults.push((
                Slot::ManagedMove,
                COMMAND_TYPE_MANAGED_CONTAINER_MOVE,
                request.encode(),
            ));
        }
    }
    let mut decoders = defaults
        .into_iter()
        .map(|(slot, kind, payload)| {
            let command = FeatureCommand {
                capability: if slot == Slot::Stash {
                    stash::CAPABILITY_STASH_V1
                } else {
                    42
                },
                kind,
                payload,
            };
            feature_decoders::for_slot(slot)
                .map(|decoder| (slot, command, decoder))
                .ok_or("missing registered decoder")
        })
        .collect::<Result<Vec<_>, _>>()?;
    decoders.push((
        Slot::Support,
        FeatureCommand {
            capability: 462,
            kind: 0,
            payload: vec![],
        },
        feature_decoders::support_ack,
    ));
    let (link, mut commands, outbox) = play_channel();
    outbox.personal_map_marks_initialize();
    outbox.register_personal_map_marks();
    let marks = outbox
        .next_registered_exchange()
        .ok_or("marks decoder exchange")?;
    if let ExchangeCommand::Feature(command) = marks.command {
        decoders.push((
            Slot::PersonalMapMarks,
            command,
            marks.decoder.ok_or("marks decoder")?,
        ));
    } else {
        return Err("expected a feature exchange for map marks".into());
    }

    outbox.imbue_initialize(true);
    link.imbue_item(NonZeroU64::MIN);
    link.imbue_request(oteryn_client_ui::imbue::Intent::Refresh);
    let imbue = take(&outbox, commands.try_recv()?).ok_or("imbue decoder exchange")?;
    if let ExchangeCommand::Feature(command) = imbue.command {
        decoders.push((Slot::Imbue, command, imbue.decoder.ok_or("imbue decoder")?));
    } else {
        return Err("expected a feature exchange for imbuement".into());
    }

    // Every slot with a registered decoder, and every projection decoder, must be
    // in the property set; a new decoder fails here until it is exercised.
    for slot in every_exchange_slot() {
        let decoded =
            feature_decoders::for_slot(slot).is_some() || PROJECTION_DECODER_SLOTS.contains(&slot);
        assert_eq!(
            decoded,
            decoders.iter().any(|(covered, _, _)| *covered == slot),
            "{slot:?} reply decoder coverage"
        );
    }

    let decode_fatal = std::cell::Cell::new(false);
    let mut runner = TestRunner::new(Config {
        cases: 64,
        failure_persistence: None,
        ..Config::default()
    });
    runner
        .run(
            &(vec(any::<u8>(), 0..512), any::<bool>()),
            |(bytes, selected)| {
                for (slot, command, decoder) in &decoders {
                    let result = (|| -> Result<(), TestError> {
                        let (link, mut commands, outbox) = play_channel();
                        let settlements = Arc::new(Settlements::default());
                        for (id, status, payload) in [
                            (1, CommandStatus::Accepted, bytes.clone()),
                            (2, CommandStatus::DuplicateReplay, bytes.clone()),
                            (3, CommandStatus::Accepted, vec![1]),
                        ] {
                            let kind = if id == 2 {
                                ExchangeKind::Mutation
                            } else {
                                ExchangeKind::Read
                            };
                            let projection = Projection {
                                decoder: Some(if id == 3 {
                                    feature_decoders::support_ack
                                } else {
                                    *decoder
                                }),
                                settlements: Arc::clone(&settlements),
                                ..Projection::default()
                            };
                            let exchange_id = lock(&link.mailbox)
                                .register_fifo_exchange(
                                    &link.commands,
                                    ExchangeRequest {
                                        kind,
                                        command: ExchangeCommand::Feature(command.clone()),
                                        stamp: None,
                                        recovery: None,
                                        projection: Box::new(projection),
                                    },
                                )
                                .ok_or("reserve feature exchange")?;
                            let exchange = take(&outbox, commands.try_recv()?)
                                .ok_or("take feature exchange")?;
                            assert_eq!(exchange.id, exchange_id);
                            assert!(exchange.progress.fixture_first_write(command.kind, id));
                            if id > 1 {
                                let stale = GatedCommandResult {
                                    command_id: id - 1,
                                    server_sequence: id - 1,
                                    status: CommandStatus::DuplicateReplay,
                                    payload: bytes.clone(),
                                };
                                let decoded =
                                    exchange.decode_feature_reply(command, stale, &|_| selected);
                                outbox.hold_registered_reply(exchange_id, Ok(decoded))?;
                                assert_eq!(settlements.snapshot().len(), (id - 1) as usize);
                            }
                            let reply = GatedCommandResult {
                                command_id: id,
                                server_sequence: id,
                                status,
                                payload,
                            };
                            let decoded =
                                exchange
                                    .decode_feature_reply(command, reply.clone(), &|_| selected);
                            let expected = if matches!(decoded, ExchangeReply::DecodeFailed { .. })
                            {
                                ExchangeOutcome::Released(if kind.durable() {
                                    Release::Uncertain
                                } else {
                                    Release::Retired
                                })
                            } else {
                                ExchangeOutcome::Applied
                            };
                            let fatal = matches!(decoded, ExchangeReply::DecodeFailed { .. });
                            let held = outbox.hold_registered_reply(exchange_id, Ok(decoded));
                            // A decode failure releases the exchange and returns the error that
                            // the session loop ends the session with (DECODE_FATAL).
                            assert_eq!(held.is_err(), fatal, "{held:?}");
                            decode_fatal.set(decode_fatal.get() || fatal);
                            // Check duplicate delivery on either side of publication.
                            let duplicate =
                                exchange
                                    .decode_feature_reply(command, reply.clone(), &|_| selected);
                            outbox.hold_registered_reply(exchange_id, Ok(duplicate))?;
                            if id == 3 {
                                // An undecodable repeat must also leave a held, valid reply intact.
                                let mut corrupted = reply.clone();
                                corrupted.payload.clear();
                                let discarded =
                                    exchange
                                        .decode_feature_reply(command, corrupted, &|_| selected);
                                assert!(matches!(discarded, ExchangeReply::DecodeFailed { .. }));
                                outbox.hold_registered_reply(exchange_id, Ok(discarded))?;
                                assert_eq!(expected, ExchangeOutcome::Applied);
                            }
                            let (ended, child) =
                                outbox.publish_exchange_reply_and_next(exchange_id);
                            assert!(!ended && child.is_none());
                            let duplicate =
                                exchange.decode_feature_reply(command, reply, &|_| selected);
                            outbox.hold_registered_reply(exchange_id, Ok(duplicate))?;
                            let outcomes = settlements.snapshot();
                            assert_eq!(outcomes.len(), id as usize);
                            assert_eq!(outcomes.last(), Some(&expected));
                            assert!(!lock(&link.mailbox).terminal_claimed());
                        }
                        Ok(())
                    })();
                    prop_assert!(result.is_ok(), "{slot:?}/{}: {result:?}", command.kind);
                }
                Ok(())
            },
        )
        .map_err(|error| format!("{error}"))?;
    // Shrink-only: the entry is listed exactly while the detector still observes it.
    let observed: Vec<_> = decode_fatal
        .get()
        .then_some(DECODE_FATAL)
        .into_iter()
        .collect();
    assert_eq!(
        REPLY_ALLOWLIST.lines().collect::<Vec<_>>(),
        observed,
        "reply_allowlist.txt must list exactly the live findings"
    );
    Ok(())
}

const DECODE_FATAL: &str = "decode-fatal apps/client/src/play/session_loop.rs:241 S6";
const REPLY_ALLOWLIST: &str = include_str!("reply_allowlist.txt");

/// Slots whose projection supplies its own reply decoder (`fn reply_decoder`).
const PROJECTION_DECODER_SLOTS: [ExchangeSlot; 3] = [
    ExchangeSlot::Imbue,
    ExchangeSlot::PersonalMapMarks,
    ExchangeSlot::Support,
];

fn every_exchange_slot() -> Vec<ExchangeSlot> {
    use ExchangeSlot as Slot;
    // The match is exhaustive: a new slot does not compile until it is listed.
    let listed = |slot: Slot| match slot {
        Slot::AccountAchievements
        | Slot::CastConsent
        | Slot::ChannelSwitch
        | Slot::CharacterAchievements
        | Slot::CyclopediaMap
        | Slot::Gift
        | Slot::Guild
        | Slot::HirelingCheckout
        | Slot::House
        | Slot::HouseFurnitureWrap
        | Slot::HouseTransfer
        | Slot::Highscores
        | Slot::Imbue
        | Slot::ItemMove
        | Slot::Modal
        | Slot::Party
        | Slot::PersonalMapMarks
        | Slot::Proficiency
        | Slot::Returner
        | Slot::ServerInfo
        | Slot::Spellbook
        | Slot::Stash
        | Slot::Subarea
        | Slot::Support
        | Slot::TaskBoard
        | Slot::Training
        | Slot::Vip => slot,
        #[cfg(bevy_shell)]
        Slot::ManagedMove => slot,
    };
    let slots = [
        Slot::AccountAchievements,
        Slot::CastConsent,
        Slot::ChannelSwitch,
        Slot::CharacterAchievements,
        Slot::CyclopediaMap,
        Slot::Gift,
        Slot::Guild,
        Slot::HirelingCheckout,
        Slot::House,
        Slot::HouseFurnitureWrap,
        Slot::HouseTransfer,
        Slot::Highscores,
        Slot::Imbue,
        Slot::ItemMove,
        Slot::Modal,
        Slot::Party,
        Slot::PersonalMapMarks,
        Slot::Proficiency,
        Slot::Returner,
        Slot::ServerInfo,
        Slot::Spellbook,
        Slot::Stash,
        Slot::Subarea,
        Slot::Support,
        Slot::TaskBoard,
        Slot::Training,
        Slot::Vip,
    ]
    .into_iter();
    #[cfg(bevy_shell)]
    let slots = slots.chain([Slot::ManagedMove]);
    slots.map(listed).collect()
}

#[test]
fn projection_reply_decoders_are_listed_for_the_reply_property() -> Result<(), TestError> {
    // Source scan: each `fn reply_decoder` override belongs to a listed slot's feature.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pending = vec![root.clone()];
    let mut found = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && std::fs::read_to_string(&path)?.contains("fn reply_decoder(")
            {
                found.push(
                    path.strip_prefix(&root)?
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    found.sort();
    assert_eq!(
        found,
        [
            "features/0068-imbue/protocol.rs",
            "features/0451-personal-map-marks/protocol.rs",
            "features/0462-support-intake/input.rs",
            "play/mailbox/logout.rs",
            "play/mailbox/logout/ordered_tests.rs",
        ],
        "a new projection reply decoder must join PROJECTION_DECODER_SLOTS"
    );
    Ok(())
}

/// A read registered while the player walks lets the steps go first and is sent in the next gap.
#[test]
fn a_registered_read_waits_for_the_walk() -> Result<(), TestError> {
    let (link, _commands, outbox) = play_channel();
    let mut read = step(StepDirection::East);
    read.kind = ExchangeKind::Read;
    lock(&link.mailbox)
        .quiet_reads
        .hold(true, true, std::time::Instant::now());
    let id = link.register_exchange(read).ok_or("register the read")?;
    assert!(
        outbox.next_registered_exchange().is_none(),
        "the read went ahead of a step"
    );
    lock(&link.mailbox)
        .quiet_reads
        .hold(false, false, std::time::Instant::now());
    assert_eq!(
        outbox.next_registered_exchange().map(|sent| sent.id),
        Some(id)
    );
    Ok(())
}
