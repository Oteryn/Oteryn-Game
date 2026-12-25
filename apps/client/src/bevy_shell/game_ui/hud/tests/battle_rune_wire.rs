//! Wire proof for Battle List rune targeting.

use super::*;

pub(super) async fn assert_battle_rune_wire(
    command: &oteryn_client_runtime::world_interaction::Command,
    rune: oteryn_session::ItemEntry,
    target: WorldSpatialEntity,
) -> TestResult {
    use oteryn_session::{
        Admission, Session, SessionError, read_frame, test_support::wire, write_frame,
    };
    use std::time::Duration;
    use wire::{
        DomainSnapshot, item_view, world_object, world_spatial, world_spatial_entities as spatial,
    };

    const CAPS: &[u32] = &[
        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        spatial::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        world_object::CAPABILITY_ITEM_USE_V1,
    ];
    let id = [1, 1, 1, 1, 1, 1, 0x70, 1, 0x80, 1, 1, 1, 1, 1, 1, 1];
    let own = WorldSpatialEntity {
        entity: EntityRef {
            identity: id,
            generation: 1,
        },
        kind: EntityKind::Player,
        position: ActorPosition {
            x: 100,
            ..target.position
        },
        ..target
    };
    let entities =
        spatial::encode_world_spatial_entities_snapshot(&spatial::WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: own.position,
            own_identity: id,
            entities: vec![own, target],
        })
        .map_err(SessionError::WorldSpatial)?;
    let inventory = item_view::encode_character_inventory(&item_view::CharacterInventory {
        main_backpack: Some(item_view::ItemEntry {
            appearance_id: 0,
            handle: std::num::NonZeroU64::MIN,
            item_definition_ref: std::num::NonZeroU32::MIN,
            ..rune
        }),
        entries: vec![rune],
        ..default()
    })
    .map_err(SessionError::ItemView)?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let server = async {
        read_frame(&mut peer).await?;
        let accepted = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id)?,
            world_id: wire::WorldId::decode(&id)?,
            channel_id: wire::ChannelId::decode(&id)?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: CAPS,
        })?;
        write_frame(&mut peer, &accepted).await?;
        for frame in wire::encode_single_chunk_snapshot(
            1,
            1,
            0,
            &[
                DomainSnapshot {
                    domain_id: world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                    revision: 1,
                    snapshot_type: spatial::SNAPSHOT_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                    payload: &entities,
                },
                DomainSnapshot {
                    domain_id: world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
                    revision: 1,
                    snapshot_type: world_object::SNAPSHOT_TYPE_WORLD_OBJECT_OVERLAY_V1,
                    payload: &[],
                },
                DomainSnapshot {
                    domain_id: item_view::STATE_DOMAIN_CHARACTER_INVENTORY,
                    revision: 1,
                    snapshot_type: item_view::SNAPSHOT_TYPE_CHARACTER_INVENTORY_V1,
                    payload: &inventory,
                },
            ],
        )? {
            write_frame(&mut peer, &frame).await?;
        }

        let frame = read_frame(&mut peer).await?;
        let sent = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(sent.command_id, 1);
        assert_eq!(sent.command_type, world_object::COMMAND_TYPE_USE_INTENT);
        let intent = world_object::decode_use_intent_target(CAPS, sent.payload)
            .map_err(SessionError::WorldObject)?;
        assert_eq!(
            intent,
            world_object::UseIntent {
                target: world_object::UseTarget::Item(rune.handle),
                use_with: Some(target.entity),
                use_with_map_item: None,
                use_with_position: None,
            }
        );
        let result = world_object::encode_use_result(world_object::UseDisposition::Committed)
            .map_err(SessionError::WorldObject)?;
        let reply = wire::encode_command_result(1, 1, 1, wire::CommandStatus::Accepted, &result)?;
        write_frame(&mut peer, &reply).await?;
        TestResult::Ok(())
    };
    let client = async {
        let mut session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id)?,
                admission_material: b"battle-rune-test",
                client_build_id: "battle-rune-test",
                supported_capabilities: CAPS,
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        let feedback =
            oteryn_client_runtime::world_interaction::send(&mut session, command).await?;
        assert_eq!(feedback, "Use with: completed");
        TestResult::Ok(())
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::try_join!(client, server)
    })
    .await??;
    Ok(())
}
