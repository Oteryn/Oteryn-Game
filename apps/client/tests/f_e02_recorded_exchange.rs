use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_session::test_support::wire::{self, DomainSnapshot, item_view, npc_service};
use oteryn_session::{
    ActorPosition, Admission, CharacterId, EntityRef, Session, StepDirection, read_frame,
    write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[3, 4, 6];
const NPC: EntityRef = EntityRef {
    identity: id(9),
    generation: 2,
};
const TRANSCRIPT: [&str; 4] = [
    "Welcome to the bank. I can help with your account balance, deposits, withdrawals and transfers.",
    "How many platinum coins would you like to get?",
    "So you would like me to change 100 of your gold coins into 1 platinum coins?",
    "Here you are.",
];

// Domain 7 wire payloads for the fixed Paulie recording. The final payload has
// no NPC ref or Open state, as when a historical reply crosses a reconnect.
const CONVERSATIONS: [&[u8]; 5] = [
    b"\x0a\x14\x0a\x10\x09\x09\x09\x09\x09\x09\x70\x09\x80\x09\x09\x09\x09\x09\x09\x09\x10\x02\x10\x01\x1a\x5fWelcome to the bank. I can help with your account balance, deposits, withdrawals and transfers.",
    b"\x0a\x14\x0a\x10\x09\x09\x09\x09\x09\x09\x70\x09\x80\x09\x09\x09\x09\x09\x09\x09\x10\x02\x10\x01\x1a\x2eHow many platinum coins would you like to get?",
    b"\x0a\x14\x0a\x10\x09\x09\x09\x09\x09\x09\x70\x09\x80\x09\x09\x09\x09\x09\x09\x09\x10\x02\x10\x01\x1a\x4cSo you would like me to change 100 of your gold coins into 1 platinum coins?",
    b"\x0a\x14\x0a\x10\x09\x09\x09\x09\x09\x09\x70\x09\x80\x09\x09\x09\x09\x09\x09\x09\x10\x02\x10\x01\x1a\x0dHere you are.",
    b"\x1a\x0dHere you are.",
];

const fn id(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

#[test]
fn recorded_exchange_updates_history_and_inventory_and_reconnect_closes_prompt() -> Result<(), Error>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let (stream, mut peer) = tokio::io::duplex(64 * 1024);
                    let serving = tokio::spawn(async move {
                        startup(&mut peer, false).await?;
                        play_recording(&mut peer).await
                    });
                    let session = admit(stream).await?;
                    let (link, commands, outbox) = play_channel();
                    let playing = tokio::spawn(run_session(session, commands, outbox));
                    wait_until(|| {
                        link.npc_dialogue_panel().selected
                            && link.inventory_panel().inventory.is_some()
                    })
                    .await?;
                    assert_coins(&link, 3031, 100)?;
                    assert!(link.npc_dialogue_submit(NPC, "hi"));
                    for (index, next) in ["change gold", "1", "yes"].into_iter().enumerate() {
                        let line = TRANSCRIPT[index];
                        wait_until(|| link.npc_dialogue_panel().lines == [line]).await?;
                        let panel = link.npc_dialogue_panel();
                        assert!(panel.open);
                        assert_eq!(panel.target, Some(NPC));
                        assert_eq!(link.chat_panel().console.npc_lines, TRANSCRIPT[..=index]);
                        assert_coins(&link, 3031, 100)?;
                        assert!(link.npc_dialogue_reply(NPC, &panel.lines, next));
                    }
                    wait_until(|| {
                        link.inventory_panel()
                            .inventory
                            .as_ref()
                            .is_some_and(|inv| {
                                inv.entries
                                    .first()
                                    .is_some_and(|item| u32::from(item.item_definition_ref) == 3035)
                            })
                    })
                    .await?;
                    assert_coins(&link, 3035, 1)?;
                    assert_eq!(link.chat_panel().console.npc_lines, TRANSCRIPT);
                    drop(link);
                    tokio::time::timeout(DEADLINE, playing).await??;
                    tokio::time::timeout(DEADLINE, serving).await???;

                    // Open another transport for the same character and publish the durable purse.
                    let (stream, mut peer) = tokio::io::duplex(64 * 1024);
                    let serving = tokio::spawn(async move {
                        startup(&mut peer, true).await?;
                        write_frame(
                            &mut peer,
                            &wire::encode_state_delta(
                                1,
                                2,
                                npc_service::STATE_DOMAIN_NPC_CONVERSATION,
                                0,
                                1,
                                npc_service::DELTA_TYPE_NPC_CONVERSATION_V1,
                                CONVERSATIONS[4],
                            )?,
                        )
                        .await?;
                        let mut byte = [0];
                        assert_eq!(
                            tokio::io::AsyncReadExt::read(&mut peer, &mut byte).await?,
                            0
                        );
                        Ok::<(), Error>(())
                    });
                    let session = admit(stream).await?;
                    let (link, commands, outbox) = play_channel();
                    let playing = tokio::spawn(run_session(session, commands, outbox));
                    wait_until(|| link.npc_dialogue_panel().lines == [TRANSCRIPT[3]]).await?;
                    assert_coins(&link, 3035, 1)?;
                    assert_eq!(link.chat_panel().console.npc_lines, [TRANSCRIPT[3]]);
                    let panel = link.npc_dialogue_panel();
                    assert!(!panel.open);
                    assert!(!panel.pending);
                    assert_eq!(panel.target, None);
                    assert!(!link.npc_dialogue_reply(NPC, &[TRANSCRIPT[2].into()], "yes"));
                    drop(link);
                    tokio::time::timeout(DEADLINE, playing).await??;
                    tokio::time::timeout(DEADLINE, serving).await???;
                    Ok::<(), Error>(())
                })
        })?
        .join()
        .map_err(|_| "client E02 scenario thread panicked")?
}

async fn wait_until(mut condition: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

fn assert_coins(link: &PlayLink, definition: u32, count: u32) -> Result<(), Error> {
    let panel = link.inventory_panel();
    let inventory = panel.inventory.ok_or("carried inventory")?;
    let [coin] = inventory.entries.as_slice() else {
        return Err("expected exactly one carried stack".into());
    };
    assert_eq!(
        (u32::from(coin.item_definition_ref), u32::from(coin.count)),
        (definition, count)
    );
    Ok(())
}

async fn admit(stream: DuplexStream) -> Result<Session<DuplexStream>, Error> {
    Ok(Session::admit(
        stream,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&id(4))?,
            admission_material: b"e02-recording",
            client_build_id: "e02-recording",
            supported_capabilities: CAPS,
            deadline: DEADLINE,
        },
    )
    .await?)
}

fn inventory(converted: bool) -> Result<Vec<u8>, Error> {
    let entry = |handle, definition: u32, count: u32| -> Result<item_view::ItemEntry, Error> {
        Ok(item_view::ItemEntry {
            handle: item_view::ItemHandle::new(handle).ok_or("item handle")?,
            item_definition_ref: definition.try_into()?,
            count: count.try_into()?,
            appearance_id: 0,
            sub_type: 0,
        })
    };
    let coin = if converted {
        entry(3, 3035, 1)?
    } else {
        entry(2, 3031, 100)?
    };
    item_view::encode_character_inventory(&item_view::CharacterInventory {
        main_backpack: Some(entry(1, 2854, 1)?),
        entries: vec![coin],
        equipment: Vec::new(),
    })
    .map_err(|error| format!("{error:?}").into())
}

async fn startup(peer: &mut DuplexStream, converted: bool) -> Result<(), Error> {
    let bootstrap = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&bootstrap)?;
    assert_eq!(envelope.client_bootstrap()?.character_id.as_bytes(), &id(4));
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(if converted { 7 } else { 2 }))?,
            world_id: wire::WorldId::decode(&id(3))?,
            channel_id: wire::ChannelId::decode(&id(5))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?,
    )
    .await?;
    use wire::world_spatial_entities::*;
    let position = ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let own = WorldSpatialEntity {
        motion: None,
        entity: EntityRef {
            identity: id(5),
            generation: 1,
        },
        kind: EntityKind::Player,
        display_name: None,
        position,
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    };
    let spatial = encode_world_spatial_entities_snapshot(&WorldSpatialEntitiesSnapshot {
        content_generation: [7; 32],
        actor_position: position,
        own_identity: own.entity.identity,
        entities: vec![
            own,
            WorldSpatialEntity {
                entity: NPC,
                kind: EntityKind::Npc,
                position: ActorPosition { x: 101, ..position },
                ..own
            },
        ],
    })
    .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let purse = inventory(converted)?;
    let domains = [
        DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 2,
            payload: &spatial,
        },
        DomainSnapshot {
            domain_id: 2,
            revision: 1,
            snapshot_type: 1,
            payload: &overlay,
        },
        DomainSnapshot {
            domain_id: 7,
            revision: 0,
            snapshot_type: 1,
            payload: &[],
        },
        DomainSnapshot {
            domain_id: 8,
            revision: 0,
            snapshot_type: 1,
            payload: &[],
        },
        DomainSnapshot {
            domain_id: 9,
            revision: 0,
            snapshot_type: 1,
            payload: &purse,
        },
        DomainSnapshot {
            domain_id: item_view::STATE_DOMAIN_OPEN_CONTAINER,
            revision: 0,
            snapshot_type: 1,
            payload: &[],
        },
    ];
    for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn play_recording(peer: &mut DuplexStream) -> Result<(), Error> {
    for (index, (words, recorded)) in ["hi", "change gold", "1", "yes"]
        .into_iter()
        .zip(CONVERSATIONS)
        .enumerate()
    {
        let raw = read_frame(peer).await?;
        let envelope = wire::decode_wire_envelope(&raw)?;
        let command = envelope.client_command(1)?;
        let offset = u64::try_from(index)?;
        assert_eq!(command.command_id, offset + 1);
        assert_eq!(
            command.command_type,
            npc_service::COMMAND_TYPE_NPC_TALK_INTENT
        );
        let intent = npc_service::decode_npc_talk_intent(command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!((intent.npc_actor, intent.text.as_str()), (NPC, words));
        write_frame(
            peer,
            &wire::encode_command_result(
                1,
                2 + 2 * offset,
                command.command_id,
                wire::CommandStatus::Accepted,
                &npc_service::encode_npc_intent_result(npc_service::NpcIntentDisposition::Ok),
            )?,
        )
        .await?;
        write_frame(
            peer,
            &wire::encode_state_delta(
                1,
                3 + 2 * offset,
                npc_service::STATE_DOMAIN_NPC_CONVERSATION,
                offset,
                offset + 1,
                npc_service::DELTA_TYPE_NPC_CONVERSATION_V1,
                recorded,
            )?,
        )
        .await?;
    }
    write_frame(
        peer,
        &wire::encode_state_delta(
            1,
            10,
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            0,
            1,
            item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
            &inventory(true)?,
        )?,
    )
    .await?;
    let mut byte = [0];
    assert_eq!(tokio::io::AsyncReadExt::read(peer, &mut byte).await?, 0);
    Ok(())
}
