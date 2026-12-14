use oteryn_client::play::{play_channel, run_session};
use oteryn_protocol_oteryn::{
    self as wire, item_view, npc_service, world_spatial_entities as spatial,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const DEADLINE: Duration = Duration::from_secs(5);
const SHOP: spatial::EntityRef = spatial::EntityRef {
    identity: [b'S'; 16],
    generation: 1,
};
const BANK: spatial::EntityRef = spatial::EntityRef {
    identity: [b'B'; 16],
    generation: 1,
};
const CAPABILITIES: [u32; 3] = [
    npc_service::CAPABILITY_NPC_SERVICE_V1,
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
];

// Frozen protocol field payloads. Envelopes add the fixture's connection sequence.
const SHOP_OPEN: &[u8] =
    b"\x0a\x14\x0a\x10SSSSSSSSSSSSSSSS\x10\x01\x10\x01\x1a\x12Here are my wares.";
const QUOTES: &[u8] =
    b"\x0a\x14\x0a\x10SSSSSSSSSSSSSSSS\x10\x01\x10\x07\x1a\x08\x08\x2a\x10\x01\x18\x01\x20\x05";
const BANK_GREETING: &[u8] = b"\x0a\x14\x0a\x10BBBBBBBBBBBBBBBB\x10\x01\x10\x01\x1a\x08Welcome.";
const BANK_PROMPT: &[u8] =
    b"\x0a\x14\x0a\x10BBBBBBBBBBBBBBBB\x10\x01\x10\x01\x1a\x1fDo you want to deposit 20 gold?";
const BANK_RECEIPT: &[u8] =
    b"\x0a\x14\x0a\x10BBBBBBBBBBBBBBBB\x10\x01\x10\x01\x1a\x1bYou have deposited 20 gold.";
const BEFORE: &[u8] = b"\x0a\x06\x08\x01\x10\x07\x18\x01\x12\x06\x08\x02\x10\x03\x18\x64";
const PURCHASED: &[u8] = b"\x0a\x06\x08\x01\x10\x07\x18\x01\x12\x06\x08\x02\x10\x03\x18\x55\x12\x06\x08\x03\x10\x2a\x18\x03";
const DEPOSITED: &[u8] = b"\x0a\x06\x08\x01\x10\x07\x18\x01\x12\x06\x08\x02\x10\x03\x18\x41\x12\x06\x08\x03\x10\x2a\x18\x03";

#[test]
fn replayed_purchase_and_bank_dialogue_update_inventory_and_show_refusal_text() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                let (client, mut peer) = tokio::io::duplex(64 << 10);
                let (served, session) = tokio::join!(
                    admission_frames(&mut peer),
                    Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: wire::CharacterId::decode(&id(4))?,
                            admission_material: b"e01-replay",
                            client_build_id: "e01-replay",
                            supported_capabilities: &CAPABILITIES,
                            deadline: DEADLINE,
                        }
                    )
                );
                served?;
                let (link, commands, outbox) = play_channel();
                let session_task = tokio::spawn(run_session(session?, commands, outbox));
                tokio::time::timeout(DEADLINE, async {
                    delta(&mut peer, 2, 7, 1, SHOP_OPEN).await?;
                    delta(&mut peer, 3, 8, 1, QUOTES).await?;
                    wait_for(|| link.npc_shop_panel().live.quotes().len() == 1).await;
                    let panel = link.npc_shop_panel();
                    let quote = *panel.live.quotes().first().ok_or("meat quote")?;
                    assert_eq!((quote.item, quote.price, quote.count), (42, 5, 1));
                    assert_eq!(carried(&link), [(3, 100)]);
                    link.npc_trade_request(quote, 3);
                    expect_buy(&mut peer, 1, 3).await?;
                    reply(&mut peer, 4, 1, b"\x08\x01").await?;
                    delta(&mut peer, 5, 9, 1, PURCHASED).await?;
                    wait_for(|| carried(&link) == [(3, 85), (42, 3)]).await;
                    assert_eq!(link.npc_shop_panel().live.feedback, "Completed");

                    link.npc_trade_request(quote, 20);
                    expect_buy(&mut peer, 2, 20).await?;
                    reply(&mut peer, 6, 2, b"\x08\x03").await?;
                    wait_for(|| !link.npc_shop_panel().live.is_pending()).await;
                    assert_eq!(
                        link.npc_shop_panel().live.feedback,
                        "NPC shop refused: no open conversation\nTrade refused: Start a conversation with the NPC first",
                    );
                    assert_eq!(carried(&link), [(3, 85), (42, 3)]);

                    assert!(link.npc_dialogue_submit(BANK, "hi"));
                    expect_talk(&mut peer, 3, "hi").await?;
                    reply(&mut peer, 7, 3, b"\x08\x01").await?;
                    delta(&mut peer, 8, 7, 2, BANK_GREETING).await?;
                    wait_for(|| link.npc_dialogue_panel().lines == ["Welcome."]).await;
                    assert!(link.npc_dialogue_submit(BANK, "deposit 20"));
                    expect_talk(&mut peer, 4, "deposit 20").await?;
                    reply(&mut peer, 9, 4, b"\x08\x01").await?;
                    delta(&mut peer, 10, 7, 3, BANK_PROMPT).await?;
                    wait_for(|| {
                        link.npc_dialogue_panel().lines == ["Do you want to deposit 20 gold?"]
                    })
                    .await;
                    assert_eq!(carried(&link), [(3, 85), (42, 3)]);
                    assert!(link.npc_dialogue_reply(BANK, &link.npc_dialogue_panel().lines, "yes"));
                    expect_talk(&mut peer, 5, "yes").await?;
                    reply(&mut peer, 11, 5, b"\x08\x01").await?;
                    delta(&mut peer, 12, 7, 4, BANK_RECEIPT).await?;
                    delta(&mut peer, 13, 9, 2, DEPOSITED).await?;
                    wait_for(|| carried(&link) == [(3, 65), (42, 3)]).await;
                    assert_eq!(
                        link.npc_dialogue_panel().lines,
                        ["You have deposited 20 gold."]
                    );

                    assert!(link.npc_dialogue_submit(BANK, "withdraw 1"));
                    expect_talk(&mut peer, 6, "withdraw 1").await?;
                    reply(&mut peer, 14, 6, b"\x08\x02").await?;
                    wait_for(|| {
                        link.npc_dialogue_panel().feedback.as_deref()
                            == Some("Talk refused: Move closer to the NPC")
                    })
                    .await;
                    assert_eq!(carried(&link), [(3, 65), (42, 3)]);
                    Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                })
                .await??;
                drop(link);
                tokio::time::timeout(DEADLINE, session_task).await??;
                Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
            })
        })?
        .join()
        .map_err(|_| "E01 client replay thread panicked")?
}

async fn wait_for(condition: impl Fn() -> bool) {
    while !condition() {
        tokio::task::yield_now().await;
    }
}

fn carried(link: &oteryn_client::play::PlayLink) -> Vec<(u32, u32)> {
    link.inventory_panel()
        .rows()
        .iter()
        .filter(|item| item.handle.get() != 1)
        .map(|item| (item.item_definition_ref.get(), item.count.get()))
        .collect()
}

async fn expect_buy(peer: &mut DuplexStream, id: u64, quantity: u32) -> TestResult {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type),
        (id, npc_service::COMMAND_TYPE_NPC_TRADE_INTENT)
    );
    assert_eq!(
        npc_service::decode_npc_trade_intent(command.payload)
            .map_err(|error| format!("{error:?}"))?,
        npc_service::NpcTradeIntent {
            npc_actor: SHOP,
            catalogue_revision: 7,
            offer_index: 0,
            side: npc_service::NpcTradeSide::Buy,
            quantity,
            expected_unit_price: 5,
        },
    );
    Ok(())
}

async fn expect_talk(peer: &mut DuplexStream, id: u64, text: &str) -> TestResult {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type),
        (id, npc_service::COMMAND_TYPE_NPC_TALK_INTENT)
    );
    assert_eq!(
        npc_service::decode_npc_talk_intent(command.payload)
            .map_err(|error| format!("{error:?}"))?,
        npc_service::NpcTalkIntent {
            npc_actor: BANK,
            text: text.into()
        },
    );
    Ok(())
}

async fn reply(peer: &mut DuplexStream, sequence: u64, command: u64, payload: &[u8]) -> TestResult {
    write_frame(
        peer,
        &wire::encode_command_result(1, sequence, command, wire::CommandStatus::Accepted, payload)?,
    )
    .await?;
    Ok(())
}

async fn delta(
    peer: &mut DuplexStream,
    sequence: u64,
    domain: u32,
    base: u64,
    payload: &[u8],
) -> TestResult {
    write_frame(
        peer,
        &wire::encode_state_delta(1, sequence, domain, base, base + 1, 1, payload)?,
    )
    .await?;
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut value = [marker; 16];
    value[6] = 0x70;
    value[8] = 0x80;
    value
}

async fn admission_frames(peer: &mut DuplexStream) -> TestResult {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: &CAPABILITIES,
        })?,
    )
    .await?;
    let position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 7,
    };
    let own = id(5);
    let room =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: position,
            own_identity: own,
            entities: vec![spatial::WorldSpatialEntity {
                entity: spatial::EntityRef {
                    identity: own,
                    generation: 1,
                },
                kind: spatial::EntityKind::Player,
                position,
                detail: spatial::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                display_name: None,
                motion: None,
            }],
        })
        .map_err(|error| format!("{error:?}"))?;
    let empty_overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &room,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &empty_overlay,
            },
            wire::DomainSnapshot {
                domain_id: 7,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
            wire::DomainSnapshot {
                domain_id: 8,
                revision: 1,
                snapshot_type: 1,
                payload: &[],
            },
            wire::DomainSnapshot {
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: BEFORE,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}
