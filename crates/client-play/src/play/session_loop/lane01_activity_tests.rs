use super::{
    lane01_end_tests::id,
    lane01_marks_tests::{Error, scenario},
};
use oteryn_protocol_oteryn::{self as wire, FoundationProtocolError};
use oteryn_session::write_frame;

pub(super) async fn write_activity_handoff(
    peer: &mut tokio::io::DuplexStream,
    caps: &[u32],
    requires_ack: bool,
    destination_sequence: Option<u64>,
    source_sequence: u64,
) -> Result<(), Error> {
    use wire::{
        DomainSnapshot,
        activity_scope::{self, ActivityScope, ActivityScopeSnapshot},
        world_spatial_entities as spatial,
    };
    let scope = ActivityScopeSnapshot {
        handoff: id(30),
        source_session: id(1),
        session: id(2),
        scope: ActivityScope::Instance {
            world: id(20),
            instance: id(31),
        },
        scope_generation: 2,
        connection_generation: 2,
        lease_generation: 2,
        selection: caps.to_vec(),
        requires_ack,
    };
    let encode = |scope: &ActivityScopeSnapshot| {
        activity_scope::encode_activity_scope(scope).map_err(|error| format!("{error:?}"))
    };
    for frame in wire::encode_single_chunk_snapshot(
        1,
        2,
        source_sequence,
        &[DomainSnapshot {
            domain_id: 99,
            revision: 1,
            snapshot_type: 1,
            payload: &encode(&scope)?,
        }],
    )? {
        write_frame(peer, &frame).await?;
    }
    if let Some(sequence) = destination_sequence {
        let scope = ActivityScopeSnapshot {
            requires_ack: false,
            ..scope.clone()
        };
        let position = wire::world_spatial::ActorPosition {
            x: 102,
            y: 200,
            floor: 7,
        };
        let own_identity = id(4);
        let world = spatial::encode_world_spatial_entities_snapshot(
            &spatial::WorldSpatialEntitiesSnapshot {
                content_generation: [1; 32],
                actor_position: position,
                own_identity,
                entities: vec![spatial::WorldSpatialEntity {
                    entity: spatial::EntityRef {
                        identity: own_identity,
                        generation: 1,
                    },
                    position,
                    kind: spatial::EntityKind::Player,
                    motion: None,
                    display_name: None,
                    detail: spatial::EntityDetail::Actor {
                        direction: wire::world_spatial::StepDirection::South,
                        appearance_ref: 0,
                        health_percent: 100,
                    },
                }],
            },
        )
        .map_err(|error| format!("{error:?}"))?;
        let payload = encode(&scope)?;
        let inventory = wire::item_view::encode_character_inventory(&Default::default())
            .map_err(|error| format!("{error:?}"))?;
        let container = wire::item_view::encode_open_container(&Default::default())
            .map_err(|error| format!("{error:?}"))?;
        let mut domains = vec![DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 2,
            payload: &world,
        }];
        if !caps.contains(&18) {
            domains.push(DomainSnapshot {
                domain_id: 2,
                revision: 0,
                snapshot_type: 1,
                payload: &[],
            });
        }
        domains.push(DomainSnapshot {
            domain_id: 99,
            revision: 2,
            snapshot_type: 1,
            payload: &payload,
        });
        if caps.contains(&4) {
            domains.extend(
                [(9, &inventory), (11, &container)].map(|(domain_id, payload)| DomainSnapshot {
                    domain_id,
                    revision: 1,
                    snapshot_type: 1,
                    payload,
                }),
            );
        }
        let map = if caps.contains(&18) {
            use wire::world_map::{self, MapViewHeader, WorldMapViewSnapshot};
            world_map::encode_world_map_snapshot(&WorldMapViewSnapshot {
                header: MapViewHeader {
                    content_generation: [1; 32],
                    bundle_digest: [2; 32],
                    reset_epoch: 1,
                    origin: position,
                    first_visible_floor: world_map::first_visible_floor_start(position.floor),
                },
                tiles: Vec::new(),
            })
            .map_err(|error| format!("{error:?}"))?
        } else {
            Vec::new()
        };
        if !map.is_empty() {
            domains.push(DomainSnapshot {
                domain_id: 17,
                revision: 1,
                snapshot_type: 1,
                payload: &map,
            });
        }
        for frame in wire::encode_single_chunk_snapshot(2, 1, sequence, &domains)? {
            write_frame(peer, &frame).await?;
        }
    }
    Ok(())
}

#[cfg_attr(not(bevy_shell), test)]
pub fn activity_barrier_preserves_diagnostic_with_narrower_destination_selection()
-> Result<(), Error> {
    scenario(async {
        let trace = wire::connection_trace::CAPABILITY_CONNECTION_TRACE_V1;
        let (link, mut peer, task) =
            crate::play::PlayLink::fixture_start_wire(&[6, trace, 21, 117]).await?;
        write_activity_handoff(&mut peer, &[6, trace, 117], true, None, 41).await?;
        write_frame(
            &mut peer,
            &wire::encode_protocol_error_with_trace(
                FoundationProtocolError::MalformedFrame,
                2,
                &id(0xcd),
            )?,
        )
        .await?;
        task.await?;
        let status = crate::play::test_window::offline_training_logout_status(link)?;
        assert!(
            status
                .contains("Server error 1001. Connection trace cdcdcdcdcdcd70cd80cdcdcdcdcdcdcd."),
            "destination-selected trace was discarded: {status:?}"
        );
        Ok(())
    })
}
