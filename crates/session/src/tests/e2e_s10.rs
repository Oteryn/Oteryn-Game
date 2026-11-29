//! S10 client replay: Rashid's weekday shop conversation and trade window reach the client as
//! `STATE_DOMAIN_NPC_CONVERSATION` / `STATE_DOMAIN_NPC_TRADE_WINDOW` deltas, consumed by
//! `Session::apply_state_delta` (`domain_dispatch.rs`) and exposed as
//! `SessionEvent::NpcConversation` / `SessionEvent::NpcTradeWindow`.
use super::*;
use crate::tests::npc_conversation_replay::{built, built_window, replay};
use oteryn_protocol_oteryn::npc_service;

const NPC: [u8; 16] = [0x10; 16];

#[test]
#[ignore = "requires a fresh S10 node boot capture"]
fn e2e_s10_rashid_shop_conversation_and_window_replay() -> Result<(), BoxError> {
    let dir = std::env::var_os("E2E_ALL_CAPTURE_DIR")
        .filter(|dir| !dir.is_empty())
        .ok_or("S10 live replay requires E2E_ALL_CAPTURE_DIR")?;
    replay_native(std::path::Path::new(&dir))
}

#[test]
fn s10_rashid_shop_conversation_and_window_protocol_fixture() -> Result<(), BoxError> {
    let frames = {
        let open = Some((NPC, 2));
        let window = npc_service::NpcTradeWindow {
            details: Vec::new(),
            open: Some((
                EntityRef {
                    identity: NPC,
                    generation: 2,
                },
                9,
            )),
            offers: vec![npc_service::NpcOffer {
                item_definition_ref: 7,
                side: NpcTradeSide::Buy,
                count: 1,
                unit_price: 15,
            }],
        };
        vec![
            built("hi", (21, 0), open, &["Welcome. Ask to {trade}."])?,
            built("trade", (23, 1), open, &["Here are my wares."])?,
            built_window("trade", (24, 0), (NPC, 2), &window)?,
        ]
    };
    assert!(
        frames
            .iter()
            .any(|frame| frame.domain == npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW),
        "S10 replay lacks the shop window frame"
    );
    replay("s10", frames)
}

fn replay_native(dir: &std::path::Path) -> Result<(), BoxError> {
    let expected = crate::tests::npc_conversation_replay::captured("s10", dir)?;
    assert_eq!(
        expected
            .iter()
            .map(|frame| (frame.step.as_str(), frame.domain))
            .collect::<Vec<_>>(),
        [
            ("hi", npc_service::STATE_DOMAIN_NPC_CONVERSATION),
            ("trade", npc_service::STATE_DOMAIN_NPC_CONVERSATION),
            ("trade", npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW),
        ]
    );
    assert!(
        expected
            .windows(2)
            .all(|frames| frames[0].sequence < frames[1].sequence)
    );
    let identity = std::fs::read_to_string(dir.join("s10-session.txt"))?;
    let bytes = std::fs::read(dir.join("s10-native.bin"))?;
    let mut remaining = bytes.as_slice();
    let mut trace = Vec::new();
    let mut commands = Vec::new();
    while !remaining.is_empty() {
        let (header, tail) = remaining
            .split_at_checked(5)
            .ok_or("S10 short capture header")?;
        let inbound = match header[0] {
            0 => false,
            1 => true,
            _ => return Err("S10 invalid capture direction".into()),
        };
        let length = FrameLength::from_prefix(&header[1..])?.get() as usize;
        let (frame, rest) = tail
            .split_at_checked(length)
            .ok_or("S10 short capture frame")?;
        remaining = rest;
        if !inbound {
            let envelope = decode_wire_envelope(frame)?;
            if envelope.message_type() == MessageType::ClientCommand {
                let command = envelope.client_command(envelope.connection_generation())?;
                commands.push((command.command_type, command.payload.to_vec()));
            }
        }
        trace.push((inbound, frame.to_vec()));
    }
    assert!(trace.len() > 3, "S10 native capture is empty");
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        block_on(async move {
            let (client, mut peer) = tokio::io::duplex(64 * 1024);
            let peer = tokio::spawn(async move {
                // Replay through Session::admit with a local grant. This message is the replay
                // transport's input and is never used as evidence of what the server sent.
                let bootstrap = read_frame(&mut peer).await?;
                decode_wire_envelope(&bootstrap)?.client_bootstrap()?;
                for (inbound, frame) in trace {
                    if inbound {
                        write_frame(&mut peer, &frame).await?;
                    } else if read_frame(&mut peer).await? != frame {
                        return Err::<(), BoxError>("S10 replay sent different session bytes".into());
                    }
                }
                Ok(())
            });
            let mut session = Session::admit(client, admission_with(CLIENT_SUPPORTED_CAPABILITIES)?).await?;
            let session_id = session.join_snapshot().game_session_id;
            let details = session.is_selected(oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
            let hex = session_id.as_bytes().iter().map(|value| format!("{value:02x}")).collect::<String>();
            let declared = identity.trim().replace('-', "");
            assert_eq!(declared, format!("session={hex} trade_details={details}"));
            let mut text = Vec::new();
            let mut logged_out = false;
            for (command, payload) in commands {
                assert!(!logged_out, "S10 native command after logout");
                match command {
                    oteryn_protocol_oteryn::world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
                        assert!(text.is_empty(), "S10 native movement after dialogue");
                        let step = oteryn_protocol_oteryn::world_spatial::decode_step_intent(&payload)
                            .map_err(|error| format!("{error:?}"))?;
                        session.step(step).await?;
                    }
                    npc_service::COMMAND_TYPE_NPC_TALK_INTENT => {
                        let intent = npc_service::decode_npc_talk_intent(&payload)
                            .map_err(|error| format!("{error:?}"))?;
                        text.push(intent.text);
                        let reply = session.gated_command(
                            npc_service::CAPABILITY_NPC_SERVICE_V1,
                            command,
                            &payload,
                        ).await?;
                        assert_eq!(reply.status, CommandStatus::Accepted);
                    }
                    oteryn_protocol_oteryn::logout::COMMAND_TYPE_LOGOUT_INTENT => {
                        let reply = session.logout().await?;
                        assert_eq!(reply.result, Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted));
                        logged_out = true;
                    }
                    _ => return Err(format!("S10 unexpected native command {command}").into()),
                }
            }
            assert_eq!(text, ["hi", "trade"]);
            assert!(logged_out, "S10 native capture lacks logout");
            let observed = session.take_events();
            for frame in expected {
                match frame.domain {
                    npc_service::STATE_DOMAIN_NPC_CONVERSATION => {
                        let event = observed.iter().find_map(|event| match event {
                            SessionEvent::NpcConversation(delta) if delta.server_sequence == frame.sequence => Some(delta),
                            _ => None,
                        }).ok_or("S10 native conversation event missing")?;
                        let live = npc_service::decode_npc_conversation(&frame.payload)
                            .map_err(|error| format!("{error:?}"))?;
                        assert_eq!((event.base_revision, event.new_revision), (frame.base, frame.new));
                        assert_eq!(event.value, live);
                        assert_eq!(event.value.lines, frame.lines);
                        assert_eq!(event.value.open.map(|(npc, _)| (npc.identity, npc.generation)), frame.npc);
                    }
                    npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW => {
                        let event = observed.iter().find_map(|event| match event {
                            SessionEvent::NpcTradeWindow(delta) if delta.server_sequence == frame.sequence => Some(delta),
                            _ => None,
                        }).ok_or("S10 native shop window event missing")?;
                        let live = npc_service::decode_npc_trade_window_for(&frame.payload, details)
                            .map_err(|error| format!("{error:?}"))?;
                        assert_eq!((event.base_revision, event.new_revision), (frame.base, frame.new));
                        assert_eq!(event.value, live);
                        assert_eq!(event.value.open.map(|(npc, _)| (npc.identity, npc.generation)), frame.npc);
                        assert!(!event.value.offers.is_empty());
                    }
                    _ => unreachable!("S10 expected domain list already checked"),
                }
            }
            peer.await??;
            Ok::<(), BoxError>(())
        })?
    })?.join().map_err(|_| "S10 native replay thread panicked")?
}
