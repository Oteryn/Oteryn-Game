//! Replay frozen imbuement and targeted USE reply bodies over a real Session.
use oteryn_client::play::{PlayLink, play_channel, run_session};
use oteryn_client_ui::imbue::Intent;
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::imbuement::{
    AppliedImbuement, ImbuementAction, decode_imbuement_request,
};
use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry, ItemHandle};
use oteryn_protocol_oteryn::world_object::{MapUseTarget, UseTarget, decode_use_intent_target};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(5);
const CAPS: &[u32] = &[4, 6, 11, 15, 18, 68, 470];
// ImbuementReply V1 recordings. The second window installs Intricate Strike in slot 0.
const EMPTY_WINDOW: &[u8] = &[
    8, 1, 16, 2, 34, 10, 8, 1, 16, 2, 24, 224, 212, 3, 32, 1, 40, 152, 117,
];
const STRIKE_WINDOW: &[u8] = &[
    8, 1, 16, 2, 26, 11, 8, 0, 16, 1, 24, 2, 32, 128, 196, 170, 34, 34, 10, 8, 1, 16, 2, 24, 224,
    212, 3, 32, 1, 40, 152, 117,
];
const COMMITTED: &[u8] = &[8, 1];

#[test]
fn f_p21_recorded_scroll_etcher_and_shrine_replies_update_panel_and_pending_state()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            oteryn_client_runtime::ClientRuntime::new()?.block_on(async {
                let (client, mut peer) = tokio::io::duplex(64 * 1024);
                let (admission, session) = tokio::join!(
                    admit_peer(&mut peer),
                    Session::admit(
                        client,
                        Admission {
                            appearance_items: None,
                            schema_revision: 1,
                            character_id: wire::CharacterId::decode(&id(4))?,
                            admission_material: b"f-p21",
                            client_build_id: "f-p21-wire",
                            supported_capabilities: CAPS,
                            deadline: DEADLINE,
                        }
                    ),
                );
                admission?;
                let (link, commands, outbox) = play_channel();
                let task = tokio::spawn(run_session(session?, commands, outbox));
                wait_for(|| {
                    link.imbue_panel().selected && link.inventory_panel().rows().len() == 4
                })
                .await?;

                let sword = handle(2)?;
                let scroll = handle(3)?;
                let etcher = handle(4)?;
                link.imbue_item(sword);
                link.open_imbue();
                shrine_reply(
                    &link,
                    &mut peer,
                    1,
                    sword,
                    ImbuementAction::Query,
                    EMPTY_WINDOW,
                )
                .await?;
                assert!(link.imbue_panel().can_apply());

                use_reply(&link, &mut peer, 2, scroll, sword).await?;
                link.imbue_request(Intent::Refresh);
                shrine_reply(
                    &link,
                    &mut peer,
                    3,
                    sword,
                    ImbuementAction::Query,
                    STRIKE_WINDOW,
                )
                .await?;
                let window = link.imbue_panel().window.ok_or("installed Strike window")?;
                assert_eq!(
                    window.applied,
                    [AppliedImbuement {
                        slot: 0,
                        family: 1,
                        tier: 2,
                        remaining_ms: 72_000_000
                    }]
                );
                assert!(link.imbue_panel().can_clear());
                assert!(!link.imbue_panel().can_apply());

                use_reply(&link, &mut peer, 4, etcher, sword).await?;
                link.imbue_request(Intent::Refresh);
                shrine_reply(
                    &link,
                    &mut peer,
                    5,
                    sword,
                    ImbuementAction::Query,
                    EMPTY_WINDOW,
                )
                .await?;
                assert!(
                    link.imbue_panel()
                        .window
                        .ok_or("etched window")?
                        .applied
                        .is_empty()
                );
                assert!(!link.imbue_panel().can_clear());

                assert!(link.imbue_slot(1));
                link.imbue_request(Intent::Apply);
                shrine_reply(
                    &link,
                    &mut peer,
                    6,
                    sword,
                    ImbuementAction::Apply {
                        slot: 1,
                        imbuement: 0,
                    },
                    COMMITTED,
                )
                .await?;
                let panel = link.imbue_panel();
                assert!(panel.refresh_required);
                assert!(panel.window.is_none());
                drop(link);
                tokio::time::timeout(DEADLINE, task).await??;
                Ok::<_, Error>(())
            })?
        })?
        .join()
        .map_err(|_| "P21 client wire thread panicked")?
}

async fn wait_for(mut ready: impl FnMut() -> bool) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        while !ready() {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    Ok(())
}

async fn shrine_reply(
    link: &PlayLink,
    peer: &mut DuplexStream,
    id: u64,
    item: ItemHandle,
    action: ImbuementAction,
    reply: &[u8],
) -> Result<(), Error> {
    let raw = tokio::time::timeout(DEADLINE, read_frame(peer)).await??;
    let envelope = wire::decode_wire_envelope(&raw)?;
    let command = envelope.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type),
        (id, wire::imbuement::COMMAND_TYPE_IMBUEMENT)
    );
    let request = decode_imbuement_request(command.payload).map_err(debug)?;
    assert_eq!((request.item, request.action), (item, action));
    assert!(link.imbue_panel().pending);
    assert!(!link.imbue_slot(0));
    send_reply(peer, id, reply).await?;
    wait_for(|| !link.imbue_panel().pending).await
}

async fn use_reply(
    link: &PlayLink,
    peer: &mut DuplexStream,
    id: u64,
    source: ItemHandle,
    target: ItemHandle,
) -> Result<(), Error> {
    assert!(link.inventory_select(source));
    assert!(link.inventory_use_with());
    assert!(link.use_with_armed());
    assert!(link.inventory_select(target));
    assert!(link.inventory_use_with());
    let raw = tokio::time::timeout(DEADLINE, read_frame(peer)).await??;
    let envelope = wire::decode_wire_envelope(&raw)?;
    let command = envelope.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type),
        (id, wire::world_object::COMMAND_TYPE_USE_INTENT)
    );
    let request = decode_use_intent_target(CAPS, command.payload).map_err(debug)?;
    assert_eq!(request.target, UseTarget::Item(source));
    assert_eq!(request.use_with_map_item, Some(MapUseTarget::Item(target)));
    assert!(!link.use_with_armed());
    // The next use does not wait for the answer.
    assert!(link.inventory_select(source));
    assert!(link.inventory_use_with());
    assert!(link.use_with_cancel_input(&[NormalizedInputEvent::Key {
        code: KeyCode::ESCAPE,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    }]));
    assert!(!link.use_with_armed());
    send_reply(peer, id, COMMITTED).await?;
    wait_for(|| link.world_context_feedback().as_deref() == Some("Use with: completed")).await
}

async fn send_reply(peer: &mut DuplexStream, id: u64, payload: &[u8]) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_command_result(1, id + 1, id, wire::CommandStatus::Accepted, payload)?,
    )
    .await?;
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn handle(value: u64) -> Result<ItemHandle, Error> {
    ItemHandle::new(value).ok_or_else(|| "zero handle".into())
}

fn item(value: u64, definition: u32) -> Result<ItemEntry, Error> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle(value)?,
        item_definition_ref: NonZeroU32::new(definition).ok_or("item definition")?,
        count: NonZeroU32::MIN,
        sub_type: 0,
    })
}

fn debug(error: impl std::fmt::Debug) -> Error {
    format!("{error:?}").into()
}

async fn admit_peer(peer: &mut DuplexStream) -> Result<(), Error> {
    use wire::world_map::{MapViewHeader, WorldMapViewSnapshot, encode_world_map_snapshot};
    use wire::world_spatial::ActorPosition;
    use wire::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
        WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot_with_item_handles,
    };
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
            selected_capabilities: CAPS,
        })?,
    )
    .await?;

    let origin = ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let content_generation = [0x11; 32];
    let own_identity = [4; 16];
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation,
            actor_position: origin,
            own_identity,
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity: own_identity,
                    generation: 1,
                },
                position: origin,
                detail: EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            }],
        })
        .map_err(debug)?;
    let map = encode_world_map_snapshot(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation,
            bundle_digest: [2; 32],
            reset_epoch: 0,
            origin,
            first_visible_floor: 0,
        },
        tiles: vec![],
    })
    .map_err(debug)?;
    let inventory = wire::item_view::encode_character_inventory(&CharacterInventory {
        main_backpack: Some(item(1, 2854)?),
        entries: vec![item(2, 3264)?, item(3, 51742)?, item(4, 51443)?],
        equipment: vec![],
    })
    .map_err(debug)?;
    let container =
        wire::item_view::encode_open_container(&wire::item_view::OpenContainer::default())
            .map_err(debug)?;
    let domains = [(1, &spatial), (9, &inventory), (11, &container), (17, &map)].map(
        |(domain_id, payload)| wire::DomainSnapshot {
            domain_id,
            revision: 1,
            snapshot_type: if domain_id == 1 {
                SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2
            } else {
                1
            },
            payload,
        },
    );
    for frame in wire::encode_single_chunk_snapshot(1, 1, 1, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}
