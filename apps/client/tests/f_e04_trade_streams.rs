use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::player_trade::{Intent, panel_text};
use oteryn_protocol_oteryn::{
    self as wire, CommandStatus, MessageType, item_view, player_trade,
    world_spatial_entities::{
        self, EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
    },
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::{num::NonZeroU32, time::Duration};
use tokio::{io::DuplexStream, task::JoinHandle};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[4, 6, 21, 60];

#[test]
fn native_trade_streams_reset_both_client_panels_and_preserve_inventory() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    for result in [
                        player_trade::ResultCode::Completed,
                        player_trade::ResultCode::Cancelled,
                        player_trade::ResultCode::NoRoom,
                    ] {
                        tokio::time::timeout(DEADLINE, replay_transfer(result)).await??;
                    }
                    Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
                })
        })?
        .join()
        .map_err(|_| "native trade replay thread panicked")?
}

async fn replay_transfer(result: player_trade::ResultCode) -> TestResult {
    let sides = [(entity(11), item(2, 10, 3)?), (entity(12), item(2, 20, 5)?)];
    let mut players = Vec::new();
    for (side, (me, own)) in sides.into_iter().enumerate() {
        let (partner, counter) = sides[1 - side];
        let state = player_trade::State {
            trade_id: Some(id(9)),
            partner: Some(partner),
            phase: 2,
            reason: 0,
            own: Some(offer(own)),
            counter: Some(offer(counter)),
            ..Default::default()
        };
        let mut player = Player::admit(me, &state, own).await?;
        while !player.link.player_trade_panel().selected {
            tokio::task::yield_now().await;
        }
        assert_eq!(player.link.player_trade_panel().partner, Some(partner));
        assert_eq!(
            player.link.player_trade_panel().items.inventory.entries,
            [own]
        );
        assert!(player.link.player_trade_choose_item(1));
        assert_eq!(
            player.link.player_trade_panel().offer,
            Some((partner, own.handle.get()))
        );
        let completed = result == player_trade::ResultCode::Completed;
        let cancelled = result == player_trade::ResultCode::Cancelled;
        let disposition = match (side, result) {
            (0, player_trade::ResultCode::Completed | player_trade::ResultCode::NoRoom) => {
                player_trade::ResultCode::Accepted
            }
            (_, code) => code,
        };
        let intent = if cancelled {
            Intent::Cancel
        } else {
            Intent::Accept
        };
        player.link.player_trade_request(intent);
        let bytes = read_frame(&mut player.peer).await?;
        let frame = wire::decode_wire_envelope(&bytes)?;
        let command = frame.client_command(1)?;
        assert_eq!(
            command.command_type,
            player_trade::COMMAND_TYPE_PLAYER_TRADE_INTENT
        );
        assert_eq!(
            player_trade::decode_intent(command.payload).map_err(|error| format!("{error:?}"))?,
            if cancelled {
                player_trade::Intent::Cancel
            } else {
                player_trade::Intent::Accept { trade_id: id(9) }
            }
        );
        assert!(player.link.player_trade_panel().pending);
        write_frame(
            &mut player.peer,
            &wire::encode_command_result(
                1,
                2,
                command.command_id,
                CommandStatus::Accepted,
                &disposition.payload(),
            )?,
        )
        .await?;
        let reason = match result {
            player_trade::ResultCode::Completed => 1,
            player_trade::ResultCode::Cancelled => 2,
            player_trade::ResultCode::NoRoom => 3,
            _ => return Err("unexpected terminal fixture result".into()),
        };
        let terminal = player_trade::State {
            phase: 4,
            reason,
            message: result.message().into(),
            ..state
        };
        player
            .delta(
                3,
                player_trade::STATE_DOMAIN_PLAYER_TRADE,
                &trade_bytes(&terminal)?,
            )
            .await?;
        let received = if completed {
            let received = item(3, counter.item_definition_ref.get(), counter.count.get())?;
            player
                .delta(
                    4,
                    item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    &inventory_bytes(received)?,
                )
                .await?;
            received
        } else {
            own
        };
        loop {
            let panel = player.link.player_trade_panel();
            if panel.state.as_ref() == Some(&terminal)
                && panel.items.inventory.entries == [received]
            {
                assert!(!panel.pending);
                assert_eq!(panel.partner, None);
                assert_eq!(panel.offer, None);
                assert!(!panel.open);
                let text = panel_text(&panel);
                assert!(text.contains("Trade: closed"));
                let backpack_row = format!(
                    "Backpack: item {} x{} (subtype 0)",
                    received.item_definition_ref, received.count
                );
                assert_eq!(text.lines().filter(|line| *line == backpack_row).count(), 1);
                break;
            }
            tokio::task::yield_now().await;
        }
        players.push(player);
    }
    for player in players {
        drop(player.peer);
        player.task.await?;
    }
    Ok(())
}

struct Player {
    link: PlayLink,
    peer: DuplexStream,
    task: JoinHandle<()>,
}

impl Player {
    async fn admit(
        me: EntityRef,
        state: &player_trade::State,
        own: item_view::ItemEntry,
    ) -> TestResult<Self> {
        let (client, mut peer) = tokio::io::duplex(64 << 10);
        let bootstrap = async {
            let frame = read_frame(&mut peer).await?;
            assert_eq!(
                wire::decode_wire_envelope(&frame)?.message_type(),
                MessageType::ClientBootstrap
            );
            write_frame(
                &mut peer,
                &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                    game_session_id: wire::GameSessionId::decode(&me.identity)?,
                    world_id: wire::WorldId::decode(&id(2))?,
                    channel_id: wire::ChannelId::decode(&id(3))?,
                    connection_generation: 1,
                    current_server_sequence: 0,
                    next_command_id: 1,
                    schema_revision: 1,
                    selected_capabilities: CAPS,
                })?,
            )
            .await?;
            let actor_position = wire::world_spatial::ActorPosition {
                x: 100,
                y: 200,
                floor: 0,
            };
            let player = |entity, position| WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity,
                position,
                detail: EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::North,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            };
            let partner = state.partner.ok_or("snapshot trade partner")?;
            let spatial =
                world_spatial_entities::encode_world_spatial_entities_snapshot_with_item_handles(
                    &WorldSpatialEntitiesSnapshot {
                        content_generation: [0x11; 32],
                        actor_position,
                        own_identity: me.identity,
                        entities: vec![
                            player(me, actor_position),
                            player(
                                partner,
                                wire::world_spatial::ActorPosition {
                                    x: actor_position.x + 1,
                                    ..actor_position
                                },
                            ),
                        ],
                    },
                )
                .map_err(|error| format!("{error:?}"))?;
            let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
                .map_err(|error| format!("{error:?}"))?;
            let payloads = [
                (
                    wire::world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    world_spatial_entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    spatial,
                ),
                (
                    wire::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                    wire::world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                    overlay,
                ),
                (
                    item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                    inventory_bytes(own)?,
                ),
                (
                    player_trade::STATE_DOMAIN_PLAYER_TRADE,
                    1,
                    trade_bytes(state)?,
                ),
            ];
            let domains = payloads
                .each_ref()
                .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
                    domain_id: *domain_id,
                    revision: 1,
                    snapshot_type: *snapshot_type,
                    payload,
                });
            for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
                write_frame(&mut peer, &frame).await?;
            }
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
        };
        let (accepted, session) = tokio::join!(
            bootstrap,
            Session::admit(
                client,
                Admission {
                    appearance_items: None,
                    schema_revision: 1,
                    character_id: wire::CharacterId::decode(&me.identity)?,
                    admission_material: b"trade-replay",
                    client_build_id: "e04-trade-replay",
                    supported_capabilities: CAPS,
                    deadline: DEADLINE,
                }
            )
        );
        accepted?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session?, commands, outbox));
        Ok(Self { link, peer, task })
    }

    async fn delta(&mut self, sequence: u64, domain: u32, payload: &[u8]) -> TestResult {
        let frame = wire::encode_state_delta(1, sequence, domain, 1, 2, 1, payload)?;
        write_frame(&mut self.peer, &frame).await?;
        Ok(())
    }
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn entity(marker: u8) -> EntityRef {
    EntityRef {
        identity: id(marker),
        generation: 1,
    }
}

fn item(handle: u64, definition: u32, count: u32) -> TestResult<item_view::ItemEntry> {
    Ok(item_view::ItemEntry {
        appearance_id: 0,
        handle: item_view::ItemHandle::new(handle).ok_or("item handle")?,
        item_definition_ref: NonZeroU32::new(definition).ok_or("item definition")?,
        count: NonZeroU32::new(count).ok_or("item count")?,
        sub_type: 0,
    })
}

fn offer(item: item_view::ItemEntry) -> player_trade::Offer {
    player_trade::Offer {
        definition: item.item_definition_ref.get(),
        count: item.count.get(),
        sub_type: item.sub_type,
        appearance_id: None,
    }
}

fn inventory_bytes(entry: item_view::ItemEntry) -> TestResult<Vec<u8>> {
    Ok(
        item_view::encode_character_inventory(&item_view::CharacterInventory {
            main_backpack: Some(item(1, 30, 1)?),
            entries: vec![entry],
            ..Default::default()
        })
        .map_err(|error| format!("{error:?}"))?,
    )
}

fn trade_bytes(state: &player_trade::State) -> TestResult<Vec<u8>> {
    Ok(player_trade::encode_state(state).map_err(|error| format!("{error:?}"))?)
}
