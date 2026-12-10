use super::fixture::{debug, id, join_two};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::npc_paid_travel_fixtures::travel_world;
use super::nx4_npc_presence_fixtures::with_harness;
use super::{ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session};
use crate::content::native_gameplay::test_support::activated_with_loot_tables;
use crate::content::{NativeEntryStart, NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    ChannelContentPin, MessageType, MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements,
    WorldId, decode_wire_envelope,
};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, ConnectionEnd, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority,
    IDLE_LIVENESS, UseCommand, serve_admitted,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use crate::gameplay_transport::spell_premium_coordinator::purchase_fixture;
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_protocol_oteryn::item_view;
use oteryn_protocol_oteryn::npc_service::{
    self, NpcConversation, NpcConversationState, NpcIntentDisposition, NpcTalkIntent,
};
use oteryn_protocol_oteryn::world_spatial::{ActorPosition, STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY};
use oteryn_protocol_oteryn::world_spatial_entities::{
    EntityRef, decode_world_spatial_entities_delta_with_item_handles,
    decode_world_spatial_entities_snapshot_with_item_handles,
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, decode_command_result, decode_snapshot_chunk,
    decode_state_delta, encode_client_command,
};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::io::AsyncWriteExt;

// Use the current Tibia fare from https://tibia.fandom.com/wiki/Petros.
// The destination matches Crystal 201189f8 data-global/npc/petros.lua:96.
const FARE: i64 = 60;
const VENORE: (i32, i32, i16) = (32954, 32022, 6);
const START: (i32, i32, i16) = (32310, 32210, 6);

#[derive(Clone, Copy)]
enum Passage {
    Paid,
    InsufficientFunds,
    Expired,
    IncorrectAnswer,
    NoPremium,
    MalformedActor,
    DistantActor,
    ReconnectQuote,
    LostArrivalReply,
    ReplayArrival,
}

impl Passage {
    fn reconnect(self) -> bool {
        matches!(self, Self::ReconnectQuote | Self::LostArrivalReply)
    }

    fn settles(self) -> bool {
        matches!(self, Self::Paid | Self::LostArrivalReply)
    }

    fn intent_disposition(self) -> NpcIntentDisposition {
        match self {
            Self::MalformedActor => NpcIntentDisposition::Rejected,
            Self::DistantActor => NpcIntentDisposition::NotInRange,
            _ => NpcIntentDisposition::Ok,
        }
    }

    fn dialogue(self) -> Option<&'static str> {
        match self {
            Self::Paid => Some("Set the sails!"),
            Self::InsufficientFunds => Some("You don't have enough money."),
            Self::Expired => Some("The offer has expired. Please ask for your destination again."),
            Self::IncorrectAnswer => None,
            Self::NoPremium => {
                Some("I'm sorry, but you need a premium account in order to travel.")
            }
            Self::MalformedActor
            | Self::DistantActor
            | Self::ReconnectQuote
            | Self::LostArrivalReply
            | Self::ReplayArrival => None,
        }
    }
}

const GOLD: &str = "oteryn:item.tibia.i3031";

#[test]
fn petros_native_travel_publishes_dialogue_inventory_and_durable_arrival_once() -> TestResult {
    run_case(
        "petros_native_travel_publishes_dialogue_inventory_and_durable_arrival_once",
        Passage::Paid,
    )
}

#[test]
fn petros_native_travel_refuses_insufficient_carried_gold_without_moving() -> TestResult {
    run_case(
        "petros_native_travel_refuses_insufficient_carried_gold_without_moving",
        Passage::InsufficientFunds,
    )
}

#[test]
fn petros_refuses_a_confirmation_after_the_quote_expires() -> TestResult {
    run_case(
        "petros_refuses_a_confirmation_after_the_quote_expires",
        Passage::Expired,
    )
}

#[test]
fn petros_does_not_treat_a_partial_word_as_confirmation() -> TestResult {
    run_case(
        "petros_does_not_treat_a_partial_word_as_confirmation",
        Passage::IncorrectAnswer,
    )
}

#[test]
fn petros_refuses_to_quote_a_premium_route_for_a_free_account() -> TestResult {
    run_case(
        "petros_refuses_to_quote_a_premium_route_for_a_free_account",
        Passage::NoPremium,
    )
}

#[test]
fn petros_travel_rejects_a_malformed_actor_on_the_wire() -> TestResult {
    run_case(
        "petros_travel_rejects_a_malformed_actor_on_the_wire",
        Passage::MalformedActor,
    )
}

#[test]
fn petros_travel_rejects_a_valid_actor_outside_talk_range() -> TestResult {
    run_case(
        "petros_travel_rejects_a_valid_actor_outside_talk_range",
        Passage::DistantActor,
    )
}

#[test]
fn reconnect_during_petros_quote_requires_a_new_quote_under_the_new_generation() -> TestResult {
    run_case(
        "reconnect_during_petros_quote_requires_a_new_quote_under_the_new_generation",
        Passage::ReconnectQuote,
    )
}

#[test]
fn reconnect_after_lost_petros_arrival_reply_replays_one_fare_and_sees_arrival() -> TestResult {
    run_case(
        "reconnect_after_lost_petros_arrival_reply_replays_one_fare_and_sees_arrival",
        Passage::LostArrivalReply,
    )
}

fn run_case(name: &'static str, passage: Passage) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(passage).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "S10 native travel thread panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(passage: Passage) -> TestResult {
    super::reset();
    with_harness("f_s10_travel", true, async |h| {
        let source = if passage.reconnect() {
            let source = RecoverySource::start(h).await?;
            prepare_owned_session(h).await?;
            Some(source)
        } else {
            prepare_current_session(h).await?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = activated_with_loot_tables(world, None);
        let bundle = travel_world(world, &[])?;
        let base = pin.qualified_room().clone();
        let cells = bundle
            .movement_cells(base.movement_cells())
            .map_err(debug)?;
        let room = base
            .bundle_view(
                cells,
                bundle.frame_binding_digest(world),
                bundle.map_revision_digest(),
                NativeEntryStart {
                    x: 32310,
                    y: 32210,
                    floor: 6,
                },
            )
            .ok_or("travel room")?;
        let deps = Dependencies::with_content_and_capacity(
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                bundle.frame_binding_digest(world),
                bundle.map_revision_digest(),
                START,
            ),
            base,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            2,
        )?;
        let (premium, _) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
        let mut owner = deps.owner(h, &authority);
        if matches!(passage, Passage::ReconnectQuote) {
            owner
                .states
                .test_owner_time
                .store(1_000_001, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(source) = &source {
            owner.evidence = &source.evidence;
        }
        owner.active_generation = controller.active();
        owner.movement_cells = room.movement_cells().into();
        owner.rooms = crate::gameplay_transport::composed_test_owner::test_rooms(None, Some(&room));
        if !matches!(passage, Passage::NoPremium) {
            owner.premium_coordinator = Some(&premium);
        }
        deps.initialize(&owner).await;

        let catalogue = NpcDataCatalogue::load(
            Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let book = Arc::new(NpcTalkBook::from_model(
            &catalogue.service_model_for_project().map_err(debug)?,
        ));
        owner.states.chat.install_npc_talk(book);
        let (npc_x, npc_y) = if matches!(passage, Passage::DistantActor) {
            (32816, 31272)
        } else {
            (32311, 32210)
        };
        let npc = {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            let npc = runtime
                .place_npcs(
                    &NpcPlacementTable {
                        npcs: vec![NpcPlacements {
                            key: "oteryn:npc.petros".into(),
                            placements: vec![NpcPlacement {
                                x: npc_x,
                                y: npc_y,
                                floor: -6,
                                direction: MovementFacing::South,
                            }],
                        }],
                    },
                    |_| true,
                    true,
                )
                .map_err(debug)?
                .actors[0];
            EntityRef {
                identity: npc.placement_identity(),
                generation: npc.actor_local_generation(),
            }
        };
        let gold = if matches!(passage, Passage::InsufficientFunds) {
            FARE - 1
        } else {
            100
        };
        super::item_look_fixtures::seed_main_backpack(h, &[(GOLD, gold)]).await?;
        assert!(owner.ensure_source_map_initialized().await);
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[
                npc_service::CAPABILITY_NPC_SERVICE_V1,
                item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            ],
        )
        .ok_or("spatial, item and NPC capabilities")?;
        admitted.item_fence = Some(
            owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|_| "current travel fence")?
                .ok_or("travel fence")?
                .item_fence(),
        );

        let exchange = travel(&owner, admitted, npc, passage, &h.pool).await?;
        let replies = &exchange.conversations;
        if passage.intent_disposition() == NpcIntentDisposition::Ok {
            assert_eq!(replies[0].open, Some((npc, NpcConversationState::Open)));
            assert!(!replies[0].lines.is_empty());
            if !matches!(passage, Passage::NoPremium) {
                assert_eq!(
                    replies[1].open,
                    Some((npc, NpcConversationState::Confirming))
                );
                assert_eq!(
                    replies[1].lines,
                    ["Do you seek a passage to Venore for 60 gold?"]
                );
            }
        } else {
            assert!(replies.is_empty());
        }
        if !passage.reconnect() && passage.intent_disposition() == NpcIntentDisposition::Ok {
            if matches!(passage, Passage::Paid) {
                assert_eq!(replies.len(), 3, "greeting, quote and paid confirmation");
            }
            let terminal = replies.last().ok_or("travel branch dialogue")?;
            if let Some(expected) = passage.dialogue() {
                assert_eq!(terminal.lines, [expected]);
            } else {
                assert!(terminal.lines.is_empty());
            }
            if matches!(passage, Passage::Paid) {
                assert_eq!(terminal.open, None);
            } else {
                assert_eq!(terminal.open, Some((npc, NpcConversationState::Open)));
            }
        }
        let arrival = if passage.reconnect() {
            let lost = exchange.ended;
            assert_eq!(
                owner
                    .lose_control_for_cause(lost, Duration::ZERO, None)
                    .await,
                ControlLossResult::Recorded,
            );
            let successor = resume_same_session(
                &owner,
                lost.game_session_id,
                &RecoverySource::token(90)?,
                90,
                lost.continuity.selected_capabilities.as_slice(),
            )
            .await?;
            assert_eq!(
                successor.continuity.connection_generation,
                lost.continuity.connection_generation + 1,
            );
            let old_fence = lost.item_fence.ok_or("predecessor fence")?;
            let new_fence = successor.item_fence.ok_or("successor fence")?;
            assert_ne!(
                old_fence.connection_generation,
                new_fence.connection_generation
            );
            if matches!(passage, Passage::ReconnectQuote) {
                // Drive the production talk owner before the join snapshot resets NPC focus.
                // The previous transport issued the quote and the real resume changed its fence.
                let actor = successor.runtime_actor.ok_or("resumed Petros customer")?;
                let session = successor.game_session_id;
                let intent = NpcTalkIntent {
                    npc_actor: npc,
                    text: "yes".into(),
                };
                let command = UseCommand {
                    game_session_id: session,
                    command_id: successor.continuity.next_command_id,
                    item_fence: Some(new_fence),
                };
                let context = owner
                    .states
                    .npc_conversations
                    .current_npc(
                        &owner.states.chat,
                        &*owner.runtime.lock().await,
                        actor,
                        session,
                        &intent,
                    )
                    .ok_or("original Petros conversation")?;
                assert!(
                    owner.has_pending_paid_confirmation(
                        UseCommand {
                            item_fence: Some(old_fence),
                            ..command
                        },
                        &intent,
                        &context,
                        owner.owner_now(),
                    ),
                    "the predecessor's quote must still be live"
                );
                let reply = owner.npc_talk(actor, command, intent).await;
                assert_eq!(reply.disposition, NpcIntentDisposition::Ok);
                let reply = reply.conversation.ok_or("stale quote reply")?;
                assert_eq!(
                    reply.lines,
                    ["The offer has expired. Please ask for your destination again."]
                );
                assert_eq!(reply.open, Some((npc, NpcConversationState::Open)));
                None
            } else {
                travel(&owner, successor, npc, Passage::ReplayArrival, &h.pool)
                    .await?
                    .arrival
            }
        } else {
            exchange.arrival
        };

        let (count, fare, pending): (i64, i64, i64) = sqlx::query_as(
            "SELECT count(*), COALESCE(sum(fare_gold_units),0)::bigint,
                    (SELECT count(*) FROM game_character_pending_arrivals)
             FROM game_newhaven_travel_receipts",
        )
        .fetch_one(&h.pool)
        .await?;
        let carried: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(i.quantity),0)::bigint FROM game_item_container_entries e
             JOIN game_item_instances i USING(item_instance_id)
             WHERE e.character_id=encode($1,'hex')::uuid AND i.definition_production_key=$2",
        )
        .bind(id(41).as_slice())
        .bind(GOLD)
        .fetch_one(&h.pool)
        .await?;
        let runtime = deps
            .runtime
            .lock()
            .await
            .read_actor_position(deps.actor)
            .map_err(debug)?
            .position();
        let position = (runtime.x, runtime.y, runtime.floor);
        if passage.settles() {
            assert_eq!((count, fare, pending, carried), (1, FARE, 0, gold - FARE));
            let saved: (i32, i32, i16) = sqlx::query_as(
                "SELECT tile_x,tile_y,tile_floor FROM game_character_last_positions
                 WHERE character_id=encode($1,'hex')::uuid",
            )
            .bind(id(41).as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(saved, VENORE);
            assert_eq!(position, saved);
            let (wire, wire_count) = arrival.ok_or("arrival frames")?;
            assert_eq!((wire.x, wire.y, wire.floor), saved);
            assert_eq!(i64::from(wire_count), carried);
        } else {
            assert_eq!((count, fare, pending, carried), (0, 0, 0, gold));
            assert_eq!(position, START);
        }
        drop(owner);
        drop(authority);
        drop(seal);
        Ok(())
    })
}

struct TravelExchange {
    conversations: Vec<NpcConversation>,
    arrival: Option<(ActorPosition, u32)>,
    ended: AdmittedSession,
}

async fn travel(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    npc: EntityRef,
    passage: Passage,
    pool: &sqlx::PgPool,
) -> TestResult<TravelExchange> {
    use std::sync::atomic::Ordering;
    let commands: &[&str] = match passage {
        Passage::Paid => &["hi", "venore", "yes", "yes"],
        Passage::IncorrectAnswer => &["hi", "venore", "yesterday"],
        Passage::NoPremium | Passage::ReconnectQuote => &["hi", "venore"],
        Passage::ReplayArrival => &["yes"],
        Passage::MalformedActor | Passage::DistantActor => &["hi"],
        _ => &["hi", "venore", "yes"],
    };
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let driving = async move {
        let mut conversations = Vec::new();
        let mut inventory = None;
        let mut position = None;
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            if envelope.message_type() == MessageType::SnapshotCommit {
                break;
            }
            if matches!(passage, Passage::ReplayArrival)
                && envelope.message_type() == MessageType::SnapshotChunk
            {
                let (_, domains) = decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                for domain in domains {
                    match domain.domain_id {
                        STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY => {
                            let spatial = decode_world_spatial_entities_snapshot_with_item_handles(
                                domain.payload,
                            )
                            .map_err(debug)?;
                            position = Some(spatial.actor_position);
                        }
                        item_view::STATE_DOMAIN_CHARACTER_INVENTORY => {
                            let view = item_view::decode_character_inventory(domain.payload)
                                .map_err(debug)?;
                            assert_eq!(view.entries.len(), 1);
                            inventory = Some(view.entries[0].count.get());
                        }
                        _ => {}
                    }
                }
            }
        }
        let first = admitted.continuity.next_command_id;
        for (offset, text) in (0..).zip(commands) {
            let replay = matches!(passage, Passage::ReplayArrival);
            let paid_duplicate = offset == 3;
            let duplicate = replay || paid_duplicate;
            let command_id = if replay {
                first
                    .checked_sub(1)
                    .ok_or("retained confirmation command")?
            } else {
                first + offset.min(2)
            };
            if offset == 2 && matches!(passage, Passage::Expired) {
                owner.states.test_owner_time.store(
                    owner.owner_now().get()
                        + (u64::from(npc_service::TRAVEL_CONFIRMATION_TIMEOUT_SECONDS) + 1)
                            * 1_000_000,
                    Ordering::Relaxed,
                );
            }
            let payload = if matches!(passage, Passage::MalformedActor) {
                // NpcTalkIntent field 1: a nested actor with a truncated identity.
                vec![0x0a, 0x03, 0x0a, 0x01, 0x99, 0x12, 0x02, b'h', b'i']
            } else {
                npc_service::encode_npc_talk_intent(&NpcTalkIntent {
                    npc_actor: npc,
                    text: (*text).into(),
                })
                .map_err(debug)?
            };
            write_frame(
                &mut client,
                &encode_client_command(
                    admitted.continuity.connection_generation,
                    &ClientCommandValue {
                        command_id,
                        command_type: npc_service::COMMAND_TYPE_NPC_TALK_INTENT,
                        payload: &payload,
                    },
                )
                .map_err(debug)?,
            )
            .await?;
            if offset == 2 && matches!(passage, Passage::LostArrivalReply) {
                // Wait until PostgreSQL records arrival without consuming any confirmation
                // or arrival frame, then drop the socket with those replies unread.
                loop {
                    let arrived: bool = sqlx::query_scalar(
                        "SELECT EXISTS(SELECT 1 FROM game_newhaven_travel_receipts WHERE arrived_at IS NOT NULL)",
                    ).fetch_one(pool).await?;
                    if arrived {
                        return Ok((conversations, None));
                    }
                    tokio::task::yield_now().await;
                }
            }
            let mut result_seen = false;
            let mut dialogue_seen = false;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                match envelope.message_type() {
                    MessageType::CommandResult => {
                        let result = decode_command_result(envelope.payload()).map_err(debug)?;
                        assert_eq!(result.command_id, command_id);
                        assert_eq!(
                            result.status,
                            if duplicate {
                                CommandStatus::DuplicateReplay
                            } else if passage.intent_disposition() == NpcIntentDisposition::Rejected
                            {
                                CommandStatus::Rejected
                            } else {
                                CommandStatus::Accepted
                            }
                        );
                        assert_eq!(
                            npc_service::decode_npc_intent_result(result.payload).map_err(debug)?,
                            passage.intent_disposition()
                        );
                        result_seen = true;
                    }
                    MessageType::StateDelta => {
                        let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                        match delta.domain_id {
                            npc_service::STATE_DOMAIN_NPC_CONVERSATION => {
                                let conversation =
                                    npc_service::decode_npc_conversation(delta.payload)
                                        .map_err(debug)?;
                                if paid_duplicate {
                                    // The paid arrival can queue an NPC follow update before
                                    // the duplicate result. It closes the walked-away dialogue.
                                    assert!(!dialogue_seen, "one Petros walk-away update");
                                    assert_eq!(conversation.open, None);
                                    assert_eq!(conversation.lines, ["Bye"]);
                                } else {
                                    conversations.push(conversation);
                                }
                                dialogue_seen = true;
                            }
                            item_view::STATE_DOMAIN_CHARACTER_INVENTORY if offset == 2 => {
                                let view = item_view::decode_character_inventory(delta.payload)
                                    .map_err(debug)?;
                                assert_eq!(view.entries.len(), 1);
                                inventory = Some(view.entries[0].count.get());
                            }
                            STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY if offset == 2 => {
                                let spatial =
                                    decode_world_spatial_entities_delta_with_item_handles(
                                        delta.payload,
                                    )
                                    .map_err(debug)?;
                                if (
                                    spatial.actor_position.x,
                                    spatial.actor_position.y,
                                    spatial.actor_position.floor,
                                ) == VENORE
                                {
                                    position = Some(spatial.actor_position);
                                }
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
                let frames_seen = if offset == 2 && matches!(passage, Passage::Paid) {
                    dialogue_seen && inventory.is_some() && position.is_some()
                } else {
                    duplicate
                        || dialogue_seen
                        || passage.intent_disposition() != NpcIntentDisposition::Ok
                };
                if result_seen && frames_seen {
                    break;
                }
            }
        }
        client.shutdown().await?;
        Ok((conversations, position.zip(inventory)))
    };
    let (end, result) =
        tokio::time::timeout(Duration::from_secs(30), join_two(serving, driving)).await?;
    let (conversations, arrival) =
        result.map_err(|error: Box<dyn std::error::Error>| format!("{end:?}: {error}"))?;
    let ended = match end {
        ConnectionEnd::AdmittedThenDisconnected(ended)
        | ConnectionEnd::AdmittedThenClosed(ended, _)
        | ConnectionEnd::AdmittedThenControlLost(ended) => ended,
        other => return Err(format!("unexpected travel connection end: {other:?}").into()),
    };
    Ok(TravelExchange {
        conversations,
        arrival,
        ended,
    })
}
