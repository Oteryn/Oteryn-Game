//! M06 live key USE-WITH. Bundle door poses are published in WORLD_MAP_VIEW.

use super::*;
use oteryn_protocol_oteryn::world_map::{MapOrigin, WorldMapViewSnapshot};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::ActorPosition;

const LOCKED_APPEARANCE: u16 = 1628;
const OPEN_APPEARANCE: u16 = 1629;

#[derive(Clone, Copy)]
struct Door {
    at: TilePos,
    ordinal: u8,
}

fn key_doors(bytes: &[u8], world: &BundleWorld) -> TestResult<Vec<Door>> {
    let mut found = Vec::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            let at = TilePos {
                x: tile.x,
                y: tile.y,
                floor: sector.floor,
            };
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                let appearance =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key);
                if appearance == Some(LOCKED_APPEARANCE) && world.facts().doors().at(at) {
                    found.push(Door {
                        at,
                        ordinal: u8::try_from(ordinal).map_err(|_| {
                            oteryn_world_bundle::Error::Limit("M06 client ordinal".into())
                        })?,
                    });
                }
            }
        }
        Ok(())
    })?;
    Ok(found)
}

fn target(world: &BundleWorld, door: Door) -> TestResult<WorldObjectTarget> {
    let key =
        crate::map::view::placement_key(door.at, door.ordinal).ok_or("M06 client placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: 0,
    })
}

fn door_pose(map: &WorldMapViewSnapshot, door: Door) -> TestResult<(u16, u64)> {
    let position = ActorPosition {
        x: i32::from(door.at.x),
        y: i32::from(door.at.y),
        floor: -i16::from(door.at.floor),
    };
    map.tiles
        .iter()
        .find(|tile| tile.position == position)
        .and_then(|tile| {
            tile.items.iter().find_map(|item| match item.origin {
                MapOrigin::BaseOrdinal {
                    ordinal,
                    object_revision,
                } if ordinal == door.ordinal => Some((item.appearance_id, object_revision)),
                _ => None,
            })
        })
        .ok_or_else(|| "M06 missing authored door in live map".into())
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
    let mut client = connect_world(clients, 0xc6).await?;
    let from = tile(client.world_spatial().actor_position)?;
    let (door, path) = key_doors(&bytes, world)?
        .into_iter()
        .find_map(|door| {
            route(world, from, |at| {
                at.floor == door.at.floor
                    && at.x.abs_diff(door.at.x).max(at.y.abs_diff(door.at.y)) == 1
            })
            .map(|path| (door, path))
        })
        .ok_or("M06 client has no reachable authored key door")?;
    walk(&mut client, world, &path).await?;
    let before = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("M06 missing live map")?;
    assert_eq!(before.header.bundle_digest, world.base().digest());
    assert_eq!(door_pose(&before, door)?, (LOCKED_APPEARANCE, 0));
    let _ = client.take_events();
    let carried = client
        .inventory()
        .and_then(|inventory| inventory.entries.first())
        .copied()
        .ok_or("M06 client has no carried key candidate")?;
    let intent = UseIntent {
        target: UseTarget::Item(carried.handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target(world, door)?)),
        use_with_position: None,
    };
    let payload = encode_item_use_intent(&intent).map_err(|error| format!("{error:?}"))?;
    let result = client.session_mut().world_context_use(&payload).await?;
    let disposition = oteryn_protocol_oteryn::world_object::decode_use_result(&result.payload)
        .map_err(|error| format!("{error:?}"))?;
    if result.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
        return Err(format!(
            "M06 client key action observed={:?}/{disposition:?}; expected Accepted/Committed",
            result.status
        )
        .into());
    }
    // The key-door registry's 1628/1629/1630 triple supplies the open pose.
    // Observe the bound placement through the live Session's map reducer.
    let session = client.session_mut();
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let map = session.world_map_snapshot().ok_or("M06 lost live map")?;
            assert_eq!(map.header.bundle_digest, world.base().digest());
            let pose = door_pose(&map, door)?;
            if pose != (LOCKED_APPEARANCE, 0) {
                assert_eq!(pose, (OPEN_APPEARANCE, 1));
                return Ok::<_, Box<dyn std::error::Error>>(());
            }
            session
                .wait_for_events(std::time::Duration::from_secs(5))
                .await?;
        }
    })
    .await??;
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let result = verdict::observe(journey(clients)).await;
    evidence(&format!(
        "e2e_all scenario=M06.client status={}{}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        result
            .err()
            .map(|error| format!(" evidence={}", error.to_string().replace(' ', "-")))
            .unwrap_or_default()
    ));
}
