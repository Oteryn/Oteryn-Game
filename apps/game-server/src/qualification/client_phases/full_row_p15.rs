//! Shared authored-map and admission helpers for the P15 exercise journey.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{
    item_view::ItemHandle,
    world_map::{MapDefinition, MapOrigin, MapTile},
};

const EXERCISE_SWORD: u32 = 28552;

pub(super) fn carried_weapon(client: &DevClientSession) -> TestResult<(ItemHandle, u32, u16)> {
    let index = provisioning::item_index()?;
    let reference = provisioning::item_reference(&index, EXERCISE_SWORD)?;
    let inventory = client.inventory().ok_or("inventory frame missing")?;
    let item = inventory
        .entries
        .iter()
        .find(|item| item.item_definition_ref == reference)
        .ok_or("fixture exercise sword missing from the main backpack")?;
    Ok((item.handle, 500, weapon_range(EXERCISE_SWORD)))
}

fn weapon_range(id: u32) -> u16 {
    if matches!(id, 28543..=28545 | 28555..=28557) {
        7
    } else {
        1
    }
}

pub(super) fn dummy_distance(at: TilePos, dummy: TilePos) -> Option<u16> {
    (at.floor == dummy.floor).then(|| at.x.abs_diff(dummy.x).max(at.y.abs_diff(dummy.y)))
}

pub(super) struct DummyView {
    target: ActorPosition,
    origin: ActorPosition,
    tile: Option<MapTile>,
}

impl DummyView {
    pub(super) fn admitted(client: &mut DevClientSession, target: TilePos) -> TestResult<Self> {
        let target = ActorPosition {
            x: i32::from(target.x),
            y: i32::from(target.y),
            floor: -i16::from(target.floor),
        };
        let map = client
            .session_mut()
            .world_map_snapshot()
            .ok_or("world-map admission snapshot missing")?;
        Ok(Self {
            target,
            origin: map.header.origin,
            tile: map.tiles.into_iter().find(|tile| tile.position == target),
        })
    }

    fn observe(&mut self, client: &mut DevClientSession) {
        for event in client.take_events() {
            match event {
                SessionEvent::WorldMap(delta) => {
                    self.origin = delta.value.header.origin;
                    if delta.value.cleared.contains(&self.target) {
                        self.tile = None;
                    }
                    if let Some(tile) = delta
                        .value
                        .tiles
                        .into_iter()
                        .find(|tile| tile.position == self.target)
                    {
                        self.tile = Some(tile);
                    }
                }
                SessionEvent::WorldMapSnapshot(snapshot) => {
                    self.origin = snapshot.value.header.origin;
                    self.tile = snapshot
                        .value
                        .tiles
                        .into_iter()
                        .find(|tile| tile.position == self.target);
                }
                _ => {}
            }
        }
    }

    pub(super) async fn handle(&mut self, client: &mut DevClientSession) -> TestResult<ItemHandle> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            self.observe(client);
            if self.origin == client.world_spatial().actor_position {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "current world-map origin missing for planned dummy {:?}",
                    self.target
                )
                .into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
        }
        let index = provisioning::item_index()?;
        let refs = (28558..=28565)
            .map(|id| provisioning::item_reference(&index, id))
            .collect::<TestResult<Vec<_>>>()?;
        let item = self.tile.as_ref().and_then(|tile| {
            tile.items.iter().find(|item| {
                matches!(item.definition, MapDefinition::Item(reference) if refs.contains(&reference))
            })
        }).ok_or_else(|| format!("live map missing authored exercise dummy at {:?}", self.target))?;
        match item.origin {
            MapOrigin::Handle(handle) => Ok(handle),
            origin => Err(format!("exercise dummy at {:?} has live map origin {origin:?}; need a handle for EXERCISE_TRAINING", self.target).into()),
        }
    }
}

pub(super) async fn walk_to_probe(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    dummy: &mut DummyView,
) -> TestResult {
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("planned STEP has no landing")?;
        let step = harness_support::route_step(
            client,
            direction,
            ActorPosition {
                x: i32::from(expected.x),
                y: i32::from(expected.y),
                floor: -i16::from(expected.floor),
            },
        )
        .await?;
        if step.step_wait_ms != 0 {
            client
                .service_liveness(Duration::from_millis(u64::from(step.step_wait_ms)))
                .await?;
        }
        verdict::Harness::global().progress("walk");
        dummy.observe(client);
    }
    Ok(())
}

pub(super) fn dummy_positions(bytes: &[u8]) -> TestResult<std::collections::BTreeSet<TilePos>> {
    let mut positions = std::collections::BTreeSet::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            if tile.items.iter().any(|item| {
                let key = &manifest.palette[item.palette as usize].key;
                (28558..=28565).any(|id| key == &format!("oteryn:item.tibia.i{id}"))
            }) {
                positions.insert(TilePos {
                    x: tile.x,
                    y: tile.y,
                    floor: sector.floor,
                });
            }
        }
        Ok(())
    })?;
    Ok(positions)
}

pub(super) async fn exercise_character(
    clients: &SeamClients<'_>,
    row: &str,
    tag: u8,
) -> TestResult<DevClientSession> {
    character_prep::declare_seeded(
        row,
        "exercise sword i28552",
        "exercise range and charge persistence",
    );
    let setup = connect_character(clients, 0xb4, 0).await?;
    character_prep::grant_item(&setup, EXERCISE_SWORD, 1).await?;
    let setup_session = setup.join_snapshot().game_session_id;
    // Admit only after the fixture session has committed logout.
    let mut setup = setup;
    harness_support::asserted_logout(&mut setup, clients.url).await?;
    drop(setup);

    let client = connect_character(clients, tag, 0).await?;
    if client.join_snapshot().game_session_id == setup_session {
        return Err("exercise journey reused the fixture session".into());
    }
    Ok(client)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_respects_floor_and_weapon_family() {
        let dummy = TilePos {
            x: 10,
            y: 20,
            floor: 7,
        };
        assert_eq!(
            dummy_distance(
                TilePos {
                    x: 12,
                    y: 21,
                    floor: 7
                },
                dummy
            ),
            Some(2)
        );
        assert_eq!(
            dummy_distance(
                TilePos {
                    x: 10,
                    y: 20,
                    floor: 6
                },
                dummy
            ),
            None
        );
        assert_eq!(weapon_range(28552), 1);
        assert_eq!(weapon_range(28557), 7);
    }
}
