use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_client_ui::chat::{ChannelTab, panel_text};
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::npc_service::{
    self, NpcConversation, NpcConversationState, NpcOffer, NpcTradeSide, NpcTradeWindow,
};
use oteryn_protocol_oteryn::world_spatial::{self, ActorPosition, WorldSpatialObservation};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::{num::NonZeroU64, path::Path, time::Duration};
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPS: &[u32] = &[3, 7, 81];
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
const RASHID: EntityRef = EntityRef {
    identity: [3; 16],
    generation: 2,
};

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn spatial(position: ActorPosition) -> Vec<u8> {
    world_spatial::encode_world_spatial(&WorldSpatialObservation {
        content_generation: [0x11; 32],
        actor_position: position,
    })
}

async fn serve_join(
    peer: &mut DuplexStream,
    generation: u64,
    at: ActorPosition,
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
    for frame in wire::encode_single_chunk_snapshot(
        generation,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial(at),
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
) -> Result<(Session<DuplexStream>, DuplexStream), Error> {
    let (transport, mut peer) = tokio::io::duplex(64 * 1024);
    let (served, client) = tokio::join!(
        serve_join(&mut peer, generation, at),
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

fn petros_recording(directory: Option<&Path>) -> Result<(Vec<u8>, Vec<u8>, ActorPosition), Error> {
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
    // This replay uses basic spatial visibility. Preserve the destination of the
    // recorded entity-visibility delta when constructing the legacy envelope.
    let arrival =
        wire::world_spatial_entities::decode_world_spatial_entities_delta_with_item_handles(&delta)
            .map_err(|error| format!("{error:?}"))?
            .actor_position;
    Ok((quote, reply, arrival))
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
    let (session, mut peer) = connect(1, PORT).await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let origin = view.scene().view().origin();
    let (link, commands, outbox) = play_channel();
    let run = tokio::spawn(run_session(session, commands, outbox));
    // Crystal 201189f8 data-global/npc/valindara.lua:34.
    let voice = wire::chat::encode_chat_line(&wire::chat::ChatLine::Local {
        speaker: wire::chat::ChatSpeaker {
            identity: [1; 16],
            generation: NonZeroU64::MIN,
        },
        speaker_name: "Valindara".into(),
        mode: wire::chat::ChatSpeechMode::Say,
        text: "I'm eager for a bath in the lake.".into(),
        position: PORT,
    })
    .map_err(|e| format!("{e:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 2, 12, 1, 2, 1, &voice)?,
    )
    .await?;
    until(|| {
        Ok(panel_text(&link.chat_panel()).contains("Valindara: I'm eager for a bath in the lake."))
    })
    .await?;

    let capture = std::env::var_os("E2E_ALL_CAPTURE_DIR");
    let capture = capture.as_deref().map(Path::new);
    let capture = match capture {
        Some(directory) if directory.join("s10-petros-arrival.bin").try_exists()? => {
            Some(directory)
        }
        _ => None,
    };
    let (quote, arrived, destination) = petros_recording(capture)?;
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

    for (sequence, domain, revision, payload) in
        [(4, 7, 2, arrived), (5, 1, 1, spatial(destination))]
    {
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, sequence, domain, revision, revision + 1, 1, &payload)?,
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

    let (replacement, mut peer) = connect(2, ARRIVAL).await?;
    let (link, commands, outbox) = play_channel();
    let run = tokio::spawn(run_session(replacement, commands, outbox));
    let offer = NpcOffer {
        item_definition_ref: 5,
        side: NpcTradeSide::Sell,
        count: 1,
        unit_price: 30_000,
    };
    let window = npc_service::encode_npc_trade_window(&NpcTradeWindow {
        open: Some((RASHID, 10)),
        offers: vec![offer],
        details: vec![],
    })
    .map_err(|e| format!("{e:?}"))?;
    let dialogue = npc_service::encode_npc_conversation(&NpcConversation {
        open: Some((RASHID, NpcConversationState::Open)),
        lines: vec!["Of course, old friend. You can also browse only armor.".into()],
    })
    .map_err(|e| format!("{e:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(2, 2, 7, 1, 2, 1, &dialogue)?,
    )
    .await?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(2, 3, 8, 1, 2, 1, &window)?,
    )
    .await?;
    until(|| Ok(link.npc_shop_panel().live.window.open == Some((RASHID, 10)))).await?;
    assert_eq!(link.npc_dialogue_panel().target, Some(RASHID));
    let shop = link.npc_shop_panel();
    assert_eq!(shop.live.window.offers, [offer]);
    assert_eq!(shop.live.quotes().len(), 1);
    assert_eq!(
        link.chat_panel().console.npc_lines,
        ["Of course, old friend. You can also browse only armor."]
    );
    drop(link);
    drop(peer);
    tokio::time::timeout(TIMEOUT, run).await??;
    Ok(())
}
