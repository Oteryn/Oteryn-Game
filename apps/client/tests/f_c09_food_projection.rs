use oteryn_client::play::{BarAction, ItemUseMode, PlayLink, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_renderer::AtlasImage;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::num::NonZeroU32;
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const DEADLINE: Duration = Duration::from_secs(10);
const CAPS: &[u32] = &[4, 6, 15, 277];
const BEFORE_VITALS: &[u8] = &[8, 100, 16, 200, 1, 24, 50, 32, 100, 40, 100];
const TICKED_VITALS: &[u8] = &[8, 120, 16, 200, 1, 24, 60, 32, 100, 40, 100];
// RestStatusV1 payloads for the same tier-six resting actor. Remaining time uses LE milliseconds.
const REST_FRAMES: [(&[u8], i32, &str); 3] = [
    (
        &[7, 6, 0, 0, 0, 0x60, 0xea, 0, 0, 2, 2],
        60_000,
        "Food: 60 s",
    ),
    (&[7, 6, 0, 0, 0, 0xe9, 0x03, 0, 0, 2, 2], 1001, "Food: 2 s"),
    (&[7, 6, 0, 0, 0, 0, 0, 0, 0, 2, 2], 0, "Food: hungry"),
];

#[test]
fn f_c09_food_use_frames_update_inventory_countdown_and_both_vital_bars() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            rt.block_on(async { tokio::time::timeout(DEADLINE, exercise()).await? })
        })?
        .join()
        .map_err(|_| "C09 client wire test thread panicked")?
}

async fn exercise() -> Result<(), Error> {
    let (client, mut peer) = tokio::io::duplex(1 << 16);
    let (joined, session) = tokio::join!(
        join_peer(&mut peer),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"f-c09-client",
                client_build_id: "f-c09-food",
                supported_capabilities: CAPS,
                deadline: DEADLINE,
            }
        ),
    );
    joined?;
    let session = session?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    while !link.rest_status_panel().selected
        || link.inventory_panel().rows().len() != 2
        || link.actor_vitals().is_none()
    {
        tokio::task::yield_now().await;
    }

    let food = item(2, 3584)?;
    assert_eq!(link.inventory_panel().rows(), [item(1, 2854)?, food]);
    assert!(link.inventory_select(food.handle));
    assert!(link.assign_bar_action(
        0,
        BarAction::Use {
            definition: food.item_definition_ref,
            sub_type: None,
            mode: ItemUseMode::Use,
        }
    ));
    let atlas = AtlasImage::new(2, 3, 1, vec![0; 3 * 2 * 2 * 4])?;
    view.tick(&link)
        .map_err(|error| format!("initial play projection: {error:?}"))?;
    check_bars(&view, &atlas, (100, 50), 60.0)?;
    link.cast_spell_slot(NonZeroU32::MIN);
    expect_command(&mut peer, 1, 2, &[0x12, 0x02, 0x08, 0x02]).await?;
    reply(&mut peer, 41, 1, &[8, 1]).await?;
    let depleted = wire::item_view::encode_character_inventory(&inventory(false)?)
        .map_err(|error| format!("inventory delta: {error:?}"))?;
    write_frame(
        &mut peer,
        &wire::encode_state_delta(1, 42, 9, 1, 2, 1, &depleted)?,
    )
    .await?;
    while link.inventory_panel().rows().len() != 1 {
        tokio::task::yield_now().await;
    }
    assert_eq!(link.inventory_panel().rows(), [item(1, 2854)?]);
    assert_eq!(link.inventory_panel().selected_item(), None);

    for (stage, (payload, remaining, countdown)) in REST_FRAMES.into_iter().enumerate() {
        let stage = u64::try_from(stage)?;
        if stage == 1 {
            write_frame(
                &mut peer,
                &wire::encode_state_delta(1, 44, 3, 1, 2, 1, TICKED_VITALS)?,
            )
            .await?;
        }
        link.rest_status_request();
        assert!(link.rest_status_panel().pending);
        expect_command(&mut peer, 2 + stage, 493, &[]).await?;
        reply(
            &mut peer,
            if stage == 0 { 43 } else { 44 + stage },
            2 + stage,
            payload,
        )
        .await?;
        let panel = wait_for_rest(&link).await;
        let status = panel.snapshot.ok_or("rest status payload")?;
        assert_eq!(status.food_remaining_ms, remaining);
        assert_eq!((status.health_multiplier, status.mana_multiplier), (2, 2));
        assert!(oteryn_client_ui::rest_status::panel_text(&panel).contains(countdown));
        let (pools, width) = if stage == 0 {
            ((100, 50), 60.0)
        } else {
            ((120, 60), 72.0)
        };
        loop {
            view.tick(&link)
                .map_err(|error| format!("play projection: {error:?}"))?;
            if view
                .actor_vitals()
                .is_some_and(|vitals| (vitals.health, vitals.mana) == pools)
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        check_bars(&view, &atlas, pools, width)?;
        assert_eq!(link.inventory_panel().rows(), [item(1, 2854)?]);
    }
    drop(link);
    task.await?;
    Ok(())
}

async fn wait_for_rest(link: &PlayLink) -> oteryn_client_ui::rest_status::RestStatusPanel {
    loop {
        let panel = link.rest_status_panel();
        if !panel.pending {
            return panel;
        }
        tokio::task::yield_now().await;
    }
}

fn check_bars(
    view: &PlayView,
    atlas: &AtlasImage,
    expected: (u32, u32),
    width: f32,
) -> Result<(), Error> {
    let vitals = view.actor_vitals().ok_or("HUD vitals")?;
    assert_eq!((vitals.health, vitals.mana), expected);
    let quads = oteryn_client_ui::spell_action_bar::vitals_bars(
        atlas,
        Some(vitals),
        [0.0, 0.0],
        (0, 1, 2),
    )?;
    assert_eq!(quads.len(), 4);
    assert!((quads[1].size[0] - width).abs() < 0.001, "health bar");
    assert!((quads[3].size[0] - width).abs() < 0.001, "mana bar");
    Ok(())
}

async fn expect_command(
    peer: &mut DuplexStream,
    id: u64,
    kind: u32,
    payload: &[u8],
) -> Result<(), Error> {
    let frame = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!(
        (command.command_id, command.command_type, command.payload),
        (id, kind, payload)
    );
    Ok(())
}

async fn reply(
    peer: &mut DuplexStream,
    sequence: u64,
    id: u64,
    payload: &[u8],
) -> Result<(), Error> {
    write_frame(
        peer,
        &wire::encode_command_result(1, sequence, id, wire::CommandStatus::Accepted, payload)?,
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

fn item(handle: u64, definition: u32) -> Result<wire::item_view::ItemEntry, Error> {
    Ok(wire::item_view::ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: definition.try_into()?,
        count: NonZeroU32::MIN,
        sub_type: 0,
    })
}

fn inventory(has_food: bool) -> Result<wire::item_view::CharacterInventory, Error> {
    Ok(wire::item_view::CharacterInventory {
        main_backpack: Some(item(1, 2854)?),
        entries: if has_food {
            vec![item(2, 3584)?]
        } else {
            Vec::new()
        },
        equipment: Vec::new(),
    })
}

async fn join_peer(peer: &mut DuplexStream) -> Result<(), Error> {
    use wire::world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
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
    let actor_position = wire::world_spatial::ActorPosition {
        x: 100,
        y: 200,
        floor: 0,
    };
    let own_identity = [1; wire::world_spatial_entities::ENTITY_IDENTITY_BYTES];
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: [0x11; 32],
            actor_position,
            own_identity,
            entities: vec![WorldSpatialEntity {
                motion: None,
                display_name: None,
                kind: EntityKind::Player,
                entity: EntityRef {
                    identity: own_identity,
                    generation: 1,
                },
                position: actor_position,
                detail: EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 50,
                },
            }],
        })
        .map_err(|error| format!("spatial snapshot: {error:?}"))?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("overlay snapshot: {error:?}"))?;
    let items = wire::item_view::encode_character_inventory(&inventory(true)?)
        .map_err(|error| format!("inventory snapshot: {error:?}"))?;
    let closed = wire::item_view::encode_open_container(&wire::item_view::OpenContainer::default())
        .map_err(|error| format!("closed container snapshot: {error:?}"))?;
    let domains = [
        (1, 2, spatial.as_slice()),
        (2, 1, &overlay),
        (3, 1, BEFORE_VITALS),
        (9, 1, &items),
        (11, 1, &closed),
    ]
    .map(|(domain_id, snapshot_type, payload)| wire::DomainSnapshot {
        domain_id,
        snapshot_type,
        revision: 1,
        payload,
    });
    for frame in wire::encode_single_chunk_snapshot(1, 1, 40, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}
