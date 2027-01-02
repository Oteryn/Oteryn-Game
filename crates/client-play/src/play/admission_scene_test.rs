use super::test_support::{CHANNEL, Stack, WORLD};
use oteryn_renderer::TileCoord;
use oteryn_session::test_support::wire::{
    self, DomainSnapshot, world_map, world_spatial_entities as entities,
};

#[path = "admission_draw_test.rs"]
mod draw;

fn id(value: u8) -> [u8; 16] {
    let mut bytes = [value; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

fn frames(world: [u8; 16], channel: [u8; 16]) -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
    frames_with(world, channel, Vec::new())
}

fn frames_with(
    world: [u8; 16],
    channel: [u8; 16],
    tiles: Vec<world_map::MapTile>,
) -> Result<Vec<Vec<u8>>, Box<dyn std::error::Error>> {
    use entities::*;
    let caps = [4, 6, 18, 286];
    let own = WorldSpatialEntity {
        motion: None,
        display_name: Some(
            wire::entity_names::EntityDisplayName::new("Ari")
                .map_err(|error| format!("{error:?}"))?,
        ),
        entity: EntityRef {
            identity: id(1),
            generation: 1,
        },
        kind: EntityKind::Player,
        position: wire::world_spatial::ActorPosition {
            x: 100,
            y: 200,
            floor: 7,
        },
        detail: EntityDetail::Actor {
            direction: wire::world_spatial::StepDirection::South,
            appearance_ref: 0,
            health_percent: 100,
        },
    };
    let neighbour = WorldSpatialEntity {
        kind: EntityKind::Creature,
        entity: EntityRef {
            identity: id(2),
            generation: 1,
        },
        position: wire::world_spatial::ActorPosition {
            x: 101,
            ..own.position
        },
        display_name: Some(
            wire::entity_names::EntityDisplayName::new("Rat")
                .map_err(|error| format!("{error:?}"))?,
        ),
        ..own
    };
    let spatial = encode_world_spatial_entities_snapshot_with_fields(
        &WorldSpatialEntitiesSnapshot {
            content_generation: [17; 32],
            actor_position: own.position,
            own_identity: own.entity.identity,
            entities: vec![own, neighbour],
        },
        EntityFields::selected(&caps),
        &EntityLights::new(),
    )
    .map_err(|error| format!("{error:?}"))?;
    let map = world_map::encode_world_map_snapshot(&world_map::WorldMapViewSnapshot {
        header: world_map::MapViewHeader {
            origin: own.position,
            first_visible_floor: own.position.floor,
            content_generation: [17; 32],
            bundle_digest: [3; 32],
            reset_epoch: 1,
        },
        tiles,
    })
    .map_err(|error| format!("{error:?}"))?;
    let inventory = wire::item_view::encode_character_inventory(&Default::default())
        .map_err(|error| format!("{error:?}"))?;
    let mut frames = vec![wire::encode_server_accepted(&wire::ServerAcceptedValue {
        game_session_id: wire::GameSessionId::decode(&id(3))?,
        world_id: wire::WorldId::decode(&world)?,
        channel_id: wire::ChannelId::decode(&channel)?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: &caps,
    })?];
    frames.extend(wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
            DomainSnapshot {
                domain_id: 17,
                revision: 1,
                snapshot_type: 1,
                payload: &map,
            },
        ],
    )?);
    Ok(frames)
}

#[test]
fn review_admitted_first_scene_projects_wire_entities_and_presentations()
-> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let run = || -> Result<(), Box<dyn std::error::Error>> {
                let (world, channel) = route_ids()?;
                let stack = Stack::start_with_frames(Vec::new(), frames(world, channel)?)?;
                let client = crate::ClientBootstrap::new()?.with_native_login(stack.config());
                let admission = client.request_gameplay_entry()?;
                let view = admission.play_view()?;
                assert_eq!(view.floor(), 7);
                let target = view.scene().target_at(TileCoord::new(101, 200));
                assert_eq!((target.is_some(), view.scene().name_count()), (true, 2));
                drop(admission);
                client.shutdown();
                stack.finish();
                Ok(())
            };
            run().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "admission scene test thread failed")?
        .map_err(Into::into)
}

fn route_ids() -> Result<([u8; 16], [u8; 16]), &'static str> {
    Ok((
        super::parse_uuid_v7(WORLD).ok_or("World ID")?,
        super::parse_uuid_v7(CHANNEL).ok_or("Channel ID")?,
    ))
}

#[test]
fn node_acceptance_must_match_the_confirmed_world_and_channel()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::GameplayEntryError;
    crate::account_services::test_server::test_thread(|| {
        let (world, channel) = route_ids()?;
        let mut unexpected = Vec::new();
        for (field, world, channel) in [("World", id(4), channel), ("Channel", world, id(5))] {
            let stack = Stack::start_with_frames(Vec::new(), frames(world, channel)?)?;
            let client = crate::ClientBootstrap::new()?.with_native_login(stack.config());
            let result = client.request_gameplay_entry();
            if !matches!(result, Err(GameplayEntryError::TopologyUnavailable)) {
                unexpected.push((field, result.as_ref().err().cloned()));
            }
            drop(result);
            client.shutdown();
            stack.finish();
        }
        assert!(
            unexpected.is_empty(),
            "node route mismatch escaped admission refusal: {unexpected:?}"
        );
        Ok(())
    })
}
