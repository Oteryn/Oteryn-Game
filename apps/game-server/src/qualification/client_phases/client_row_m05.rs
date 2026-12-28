//! Checks live bundle door poses and retains the legacy overlay capture path.

use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectOverlayEntry, encode_world_object_overlay_delta,
};

#[derive(Clone, Copy)]
struct Door {
    at: TilePos,
    ordinal: u8,
    appearance: u16,
}

/// The donor's plain closed doors of the wooden, stone and framed walls.
const BASIC_DOORS: [u16; 14] = [
    1638, 1640, 1656, 1658, 1685, 1694, 2177, 2179, 5082, 5084, 5100, 5109, 5118, 5127,
];

fn family(appearance: u16) -> Option<&'static str> {
    match appearance {
        1629 => Some("key"),
        id if BASIC_DOORS.contains(&id) => Some("basic"),
        _ => None,
    }
}

fn doors(bytes: &[u8], world: &BundleWorld) -> TestResult<Vec<Door>> {
    let mut found = Vec::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                let appearance =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key);
                let at = TilePos {
                    x: tile.x,
                    y: tile.y,
                    floor: sector.floor,
                };
                if appearance.is_some_and(|appearance| family(appearance).is_some())
                    && world.facts().doors().at(at)
                {
                    found.push(Door {
                        at,
                        ordinal: u8::try_from(ordinal).map_err(|_| {
                            oteryn_world_bundle::Error::Limit("M05 client door ordinal".into())
                        })?,
                        appearance: appearance.unwrap_or_default(),
                    });
                }
            }
        }
        Ok(())
    })?;
    Ok(found)
}

fn placement(world: &BundleWorld, door: Door) -> TestResult<Vec<u8>> {
    let key = crate::map::view::placement_key(door.at, door.ordinal)
        .ok_or("M05 client door placement")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(placement)
}

/// The nearest door outside every house with a free cardinal neighbour, and that neighbour.
pub(super) fn nearest_public_door<D: Copy>(
    world: &BundleWorld,
    from: TilePos,
    doors: impl Iterator<Item = D>,
    at: impl Fn(&D) -> TilePos,
) -> Option<(D, TilePos)> {
    let public = |tile: TilePos| {
        world.enterable(tile)
            && world.facts().house_id(tile).is_none()
            && world
                .base()
                .tile(tile.x, tile.y, tile.floor)
                .is_some_and(|facts| !facts.no_logout())
    };
    doors
        .filter_map(|door| {
            let door_at = at(&door);
            [(0, 1), (1, 0), (0, -1), (-1, 0)]
                .into_iter()
                .find_map(|(dx, dy)| {
                    let beside = TilePos {
                        x: door_at.x.checked_add_signed(dx)?,
                        y: door_at.y.checked_add_signed(dy)?,
                        floor: door_at.floor,
                    };
                    public(beside).then_some((door, beside))
                })
        })
        .min_by_key(|(_, beside)| {
            (
                beside.floor.abs_diff(from.floor),
                beside.x.abs_diff(from.x).max(beside.y.abs_diff(from.y)),
            )
        })
}

/// Log the character out and in again on `beside`, as a declared placement.
pub(super) async fn stand_beside(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
    row: &str,
    tag: u8,
    beside: TilePos,
) -> TestResult {
    harness_support::seed_logout(client).await?;
    character_prep::place_released_character(
        clients,
        1,
        row,
        beside,
        "the row proves the door, not the way to it",
    )
    .await?;
    *client = connect_world(clients, tag).await?;
    let stands = tile(client.world_spatial().actor_position)?;
    if stands != beside {
        return Err(format!("{row} was placed at {beside:?} and admitted at {stands:?}").into());
    }
    Ok(())
}

/// A bundle door replaces its base-ordinal entry in the player's world map.
pub(super) async fn expect_map_pose(
    client: &mut DevClientSession,
    at: TilePos,
    ordinal: u8,
    appearance: u16,
    revision: u64,
) -> TestResult {
    use oteryn_protocol_oteryn::world_map::MapOrigin;

    character_prep::await_state(
        client,
        &format!("door {at:?} ordinal {ordinal} appearance {appearance} revision {revision}"),
        |client, _| {
            let map = client.session_mut().world_map_snapshot()?;
            let entry = map
                .tiles
                .iter()
                .find(|entry| tile(entry.position).ok() == Some(at))?;
            entry
                .items
                .iter()
                .any(|item| {
                    item.appearance_id == appearance
                        && item.origin
                            == MapOrigin::BaseOrdinal {
                                ordinal,
                                object_revision: revision,
                            }
                })
                .then_some(())
        },
    )
    .await
}

async fn next_overlay(client: &mut DevClientSession) -> TestResult<WorldObjectOverlayEntry> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        if let Some(entry) = client
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                SessionEvent::WorldObjectOverlay(delta) => Some(delta.value),
                _ => None,
            })
        {
            return Ok(entry);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("M05 client capture timed out waiting for overlay".into());
        }
    }
}

fn capture(entries: &[(&str, &WorldObjectOverlayEntry)]) {
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    let result: TestResult = (|| {
        let path = Path::new(&path);
        for (name, entry) in entries {
            std::fs::write(
                path.join(format!("m05-{name}.bin")),
                encode_world_object_overlay_delta(entry)
                    .map_err(|error| format!("M05 {name} encode: {error:?}"))?,
            )?;
        }
        std::fs::write(
            path.join("m05-expected.txt"),
            entries
                .iter()
                .map(|(_, entry)| format!("{}\n", String::from_utf8_lossy(&entry.state)))
                .collect::<String>(),
        )?;
        Ok(())
    })();
    if let Err(error) = result {
        evidence(&format!("M05_CLIENT_CAPTURE_WRITE_ERROR {error}"));
    }
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let doors = doors(&bytes, world)?;
    let mut client = connect_world(clients, 0xc5).await?;
    let mut captured = Vec::new();
    for family in ["basic", "key"] {
        let from = tile(client.world_spatial().actor_position)?;
        let candidates = doors
            .iter()
            .copied()
            .filter(|d| self::family(d.appearance) == Some(family));
        let (door, beside) = nearest_public_door(world, from, candidates, |door| door.at)
            .ok_or_else(|| format!("M05 client capture has no public {family} door"))?;
        let appearance = door.appearance;
        stand_beside(clients, &mut client, "M05.client", 0xc5, beside).await?;
        let placement = placement(world, door)?;
        let bundle_map = client
            .selected_capabilities()
            .contains(&oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1);
        let open_appearance = crate::map::door::open_of(u32::from(appearance))
            .and_then(|id| u16::try_from(id).ok())
            .ok_or("M05 authored door has no open counterpart")?;
        if bundle_map {
            expect_map_pose(&mut client, door.at, door.ordinal, appearance, 0).await?;
        }
        let opened = client.use_object(&placement, 0).await?;
        if opened.disposition != UseDisposition::Committed {
            return Err(format!("M05 {family} open observed {:?}", opened.disposition).into());
        }
        if bundle_map {
            // A successful toggle increments the door revision by exactly one.
            expect_map_pose(&mut client, door.at, door.ordinal, open_appearance, 1).await?;
            // Step into the open doorway and back out before trying to close it.
            // These are paced player steps, so the close is past the world USE cooldown.
            let beside = tile(client.world_spatial().actor_position)?;
            let (enter, leave) = match (
                i32::from(door.at.x) - i32::from(beside.x),
                i32::from(door.at.y) - i32::from(beside.y),
            ) {
                (1, 0) => (StepDirection::East, StepDirection::West),
                (-1, 0) => (StepDirection::West, StepDirection::East),
                (0, 1) => (StepDirection::South, StepDirection::North),
                (0, -1) => (StepDirection::North, StepDirection::South),
                _ => return Err("M05 doorway is not one cardinal step away".into()),
            };
            harness_support::route_step_expected(&mut client, enter, door.at).await?;
            harness_support::route_step_expected(&mut client, leave, beside).await?;
            let closed = client.use_object(&placement, 1).await?;
            if closed.disposition != UseDisposition::Committed {
                return Err(format!("M05 {family} close observed {:?}", closed.disposition).into());
            }
            expect_map_pose(&mut client, door.at, door.ordinal, appearance, 2).await?;
            continue;
        }
        let open = next_overlay(&mut client).await?;
        let closed = client.use_object(&placement, open.revision).await?;
        if closed.disposition != UseDisposition::Committed {
            return Err(format!("M05 {family} close observed {:?}", closed.disposition).into());
        }
        let closed = next_overlay(&mut client).await?;
        if open.placement != placement
            || closed.placement != placement
            || open.state == closed.state
            || closed.revision <= open.revision
        {
            return Err(format!(
                "M05 {family} overlays do not show this door open and then closed: \
                 open={}@{} closed={}@{}",
                String::from_utf8_lossy(&open.state),
                open.revision,
                String::from_utf8_lossy(&closed.state),
                closed.revision
            )
            .into());
        }
        captured.push((format!("{family}-open"), open));
        captured.push((format!("{family}-closed"), closed));
    }
    let entries = captured
        .iter()
        .map(|(name, entry)| (name.as_str(), entry))
        .collect::<Vec<_>>();
    if entries.is_empty() {
        evidence("M05_LIVE_MAP door-poses PASS");
    } else {
        capture(&entries);
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::observe(journey(clients)).await;
    evidence(&format!(
        "e2e_all scenario=M05.client status={} seconds={:.3}{}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        result
            .err()
            .map(|error| format!(" evidence={}", error.to_string().replace(' ', "-")))
            .unwrap_or_default()
    ));
}
