//! Frozen command and reply payloads through the native client session and play feature.
use oteryn_client::play::{BarAction, ItemUseMode, PlayView, play_channel, run_session};
use oteryn_protocol_oteryn::{
    ChannelId, DomainSnapshot, GameSessionId, ServerAcceptedValue, WorldId,
    actor_spell::{ActorVitals, encode_actor_vitals},
    decode_wire_envelope, encode_command_result, encode_server_accepted,
    encode_single_chunk_snapshot, encode_state_delta, item_view,
    world_map::{MapViewHeader, WorldMapViewSnapshot, encode_world_map_snapshot},
    world_spatial::StepDirection,
    world_spatial_entities::{
        EntityDetail, EntityKind, EntityRef, WorldSpatialEntitiesSnapshot, WorldSpatialEntity,
        encode_world_spatial_entities_snapshot_with_item_handles,
    },
};
use oteryn_renderer::TileCoord;
use oteryn_session::{
    ActorPosition, Admission, CharacterId, CharacterInventory, CommandStatus, ItemEntry, Session,
    read_frame, write_frame,
};
use std::{num::NonZeroU32, time::Duration};
use tokio::io::{AsyncReadExt, DuplexStream};

type TestError = Box<dyn std::error::Error + Send + Sync>;
const CAPABILITIES: &[u32] = &[4, 6, 12, 14, 15, 18, 22, 61];
const ORIGIN: ActorPosition = ActorPosition {
    x: 100,
    y: 200,
    floor: 0,
};
const SD_USE: &[u8] = &[
    18, 2, 8, 2, 34, 20, 10, 16, 0xb7, 0xb7, 0xb7, 0xb7, 0xb7, 0xb7, 0xb7, 0xb7, 0xb7, 0xb7, 0xb7,
    0xb7, 0xb7, 0xb7, 0xb7, 0xb7, 16, 4,
];
const SELF_HEAL: &[u8] = &[
    18, 2, 8, 3, 34, 20, 10, 16, 1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 9, 0x80, 0x5b, 0x3b, 0x11,
    0x22, 0x33, 0x44, 9, 16, 1,
];
const HEAL_USE: &[u8] = &[
    18, 2, 8, 3, 34, 20, 10, 16, 0xb8, 0xb8, 0xb8, 0xb8, 0xb8, 0xb8, 0xb8, 0xb8, 0xb8, 0xb8, 0xb8,
    0xb8, 0xb8, 0xb8, 0xb8, 0xb8, 16, 5,
];
const CONJURE: &[u8] = &[8, 42, 16, 1];

fn identity(tag: u8) -> [u8; 16] {
    [
        1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, tag, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, tag,
    ]
}

fn actors() -> [WorldSpatialEntity; 3] {
    [
        (EntityKind::Player, identity(9), 1, 100),
        (EntityKind::Creature, [0xb7; 16], 4, 101),
        (EntityKind::Player, [0xb8; 16], 5, 102),
    ]
    .map(|(kind, identity, generation, x)| WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind,
        entity: EntityRef {
            identity,
            generation,
        },
        position: ActorPosition { x, ..ORIGIN },
        detail: EntityDetail::Actor {
            direction: StepDirection::South,
            appearance_ref: 1,
            health_percent: 50,
        },
    })
}

fn inventory(sd: u32, heal: u32, blank: u32) -> Result<CharacterInventory, TestError> {
    let item = |handle: u64, definition: u32, count: u32| -> Result<ItemEntry, TestError> {
        Ok(ItemEntry {
            handle: handle.try_into()?,
            item_definition_ref: definition.try_into()?,
            count: count.try_into()?,
            appearance_id: 0,
            sub_type: 0,
        })
    };
    Ok(CharacterInventory {
        main_backpack: Some(item(1, 2854, 1)?),
        entries: vec![
            item(2, 3155, sd)?,
            item(3, 3152, heal)?,
            item(4, 3147, blank)?,
        ],
        equipment: vec![],
    })
}

fn vitals(mana: u32, soul: u32) -> ActorVitals {
    ActorVitals {
        health: 185,
        max_health: 185,
        mana,
        max_mana: 500,
        soul,
        ..Default::default()
    }
}

async fn admit_peer(stream: &mut DuplexStream) -> Result<(), TestError> {
    let bootstrap = read_frame(stream).await?;
    assert_eq!(
        decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities,
        CAPABILITIES
    );
    write_frame(
        stream,
        &encode_server_accepted(&ServerAcceptedValue {
            game_session_id: GameSessionId::decode(&identity(1))?,
            world_id: WorldId::decode(&identity(2))?,
            channel_id: ChannelId::decode(&identity(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 7,
            schema_revision: 1,
            selected_capabilities: CAPABILITIES,
        })?,
    )
    .await?;
    let spatial =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: ORIGIN,
            own_identity: identity(9),
            entities: actors().to_vec(),
        })
        .map_err(|error| format!("{error:?}"))?;
    let carried = item_view::encode_character_inventory(&inventory(2, 2, 2)?)
        .map_err(|error| format!("{error:?}"))?;
    let container = item_view::encode_open_container(&item_view::OpenContainer::default())
        .map_err(|error| format!("{error:?}"))?;
    let containers = oteryn_protocol_oteryn::container_tree::encode_container_views(
        &oteryn_protocol_oteryn::container_tree::ContainerViews::default(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let map = encode_world_map_snapshot(&WorldMapViewSnapshot {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 0,
            origin: ORIGIN,
            first_visible_floor: 0,
        },
        tiles: vec![],
    })
    .map_err(|error| format!("{error:?}"))?;
    let initial_vitals =
        encode_actor_vitals(&vitals(500, 100)).map_err(|error| format!("{error:?}"))?;
    let domains = [
        (1, 2, &spatial),
        (3, 1, &initial_vitals),
        (9, 1, &carried),
        (11, 1, &container),
        (14, 1, &containers),
        (17, 1, &map),
    ]
    .map(|(domain_id, snapshot_type, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type,
        payload,
    });
    for frame in encode_single_chunk_snapshot(1, 1, 40, &domains)? {
        write_frame(stream, &frame).await?;
    }
    Ok(())
}

async fn record_peer(mut stream: DuplexStream) -> Result<(), TestError> {
    admit_peer(&mut stream).await?;
    for (id, sequence, kind, intent, receipt, inventory_update) in [
        (
            7,
            41,
            2,
            SD_USE,
            &[8, 1][..],
            Some((1, inventory(1, 2, 2)?)),
        ),
        (
            8,
            43,
            2,
            SELF_HEAL,
            &[8, 1][..],
            Some((2, inventory(1, 1, 2)?)),
        ),
        (9, 45, 2, HEAL_USE, &[8, 18][..], None),
        (
            10,
            46,
            3,
            CONJURE,
            &[8, 1][..],
            Some((3, inventory(1, 2, 1)?)),
        ),
    ] {
        let frame = read_frame(&mut stream).await?;
        let decoded = decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            (decoded.command_id, decoded.command_type, decoded.payload),
            (id, kind, intent)
        );
        write_frame(
            &mut stream,
            &encode_command_result(1, sequence, id, CommandStatus::Accepted, receipt)?,
        )
        .await?;
        if let Some((base, updated)) = inventory_update {
            let payload = item_view::encode_character_inventory(&updated)
                .map_err(|error| format!("{error:?}"))?;
            write_frame(
                &mut stream,
                &encode_state_delta(1, sequence + 1, 9, base, base + 1, 1, &payload)?,
            )
            .await?;
        }
    }
    let paid = encode_actor_vitals(&vitals(380, 98)).map_err(|error| format!("{error:?}"))?;
    write_frame(&mut stream, &encode_state_delta(1, 48, 3, 1, 2, 1, &paid)?).await?;
    let mut extra = [0];
    assert_eq!(stream.read(&mut extra).await?, 0);
    Ok(())
}

async fn until(mut condition: impl FnMut() -> bool) {
    while !condition() {
        tokio::task::yield_now().await;
    }
}

async fn exchange() -> Result<(), TestError> {
    let (client, server) = tokio::io::duplex(64 * 1024);
    tokio::try_join!(record_peer(server), play_exchange(client))?;
    Ok(())
}

async fn play_exchange(client: DuplexStream) -> Result<(), TestError> {
    let session = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: CharacterId::decode(&identity(4))?,
            admission_material: b"c06-fixture",
            client_build_id: "c06-rune-exchange",
            supported_capabilities: CAPABILITIES,
            deadline: Duration::from_secs(5),
        },
    )
    .await?;
    let mut view =
        PlayView::new(TileCoord::new(100, 200), 0, &[])?.with_entities(actors()[1..].to_vec())?;
    let (link, commands, outbox) = play_channel();
    let session_task = tokio::spawn(run_session(session, commands, outbox));
    let initial = inventory(2, 2, 2)?;
    let after_attack = inventory(1, 2, 2)?;
    let after_heal = inventory(1, 1, 2)?;
    let after_conjure = inventory(1, 2, 1)?;
    let observed = |expected| link.inventory_panel().inventory.as_ref() == Some(expected);
    until(|| observed(&initial)).await;

    assert!(link.inventory_select(2_u64.try_into()?));
    assert!(link.inventory_use_rune());
    view.primary_click(TileCoord::new(101, 200), &link)?;
    until(|| {
        observed(&after_attack)
            && link.world_context_feedback().as_deref() == Some("Use with: completed")
    })
    .await;

    assert!(link.assign_bar_action(
        1,
        BarAction::Use {
            definition: 3152_u32.try_into()?,
            sub_type: None,
            mode: ItemUseMode::SelfActor,
        }
    ));
    link.cast_spell_slot(2_u32.try_into()?);
    until(|| observed(&after_heal)).await;

    assert!(link.inventory_select(3_u64.try_into()?));
    assert!(link.inventory_use_rune());
    view.primary_click(TileCoord::new(102, 200), &link)?;
    until(|| {
        link.world_context_feedback().as_deref()
            == Some("Use with: illegal target or blocked line of sight")
    })
    .await;
    assert!(observed(&after_heal));

    assert!(link.spell_bar_bind(&["42".into(), String::new(), String::new(), String::new()]));
    link.cast_spell_slot(NonZeroU32::MIN);
    until(|| observed(&after_conjure) && link.actor_vitals() == Some(vitals(380, 98))).await;
    drop(link);
    session_task.await?;
    Ok(())
}

#[test]
fn recorded_entity_runes_and_conjure_refresh_charges_and_show_target_refusal()
-> Result<(), TestError> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = oteryn_client_runtime::ClientRuntime::new()?;
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(10), exchange()).await?
            })?
        })?
        .join()
        .map_err(|_| std::io::Error::other("C06 recorded exchange thread panicked"))?
}
