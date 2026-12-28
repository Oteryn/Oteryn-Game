use oteryn_client_runtime::world_interaction::{Action, Target, world_object};
use oteryn_protocol_oteryn::{self as wire, DomainSnapshot, world_spatial_entities as spatial};
use oteryn_session::{ActorPosition, Admission, CommandStatus, ItemHandle, Session};
use std::time::Duration;
use tokio::io::DuplexStream;

#[cfg(bevy_shell)]
#[path = "served_view.rs"]
pub(crate) mod served_view;

pub(crate) type Error = Box<dyn std::error::Error + Send + Sync>;

pub(crate) fn identity(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

const SPOT: ActorPosition = ActorPosition {
    x: 100,
    y: 100,
    floor: 7,
};

pub(crate) async fn admit_peer(stream: &mut DuplexStream, caps: &[u32]) -> Result<(), Error> {
    admit_item_peer(stream, caps, &carried(), None).await
}

pub(crate) async fn admit_item_peer(
    stream: &mut DuplexStream,
    caps: &[u32],
    items: &wire::item_view::CharacterInventory,
    map: Option<&[u8]>,
) -> Result<(), Error> {
    assert_eq!(
        wire::decode_wire_envelope(&oteryn_session::read_frame(stream).await?)?.message_type(),
        wire::MessageType::ClientBootstrap
    );
    let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&identity(1))?,
        world_id: wire::WorldId::decode(&identity(2))?,
        channel_id: wire::ChannelId::decode(&identity(3))?,
        connection_generation: 1,
        current_server_sequence: 40,
        next_command_id: 7,
        schema_revision: 1,
        selected_capabilities: caps,
    })?;
    oteryn_session::write_frame(stream, &accepted).await?;
    let own = spatial::WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: spatial::EntityKind::Player,
        entity: spatial::EntityRef {
            identity: identity(4),
            generation: 1,
        },
        position: SPOT,
        detail: spatial::EntityDetail::Actor {
            direction: wire::world_spatial::StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    };
    let spatial = spatial::encode_world_spatial_entities_snapshot_with_item_handles(
        &spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [1; 32],
            actor_position: SPOT,
            own_identity: own.entity.identity,
            entities: vec![own],
        },
    )
    .map_err(|error| format!("{error:?}"))?;
    let inventory = wire::item_view::encode_character_inventory_with_appearances(
        items,
        false,
        caps.contains(&499),
    )
    .map_err(|error| format!("{error:?}"))?;
    let container = wire::item_view::encode_open_container(&Default::default())
        .map_err(|error| format!("{error:?}"))?;
    let overlay = world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let mut domains = vec![
        DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 2,
            payload: &spatial,
        },
        DomainSnapshot {
            domain_id: 9,
            revision: 0,
            snapshot_type: 1,
            payload: &inventory,
        },
        DomainSnapshot {
            domain_id: 11,
            revision: 0,
            snapshot_type: 1,
            payload: &container,
        },
    ];
    use wire::world_map as world;
    let default_map;
    let map = if map.is_none() && caps.contains(&world::CAPABILITY_WORLD_MAP_VIEW_V1) {
        default_map = world::encode_world_map_snapshot(&world::WorldMapViewSnapshot {
            header: world::MapViewHeader {
                content_generation: [1; 32],
                bundle_digest: [2; 32],
                reset_epoch: 0,
                origin: SPOT,
                first_visible_floor: SPOT.floor,
            },
            tiles: Vec::new(),
        })
        .map_err(|error| format!("{error:?}"))?;
        Some(default_map.as_slice())
    } else {
        map
    };
    if let Some(payload) = map {
        domains.push(DomainSnapshot {
            domain_id: world::STATE_DOMAIN_WORLD_MAP_VIEW,
            revision: 1,
            snapshot_type: world::SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
            payload,
        });
    } else {
        domains.insert(
            1,
            DomainSnapshot {
                domain_id: 2,
                revision: 0,
                snapshot_type: 1,
                payload: &overlay,
            },
        );
    }
    for frame in wire::encode_single_chunk_snapshot(1, 1, 40, &domains)? {
        oteryn_session::write_frame(stream, &frame).await?;
    }
    Ok(())
}

pub(crate) async fn admit(
    stream: DuplexStream,
    caps: &[u32],
) -> Result<Session<DuplexStream>, Error> {
    Ok(Session::admit(
        stream,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&identity(4))?,
            admission_material: b"grant",
            client_build_id: "client-gap-receipts-test",
            supported_capabilities: caps,
            deadline: Duration::from_secs(3),
        },
    )
    .await?)
}

pub(crate) async fn exchange(
    stream: &mut DuplexStream,
    index: u64,
    kind: u32,
    payload: &[u8],
    status: CommandStatus,
    reply: &[u8],
) -> Result<(), Error> {
    assert_eq!(
        oteryn_session::read_frame(stream).await?,
        // Every ordinary command carries the admitted GameSession id from `admit_item_peer`.
        wire::encode_client_command_for_session(
            1,
            &wire::ClientCommandValue {
                command_id: 7 + index,
                command_type: kind,
                payload,
            },
            &identity(1),
        )?
    );
    oteryn_session::write_frame(
        stream,
        &wire::encode_command_result(1, 41 + index, 7 + index, status, reply)?,
    )
    .await?;
    Ok(())
}

fn carried() -> wire::item_view::CharacterInventory {
    use std::num::NonZeroU32;
    wire::item_view::CharacterInventory {
        main_backpack: Some(wire::item_view::ItemEntry {
            appearance_id: 0,
            handle: ItemHandle::MAX,
            item_definition_ref: NonZeroU32::MIN,
            count: NonZeroU32::MIN,
            sub_type: 0,
        }),
        entries: vec![wire::item_view::ItemEntry {
            appearance_id: 0,
            handle: ItemHandle::MIN,
            item_definition_ref: NonZeroU32::MIN,
            count: NonZeroU32::MIN,
            sub_type: 0,
        }],
        ..Default::default()
    }
}

fn use_receipt(
    extension: Option<u32>,
    reply: Vec<u8>,
    expected: &'static str,
) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let mut caps = vec![4, 6, 15, 66];
                    caps.extend(extension);
                    let (client, mut server) = tokio::io::duplex(4096);
                    let selected = caps.clone();
                    let peer = tokio::spawn(async move {
                        admit_peer(&mut server, &selected).await?;
                        exchange(
                            &mut server,
                            0,
                            world_object::COMMAND_TYPE_USE_INTENT,
                            &world_object::encode_use_item_intent(ItemHandle::MIN),
                            CommandStatus::Accepted,
                            &reply,
                        )
                        .await
                    });
                    let mut session = admit(client, &caps).await?;
                    let (link, mut commands, outbox) = crate::play::play_channel();
                    outbox.inventory_initialize(Some(carried()), false);
                    let view = crate::play::PlayView::new(
                        oteryn_renderer::TileCoord::new(SPOT.x, SPOT.y),
                        7,
                        &[],
                    )?;
                    let menu = oteryn_client_ui::world_interaction::menu::Menu::new(
                        Target::Item(ItemHandle::MIN),
                        false,
                        false,
                    );
                    assert!(view.world_context_choose(&link, &menu, Action::Use));
                    let crate::combat_input::PlayCommand::WorldContext(command) =
                        commands.try_recv()?
                    else {
                        return Err("expected a USE command".into());
                    };
                    outbox.world_context_run(&mut session, &command).await?;
                    #[cfg(bevy_shell)]
                    if extension.is_some() {
                        let notices = link.take_window_notices();
                        assert_eq!(notices.len(), 1);
                        assert_eq!(notices[0].text, expected);
                        assert!(link.take_window_notices().is_empty());
                        assert!(link.world_context_feedback().is_none());
                    } else {
                        assert_eq!(link.world_context_feedback().as_deref(), Some(expected));
                    }
                    #[cfg(not(bevy_shell))]
                    assert_eq!(link.world_context_feedback().as_deref(), Some(expected));
                    peer.await??;
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "USE receipt test failed")?
}

#[test]
fn gap_0593_potion_utterance_reaches_native_feedback() -> Result<(), Error> {
    let utterance = world_object::PotionUtterance::Restore;
    use_receipt(
        Some(world_object::CAPABILITY_POTION_UTTERANCE_V1),
        world_object::encode_use_result_with_utterance(
            world_object::UseDisposition::Committed,
            None,
            Some(utterance),
        )
        .map_err(|error| format!("{error:?}"))?,
        utterance.text(),
    )
}

#[test]
fn gap_0594_reward_occurrence_reaches_native_feedback() -> Result<(), Error> {
    use_receipt(
        Some(world_object::CAPABILITY_GAMEPLAY_OCCURRENCES_V1),
        world_object::encode_use_reward_result([7; 16]).map_err(|error| format!("{error:?}"))?,
        "You found a reward.",
    )
}

#[test]
fn legacy_use_receipt_keeps_old_bytes() -> Result<(), Error> {
    use_receipt(None, vec![8, 1], "Use: completed")
}
