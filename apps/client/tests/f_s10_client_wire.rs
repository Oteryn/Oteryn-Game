use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_client_ui::chat::{ChannelTab, panel_text};
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::npc_service::{self, NpcConversation, NpcTradeSide, NpcTradeWindow};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;
use oteryn_protocol_oteryn::world_spatial_entities::{
    self, EntityKind, EntityRef, WorldSpatialEntitiesDelta, WorldSpatialEntitiesSnapshot,
};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::{path::Path, time::Duration};
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[
    3,
    4,
    6,
    7,
    81,
    wire::trade_details::CAPABILITY_TRADE_DETAILS_V1,
    wire::npc_shop::CAPABILITY_NPC_SHOP_OPTIONS_V1,
    wire::trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1,
];
const TIMEOUT: Duration = Duration::from_secs(5);
const PORT: ActorPosition = ActorPosition {
    x: 32310,
    y: 32210,
    floor: 6,
};
const ARRIVAL: ActorPosition = ActorPosition {
    x: 32954,
    y: 32022,
    floor: 6,
};

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

async fn serve_join(
    peer: &mut DuplexStream,
    generation: u64,
    at: ActorPosition,
    arrival: &WorldSpatialEntitiesDelta,
    departing_npcs: &[EntityRef],
) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: generation,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|e| format!("{e:?}"))?;
    let dialogue = npc_service::encode_npc_conversation(&NpcConversation::default())
        .map_err(|e| format!("{e:?}"))?;
    let shop = npc_service::encode_npc_trade_window(&NpcTradeWindow::default())
        .map_err(|e| format!("{e:?}"))?;
    let rooms = wire::chat::encode_chat_rooms(wire::chat::ChatRoomSet::default());
    let mut own = *arrival
        .update
        .iter()
        .find(|entity| entity.kind == EntityKind::Player)
        .ok_or("recorded Petros player update")?;
    own.position = at;
    let entities = std::iter::once(own)
        .chain(
            departing_npcs
                .iter()
                .map(|npc| world_spatial_entities::WorldSpatialEntity {
                    kind: EntityKind::Npc,
                    entity: *npc,
                    position: ActorPosition { x: at.x + 1, ..at },
                    ..own
                }),
        )
        .collect();
    let spatial = world_spatial_entities::encode_world_spatial_entities_snapshot_with_item_handles(
        &WorldSpatialEntitiesSnapshot {
            content_generation: arrival.content_generation,
            actor_position: at,
            own_identity: own.entity.identity,
            entities,
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        generation,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: world_spatial_entities::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: 7,
                revision: 1,
                snapshot_type: 1,
                payload: &dialogue,
            },
            wire::DomainSnapshot {
                domain_id: 8,
                revision: 1,
                snapshot_type: 1,
                payload: &shop,
            },
            wire::DomainSnapshot {
                domain_id: 12,
                revision: 1,
                snapshot_type: 1,
                payload: &rooms,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn connect(
    generation: u64,
    at: ActorPosition,
    arrival: &WorldSpatialEntitiesDelta,
    departing_npcs: &[EntityRef],
) -> Result<(Session<DuplexStream>, DuplexStream), Error> {
    let (transport, mut peer) = tokio::io::duplex(64 * 1024);
    let (served, client) = tokio::join!(
        serve_join(&mut peer, generation, at, arrival, departing_npcs),
        Session::admit(
            transport,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"s10-npc-wire",
                client_build_id: "s10-npc-wire",
                supported_capabilities: CAPS,
                deadline: TIMEOUT,
            }
        ),
    );
    served?;
    Ok((client?, peer))
}

async fn until(mut condition: impl FnMut() -> Result<bool, Error>) -> Result<(), Error> {
    tokio::time::timeout(TIMEOUT, async {
        while !condition()? {
            tokio::task::yield_now().await;
        }
        Ok::<(), Error>(())
    })
    .await?
}

// Valindara chat captured at the live owner's egress and Rashid dialogue and shop
// captured from the native connection at the scheduled counter.
// Crystal 201189f8 data-global/npc/valindara.lua:31-36.
const VALINDARA_VOICE: &[u8] = &[
    0x08, 0x01, 0x12, 0x10, 0x97, 0xad, 0xcb, 0xa8, 0xac, 0x5d, 0x83, 0x4b, 0x24, 0x18, 0x61, 0x67,
    0xeb, 0x19, 0xa8, 0xd1, 0x18, 0x01, 0x22, 0x09, 0x56, 0x61, 0x6c, 0x69, 0x6e, 0x64, 0x61, 0x72,
    0x61, 0x28, 0x01, 0x3a, 0x3a, 0x49, 0x27, 0x6d, 0x20, 0x69, 0x6e, 0x74, 0x65, 0x72, 0x65, 0x73,
    0x74, 0x65, 0x64, 0x20, 0x69, 0x6e, 0x20, 0x73, 0x68, 0x69, 0x6e, 0x79, 0x20, 0x70, 0x72, 0x65,
    0x63, 0x69, 0x6f, 0x75, 0x73, 0x20, 0x74, 0x68, 0x69, 0x6e, 0x67, 0x73, 0x2c, 0x20, 0x69, 0x66,
    0x20, 0x79, 0x6f, 0x75, 0x20, 0x68, 0x61, 0x76, 0x65, 0x20, 0x73, 0x6f, 0x6d, 0x65, 0x2e, 0x42,
    0x02, 0x08, 0x02,
];
const RASHID_TRADE_DIALOGUE: &[u8] = &[
    0x0a, 0x14, 0x0a, 0x10, 0x7d, 0x26, 0xb3, 0x55, 0x3d, 0x5e, 0x2a, 0x18, 0xc0, 0x83, 0x89, 0x0d,
    0xcf, 0x21, 0x10, 0xf2, 0x10, 0x01, 0x10, 0x01, 0x1a, 0x33, 0x54, 0x61, 0x6b, 0x65, 0x20, 0x61,
    0x6c, 0x6c, 0x20, 0x74, 0x68, 0x65, 0x20, 0x74, 0x69, 0x6d, 0x65, 0x20, 0x79, 0x6f, 0x75, 0x20,
    0x6e, 0x65, 0x65, 0x64, 0x20, 0x74, 0x6f, 0x20, 0x64, 0x65, 0x63, 0x69, 0x64, 0x65, 0x20, 0x77,
    0x68, 0x61, 0x74, 0x20, 0x79, 0x6f, 0x75, 0x20, 0x77, 0x61, 0x6e, 0x74, 0x21,
];
const RASHID_TRADE_WINDOW: &[u8] = &[
    0x0a, 0x14, 0x0a, 0x10, 0x7d, 0x26, 0xb3, 0x55, 0x3d, 0x5e, 0x2a, 0x18, 0xc0, 0x83, 0x89, 0x0d,
    0xcf, 0x21, 0x10, 0xf2, 0x10, 0x01, 0x10, 0xb1, 0xbf, 0xce, 0xf3, 0x8a, 0x95, 0xa7, 0xcc, 0xf7,
    0x01, 0x1a, 0x0b, 0x08, 0x93, 0xe8, 0x01, 0x10, 0x02, 0x18, 0x01, 0x20, 0x96, 0x01, 0x22, 0x0b,
    0x0a, 0x07, 0x62, 0x61, 0x6e, 0x64, 0x61, 0x6e, 0x61, 0x10, 0x01,
];

// Raw payloads from the PostgreSQL Petros dispatch case's native connection.
const PETROS_QUOTE: &[u8] = &[
    0x0a, 0x14, 0x0a, 0x10, 0x97, 0xad, 0xcb, 0xa8, 0xac, 0x5d, 0x83, 0x4b, 0x24, 0x18, 0x61, 0x67,
    0xeb, 0x19, 0xa8, 0xd1, 0x10, 0x01, 0x10, 0x02, 0x1a, 0x2c, 0x44, 0x6f, 0x20, 0x79, 0x6f, 0x75,
    0x20, 0x73, 0x65, 0x65, 0x6b, 0x20, 0x61, 0x20, 0x70, 0x61, 0x73, 0x73, 0x61, 0x67, 0x65, 0x20,
    0x74, 0x6f, 0x20, 0x56, 0x65, 0x6e, 0x6f, 0x72, 0x65, 0x20, 0x66, 0x6f, 0x72, 0x20, 0x36, 0x30,
    0x20, 0x67, 0x6f, 0x6c, 0x64, 0x3f,
];
const PETROS_DEPARTURE: &[u8] = &[
    0x1a, 0x0e, 0x53, 0x65, 0x74, 0x20, 0x74, 0x68, 0x65, 0x20, 0x73, 0x61, 0x69, 0x6c, 0x73, 0x21,
];
const PETROS_DESTINATION: &[u8] = &[
    0x0a, 0x20, 0x51, 0x22, 0xeb, 0xb7, 0x9f, 0x74, 0x45, 0xcd, 0xfc, 0xf0, 0xab, 0xc3, 0xd4, 0x3a,
    0xa2, 0x9b, 0xef, 0x08, 0xfb, 0xc0, 0x0b, 0x45, 0x46, 0x91, 0x6b, 0xd3, 0xa3, 0x93, 0x8d, 0xcf,
    0x32, 0xbf, 0x12, 0x0a, 0x08, 0xf4, 0x82, 0x04, 0x10, 0xac, 0xf4, 0x03, 0x18, 0x0c, 0x22, 0x26,
    0x08, 0x01, 0x12, 0x10, 0x34, 0x3a, 0xde, 0x02, 0x83, 0x5b, 0x9c, 0x63, 0x1d, 0x3f, 0xff, 0xc2,
    0xf3, 0xe1, 0x25, 0xd6, 0x18, 0x01, 0x22, 0x0a, 0x08, 0xf4, 0x82, 0x04, 0x10, 0xac, 0xf4, 0x03,
    0x18, 0x0c, 0x28, 0x03, 0x38, 0x64, 0x2a, 0x14, 0x0a, 0x10, 0x97, 0xad, 0xcb, 0xa8, 0xac, 0x5d,
    0x83, 0x4b, 0x24, 0x18, 0x61, 0x67, 0xeb, 0x19, 0xa8, 0xd1, 0x10, 0x01,
];

fn petros_recording(directory: Option<&Path>) -> Result<[Vec<u8>; 3], Error> {
    let read = |name: &str, recorded: &[u8]| -> Result<Vec<u8>, Error> {
        if let Some(directory) = directory {
            Ok(std::fs::read(directory.join(name))?)
        } else {
            Ok(recorded.to_vec())
        }
    };
    let quote = read("s10-petros-1-dialogue.bin", PETROS_QUOTE)?;
    let reply = read("s10-petros-2-dialogue.bin", PETROS_DEPARTURE)?;
    let delta = read("s10-petros-arrival.bin", PETROS_DESTINATION)?;
    Ok([quote, reply, delta])
}

#[test]
fn npc_voice_travel_and_rashid_service_reach_the_native_view_across_connections()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(replay())
        })?
        .join()
        .map_err(|_| "S10 client thread panicked")?
}

async fn replay() -> Result<(), Error> {
    let capture = std::env::var_os("E2E_ALL_CAPTURE_DIR");
    let capture = capture.as_deref().map(Path::new);
    let capture = match capture {
        Some(directory) if directory.join("s10-petros-arrival.bin").try_exists()? => {
            Some(directory)
        }
        _ => None,
    };
    let [quote, arrived, spatial_delta] = petros_recording(capture)?;
    let arrival = world_spatial_entities::decode_world_spatial_entities_delta_with_item_handles(
        &spatial_delta,
    )
    .map_err(|error| format!("{error:?}"))?;
    assert_eq!(arrival.actor_position, ARRIVAL);
    let (session, mut peer) = connect(1, PORT, &arrival, &arrival.leave).await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let origin = view.scene().view().origin();
    let (link, commands, outbox) = play_channel();
    let run = tokio::spawn(run_session(session, commands, outbox));
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 2, 12, 1, 2, 1, VALINDARA_VOICE)?,
    )
    .await?;
    until(|| {
        Ok(panel_text(&link.chat_panel())
            .contains("Valindara: I'm interested in shiny precious things, if you have some."))
    })
    .await?;

    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 3, 7, 1, 2, 1, &quote)?,
    )
    .await?;
    until(|| Ok(link.npc_dialogue_panel().open)).await?;
    link.chat_channel_dialog_open();
    link.chat_channel_dialog_select(link.chat_dialog_entries().len() - 1);
    assert!(link.chat_channel_dialog_confirm());
    assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Npc));
    assert_eq!(
        panel_text(&link.chat_panel()),
        "Do you seek a passage to Venore for 60 gold?\n"
    );

    for (sequence, domain, revision, kind, payload) in [
        (4, 7, 2, 1, arrived),
        (
            5,
            1,
            1,
            world_spatial_entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            spatial_delta,
        ),
    ] {
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, sequence, domain, revision, revision + 1, kind, &payload)?,
        )
        .await?;
    }
    until(|| {
        view.tick(&link).map_err(|e| format!("{e:?}"))?;
        let at = view.scene().view().origin();
        Ok(at.x - origin.x == ARRIVAL.x - PORT.x && at.y - origin.y == ARRIVAL.y - PORT.y)
    })
    .await?;
    assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Npc));
    assert_eq!(panel_text(&link.chat_panel()), "Set the sails!\n");
    assert_eq!(link.npc_dialogue_panel().target, None);
    drop(link);
    drop(peer);
    tokio::time::timeout(TIMEOUT, run).await??;

    let (replacement, mut peer) = connect(2, arrival.actor_position, &arrival, &[]).await?;
    assert_eq!(
        replacement.join_snapshot().world_spatial.actor_position,
        ARRIVAL
    );
    let (link, commands, outbox) = play_channel();
    let run = tokio::spawn(run_session(replacement, commands, outbox));
    let expected_window =
        npc_service::decode_npc_trade_window_selected(RASHID_TRADE_WINDOW, true, true)
            .map_err(|error| format!("{error:?}"))?;
    let (actor, revision) = expected_window.open.ok_or("recorded Rashid trade window")?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(2, 2, 7, 1, 2, 1, RASHID_TRADE_DIALOGUE)?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(2, 3, 8, 1, 2, 1, RASHID_TRADE_WINDOW)?,
    )
    .await?;
    until(|| Ok(link.npc_shop_panel().live.window.open.is_some())).await?;
    assert_eq!(link.npc_dialogue_panel().target, Some(actor));
    let shop = link.npc_shop_panel();
    assert_eq!(shop.live.window, expected_window);
    assert_eq!(shop.live.window.offers.len(), 1);
    let offer = shop.live.window.offers[0];
    assert_eq!(
        (offer.side, offer.count, offer.unit_price),
        (NpcTradeSide::Sell, 1, 150)
    );
    let quotes = shop.live.quotes();
    assert_eq!(quotes.len(), 1);
    let quote = quotes[0];
    assert_eq!(
        (quote.npc, quote.revision, quote.offer_index),
        (actor, revision, 0)
    );
    assert_eq!(
        (quote.item, quote.side, quote.count, quote.price),
        (offer.item_definition_ref, NpcTradeSide::Sell, 1, 150)
    );
    link.chat_channel_dialog_open();
    link.chat_channel_dialog_select(link.chat_dialog_entries().len() - 1);
    assert!(link.chat_channel_dialog_confirm());
    assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Npc));
    assert_eq!(
        panel_text(&link.chat_panel()),
        "Take all the time you need to decide what you want!\n"
    );
    drop(link);
    drop(peer);
    tokio::time::timeout(TIMEOUT, run).await??;
    Ok(())
}
