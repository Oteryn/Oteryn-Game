use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_client_ui::chat::{ChannelTab, ConsoleDisplay, panel_text};
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::npc_service::{
    self, NpcConversation, NpcConversationState, NpcOffer, NpcTradeSide, NpcTradeWindow,
};
use oteryn_protocol_oteryn::world_spatial::{self, ActorPosition, WorldSpatialObservation};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::{num::NonZeroU64, time::Duration};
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
    // A console that shows levels asks the server for them; this peer answers no such query.
    link.console_display(ConsoleDisplay {
        levels: false,
        ..ConsoleDisplay::default()
    })?;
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

    let quote = npc_service::encode_npc_conversation(&NpcConversation {
        open: Some((PETROS, NpcConversationState::Confirming)),
        lines: vec!["Do you seek a passage to Venore for 60 gold?".into()],
    })
    .map_err(|e| format!("{e:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 3, 7, 1, 2, 1, &quote)?,
    )
    .await?;
    until(|| Ok(link.npc_dialogue_panel().target == Some(PETROS))).await?;
    link.chat_channel_dialog_open();
    link.chat_channel_dialog_select(link.chat_dialog_entries().len() - 1);
    assert!(link.chat_channel_dialog_confirm());
    assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Npc));
    assert_eq!(
        panel_text(&link.chat_panel()),
        "Do you seek a passage to Venore for 60 gold?\n"
    );

    let arrived = npc_service::encode_npc_conversation(&NpcConversation {
        open: None,
        lines: vec!["Set the sails!".into()],
    })
    .map_err(|e| format!("{e:?}"))?;
    for (sequence, domain, revision, payload) in [(4, 7, 2, arrived), (5, 1, 1, spatial(ARRIVAL))] {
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
    // The tab keeps the whole talk, as the NPCs tab of OTClient.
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

#[test]
fn repeated_balance_commands_deliver_two_identical_npc_replies() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(TIMEOUT, repeated_balance_replay()).await
                })?
        })?
        .join()
        .map_err(|_| "NPC balance client thread panicked")?
}

async fn repeated_balance_replay() -> Result<(), Error> {
    let (session, mut peer) = connect(1, PORT).await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let origin = view.scene().view().origin();
    let (link, commands, outbox) = play_channel();
    let run = tokio::spawn(run_session(session, commands, outbox));
    let balance = "Your account balance is 100 gold.";
    let reply = npc_service::encode_npc_conversation(&NpcConversation {
        open: Some((PETROS, NpcConversationState::Open)),
        lines: vec![balance.into()],
    })
    .map_err(|error| format!("{error:?}"))?;
    for command_id in 1..=2 {
        until(|| Ok(link.npc_dialogue_submit(PETROS, "balance"))).await?;
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(command.command_id, command_id);
        assert_eq!(
            command.command_type,
            npc_service::COMMAND_TYPE_NPC_TALK_INTENT
        );
        let intent = npc_service::decode_npc_talk_intent(command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            (intent.npc_actor, intent.text.as_str()),
            (PETROS, "balance")
        );
        if command_id == 2 {
            // The player leaves the tab before the answer, which then brings it back.
            assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Npc));
            link.chat_channel_cycle(true);
            assert_eq!(link.chat_panel().console.current, None);
        }
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                2 * command_id,
                command_id,
                wire::CommandStatus::Accepted,
                &npc_service::encode_npc_intent_result(npc_service::NpcIntentDisposition::Ok),
            )?,
        )
        .await?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                2 * command_id + 1,
                7,
                command_id,
                command_id + 1,
                1,
                &reply,
            )?,
        )
        .await?;
        if command_id == 1 {
            until(|| Ok(link.chat_panel().console.npc_lines == [balance])).await?;
            link.chat_channel_dialog_open();
            link.chat_channel_dialog_select(link.chat_dialog_entries().len() - 1);
            assert!(link.chat_channel_dialog_confirm());
            assert_eq!(link.chat_panel().console.current, Some(ChannelTab::Npc));
            link.chat_channel_cycle(true);
            assert_ne!(link.chat_panel().console.current, Some(ChannelTab::Npc));
            assert!(!link.chat_panel().console.tab_unread(Some(&ChannelTab::Npc)));
        }
    }
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 6, 1, 1, 2, 1, &spatial(ARRIVAL))?,
    )
    .await?;
    until(|| {
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        Ok(view.scene().view().origin().x - origin.x == ARRIVAL.x - PORT.x)
    })
    .await?;
    let chat = link.chat_panel();
    assert_eq!(chat.console.npc_lines, [balance, balance]);
    // Every NPC line selects the tab, as OTClient's `addPrivateText`, so none waits unread.
    assert_eq!(chat.console.current, Some(ChannelTab::Npc));
    assert!(!chat.console.tab_unread(Some(&ChannelTab::Npc)));
    drop(peer);
    run.await?;
    Ok(())
}
