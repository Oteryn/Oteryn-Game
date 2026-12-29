//! A scripted server for tests that hold the view and its link themselves, as the window does.
use super::{Error, admit, admit_item_peer, carried, identity};
use crate::play::{PlayLink, PlayView, play_channel, run_session};
use oteryn_client_runtime::ClientRuntime;
use oteryn_protocol_oteryn::{
    self as wire,
    world_map::{
        DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1, MapDefinition, MapItem, MapOrigin, MapTile,
        MapViewHeader, SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1, STATE_DOMAIN_WORLD_MAP_VIEW,
        WorldMapViewDelta, WorldMapViewSnapshot, encode_world_map_delta, encode_world_map_snapshot,
    },
    world_spatial as motion, world_spatial_entities as spatial,
};
use oteryn_renderer::TileCoord;
use oteryn_session::{ActorPosition, CommandStatus, WorldSpatialEntity};
use std::{collections::BTreeMap, num::NonZeroU32, time::Duration};
use tokio::io::DuplexStream;

const CAPS: &[u32] = &[4, 6, 11, 15, 18, 28];
const LIMIT: Duration = Duration::from_secs(10);
pub(crate) const BUNDLE: [u8; 32] = [2; 32];
/// Where the player joins.
pub(crate) const OWN: ActorPosition = ActorPosition {
    x: 100,
    y: 100,
    floor: 7,
};

pub(crate) fn debug(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

/// Runs a test that joins a session on a stack that holds it.
pub(crate) fn on_large_stack(test: fn() -> Result<(), Error>) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(test)?
        .join()
        .map_err(|_| "the scenario panicked")?
}

/// A tile with one unmovable thing for each `(ordinal, appearance)`; ordinal 0 is the ground.
pub(crate) fn tile(position: ActorPosition, things: &[(u8, u16)]) -> MapTile {
    let items = things
        .iter()
        .map(|(ordinal, appearance_id)| MapItem {
            definition: if *ordinal == 0 {
                MapDefinition::Terrain(NonZeroU32::MIN)
            } else {
                MapDefinition::Item(NonZeroU32::MIN.saturating_add(u32::from(*ordinal)))
            },
            count: 1,
            sub_type: 0,
            origin: MapOrigin::BaseOrdinal {
                ordinal: *ordinal,
                object_revision: 1,
            },
            appearance_id: *appearance_id,
        })
        .collect();
    MapTile {
        position,
        items,
        more: false,
        ground_speed: 0,
    }
}

/// An actor on `position`; the player is number 4.
pub(crate) fn actor(
    number: u8,
    kind: spatial::EntityKind,
    position: ActorPosition,
    health_percent: u8,
) -> WorldSpatialEntity {
    WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind,
        entity: spatial::EntityRef {
            identity: identity(number),
            generation: 1,
        },
        position,
        detail: spatial::EntityDetail::Actor {
            direction: motion::StepDirection::South,
            appearance_ref: 0,
            health_percent,
        },
    }
}

/// The server's end of a joined session. The client's end runs on `runtime`.
pub(crate) struct Served {
    runtime: ClientRuntime,
    peer: DuplexStream,
    /// The last sequence the server used.
    sequence: u64,
    revisions: BTreeMap<u32, u64>,
    header: MapViewHeader,
}

impl Served {
    /// Joins at [`OWN`] with this map.
    pub(crate) fn join(
        tiles: Vec<MapTile>,
        first_visible_floor: i16,
    ) -> Result<(Self, PlayView, PlayLink), Error> {
        let header = MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: BUNDLE,
            reset_epoch: 1,
            origin: OWN,
            first_visible_floor,
        };
        let map =
            encode_world_map_snapshot(&WorldMapViewSnapshot { header, tiles }).map_err(debug)?;
        let view = PlayView::new(TileCoord::new(OWN.x, OWN.y), OWN.floor, &[]).map_err(debug)?;
        let items = carried();
        let runtime = ClientRuntime::new()?;
        let (peer, view, link) = runtime.block_on(async {
            let (client, mut peer) = tokio::io::duplex(64 * 1024);
            let (session, admitted) = tokio::join!(
                admit(client, CAPS),
                admit_item_peer(&mut peer, CAPS, &items, Some(&map))
            );
            admitted?;
            let session = session?;
            let view = view.with_join_scene(&session).map_err(debug)?;
            let (link, commands, outbox) = play_channel();
            tokio::spawn(run_session(session, commands, outbox));
            Ok::<_, Error>((peer, view, link))
        })??;
        let served = Self {
            runtime,
            peer,
            sequence: 40,
            revisions: BTreeMap::new(),
            header,
        };
        Ok((served, view, link))
    }

    fn send_delta(&mut self, domain: u32, delta_type: u32, payload: &[u8]) -> Result<(), Error> {
        self.sequence += 1;
        let revision = self.revisions.entry(domain).or_insert(1);
        let frame = wire::encode_state_delta(
            1,
            self.sequence,
            domain,
            *revision,
            *revision + 1,
            delta_type,
            payload,
        )?;
        *revision += 1;
        self.runtime
            .block_on(oteryn_session::write_frame(&mut self.peer, &frame))??;
        Ok(())
    }

    /// The server changes what the player at `own` sees of the actors.
    pub(crate) fn send_actors(
        &mut self,
        own: ActorPosition,
        enter: Vec<WorldSpatialEntity>,
        update: Vec<WorldSpatialEntity>,
    ) -> Result<(), Error> {
        let payload = spatial::encode_world_spatial_entities_delta_with_item_handles(
            &spatial::WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position: own,
                enter,
                update,
                leave: Vec::new(),
            },
        )
        .map_err(debug)?;
        self.send_delta(1, spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2, &payload)
    }

    /// The server changes the map around `origin`.
    pub(crate) fn send_map(
        &mut self,
        origin: ActorPosition,
        first_visible_floor: i16,
        tiles: Vec<MapTile>,
    ) -> Result<(), Error> {
        let before = self.header;
        self.header = MapViewHeader {
            origin,
            first_visible_floor,
            ..before
        };
        let delta = WorldMapViewDelta {
            header: self.header,
            tiles,
            cleared: Vec::new(),
        };
        let payload = encode_world_map_delta(&before, &delta).map_err(debug)?;
        self.send_delta(
            STATE_DOMAIN_WORLD_MAP_VIEW,
            DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1,
            &payload,
        )
    }

    /// The server replaces the whole map, as it does when the player changes the floor: a map
    /// delta cannot carry that.
    pub(crate) fn replace_map(
        &mut self,
        origin: ActorPosition,
        first_visible_floor: i16,
        tiles: Vec<MapTile>,
    ) -> Result<(), Error> {
        self.header = MapViewHeader {
            origin,
            first_visible_floor,
            ..self.header
        };
        let payload = encode_world_map_snapshot(&WorldMapViewSnapshot {
            header: self.header,
            tiles,
        })
        .map_err(debug)?;
        self.sequence += 1;
        let revision = self
            .revisions
            .entry(STATE_DOMAIN_WORLD_MAP_VIEW)
            .or_insert(1);
        *revision += 1;
        // A snapshot after the one of the join; the sequence tells several apart.
        let frames = wire::encode_single_chunk_snapshot(
            1,
            self.sequence,
            self.sequence,
            &[wire::DomainSnapshot {
                domain_id: STATE_DOMAIN_WORLD_MAP_VIEW,
                revision: *revision,
                snapshot_type: SNAPSHOT_TYPE_WORLD_MAP_VIEW_SNAPSHOT_V1,
                payload: &payload,
            }],
        )?;
        let peer = &mut self.peer;
        self.runtime.block_on(async {
            for frame in frames {
                oteryn_session::write_frame(peer, &frame).await?;
            }
            Ok::<_, Error>(())
        })?
    }

    /// Reads the next command of the client and accepts it with `reply`; returns its payload.
    pub(crate) fn answer(&mut self, command_type: u32, reply: &[u8]) -> Result<Vec<u8>, Error> {
        self.sequence += 1;
        let sequence = self.sequence;
        let peer = &mut self.peer;
        self.runtime
            .block_on(async {
                tokio::time::timeout(LIMIT, async {
                    let sent = oteryn_session::read_frame(peer).await?;
                    let envelope = wire::decode_wire_envelope(&sent)?;
                    let command = envelope.client_command(1)?;
                    assert_eq!(command.command_type, command_type);
                    let result = wire::encode_command_result(
                        1,
                        sequence,
                        command.command_id,
                        CommandStatus::Accepted,
                        reply,
                    )?;
                    oteryn_session::write_frame(peer, &result).await?;
                    Ok::<_, Error>(command.payload.to_vec())
                })
                .await
            })?
            .map_err(|_| format!("command {command_type} was never sent"))?
    }

    /// Runs shell ticks until the client shows what the server sent.
    pub(crate) fn tick_until(
        &self,
        what: &str,
        view: &mut PlayView,
        link: &PlayLink,
        done: impl Fn(&PlayView) -> bool,
    ) -> Result<(), Error> {
        let ticks = async {
            loop {
                view.tick(link).map_err(debug)?;
                if done(view) {
                    return Ok::<_, Error>(());
                }
                tokio::task::yield_now().await;
            }
        };
        self.runtime
            .block_on(async { tokio::time::timeout(LIMIT, ticks).await })?
            .map_err(|_| format!("{what} was never shown"))?
    }
}
