//! M06: a matching key opens an authored locked door in the player’s view.
//! Legacy sessions retain their overlay replay capture.

use super::*;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

#[derive(Clone, Copy)]
struct Door {
    at: TilePos,
    ordinal: u8,
    number: u16,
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
                if appearance == Some(1628)
                    && world.facts().doors().at(at)
                    && let Some(number) = item.attrs.action.filter(|number| *number != 0)
                {
                    found.push(Door {
                        at,
                        number,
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

fn capture(path: &Path, name: &str, bytes: &[u8]) {
    if let Err(error) = std::fs::write(path.join(name), bytes) {
        evidence(&format!(
            "M06_CLIENT_CAPTURE_WRITE name={name} error={error}"
        ));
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
    // The native M06 key fixture uses the authored copper key definition i2967.
    const COPPER_KEY: u32 = 2967;
    let item_index = provisioning::item_index()?;
    let key_ref = provisioning::item_reference(&item_index, COPPER_KEY)?;
    character_prep::declare_seeded(
        "M06.client",
        &format!("copper key {} matching the authored door", door.number),
        "exercise the live key-to-door interaction independently of the quest that supplies a key",
    );
    character_prep::seed_numbered_key(clients, 1, &mut client, COPPER_KEY, door.number).await?;
    client = connect_world(clients, 0xc7).await?;
    if tile(client.world_spatial().actor_position)? != from {
        return Err("M06 key preparation changed the approach starting position".into());
    }
    walk(&mut client, world, &path).await?;
    let bundle_map = client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1);
    if bundle_map {
        super::client_row_m05::expect_map_pose(&mut client, door.at, door.ordinal, 1628, 0).await?;
    }
    let inventory = client
        .inventory()
        .ok_or("M06 client has no inventory snapshot")?;
    let mut keys = inventory
        .entries
        .iter()
        .filter(|item| item.item_definition_ref == key_ref);
    let carried = keys
        .next()
        .ok_or("M06 seeded key is not visible in the backpack")?
        .handle;
    if keys.next().is_some() {
        return Err("M06 seeded key has an ambiguous backpack handle".into());
    }
    let intent = UseIntent {
        target: UseTarget::Item(carried),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target(world, door)?)),
        use_with_position: None,
    };
    let payload = encode_item_use_intent(&intent).map_err(|error| format!("{error:?}"))?;
    let result = client.session_mut().world_context_use(&payload).await?;
    let disposition = crate::qualification::decode_use_reply(&result.payload)
        .map_err(|error| format!("{error:?}"))?;
    if result.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
        return Err(format!(
            "M06 client key action observed={:?}/{disposition:?}; expected Accepted/Committed",
            result.status
        )
        .into());
    }
    if bundle_map {
        // The authored key family is [locked 1628, closed 1629, open 1630].
        // Matching key USE on a locked door opens it in one revision.
        let open = crate::map::door::open_of(1629)
            .and_then(|id| u16::try_from(id).ok())
            .ok_or("M06 authored key door has no open counterpart")?;
        super::client_row_m05::expect_map_pose(&mut client, door.at, door.ordinal, open, 1).await?;
        evidence("M06_LIVE_MAP door-poses PASS");
        return Ok(());
    }
    let delta = client
        .session_mut()
        .read_gated_delta(
            oteryn_protocol_oteryn::world_object::STATE_DOMAIN_WORLD_OBJECT_OVERLAY,
            1,
        )
        .await?;
    let entry =
        oteryn_protocol_oteryn::world_object::decode_world_object_overlay_delta(&delta.payload)
            .map_err(|error| format!("{error:?}"))?;
    if entry.placement != target(world, door)?.placement {
        return Err("M06 client overlay names another placement than the unlocked door".into());
    }
    if let Some(root) = std::env::var_os("E2E_ALL_CAPTURE_DIR") {
        let root = Path::new(&root);
        capture(root, "m06-overlay.bin", &delta.payload);
        capture(root, "m06-placement.bin", &entry.placement);
        capture(
            root,
            "m06-expected.txt",
            format!(
                "{} {} {} {}\n{}\n",
                delta.server_sequence,
                delta.base_revision,
                delta.new_revision,
                entry.revision,
                String::from_utf8_lossy(&entry.state)
            )
            .as_bytes(),
        );
    }
    Ok(())
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        return;
    }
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
