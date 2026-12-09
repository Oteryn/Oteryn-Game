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
const PETROS: EntityRef = EntityRef {
    identity: [2; 16],
    generation: 1,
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

fn petros_fixture() -> Result<(Vec<u8>, Vec<u8>, ActorPosition), Error> {
    let quote = npc_service::encode_npc_conversation(&NpcConversation {
        open: Some((PETROS, NpcConversationState::Confirming)),
        lines: vec!["Do you seek a passage to Venore for 60 gold?".into()],
    })
    .map_err(|e| format!("{e:?}"))?;
    let arrived = npc_service::encode_npc_conversation(&NpcConversation {
        open: None,
        lines: vec!["Set the sails!".into()],
    })
    .map_err(|e| format!("{e:?}"))?;
    Ok((quote, arrived, ARRIVAL))
}

/// The dispatch Petros case records native payloads in E2E_ALL_CAPTURE_DIR. Its
/// spatial delta uses entity visibility, while this replay negotiates basic spatial
/// visibility. Preserve the recorded destination when re-framing that observation.
fn petros_recording(directory: &Path) -> Result<(Vec<u8>, Vec<u8>, ActorPosition), Error> {
    let quote = std::fs::read(directory.join("s10-petros-1-dialogue.bin"))?;
    let reply = std::fs::read(directory.join("s10-petros-2-dialogue.bin"))?;
    let delta = std::fs::read(directory.join("s10-petros-arrival.bin"))?;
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
                .block_on(replay)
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
    let (quote, arrived, destination) = if let Some(directory) = &capture {
        let directory = Path::new(directory);
        if directory.join("s10-petros-arrival.bin").try_exists()? {
            petros_recording(directory)?
        } else {
            petros_fixture()?
        }
    } else {
        petros_fixture()?
    };
    for (sequence, domain, revision, payload) in [
        (3, 7, 1, quote),
        (4, 7, 2, arrived),
        (5, 1, 1, spatial(destination)),
    ] {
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
    link.chat_channel_dialog_open();
    link.chat_channel_dialog_select(link.chat_dialog_entries().len() - 1);
    assert!(link.chat_channel_dialog_confirm());
    assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Npc));
    assert_eq!(
        panel_text(&link.chat_panel()),
        "Do you seek a passage to Venore for 60 gold?\nSet the sails!\n"
    );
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
