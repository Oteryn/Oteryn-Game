//! Replay an unsolicited inventory transform and the revision-bearing Aldo repair exchange.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::timed_item::Intent;
use oteryn_protocol_oteryn::{self as wire, item_view, npc_service, timed_item};
use oteryn_session::{
    Admission, AppliedDelta, Recovery, Session, SessionEvent, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[
    3,
    4,
    6,
    39,
    wire::entity_names::CAPABILITY_WORLD_SPATIAL_ENTITIES_V2,
    673,
];
const ALDO: wire::world_spatial_entities::EntityRef = wire::world_spatial_entities::EntityRef {
    identity: id(9),
    generation: 17,
};
const ACTIVE: u32 = 6529;
// Domain 9 replay payload: backpack 1 and a single boots item under the connection's current
// handle.
const REPAIRED_INVENTORY: &[u8] = &[
    10, 7, 8, 1, 16, 166, 22, 24, 1, 18, 7, 8, 8, 16, 129, 51, 24, 1,
];

const fn id(value: u8) -> [u8; 16] {
    let mut result = [value; 16];
    result[6] = 0x70;
    result[8] = 0x80;
    result
}

/// The worn soft boots (item 6530) as the server names them: by their place in the catalogue.
fn worn_boots() -> Result<u32, Error> {
    let keys: serde_json::Value = serde_json::from_str(include_str!(
        "../../../tools/content-schema/native-gameplay/item-keys.json"
    ))?;
    let index = keys["records"]
        .as_array()
        .ok_or("item keys")?
        .iter()
        .position(|record| record[0] == "oteryn:item.tibia.i6530")
        .ok_or("worn soft boots")?;
    Ok(u32::try_from(index + 1)?)
}

fn inventory(handle: u64, definition: u32) -> Result<Vec<u8>, Error> {
    Ok(
        item_view::encode_character_inventory(&item_view::CharacterInventory {
            main_backpack: Some(item_view::ItemEntry {
                appearance_id: 0,
                handle: 1_u64.try_into()?,
                item_definition_ref: 2854_u32.try_into()?,
                count: 1.try_into()?,
                sub_type: 0,
            }),
            entries: vec![item_view::ItemEntry {
                appearance_id: 0,
                handle: handle.try_into()?,
                item_definition_ref: definition.try_into()?,
                count: 1.try_into()?,
                sub_type: 0,
            }],
            equipment: vec![],
        })
        .map_err(|err| format!("{err:?}"))?,
    )
}

async fn join(
    server: &mut DuplexStream,
    generation: u64,
    handle: u64,
    definition: u32,
) -> Result<(), Error> {
    let session = wire::GameSessionId::decode(&id(1))?;
    let frame = read_frame(server).await?;
    let sequence = if generation == 1 {
        write_frame(
            server,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: session,
                world_id: wire::WorldId::decode(&id(3))?,
                channel_id: wire::ChannelId::decode(&id(4))?,
                connection_generation: generation,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        1
    } else {
        let envelope = wire::decode_wire_envelope(&frame)?;
        let resume = envelope.client_resume()?;
        assert_eq!(resume.game_session_id, session);
        assert_eq!(resume.last_applied_server_sequence, 2);
        assert_eq!(resume.reconnect_material, b"timed-item-reconnect");
        write_frame(
            server,
            &wire::encode_server_resume_accepted(&wire::ServerResumeAcceptedValue {
                game_session_id: session,
                connection_generation: generation,
                current_server_sequence: 3,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: CAPS,
            })?,
        )
        .await?;
        3
    };
    use wire::world_spatial_entities as spatial;
    let own = spatial::WorldSpatialEntity {
        motion: None,
        entity: spatial::EntityRef {
            identity: id(5),
            generation: 1,
        },
        kind: spatial::EntityKind::Player,
        display_name: Some(
            wire::entity_names::EntityDisplayName::new("Player")
                .map_err(|err| format!("{err:?}"))?,
        ),
        position: wire::world_spatial::ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
        detail: spatial::EntityDetail::Actor {
            direction: wire::world_spatial::StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    };
    let aldo = spatial::WorldSpatialEntity {
        entity: ALDO,
        display_name: Some(
            wire::entity_names::EntityDisplayName::new("Aldo").map_err(|err| format!("{err:?}"))?,
        ),
        kind: spatial::EntityKind::Npc,
        position: wire::world_spatial::ActorPosition {
            x: 101,
            ..own.position
        },
        ..own
    };
    let spatial = spatial::encode_world_spatial_entities_snapshot_with_fields(
        &spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [7; 32],
            actor_position: own.position,
            own_identity: own.entity.identity,
            entities: vec![own, aldo],
        },
        spatial::EntityFields::selected(CAPS),
        &spatial::EntityLights::new(),
    )
    .map_err(|err| format!("{err:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|err| format!("{err:?}"))?;
    let inventory = inventory(handle, definition)?;
    let container =
        item_view::encode_open_container(&Default::default()).map_err(|err| format!("{err:?}"))?;
    let conversation = npc_service::encode_npc_conversation(&Default::default())
        .map_err(|err| format!("{err:?}"))?;
    let trade = npc_service::encode_npc_trade_window(&Default::default())
        .map_err(|err| format!("{err:?}"))?;
    let domains = [
        (1, 2, spatial.as_slice()),
        (2, 1, overlay.as_slice()),
        (npc_service::STATE_DOMAIN_NPC_CONVERSATION, 1, &conversation),
        (npc_service::STATE_DOMAIN_NPC_TRADE_WINDOW, 1, &trade),
        (item_view::STATE_DOMAIN_CHARACTER_INVENTORY, 1, &inventory),
        (item_view::STATE_DOMAIN_OPEN_CONTAINER, 1, &container),
    ]
    .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(generation, generation, sequence, &domains)? {
        write_frame(server, &frame).await?;
    }
    Ok(())
}

async fn admit(client: DuplexStream) -> Result<Session<DuplexStream>, Error> {
    Ok(Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(5))?,
            admission_material: b"timed-item-reconnect",
            client_build_id: "timed-item-reconnect",
            supported_capabilities: CAPS,
            deadline: DEADLINE,
        },
    )
    .await?)
}

async fn until(condition: impl Fn() -> bool, label: &'static str) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !condition() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| label)?;
    Ok(())
}

fn shows(link: &PlayLink, handle: u64, definition: u32) -> bool {
    let rows = link.inventory_panel().rows();
    rows.len() == 2
        && rows[1].handle.get() == handle
        && rows[1].item_definition_ref.get() == definition
}

async fn inventory_delta(
    server: &mut DuplexStream,
    generation: u64,
    sequence: u64,
    payload: &[u8],
) -> Result<(), Error> {
    write_frame(
        server,
        &wire::encode_state_delta(
            generation,
            sequence,
            item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
            1,
            2,
            item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1,
            payload,
        )?,
    )
    .await?;
    Ok(())
}

async fn repair_reply(
    server: &mut DuplexStream,
    command_id: u64,
    expected_revision: u64,
    status: wire::CommandStatus,
    payload: &[u8],
) -> Result<(), Error> {
    let frame = read_frame(server).await?;
    let request = wire::decode_wire_envelope(&frame)?.client_command(2)?;
    assert_eq!(request.command_id, command_id);
    assert_eq!(
        request.command_type,
        timed_item::COMMAND_TYPE_TIMED_ITEM_INTENT
    );
    assert_eq!(
        timed_item::decode_timed_item_intent(request.payload).map_err(|err| format!("{err:?}"))?,
        timed_item::TimedItemIntent {
            action: timed_item::TimedAction::Repair,
            target: 8_u64.try_into()?,
            expected_revision,
            npc: Some(ALDO),
        },
    );
    write_frame(
        server,
        &wire::encode_command_result(2, command_id + 4, command_id, status, payload)?,
    )
    .await?;
    Ok(())
}

#[test]
fn f_i05_expiry_and_repair_wire_replay_converge_after_reconnect() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(20), exercise()).await?
            })
        })?
        .join()
        .map_err(|_| "I05 client replay thread panicked")?
}

async fn exercise() -> Result<(), Error> {
    let worn = worn_boots()?;
    let (client, mut server) = tokio::io::duplex(64 << 10);
    let (joined, session) = tokio::join!(join(&mut server, 1, 7, ACTIVE), admit(client));
    joined?;
    let mut session = session?;
    let (link, _commands, outbox) = play_channel();
    outbox.push(vec![SessionEvent::Inventory(AppliedDelta {
        server_sequence: 1,
        base_revision: 0,
        new_revision: 1,
        value: session.inventory().ok_or("joined inventory")?.clone(),
    })]);
    assert!(shows(&link, 7, ACTIVE));
    inventory_delta(&mut server, 1, 2, &inventory(7, worn)?).await?;
    let events = session.wait_for_events(DEADLINE).await?;
    outbox.push(events);
    assert!(
        shows(&link, 7, worn),
        "unsolicited expiry did not transform inventory"
    );
    assert_eq!(session.last_server_sequence(), 2);
    let recovery = session.disconnect();
    drop(server);

    let (client, mut server) = tokio::io::duplex(64 << 10);
    let (joined, session) = tokio::join!(
        join(&mut server, 2, 8, worn),
        Session::resume(
            client,
            recovery,
            Recovery {
                reconnect_material: b"timed-item-reconnect",
                schema_revision: 1,
                client_build_id: "timed-item-reconnect",
                deadline: DEADLINE,
                appearance_items: None,
            }
        ),
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    let serving = tokio::spawn(run_session(session?, commands, outbox));
    until(
        || shows(&link, 8, worn) && link.timed_item_panel().selected,
        "rejoined worn boots missing",
    )
    .await?;
    let conversation = npc_service::encode_npc_conversation(&npc_service::NpcConversation {
        open: Some((ALDO, npc_service::NpcConversationState::Open)),
        lines: vec!["Hello.".into()],
    })
    .map_err(|err| format!("{err:?}"))?;
    write_frame(
        &mut server,
        &wire::encode_state_delta(
            2,
            4,
            npc_service::STATE_DOMAIN_NPC_CONVERSATION,
            1,
            2,
            npc_service::DELTA_TYPE_NPC_CONVERSATION_V1,
            &conversation,
        )?,
    )
    .await?;
    until(
        || link.npc_dialogue_panel().lines == ["Hello."],
        "Aldo conversation missing",
    )
    .await?;
    assert!(link.inventory_select(8_u64.try_into()?));
    link.timed_item_open();
    link.timed_item_edit(0, "8".into());
    link.timed_item_edit(1, "0".into());
    link.timed_item_request(Intent::Repair);
    assert!(link.timed_item_panel().pending);

    // Replay the revision-bearing refusal format from repair_wire.rs and the accepted
    // repair payload (revision 5, 14,400,000 ms, 10,000 gold).
    repair_reply(
        &mut server,
        1,
        0,
        wire::CommandStatus::Rejected,
        &[8, 3, 16, 4, 40, 0, 48, 0],
    )
    .await?;
    repair_reply(
        &mut server,
        2,
        4,
        wire::CommandStatus::Accepted,
        &[8, 1, 16, 5, 32, 128, 244, 238, 6, 40, 0, 48, 144, 78],
    )
    .await?;
    inventory_delta(&mut server, 2, 7, REPAIRED_INVENTORY).await?;
    until(
        || shows(&link, 8, ACTIVE) && !link.timed_item_panel().pending,
        "repair projections did not settle",
    )
    .await?;
    let panel = link.timed_item_panel();
    assert_eq!(panel.fields, ["8", "5"]);
    assert!(panel.summary.contains("14400000"), "{}", panel.summary);
    assert!(panel.summary.contains("10000 gold"), "{}", panel.summary);
    drop(server);
    serving.await?;
    Ok(())
}
