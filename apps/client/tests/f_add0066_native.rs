use oteryn_client::input::StepDir;
use oteryn_client::play::{PlayEnd, PlayLink, PlayView, play_channel, run_session};
use oteryn_client_runtime::world_interaction::{Action, Target};
use oteryn_client_ui::inventory::movement::DragItem;
use oteryn_client_ui::world_interaction::menu::Menu;
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;
use wire::item_view::{CharacterInventory, ItemEntry, ItemHandle};
use wire::world_spatial::{ActorPosition, StepDirection};
use wire::world_spatial_entities::{
    EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesDelta, WorldSpatialEntitiesSnapshot,
    WorldSpatialEntity, encode_world_spatial_entities_delta_with_item_handles,
    encode_world_spatial_entities_snapshot_with_item_handles,
};

// Live CommandResult envelopes recorded by f_add0066_wire against PostgreSQL.
// The duplex peer reapplies its own connection generation, sequence and ordinal.
const STEP_SELECTED: &[u8] = &[8, 8, 16, 1, 24, 2, 34, 10, 8, 2, 16, 1, 42, 4, 8, 2, 120, 1];
const STEP_LEGACY: &[u8] = &[8, 8, 16, 1, 24, 14, 34, 8, 8, 11, 16, 1, 42, 2, 8, 2];
const USE_SELECTED: &[u8] = &[8, 8, 16, 1, 24, 8, 34, 10, 8, 8, 16, 1, 42, 4, 8, 5, 120, 2];
const USE_LEGACY: &[u8] = &[8, 8, 16, 1, 24, 20, 34, 8, 8, 17, 16, 1, 42, 2, 8, 5];
const MOVE_SELECTED: &[u8] = &[8, 8, 16, 1, 24, 1, 34, 10, 8, 1, 16, 1, 42, 4, 8, 9, 120, 4];
const MOVE_LEGACY: &[u8] = &[8, 8, 16, 1, 24, 2, 34, 8, 8, 2, 16, 1, 42, 2, 8, 9];

fn recorded_payload(frame: &[u8]) -> Result<&[u8], Error> {
    let envelope = wire::decode_wire_envelope(frame)?;
    assert_eq!(envelope.message_type(), wire::MessageType::CommandResult);
    let reply = wire::decode_command_result(envelope.payload())?;
    assert_eq!(reply.status, wire::CommandStatus::Accepted);
    Ok(reply.payload)
}

const GENERATION: u64 = 2;
const DEADLINE: Duration = Duration::from_secs(5);
type Error = Box<dyn std::error::Error + Send + Sync>;

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn own(y: i32) -> WorldSpatialEntity {
    WorldSpatialEntity {
        entity: EntityRef {
            identity: [0x44; 16],
            generation: 1,
        },
        kind: EntityKind::Player,
        position: ActorPosition {
            x: 100,
            y,
            floor: 0,
        },
        detail: EntityDetail::Actor {
            direction: StepDirection::North,
            appearance_ref: 1,
            health_percent: 100,
        },
        motion: None,
        display_name: None,
    }
}

async fn admit_peer(
    peer: &mut DuplexStream,
    capabilities: &[u32],
    bag: ItemHandle,
) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: GENERATION,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: capabilities,
        })?,
    )
    .await?;
    let player = own(200);
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position: player.position,
            own_identity: player.entity.identity,
            entities: vec![player],
        })
        .map_err(|error| format!("{error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let inventory = wire::item_view::encode_character_inventory(&CharacterInventory {
        main_backpack: Some(ItemEntry {
            handle: bag,
            appearance_id: 2854,
            item_definition_ref: 1.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        }),
        ..Default::default()
    })
    .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        GENERATION,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            wire::DomainSnapshot {
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn render_until(
    view: &mut PlayView,
    link: &PlayLink,
    ready: impl Fn(&PlayView) -> bool,
) -> Result<(), Error> {
    tokio::time::timeout(DEADLINE, async {
        loop {
            view.tick(link).map_err(|error| format!("{error:?}"))?;
            if ready(view) {
                return Ok::<_, Error>(());
            }
            tokio::task::yield_now().await;
        }
    })
    .await?
}

async fn receive_intent(
    peer: &mut DuplexStream,
    id: u64,
    kind: u32,
    intent: &[u8],
) -> Result<(), Error> {
    let frame = tokio::time::timeout(DEADLINE, read_frame(peer)).await??;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(GENERATION)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (id, kind, intent)
    );
    Ok(())
}

async fn respond(
    peer: &mut DuplexStream,
    id: u64,
    kind: u32,
    intent: &[u8],
    payload: &[u8],
) -> Result<(), Error> {
    receive_intent(peer, id, kind, intent).await?;
    let frame = wire::encode_command_result(
        GENERATION,
        id + 1,
        id,
        wire::CommandStatus::Accepted,
        payload,
    )?;
    write_frame(peer, &frame).await?;
    Ok(())
}

#[test]
fn step_use_and_move_wire_refusals_reach_native_feedback_and_success_replaces_them()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    replay(&[4, 6, 15, 66]).await?;
                    replay(&[4, 6, 15]).await
                })
        })?
        .join()
        .map_err(|_| "ADD-0066 client thread panicked")?
}

async fn replay(capabilities: &[u32]) -> Result<(), Error> {
    let detailed = capabilities.contains(&66);
    let bag = ItemHandle::MIN;
    let source = ItemHandle::try_from(2)?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (admission, session) = tokio::join!(
        admit_peer(&mut peer, capabilities, bag),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"refusal-detail",
                client_build_id: "native-refusal-detail",
                supported_capabilities: capabilities,
                deadline: DEADLINE,
            }
        ),
    );
    admission?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let origin = view.own();
    let (link, commands, outbox) = play_channel();
    let runner = tokio::spawn(run_session(session, commands, outbox));
    render_until(&mut view, &link, |_| link.inventory_select(bag)).await?;

    // Crystal 201189f8 src/utils/tools.cpp:1629-1630 (NOTPOSSIBLE).
    let (payload, text): (&[u8], _) = if detailed {
        (recorded_payload(STEP_SELECTED)?, "Sorry, not possible.")
    } else {
        (recorded_payload(STEP_LEGACY)?, "The way is blocked.")
    };
    let before = view.combat_status();
    link.request(StepDir::North);
    respond(&mut peer, 1, 1, &[8, 1], payload).await?;
    let blocked = format!("spells 1-4 {text}");
    render_until(&mut view, &link, |view| view.combat_status() != before).await?;
    assert_eq!(view.combat_status(), blocked);
    assert_eq!(view.own(), origin);

    // Crystal 201189f8 src/utils/tools.cpp:1420-1421 (TOOFARAWAY).
    let (payload, text): (&[u8], _) = if detailed {
        (recorded_payload(USE_SELECTED)?, "Too far away.")
    } else {
        (recorded_payload(USE_LEGACY)?, "Use: move closer")
    };
    let menu = Menu::new(Target::Item(bag), false, false);
    let intent = wire::world_object::encode_use_item_intent(bag);
    for (id, payload, expected) in [(2, payload, text), (3, &[8, 1][..], "Use: completed")] {
        assert!(view.world_context_choose(&link, &menu, Action::Use));
        let pending = link.world_context_feedback();
        respond(&mut peer, id, 2, &intent, payload).await?;
        render_until(&mut view, &link, |view| {
            link.world_context_feedback().is_some_and(|current| {
                Some(current.as_str()) != pending.as_deref() && view.hud_status().contains(&current)
            })
        })
        .await?;
        assert_eq!(link.world_context_feedback().as_deref(), Some(expected));
        assert_eq!(view.own(), origin);
    }

    // Crystal 201189f8 src/utils/tools.cpp:1429-1430 (NOTENOUGHCAPACITY).
    // https://tibia.fandom.com/wiki/Capacity describes the retail carrying limit.
    let (payload, text): (&[u8], _) = if detailed {
        (
            recorded_payload(MOVE_SELECTED)?,
            "This object is too heavy for you to carry.",
        )
    } else {
        (recorded_payload(MOVE_LEGACY)?, "Item move refused")
    };
    for (id, payload, expected) in [(4, payload, text), (5, &[8, 1][..], "Item moved")] {
        assert!(link.item_drag_begin(DragItem {
            equipped: false,
            handle: source,
            count: 1
        }));
        link.item_drag_drop(Some(oteryn_session::ItemMoveDestination::MainBackpack));
        respond(&mut peer, id, 9, &[8, 2, 18, 0], payload).await?;
        render_until(&mut view, &link, |_| {
            link.item_movement().feedback.is_some()
        })
        .await?;
        assert_eq!(link.item_movement_status(), expected);
        assert_eq!(view.own(), origin);
    }

    link.request(StepDir::North);
    respond(&mut peer, 6, 1, &[8, 1], &[8, 1]).await?;
    let player = own(199);
    let moved = encode_world_spatial_entities_delta_with_item_handles(&WorldSpatialEntitiesDelta {
        content_generation: [0x11; 32],
        actor_position: player.position,
        enter: vec![],
        update: vec![player],
        leave: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(GENERATION, 8, 1, 1, 2, 2, &moved)?,
    )
    .await?;
    let destination = oteryn_renderer::TileCoord::new(origin.x, origin.y - 1);
    render_until(&mut view, &link, |view| view.own() == destination).await?;
    assert_eq!(view.combat_status(), "spells 1-4");

    if detailed {
        link.request(StepDir::North);
        receive_intent(&mut peer, 7, 1, &[8, 1]).await?;
        let stale =
            wire::encode_command_result(1, 9, 7, wire::CommandStatus::Accepted, &[8, 2, 120, 1])?;
        write_frame(&mut peer, &stale).await?;
        tokio::time::timeout(DEADLINE, runner).await??;
        assert_eq!(
            view.tick(&link),
            Err(PlayEnd::Ended(
                oteryn_platform_client::native_login::PublicClass::SessionUnavailable
            )),
        );
        assert_eq!(view.combat_status(), "spells 1-4");
        assert_eq!(view.own(), destination);
    } else {
        drop(link);
        tokio::time::timeout(DEADLINE, runner).await??;
    }
    Ok(())
}
