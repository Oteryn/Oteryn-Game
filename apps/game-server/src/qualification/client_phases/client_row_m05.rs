//! Captures M05's real `WORLD_OBJECT_OVERLAY` payloads for the session replay test.

use super::*;
use crate::map::door::AuthoredClosedDoor;
use std::collections::BTreeMap;

use oteryn_dev_client::{AppliedDelta, DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectOverlayEntry, encode_world_object_overlay_delta,
};

#[derive(Clone, Copy)]
struct Door {
    at: TilePos,
    ordinal: u8,
}

/// The authored closed doors of one family outside any House, whose access rules would refuse.
fn doors(world: &BundleWorld, family: AuthoredClosedDoor) -> BTreeMap<TilePos, u8> {
    let book = world.facts().doors();
    book.keys()
        .filter(|key| book.authored_closed(*key) == Some(family))
        .filter_map(crate::map::view::placement_of)
        .filter(|(at, _)| world.facts().house_id(*at).is_none())
        .collect()
}

fn next_to(at: TilePos, door: TilePos) -> bool {
    at.floor == door.floor && at.x.abs_diff(door.x).max(at.y.abs_diff(door.y)) == 1
}

fn placement(world: &BundleWorld, door: Door) -> TestResult<Vec<u8>> {
    let key = crate::map::view::placement_key(door.at, door.ordinal)
        .ok_or("M05 client door placement")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(placement)
}

async fn next_overlay(
    client: &mut DevClientSession,
) -> TestResult<AppliedDelta<WorldObjectOverlayEntry>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        if let Some(entry) = client
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                SessionEvent::WorldObjectOverlay(delta) => Some(delta),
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

fn capture(entries: &[(&str, &AppliedDelta<WorldObjectOverlayEntry>)]) {
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    let result: TestResult = (|| {
        let path = Path::new(&path);
        for (name, entry) in entries {
            std::fs::write(
                path.join(format!("m05-{name}.bin")),
                encode_world_object_overlay_delta(&entry.value)
                    .map_err(|error| format!("M05 {name} encode: {error:?}"))?,
            )?;
        }
        std::fs::write(
            path.join("m05-expected.txt"),
            entries
                .iter()
                .map(|(_, entry)| format!("{}\n", String::from_utf8_lossy(&entry.value.state)))
                .collect::<String>(),
        )?;
        std::fs::write(
            path.join("m05-revisions.txt"),
            entries
                .iter()
                .map(|(_, entry)| format!("{} {}\n", entry.base_revision, entry.new_revision))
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
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_world(clients, 0xc5).await?;
    let mut captured = Vec::new();
    for (authored, family) in [
        (AuthoredClosedDoor::Plain, "basic"),
        (AuthoredClosedDoor::KeyUnlocked, "key"),
    ] {
        let candidates = doors(world, authored);
        let from = tile(client.world_spatial().actor_position)?;
        let goals: Vec<TilePos> = candidates.keys().copied().collect();
        // One search for the nearest door of the family, off the session task.
        let path =
            crate::qualification::client_world::walk_off_session(&mut client, &[], move |_| {
                Ok(route(world, from, |at| {
                    goals.iter().any(|door| next_to(at, *door))
                }))
            })
            .await?
            .ok_or_else(|| format!("M05 client capture has no route to {family} door"))?;
        walk(&mut client, world, &path).await?;
        let at = tile(client.world_spatial().actor_position)?;
        let door = candidates
            .iter()
            .find(|(door, _)| next_to(at, **door))
            .map(|(&at, &ordinal)| Door { at, ordinal })
            .ok_or_else(|| format!("M05 client route ended away from every {family} door"))?;
        let placement = placement(world, door)?;
        let opened = client.use_object(&placement, 0).await?;
        if opened.disposition != UseDisposition::Committed {
            return Err(format!("M05 {family} open observed {:?}", opened.disposition).into());
        }
        let open = next_overlay(&mut client).await?;
        let closed = client.use_object(&placement, open.value.revision).await?;
        if closed.disposition != UseDisposition::Committed {
            return Err(format!("M05 {family} close observed {:?}", closed.disposition).into());
        }
        let closed = next_overlay(&mut client).await?;
        captured.push((format!("{family}-open"), open));
        captured.push((format!("{family}-closed"), closed));
    }
    let entries = captured
        .iter()
        .map(|(name, entry)| (name.as_str(), entry))
        .collect::<Vec<_>>();
    capture(&entries);
    super::full_row_p05::logout_after_combat(&mut client).await?;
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
