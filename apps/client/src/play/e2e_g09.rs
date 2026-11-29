//! Replay the real pocket-watch reply through the native inventory action and chat.
use super::{PlayView, play_channel, session_initialize, session_stepper::publish};
use oteryn_protocol_oteryn as wire;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[ignore = "requires fresh node-boot G09 capture"]
#[test]
fn e2e_g09_live_watch_use_reaches_native_chat() -> Result<(), Error> {
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing G09 capture directory")?;
    let root = std::path::Path::new(&root);
    let bytes = std::fs::read(root.join("g09-wire.bin"))?;
    let sent = std::fs::read(root.join("g09-command.bin"))?;
    let meta: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("g09-watch.json"))?)?;
    let run = root
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .filter(|name| name.starts_with("captures."))
        .ok_or("G09 capture directory lacks a fresh runner identity")?;
    assert_eq!(meta["run"].as_str(), Some(run));
    let wire_sha256: [u8; 32] = serde_json::from_value(meta["wire_sha256"].clone())?;
    let command_sha256: [u8; 32] = serde_json::from_value(meta["command_sha256"].clone())?;
    assert_eq!(wire_sha256, <[u8; 32]>::from(Sha256::digest(&bytes)));
    assert_eq!(command_sha256, <[u8; 32]>::from(Sha256::digest(&sent)));
    let boundary = usize::try_from(
        meta["before_command"]
            .as_u64()
            .ok_or("G09 boundary absent")?,
    )?;
    assert!((1..bytes.len()).contains(&boundary));
    let character: [u8; 16] = serde_json::from_value(meta["character"].clone())?;
    let session_id: [u8; 16] = serde_json::from_value(meta["session"].clone())?;
    let command_id = meta["command"].as_u64().ok_or("G09 command ID absent")?;
    let watch = meta["watch_definition"]
        .as_u64()
        .ok_or("G09 definition absent")?;
    let expected_handle = meta["handle"].as_u64().ok_or("G09 handle absent")?;
    let minute = (meta["utc_ms"].as_u64().ok_or("G09 timestamp absent")? / 2500) % 1440;
    let expected = format!("The time is {}:{:02}.", minute / 60, minute % 60);

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(15), async {
                let mut last_sequence = None;
                let mut generation = None;
                for mut part in [&bytes[..boundary], &bytes[boundary..]] {
                    while !part.is_empty() {
                        let frame = oteryn_session::read_frame(&mut part).await?;
                        let envelope = wire::decode_wire_envelope(&frame)?;
                        let sequence = envelope.server_sequence();
                        if sequence == 0 {
                            continue;
                        }
                        assert_eq!(
                            *generation.get_or_insert(envelope.connection_generation()),
                            envelope.connection_generation(),
                        );
                        if let Some(previous) = last_sequence {
                            assert_eq!(sequence, previous + 1);
                        }
                        last_sequence = Some(sequence);
                    }
                }
                let last_sequence = last_sequence.ok_or("G09 capture lacked sequenced frames")?;
                let (transport, mut peer) = tokio::io::duplex(256 * 1024);
                let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
                let peer = tokio::spawn(async move {
                    let bootstrap = oteryn_session::read_frame(&mut peer).await?;
                    assert_eq!(
                        wire::decode_wire_envelope(&bootstrap)?.message_type(),
                        wire::MessageType::ClientBootstrap
                    );
                    peer.write_all(&bytes[..boundary]).await?;
                    let mut sent_frames = sent.as_slice();
                    let mut captured_command = None;
                    while !sent_frames.is_empty() {
                        let frame = oteryn_session::read_frame(&mut sent_frames).await?;
                        let envelope = wire::decode_wire_envelope(&frame)?;
                        if envelope.message_type() == wire::MessageType::LivenessAck {
                            continue;
                        }
                        assert_eq!(envelope.message_type(), wire::MessageType::ClientCommand);
                        assert!(captured_command.replace(frame).is_none());
                    }
                    let captured_command =
                        captured_command.ok_or("G09 capture lacked a command")?;
                    loop {
                        let frame = oteryn_session::read_frame(&mut peer).await?;
                        let envelope = wire::decode_wire_envelope(&frame)?;
                        if envelope.message_type() == wire::MessageType::LivenessAck {
                            continue;
                        }
                        assert_eq!(frame, captured_command);
                        assert_eq!(Some(envelope.connection_generation()), generation);
                        let command = envelope.client_command(envelope.connection_generation())?;
                        assert_eq!(command.command_id, command_id);
                        assert_eq!(
                            command.command_type,
                            wire::world_object::COMMAND_TYPE_USE_INTENT
                        );
                        assert_eq!(
                            command.payload,
                            wire::world_object::encode_use_item_intent(expected_handle.try_into()?)
                        );
                        break;
                    }
                    peer.write_all(&bytes[boundary..]).await?;
                    done_rx.await?;
                    Ok::<(), Error>(())
                });
                let mut session = oteryn_session::Session::admit(
                    transport,
                    oteryn_session::Admission {
                        appearance_items: None,
                        schema_revision: 1,
                        character_id: wire::CharacterId::decode(&character)?,
                        // The offline peer consumes the bootstrap and plays back the actual acceptance.
                        admission_material: b"offline replay",
                        client_build_id: "oteryn-dev-client/world-qualification",
                        supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                        deadline: Duration::from_secs(5),
                    },
                )
                .await?;
                assert_eq!(
                    session.join_snapshot().game_session_id.as_bytes(),
                    &session_id
                );
                let mut view = PlayView::from_join(session.join_snapshot())?;
                view.set_live_map(&session.world_map_snapshot().ok_or("G09 map absent")?)?;
                let (link, mut commands, outbox) = play_channel();
                // Run the same initialization, context command handler, and publication
                // used by the play task. The recording starts at the admitted watch action.
                session_initialize::initialize(&session, &outbox)?;
                let mut held = Vec::new();
                publish(&mut session, &outbox, &mut held);
                use oteryn_client_ui::chat::ConsoleTab;
                link.chat_console_tab(ConsoleTab::Private);
                assert_eq!(link.chat_panel().console.tab, ConsoleTab::Private);
                let inventory = link.inventory_panel();
                let rows = inventory.rows();
                let mut watches = rows
                    .iter()
                    .filter(|row| u64::from(row.item_definition_ref.get()) == watch);
                let row = *watches.next().ok_or("G09 native inventory watch absent")?;
                assert!(watches.next().is_none());
                assert_eq!(row.handle.get(), expected_handle);
                assert_eq!(row.count.get(), 1);
                assert!(
                    !oteryn_client_ui::chat::panel_text(&link.chat_panel()).contains("The time is")
                );
                use oteryn_client_ui::world_interaction::menu::{Action, Menu, Target};
                let menu = Menu::new(Target::Item(row.handle), true, false).with_targeting(true);
                assert!(view.world_context_choose(&link, &menu, Action::Use));
                let Some(crate::combat_input::PlayCommand::WorldContext(command)) =
                    commands.recv().await
                else {
                    return Err("G09 native Use did not queue its world context command".into());
                };
                outbox.world_context_run(&mut session, &command).await?;
                loop {
                    publish(&mut session, &outbox, &mut held);
                    view.tick(&link)
                        .map_err(|end| format!("G09 native play ended: {end:?}"))?;
                    if session.last_server_sequence() == last_sequence {
                        let panel = link.chat_panel();
                        let rendered = oteryn_client_ui::chat::panel_text(&panel);
                        assert_eq!(rendered.matches("The time is").count(), 1);
                        assert_eq!(rendered.matches(&format!("Game: {expected}")).count(), 1);
                        assert_eq!(link.inventory_panel().inventory, inventory.inventory);
                        break;
                    }
                    session.service_liveness(Duration::from_millis(20)).await?;
                }
                drop(link);
                drop(session);
                done_tx.send(()).map_err(|()| "G09 replay peer stopped")?;
                peer.await??;
                Ok::<(), Error>(())
            })
            .await?
        })
}
