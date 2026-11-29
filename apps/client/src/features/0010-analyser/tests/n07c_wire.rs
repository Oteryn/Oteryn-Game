use super::{Error, value};
use crate::combat_input::{CombatCommand, PlayCommand};
use crate::play::{PlayLink, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

fn submit(
    link: &PlayLink,
    kind: u32,
    payload: &[u8],
    caps: &[u32],
    corpse_position: Option<oteryn_session::ActorPosition>,
) -> Result<(), Error> {
    use wire::{actor_spell, attack, cyclopedia_character, item_view, world_object, world_spatial};
    let command = match kind {
        world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT => {
            use crate::input::StepDir;
            use world_spatial::StepDirection::*;
            link.request(
                match world_spatial::decode_step_intent_selected(caps, payload)
                    .map_err(|error| format!("N07c captured command {kind}: {error:?}"))?
                {
                    North => StepDir::North,
                    East => StepDir::East,
                    South => StepDir::South,
                    West => StepDir::West,
                    NorthEast => StepDir::NorthEast,
                    SouthEast => StepDir::SouthEast,
                    SouthWest => StepDir::SouthWest,
                    NorthWest => StepDir::NorthWest,
                },
            );
            return Ok(());
        }
        attack::COMMAND_TYPE_FIGHT_MODES_INTENT => {
            link.request_combat(CombatCommand::Modes(
                attack::decode_fight_modes_intent(payload)
                    .map_err(|error| format!("N07c fight modes: {error:?}"))?,
            ));
            return Ok(());
        }
        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT => {
            link.request_combat(
                attack::decode_attack_target_intent(payload)
                    .map_err(|error| format!("N07c attack target: {error:?}"))?
                    .map_or(CombatCommand::Stop, CombatCommand::Attack),
            );
            return Ok(());
        }
        actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT => {
            link.request_combat(CombatCommand::Cast(
                actor_spell::decode_spell_cast_intent(payload)
                    .map_err(|error| format!("N07c spell: {error:?}"))?
                    .spell,
            ));
            return Ok(());
        }
        item_view::COMMAND_TYPE_ITEM_MOVE_INTENT => {
            let intent = item_view::decode_item_move_intent(payload)
                .map_err(|error| format!("N07c captured command {kind}: {error:?}"))?;
            if intent.destination != item_view::ItemMoveDestination::MainBackpack {
                return Err("unexpected N07c move destination".into());
            }
            use oteryn_client_ui::inventory::movement::DragItem;
            let panel = link.inventory_panel();
            let inventory = panel
                .inventory
                .as_ref()
                .ok_or("N07c inventory not published")?;
            let item = inventory
                .equipment
                .iter()
                .find(|entry| entry.item.handle == intent.source)
                .map(|entry| DragItem {
                    handle: intent.source,
                    count: entry.item.count.get(),
                    equipped: true,
                })
                .or_else(|| {
                    let corpse = panel.corpse.container_handle?;
                    let entry = panel.corpse_item(corpse, intent.source)?;
                    Some(DragItem {
                        handle: entry.handle,
                        count: entry.count.get(),
                        equipped: false,
                    })
                })
                .or_else(|| {
                    let panel = link.container_panel();
                    panel
                        .views?
                        .views
                        .into_iter()
                        .flat_map(|view| view.entries)
                        .find(|entry| entry.handle == intent.source)
                        .map(|entry| DragItem {
                            handle: intent.source,
                            count: entry.count.get(),
                            equipped: false,
                        })
                })
                .ok_or("N07c move source absent from rendered inventory and containers")?;
            if !link.item_drag_begin(item) {
                return Err("N07c drag was refused by the inventory control".into());
            }
            link.drop_stack(Some(intent.destination), true, false);
            return Ok(());
        }
        world_object::COMMAND_TYPE_USE_INTENT => {
            use oteryn_client_runtime::world_interaction::{Action, Command, Selection, Target};
            let intent = world_object::decode_use_intent_target(caps, payload)
                .map_err(|error| format!("N07c captured command {kind}: {error:?}"))?;
            let world_object::UseTarget::Item(handle) = intent.target else {
                return Err("N07c expected corpse USE".into());
            };
            // The ground selection belongs to the original live gesture. The
            // shipped handler checks it against the current Session map.
            PlayCommand::WorldContext(Command {
                target: Target::Item(handle),
                action: Action::Open,
                selection: Some(Selection {
                    position: corpse_position.ok_or("N07c corpse selection missing")?,
                    binding: None,
                }),
            })
        }
        wire::analyser_catalogue::COMMAND_TYPE_ANALYSER_ITEM_QUERY => {
            link.analyser_open();
            return Ok(());
        }
        cyclopedia_character::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB => {
            use oteryn_client_ui::cyclopedia_character::Intent;
            if payload != [1, 0, 0, 20]
                || !link.cyclopedia_character_request(Intent::SelectTab(
                    cyclopedia_character::CharacterTab::GeneralStats,
                ))
            {
                return Err("N07c General Stats control refused the captured request".into());
            }
            return Ok(());
        }
        _ => return Err(format!("unexpected N07c captured command {kind}").into()),
    };
    link.commands
        .send(command)
        .map_err(|_| "N07c production command queue closed".into())
}

async fn replay_production_path(
    mut frames: &[u8],
    character: wire::CharacterId,
    expected_session: &str,
    corpse_position: Option<oteryn_session::ActorPosition>,
    on_logout: impl FnOnce(&PlayLink) -> Result<(), Error>,
) -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(4 * 1024 * 1024);
    let (link, commands, outbox) = play_channel();
    let accepted = wire::decode_server_accepted(
        wire::decode_wire_envelope(
            frames
                .get(5..5 + frame_length(frames)?)
                .ok_or("N07c admission frame truncated")?,
        )?
        .payload(),
    )?;
    let session_hex = accepted
        .game_session_id
        .as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if session_hex != expected_session.replace('-', "") {
        return Err("N07c wire epoch does not belong to the asserted live session".into());
    }
    let drive = async {
        let session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: accepted.schema_revision,
                character_id: character,
                admission_material: b"offline-replay",
                client_build_id: "n07c-wire-replay",
                supported_capabilities: &accepted.selected_capabilities,
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        run_session(session, commands, outbox).await;
        Ok::<_, Error>(())
    };
    let exchange = async {
        let bootstrap = read_frame(&mut peer).await?;
        if wire::decode_wire_envelope(&bootstrap)?.message_type()
            != wire::MessageType::ClientBootstrap
        {
            return Err("N07c production reader did not send admission".into());
        }
        let mut on_logout = Some(on_logout);
        let mut record_index = 0;
        while !frames.is_empty() {
            record_index += 1;
            let length = frame_length(frames)?;
            let incoming = frames[0];
            let packet = frames
                .get(1..5 + length)
                .ok_or("N07c wire frame truncated")?;
            frames = &frames[5 + length..];
            if incoming == 1 {
                peer.write_all(packet).await?;
                continue;
            }
            if incoming != 0 {
                return Err("unexpected N07c wire record direction".into());
            }
            let envelope = wire::decode_wire_envelope(&packet[4..])?;
            if envelope.message_type() == wire::MessageType::ClientCommand {
                let command = envelope.client_command(accepted.connection_generation)?;
                eprintln!(
                    "N07C_REPLAY_COMMAND id={} kind={} record={record_index}",
                    command.command_id, command.command_type
                );
                if command.command_type == wire::logout::COMMAND_TYPE_LOGOUT_INTENT {
                    // Allow the idle production loop to publish everything received before logout.
                    tokio::time::sleep(Duration::from_millis(180)).await;
                    on_logout.take().ok_or("duplicate N07c logout")?(&link)?;
                    link.request_logout();
                } else {
                    // A wire write proves the prior command started, not that its publications
                    // have reached the controls. Let the live loop finish that exchange.
                    tokio::time::sleep(Duration::from_millis(180)).await;
                    submit(
                        &link,
                        command.command_type,
                        command.payload,
                        &accepted.selected_capabilities,
                        corpse_position,
                    )?;
                }
            }
            let actual = read_frame(&mut peer).await.map_err(|error| {
                let events: Vec<_> = std::iter::from_fn(|| link.poll())
                    .filter(|event| {
                        matches!(
                            event,
                            crate::play::PlayEvent::Ended(_)
                                | crate::play::PlayEvent::LogoutRefused(_)
                        )
                    })
                    .collect();
                format!(
                    "N07c replay record {record_index} {:?}: {error}; client events {events:?}",
                    envelope.message_type()
                )
            })?;
            if actual != packet[4..] {
                let classify = |body: &[u8]| {
                    let frame = wire::decode_wire_envelope(body).ok()?;
                    Some((
                        frame.message_type(),
                        frame
                            .client_command(accepted.connection_generation)
                            .ok()
                            .map(|command| (command.command_id, command.command_type)),
                    ))
                };
                return Err(format!(
                    "N07c production wire differs: live={:?}, replay={:?}",
                    classify(&packet[4..]),
                    classify(&actual)
                )
                .into());
            }
        }
        if on_logout.is_some() {
            return Err("N07c captured logout is absent".into());
        }
        peer.shutdown().await?;
        Ok::<_, Error>(())
    };
    tokio::time::timeout(Duration::from_secs(25), async {
        tokio::try_join!(drive, exchange)
    })
    .await??;
    let mut logged_out = false;
    while let Some(event) = link.poll() {
        match event {
            crate::play::PlayEvent::LoggedOut => logged_out = true,
            crate::play::PlayEvent::Ended(class) => {
                return Err(format!("N07c client session ended unexpectedly: {class:?}").into());
            }
            crate::play::PlayEvent::LogoutRefused(result) => {
                return Err(format!("N07c replay logout was refused: {result:?}").into());
            }
            _ => {}
        }
    }
    if !logged_out {
        return Err("N07c production play loop did not publish Accepted logout".into());
    }
    if link.analyser_panel().selected {
        return Err("N07c production logout did not retire the analyser".into());
    }
    Ok(())
}

fn frame_length(bytes: &[u8]) -> Result<usize, Error> {
    Ok(u32::from_be_bytes(
        bytes
            .get(1..5)
            .ok_or("N07c length prefix missing")?
            .try_into()?,
    ) as usize)
}

pub(super) async fn replay(
    expected: &str,
    check: impl FnOnce(&PlayLink) -> Result<(), Error>,
) -> Result<(), Error> {
    use sha2::{Digest, Sha256};
    let root = std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("N07c capture directory required")?;
    let bytes = std::fs::read(std::path::Path::new(&root).join("n07c-wire.bin"))?;
    if bytes.len() > 32 * 1024 * 1024
        || Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            != value(expected, "wire_sha256")?
    {
        return Err("N07c original wire capture digest mismatch".into());
    }
    let character = value(expected, "character")?
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| Ok(u8::from_str_radix(std::str::from_utf8(pair)?, 16)?))
        .collect::<Result<Vec<_>, Error>>()?;
    let character = wire::CharacterId::decode(&character)?;
    let mut epochs = Vec::new();
    let mut remainder = bytes.as_slice();
    let mut start = None;
    while !remainder.is_empty() {
        let length = frame_length(remainder)?;
        let offset = bytes.len() - remainder.len();
        let end = 5usize
            .checked_add(length)
            .ok_or("N07c invalid frame length")?;
        if remainder[0] == 2 && length == 0 {
            if let Some(previous) = start.replace(offset + 5) {
                epochs.push(&bytes[previous..offset]);
            }
        } else if start.is_none() || remainder[0] > 1 || length == 0 {
            return Err("N07c invalid epoch or frame".into());
        }
        remainder = remainder.get(end..).ok_or("N07c incomplete transcript")?;
    }
    epochs.push(&bytes[start.ok_or("N07c missing admission")?..]);
    let [combat, relog] = epochs.as_slice() else {
        return Err("N07c capture must contain combat and fresh relog epochs".into());
    };
    let coordinates: Vec<_> = value(expected, "corpse_position")?.split(',').collect();
    let [x, y, floor] = coordinates.as_slice() else {
        return Err("N07c captured corpse coordinates malformed".into());
    };
    let corpse_position = oteryn_session::ActorPosition {
        x: x.parse()?,
        y: y.parse()?,
        floor: floor.parse()?,
    };
    replay_production_path(
        combat,
        character,
        value(expected, "session")?,
        Some(corpse_position),
        check,
    )
    .await?;
    replay_production_path(
        relog,
        character,
        value(expected, "recovery_session")?,
        None,
        |link| {
            if link.analyser_panel().kills != 0 {
                return Err("N07c fresh session retained the previous kill".into());
            }
            Ok(())
        },
    )
    .await
}
