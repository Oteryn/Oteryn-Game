//! Captures M07's real WORLD_SPATIAL_ENTITIES payload for the session replay test.
use super::*;
use oteryn_dev_client::SessionEvent;
use oteryn_protocol_oteryn::world_object::*;
use oteryn_protocol_oteryn::world_spatial_entities::{
    WorldSpatialEntitiesSnapshot, encode_world_spatial_entities_delta_with_item_handles,
    encode_world_spatial_entities_snapshot_with_item_handles,
};

/// Writes the entity deltas seen between a row's entity snapshot and the asserted delta.
pub(super) fn write_priors(row: &str, priors: &[(u64, u64, Vec<u8>)]) -> std::io::Result<()> {
    let Some(directory) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return Ok(());
    };
    let directory = Path::new(&directory);
    let mut revisions = String::new();
    for (index, (base, new, payload)) in priors.iter().enumerate() {
        std::fs::write(directory.join(format!("{row}-prior-{index}.bin")), payload)?;
        revisions.push_str(&format!("{base} {new}\n"));
    }
    std::fs::write(directory.join(format!("{row}-prior.txt")), revisions)
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if std::env::var_os("E2E_ALL_CAPTURE_DIR").is_none() {
        return;
    }
    match verdict::observe(capture(clients)).await {
        Ok(()) => {
            evidence("e2e_all scenario=M07.client status=CAPTURED evidence=rope-ascent-delta")
        }
        Err(error) => evidence(&format!(
            "e2e_all scenario=M07.client status=FAIL evidence={error}"
        )),
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    let bundle = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bundle.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut spots = Vec::new();
    oteryn_world_bundle::bundle::visit(&bundle, |manifest, sector| {
        for map_tile in sector.tiles {
            for (ordinal, item) in map_tile
                .items
                .iter()
                .filter(|item| item.depth == 0)
                .enumerate()
            {
                let Some(appearance) =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key)
                else {
                    continue;
                };
                if [
                    386, 421, 7762, 12202, 12936, 14238, 17238, 21965, 21966, 21967, 21968, 23363,
                    12935,
                ]
                .contains(&appearance)
                {
                    spots.push((
                        TilePos {
                            x: map_tile.x,
                            y: map_tile.y,
                            floor: sector.floor,
                        },
                        u8::try_from(ordinal).map_err(|_| {
                            oteryn_world_bundle::Error::Limit("M07 placement ordinal".into())
                        })?,
                    ));
                }
            }
        }
        Ok(())
    })?;
    // The rope ascent needs a carried rope (Item 3003).
    let mut client =
        super::character_prep::connect_world_with_items(clients, 0xa7, &[(3003, 1)]).await?;
    let from = tile(client.world_spatial().actor_position)?;
    let goals: Vec<TilePos> = spots.iter().map(|(spot, _)| *spot).collect();
    let near = |at: TilePos, spot: TilePos| {
        at.floor == spot.floor && at.x.abs_diff(spot.x).max(at.y.abs_diff(spot.y)) <= 1
    };
    // One search for the nearest rope spot, off the session task: a search per spot outlasts
    // server liveness.
    let path = crate::qualification::client_world::walk_off_session(&mut client, &[], move |_| {
        Ok(route(world, from, |at| {
            goals.iter().any(|spot| near(at, *spot))
        }))
    })
    .await?
    .ok_or("M07 client capture has no reachable rope spot")?;
    walk(&mut client, world, &path).await?;
    let reached = tile(client.world_spatial().actor_position)?;
    let (spot, ordinal) = spots
        .into_iter()
        .find(|(spot, _)| near(reached, *spot))
        .ok_or("M07 client route ended away from every rope spot")?;
    // Walk deltas are behind the snapshot the replay starts from.
    client.take_events();
    let before = client.world_spatial().actor_position;
    let entities = client
        .world_entities()
        .ok_or("M07 entity snapshot absent")?;
    let snapshot_bytes =
        encode_world_spatial_entities_snapshot_with_item_handles(&WorldSpatialEntitiesSnapshot {
            content_generation: client.world_spatial().content_generation,
            actor_position: before,
            own_identity: *entities.own_identity(),
            entities: entities.iter().copied().collect(),
        })
        .map_err(|error| format!("M07 snapshot encode: {error:?}"))?;
    let index = provisioning::item_index()?;
    let reference = provisioning::item_reference(&index, 3003)?;
    let rope = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == reference)
        })
        .copied()
        .ok_or("M07 client capture character has no rope")?;
    let key = crate::map::view::placement_key(spot, ordinal).ok_or("M07 placement key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(rope.handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(|error| format!("M07 rope intent: {error:?}"))?;
    let result = client.session_mut().world_context_use(&payload).await?;
    if result.status != CommandStatus::Accepted
        || decode_use_result(&result.payload)
            .map_err(|error| format!("M07 rope result: {error:?}"))?
            != UseDisposition::Committed
    {
        return Err("M07 rope ascent refused".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut priors = Vec::new();
    let delta = 'found: loop {
        client.service_liveness(Duration::from_millis(25)).await?;
        for event in client.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                if delta.value.actor_position != before {
                    break 'found delta;
                }
                let payload = encode_world_spatial_entities_delta_with_item_handles(&delta.value)
                    .map_err(|error| format!("M07 prior encode: {error:?}"))?;
                priors.push((delta.base_revision, delta.new_revision, payload));
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("M07 spatial delta deadline".into());
        }
    };
    let bytes = oteryn_protocol_oteryn::world_spatial_entities::encode_world_spatial_entities_delta_with_item_handles(&delta.value).map_err(|error| format!("M07 spatial encode: {error:?}"))?;
    let expected = format!(
        "{} {} {}\n{} {} {}\n{} {} {} {}\n",
        before.x,
        before.y,
        before.floor,
        delta.value.actor_position.x,
        delta.value.actor_position.y,
        delta.value.actor_position.floor,
        delta.server_sequence,
        delta.base_revision,
        delta.new_revision,
        result.server_sequence
    );
    let path = std::path::Path::new(
        &std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("capture directory disappeared")?,
    )
    .to_path_buf();
    write_priors("m07", &priors).map_err(|error| format!("M07 capture write: {error}"))?;
    std::fs::write(path.join("m07-entities.bin"), snapshot_bytes)
        .map_err(|error| format!("M07 capture write: {error}"))?;
    std::fs::write(path.join("m07-spatial.bin"), bytes)
        .and_then(|()| std::fs::write(path.join("m07-expected.txt"), expected))
        .map_err(|error| format!("M07 capture write: {error}"))?;
    super::full_row_p05::logout_after_combat(&mut client).await?;
    Ok(())
}
