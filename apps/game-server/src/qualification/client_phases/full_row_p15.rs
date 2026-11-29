//! Shared authored-map and admission helpers for the P15 exercise journey.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::{
    inventory_capacity::InventoryCapacity,
    item_view::{CharacterInventory, ItemHandle},
    world_map::{MapDefinition, MapOrigin, MapTile},
};

const EXERCISE_SWORD: u32 = 28552;

pub(super) fn carried_weapon(client: &DevClientSession) -> TestResult<(ItemHandle, u32, u16)> {
    let index = provisioning::item_index()?;
    let reference = provisioning::item_reference(&index, EXERCISE_SWORD)?;
    let inventory = client.inventory().ok_or("inventory frame missing")?;
    let mut swords = inventory
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == reference);
    let item = swords
        .next()
        .ok_or("fixture exercise sword missing from the main backpack")?;
    if swords.next().is_some() {
        return Err("multiple exercise swords were visible in the main backpack".into());
    }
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
    inventory: CharacterInventory,
    capacity: Option<InventoryCapacity>,
    initial_capacity_sequence: u64,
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
            inventory: client
                .inventory()
                .cloned()
                .ok_or("P15 admission inventory missing")?,
            capacity: None,
            initial_capacity_sequence: client
                .session_mut()
                .last_server_sequence()
                .checked_add(1)
                .ok_or("P15 admission sequence overflow")?,
        })
    }

    pub(super) fn observe(&mut self, client: &mut DevClientSession) -> TestResult {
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
                SessionEvent::Inventory(delta) if delta.value != self.inventory => {
                    return Err(format!(
                        "unexpected P15 inventory change at {}",
                        delta.server_sequence
                    )
                    .into());
                }
                SessionEvent::ContainerViews(_) | SessionEvent::OpenContainer(_) => {
                    return Err(format!("unexpected P15 container publication: {event:?}").into());
                }
                SessionEvent::InventoryCapacity(delta) => {
                    if self.capacity.is_none()
                        && delta.server_sequence != self.initial_capacity_sequence
                    {
                        return Err(format!(
                            "first P15 capacity frame arrived at {}, expected {}",
                            delta.server_sequence, self.initial_capacity_sequence
                        )
                        .into());
                    }
                    if *self.capacity.get_or_insert(delta.value) != delta.value {
                        return Err(format!(
                            "unexpected P15 capacity change at {}",
                            delta.server_sequence
                        )
                        .into());
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(super) fn finish(&mut self, client: &mut DevClientSession) -> TestResult {
        self.observe(client)?;
        self.capacity
            .ok_or("P15 admission capacity publication missing")?;
        Ok(())
    }

    pub(super) async fn handle(&mut self, client: &mut DevClientSession) -> TestResult<ItemHandle> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            self.observe(client)?;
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
        let reference = provisioning::item_reference(&index, 28565)?;
        let tile = self
            .tile
            .as_ref()
            .ok_or("P15 dummy tile missing from live map")?;
        let mut matches = tile
            .items
            .iter()
            .filter(|item| item.definition == MapDefinition::Item(reference));
        let item = matches
            .next()
            .ok_or("P15 public dummy i28565 missing from live tile")?;
        if matches.next().is_some() {
            return Err("P15 public dummy i28565 appeared more than once".into());
        }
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
        dummy.observe(client)?;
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
    evidence(&format!(
        "FIXTURE row={row} item=i{EXERCISE_SWORD} quantity=1 session={:?}",
        setup.join_snapshot().game_session_id
    ));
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
