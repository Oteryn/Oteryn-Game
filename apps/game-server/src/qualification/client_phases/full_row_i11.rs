//! I11 full-row player scenario, derived from the matrix/audit and the production craft owner:
//! Mill wheat, fill a carried bucket with water, and mix flour into dough.
//! Bake one dough at an authored oven, verify a rope is refused without mutation,
//! and check the exact bake quantities after fresh admission.
use super::*;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, decode_use_result,
    encode_item_use_intent,
};

const DOUGH: u32 = 3604;
const BREAD: u32 = 3600;
const WHEAT: u32 = 3605;
const FLOUR: u32 = 3603;
const BUCKET: u32 = 2874;
const ROPE: u32 = 3003;
const WATER_SOURCES: [&str; 6] = [
    "oteryn:item.tibia.i1922",
    "oteryn:item.tibia.i1923",
    "oteryn:item.tibia.i1924",
    "oteryn:item.tibia.i1925",
    "oteryn:item.tibia.i1926",
    "oteryn:item.tibia.i1927",
];
const MILLSTONES: [&str; 4] = [
    "oteryn:item.tibia.i1943",
    "oteryn:item.tibia.i1944",
    "oteryn:item.tibia.i1945",
    "oteryn:item.tibia.i1946",
];
const OVENS: [&str; 4] = [
    "oteryn:item.tibia.i2535",
    "oteryn:item.tibia.i2537",
    "oteryn:item.tibia.i2539",
    "oteryn:item.tibia.i2541",
];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    // Three paced station approaches share the journey budget.
    let result =
        verdict::indexed_timeout(Duration::from_secs(240), verdict::observe(journey(clients)))
            .await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", "baked-refused-and-reloaded".to_owned()),
        Ok(Err(error)) => ("FAIL", error.to_string().replace([' ', '\n', '\r'], "_")),
        Err(_) => ("FAIL", "step-timeout-observed=no-reply".to_owned()),
    };
    if status == "FAIL" {
        evidence(&format!("I11_GAP {detail}"));
    }
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=I11.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn nearby_station(
    at: TilePos,
    stations: &std::collections::BTreeMap<TilePos, u8>,
) -> Option<(TilePos, u8)> {
    for x in at.x.saturating_sub(1)..=at.x.saturating_add(1) {
        for y in at.y.saturating_sub(1)..=at.y.saturating_add(1) {
            let candidate = TilePos {
                x,
                y,
                floor: at.floor,
            };
            if let Some(&ordinal) = stations.get(&candidate) {
                return Some((candidate, ordinal));
            }
        }
    }
    None
}

async fn reach_station(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    bytes: &[u8],
    here: TilePos,
    keys: &[&str],
    name: &str,
) -> TestResult<(TilePos, u8)> {
    let mut stations = std::collections::BTreeMap::new();
    let bundle = oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        if here.floor.abs_diff(sector.floor) > 2 {
            return Ok(());
        }
        for tile in sector.tiles {
            if here.x.abs_diff(tile.x) > 161 || here.y.abs_diff(tile.y) > 161 {
                continue;
            }
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                if keys.contains(&manifest.palette[item.palette as usize].key.as_str()) {
                    let at = TilePos {
                        x: tile.x,
                        y: tile.y,
                        floor: sector.floor,
                    };
                    let ordinal = u8::try_from(ordinal).map_err(|_| {
                        oteryn_world_bundle::Error::Limit("I11 oven ordinal".into())
                    })?;
                    stations.entry(at).or_insert(ordinal);
                }
            }
        }
        Ok(())
    })?;
    let occupied: std::collections::BTreeSet<_> = bundle
        .npcs
        .npcs
        .iter()
        .flat_map(|npc| &npc.placements)
        .map(|placement| TilePos {
            x: placement.x,
            y: placement.y,
            floor: placement.floor,
        })
        .collect();
    let path = route_avoiding(
        world,
        here,
        |at| nearby_station(at, &stations).is_some(),
        |at| !occupied.contains(&at),
    )
    .ok_or_else(|| format!("step={name}-route missing=reachable-compiled-world-station"))?;
    // Pin the approach and station before sending the first STEP.
    let endpoint = path
        .iter()
        .try_fold(here, |at, &direction| destination(world, at, direction))
        .ok_or_else(|| format!("step={name}-route missing=planned-endpoint"))?;
    let target = nearby_station(endpoint, &stations)
        .ok_or_else(|| format!("step={name}-route missing=planned-station"))?;
    evidence(&format!(
        "I11_STATION_ROUTE station={name} target={target:?} steps={}",
        path.len()
    ));
    walk_once(client, world, &path).await?;
    if tile(client.world_spatial().actor_position)? != endpoint {
        return Err(format!("step={name}-route observed=unexpected-endpoint-after-STEP").into());
    }
    Ok(target)
}

pub(super) async fn reach_oven(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    bytes: &[u8],
) -> TestResult<(TilePos, u8)> {
    let here = tile(client.world_spatial().actor_position)?;
    reach_station(client, world, bytes, here, &OVENS, "oven").await
}

async fn mill_wheat(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    bytes: &[u8],
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    let (mill, ordinal) =
        reach_station(client, world, bytes, here, &MILLSTONES, "millstone").await?;
    let index = provisioning::item_index()?;
    let wheat = provisioning::item_reference(&index, WHEAT)?;
    let flour = provisioning::item_reference(&index, FLOUR)?;
    let before_wheat = quantity(client, wheat)?;
    if before_wheat != 1 {
        return Err(format!("step=millstone expected=one-wheat observed={before_wheat}").into());
    }
    let before = inventory(client)?.clone();
    let handle = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == wheat)
        })
        .ok_or("step=millstone observed=fixture-wheat-handle-missing")?
        .handle;
    let key = crate::map::view::placement_key(mill, ordinal)
        .ok_or("step=millstone observed=placement-key-missing")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(|error| format!("step=millstone encode={error:?}"))?;
    log_use_start(client, "millstone");
    let reply = client
        .session_mut()
        .world_context_use(&payload)
        .await
        .map_err(|error| {
            verdict::context(
                format!("step=millstone phase=USE-result observed={error}"),
                error,
            )
        })?;
    let disposition = decode_use_reply(
        "millstone",
        reply.command_id,
        reply.server_sequence,
        reply.status,
        &reply.payload,
    )?;
    if reply.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
        return Err(format!(
            "step=millstone status={:?} disposition={disposition:?}",
            reply.status
        )
        .into());
    }
    first_inventory_change(
        client,
        &before,
        reply.server_sequence,
        &[(wheat, 0, -1), (flour, 0, 1)],
    )
    .await?;
    evidence("I11_CHECK wheat-to-flour PASS");
    Ok(())
}

fn oven_refusal_source(definition: u32, rope: u32) -> bool {
    definition == rope
}

async fn mix_dough(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    bytes: &[u8],
    index: &crate::content::item_ref::ItemDefinitionIndex,
    dough: std::num::NonZeroU32,
) -> TestResult {
    let flour = provisioning::item_reference(index, FLOUR)?;
    let bucket = provisioning::item_reference(index, BUCKET)?;
    let carried_bucket = |client: &oteryn_dev_client::DevClientSession, subtype| {
        client
            .inventory()?
            .entries
            .iter()
            .find(|item| item.item_definition_ref == bucket && item.sub_type == subtype)
            .map(|item| item.handle)
    };
    let bucket_units = |client: &oteryn_dev_client::DevClientSession, subtype| -> TestResult<u64> {
        Ok(client
            .inventory()
            .ok_or("step=dough-mix missing=inventory")?
            .entries
            .iter()
            .filter(|item| item.item_definition_ref == bucket && item.sub_type == subtype)
            .map(|item| u64::from(item.count.get()))
            .sum())
    };
    let here = tile(client.world_spatial().actor_position)?;
    let (water, ordinal) =
        reach_station(client, world, bytes, here, &WATER_SOURCES, "dough-water").await?;
    let key = crate::map::view::placement_key(water, ordinal)
        .ok_or("step=dough-water missing=placement-key")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let empty = carried_bucket(client, 0).ok_or("step=dough-water missing=empty-bucket")?;
    let empty_before_fill = bucket_units(client, 0)?;
    let water_before_fill = bucket_units(client, 1)?;
    if empty_before_fill != 1 || water_before_fill != 0 {
        return Err(format!(
            "step=dough-water expected=one-empty-zero-filled empty={empty_before_fill} filled={water_before_fill}"
        ).into());
    }
    let before = inventory(client)?.clone();
    let sequence = use_for_mixing(
        client,
        empty,
        MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        }),
        "dough-water",
    )
    .await?;
    first_inventory_change(
        client,
        &before,
        sequence,
        &[(bucket, 0, -1), (bucket, 1, 1)],
    )
    .await?;
    evidence("I11_CHECK empty-bucket-to-water-bucket PASS");
    let water = carried_bucket(client, 1).ok_or("step=dough-mix missing=water-bucket")?;
    let source = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|item| item.item_definition_ref == flour)
        })
        .ok_or("step=dough-mix missing=milled-flour")?
        .handle;
    let before = inventory(client)?.clone();
    let sequence = use_for_mixing(client, source, MapUseTarget::Item(water), "dough-mix").await?;
    first_inventory_change(
        client,
        &before,
        sequence,
        &[
            (flour, 0, -1),
            (dough, 0, 1),
            (bucket, 1, -1),
            (bucket, 0, 1),
        ],
    )
    .await?;
    evidence("I11_CHECK flour-and-water-to-dough PASS");
    Ok(())
}

pub(super) fn log_use_start(client: &mut oteryn_dev_client::DevClientSession, step: &str) {
    let session = client.session_mut();
    evidence(&format!(
        "I11_USE step={step} phase=send command={} last_server_sequence={}",
        session.next_command_id(),
        session.last_server_sequence()
    ));
}

pub(super) fn decode_use_reply(
    step: &str,
    command: u64,
    server_sequence: u64,
    status: CommandStatus,
    wire: &[u8],
) -> TestResult<UseDisposition> {
    use oteryn_protocol_oteryn::refusal_detail::split_refusal_detail;

    evidence(&format!(
        "I11_USE step={step} phase=result command={command} server_sequence={server_sequence} status={status:?} payload={wire:02x?}"
    ));
    let (payload, detail) = split_refusal_detail(wire)
        .map_err(|error| format!("step={step} refusal-detail-decode={error:?}"))?;
    let disposition =
        decode_use_result(payload).map_err(|error| format!("step={step} use-decode={error:?}"))?;
    evidence(&format!(
        "I11_USE step={step} phase=decoded command={command} server_sequence={server_sequence} disposition={disposition:?} refusal_detail={detail:?}"
    ));
    Ok(disposition)
}

async fn use_for_mixing(
    client: &mut oteryn_dev_client::DevClientSession,
    source: oteryn_protocol_oteryn::item_view::ItemHandle,
    target: MapUseTarget,
    step: &str,
) -> TestResult<u64> {
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(source),
        use_with: None,
        use_with_map_item: Some(target),
        use_with_position: None,
    })
    .map_err(|error| format!("step={step} encode={error:?}"))?;
    log_use_start(client, step);
    let reply = client
        .session_mut()
        .world_context_use(&payload)
        .await
        .map_err(|error| {
            verdict::context(
                format!("step={step} phase=USE-result observed={error}"),
                error,
            )
        })?;
    let disposition = decode_use_reply(
        step,
        reply.command_id,
        reply.server_sequence,
        reply.status,
        &reply.payload,
    )?;
    if reply.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
        return Err(format!(
            "step={step} status={:?} disposition={disposition:?}",
            reply.status
        )
        .into());
    }
    Ok(reply.server_sequence)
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
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_Q_I11_ACCOUNT").await?;
    let clients = identity.clients(clients);
    character_prep::declare_seeded(
        "I11.full",
        "wheat=1,empty-bucket=1,rope=1",
        "the journey exercises live millstone, water source, and oven conversions",
    );
    let mut client = prepare_inputs(&clients, &[WHEAT, BUCKET, ROPE]).await?;
    let index = provisioning::item_index()?;
    let wheat = provisioning::item_reference(&index, WHEAT)?;
    let flour = provisioning::item_reference(&index, FLOUR)?;
    let before_flour = quantity(&client, flour)?;
    let bucket = provisioning::item_reference(&index, BUCKET)?;
    mill_wheat(&mut client, world, &bytes).await?;
    let dough = provisioning::item_reference(&index, DOUGH)?;
    let bread = provisioning::item_reference(&index, BREAD)?;
    let rope = provisioning::item_reference(&index, ROPE)?;
    mix_dough(&mut client, world, &bytes, &index, dough).await?;
    let (oven, ordinal) = reach_oven(&mut client, world, &bytes).await?;
    let before_dough = quantity(&client, dough)?;
    let before_bread = quantity(&client, bread)?;
    let source = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == dough)
        })
        .ok_or("step-2_observed=no-carried-item-for-real-use")?
        .handle;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(
        &crate::map::view::placement_key(oven, ordinal)
            .ok_or("step-2_observed=oven-placement-unavailable")?
            .to_be_bytes(),
    );
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(source),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(|error| format!("step-2_observed=encode-{error:?}"))?;
    let before = inventory(&client)?.clone();
    log_use_start(&mut client, "bake");
    let reply = client
        .session_mut()
        .world_context_use(&payload)
        .await
        .map_err(|error| {
            verdict::context(
                format!("step=bake phase=USE-result observed={error}"),
                error,
            )
        })?;
    let disposition = decode_use_reply(
        "bake",
        reply.command_id,
        reply.server_sequence,
        reply.status,
        &reply.payload,
    )?;

    if reply.status != CommandStatus::Accepted || disposition != UseDisposition::Committed {
        return Err(format!(
            "step-2_observed=status-{:?}-disposition-{disposition:?}",
            reply.status
        )
        .into());
    }
    first_inventory_change(
        &mut client,
        &before,
        reply.server_sequence,
        &[(dough, 0, -1), (bread, 0, 1)],
    )
    .await?;
    let refusal_source = client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| oven_refusal_source(entry.item_definition_ref.get(), rope.get()))
        })
        .ok_or("step-3_observed=no-unsupported-carried-item")?
        .handle;
    let mut refusal_placement = world.base().digest().to_vec();
    refusal_placement.extend_from_slice(
        &crate::map::view::placement_key(oven, ordinal)
            .ok_or("step-3_observed=oven-placement-unavailable")?
            .to_be_bytes(),
    );
    let refusal_payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(refusal_source),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement: refusal_placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(|error| format!("step-3_observed=encode-{error:?}"))?;
    let after_bake = client.inventory().cloned();
    log_use_start(&mut client, "oven-refusal");
    let refusal = client
        .session_mut()
        .world_context_use(&refusal_payload)
        .await
        .map_err(|error| {
            verdict::context(
                format!("step=oven-refusal phase=USE-result observed={error}"),
                error,
            )
        })?;
    let refusal_disposition = decode_use_reply(
        "oven-refusal",
        refusal.command_id,
        refusal.server_sequence,
        refusal.status,
        &refusal.payload,
    )?;
    if refusal.status != CommandStatus::Accepted
        || refusal_disposition != UseDisposition::NothingToUse
    {
        return Err(format!(
            "step-3_observed=status-{:?}-disposition-{refusal_disposition:?}",
            refusal.status
        )
        .into());
    }
    client.service_liveness(Duration::from_millis(100)).await?;
    assert_no_inventory_publication(&mut client)?;
    if client.inventory() != after_bake.as_ref() {
        return Err("step-3_observed=unsupported-use-mutated-inventory".into());
    }
    logout(&mut client, clients.url).await?;
    assert_no_inventory_publication(&mut client)?;
    drop(client);
    let mut reloaded = connect_character(&clients, 0xb9, 0).await?;
    if quantity(&reloaded, dough)? != before_dough - 1
        || quantity(&reloaded, bread)? != before_bread + 1
        || quantity(&reloaded, wheat)? != 0
        || quantity(&reloaded, flour)? != before_flour
        || quantity(&reloaded, bucket)? != 1
        || !inventory(&reloaded)?.entries.iter().any(|entry| {
            entry.item_definition_ref == bucket && entry.sub_type == 0 && entry.count.get() == 1
        })
    {
        return Err("step-4_observed=baked-quantities-not-durable".into());
    }
    assert_durable_inventory(
        &clients,
        &[
            (WHEAT, 0, 0),
            (FLOUR, 0, before_flour),
            (DOUGH, 0, before_dough - 1),
            (BREAD, 0, before_bread + 1),
            (BUCKET, 0, 1),
            (BUCKET, 1, 0),
        ],
    )
    .await?;
    logout(&mut reloaded, clients.url).await?;
    Ok(())
}

pub(super) async fn prepare_inputs(
    clients: &SeamClients<'_>,
    items: &[u32],
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let mut prep = connect_character(clients, 0xb7, 0).await?;
    for &item in items {
        character_prep::grant_item(&prep, item, 1).await?;
        evidence(&format!(
            "FIXTURE row=I11 action=grant tibia_item={item} quantity=1"
        ));
    }
    logout(&mut prep, clients.url).await?;
    drop(prep);
    connect_character(clients, 0xb8, 0).await
}

async fn walk_once(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction);
        let step = client.step(direction).await?;
        if step.disposition != StepDisposition::Moved || step.status != CommandStatus::Accepted {
            let occupant = client.world_entities().and_then(|entities| {
                entities
                    .iter()
                    .find(|entity| tile(entity.position).ok() == expected)
                    .map(|entity| entity.entity)
            });
            return Err(format!(
                "I11 route refused command={} sequence={} status={:?} disposition={:?} destination={expected:?} occupant={occupant:?}",
                step.command_id, step.result_server_sequence, step.status, step.disposition,
            ).into());
        }
        let arrived = tile(client.world_spatial().actor_position)?;
        if step.world_spatial_delta.is_none() || Some(arrived) != expected {
            return Err(format!(
                "I11 station approach {direction:?} from={from:?} expected={expected:?} arrived={arrived:?} disposition={:?}",
                step.disposition
            ).into());
        }
        verdict::Harness::global().progress("walk");
    }
    Ok(())
}

fn quantity(
    client: &oteryn_dev_client::DevClientSession,
    reference: std::num::NonZeroU32,
) -> TestResult<u64> {
    Ok(client
        .inventory()
        .ok_or("I11 inventory frame absent")?
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == reference)
        .map(|entry| u64::from(entry.count.get()))
        .sum())
}

fn inventory(
    client: &oteryn_dev_client::DevClientSession,
) -> TestResult<&oteryn_dev_client::CharacterInventory> {
    client
        .inventory()
        .ok_or_else(|| "I11 inventory frame absent".into())
}

type InventoryChange = (std::num::NonZeroU32, u32, i64);

fn assert_inventory_change(
    before: &oteryn_dev_client::CharacterInventory,
    after: &oteryn_dev_client::CharacterInventory,
    changes: &[InventoryChange],
) -> TestResult {
    let unchanged = |entry: &&oteryn_protocol_oteryn::item_view::ItemEntry| {
        !changes.iter().any(|&(reference, subtype, _)| {
            entry.item_definition_ref == reference && entry.sub_type == subtype
        })
    };
    if before.main_backpack != after.main_backpack
        || before.equipment != after.equipment
        || before
            .entries
            .iter()
            .filter(unchanged)
            .ne(after.entries.iter().filter(unchanged))
    {
        return Err("I11 command changed unrelated inventory".into());
    }
    for &(reference, subtype, expected) in changes {
        let count = |inventory: &oteryn_dev_client::CharacterInventory| {
            inventory
                .entries
                .iter()
                .filter(|entry| entry.item_definition_ref == reference && entry.sub_type == subtype)
                .map(|entry| i64::from(entry.count.get()))
                .sum::<i64>()
        };
        let observed = count(after) - count(before);
        if observed != expected {
            return Err(format!("I11 inventory definition={reference} subtype={subtype} expected_delta={expected} observed_delta={observed}").into());
        }
    }
    Ok(())
}

pub(super) async fn first_inventory_change(
    client: &mut oteryn_dev_client::DevClientSession,
    before: &oteryn_dev_client::CharacterInventory,
    reply_sequence: u64,
    changes: &[InventoryChange],
) -> TestResult<oteryn_dev_client::AppliedDelta<oteryn_dev_client::CharacterInventory>> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut update = None;
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::Inventory(delta) = event {
                if delta.server_sequence <= reply_sequence || update.is_some() {
                    return Err(format!("I11 unexpected inventory publication sequence={} USE-result={reply_sequence}", delta.server_sequence).into());
                }
                assert_inventory_change(before, &delta.value, changes)?;
                update = Some(delta);
            }
        }
        if let Some(update) = update {
            return Ok(update);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("I11 command did not publish an inventory update".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

pub(super) async fn logout(
    client: &mut oteryn_dev_client::DevClientSession,
    url: &str,
) -> TestResult {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(url).await?;
    let session = client.join_snapshot().game_session_id;
    let outcome = client.session_mut().logout().await?;
    evidence(&format!(
        "I11_LOGOUT session={session:?} outcome={outcome:?}"
    ));
    if outcome.status != CommandStatus::Accepted
        || outcome.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("I11 asserted logout refused".into());
    }
    let released: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions
         WHERE game_session_id = encode($1, 'hex')::uuid AND session_state = 3
           AND current_transport_ref IS NULL)",
    )
    .bind(session.as_bytes().as_slice())
    .fetch_one(&mut db)
    .await?;
    if !released || !client.session_mut().take_duplicate_outcomes().is_empty() {
        return Err(
            "I11 logout release absent at acknowledgement or duplicate outcome observed".into(),
        );
    }
    Ok(())
}

pub(super) async fn assert_durable_inventory(
    clients: &SeamClients<'_>,
    checks: &[(u32, i16, u64)],
) -> TestResult {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    for &(item, subtype, expected) in checks {
        let observed: i64 = sqlx::query_scalar(
            "SELECT COALESCE(sum(i.quantity),0)::bigint
             FROM game_item_container_entries e
             JOIN game_item_instances i USING(item_instance_id)
             LEFT JOIN game_item_fluid_states f USING(item_instance_id)
             WHERE e.character_id=encode($1,'hex')::uuid AND i.lifecycle=1
               AND i.definition_production_key=$2 AND COALESCE(f.fluid_subtype,0)=$3",
        )
        .bind(clients.characters[0].as_slice())
        .bind(format!("oteryn:item.tibia.i{item}"))
        .bind(subtype)
        .fetch_one(&mut db)
        .await?;
        if u64::try_from(observed).ok() != Some(expected) {
            return Err(format!("I11 durable inventory item={item} subtype={subtype} expected={expected} observed={observed}").into());
        }
    }
    Ok(())
}

pub(super) fn assert_no_inventory_publication(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult {
    if client
        .take_events()
        .iter()
        .any(|event| matches!(event, oteryn_dev_client::SessionEvent::Inventory(_)))
        || !client.session_mut().take_duplicate_outcomes().is_empty()
    {
        return Err("I11 refusal published an inventory frame or duplicate outcome".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn use_reply_retains_the_disposition_with_negotiated_refusal_detail() -> TestResult {
        use oteryn_protocol_oteryn::refusal_detail::{
            CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail, append_refusal_detail,
        };
        use oteryn_protocol_oteryn::world_object::encode_use_result;

        let mut refusal = encode_use_result(UseDisposition::Rejected)
            .map_err(|error| format!("test USE encode: {error:?}"))?;
        append_refusal_detail(
            &mut refusal,
            &[CAPABILITY_REFUSAL_DETAIL_V1],
            Some(RefusalDetail::NotPossible),
        );
        assert_eq!(
            decode_use_reply("bake", 54, 169, CommandStatus::Rejected, &refusal)?,
            UseDisposition::Rejected,
        );
        let committed = encode_use_result(UseDisposition::Committed)
            .map_err(|error| format!("test USE encode: {error:?}"))?;
        assert_eq!(
            decode_use_reply("bake", 54, 170, CommandStatus::Accepted, &committed)?,
            UseDisposition::Committed,
        );
        assert!(decode_use_reply("bake", 54, 169, CommandStatus::Rejected, &[]).is_err());
        Ok(())
    }

    #[test]
    fn review_repair_existing_dough_cannot_prove_mixing() -> TestResult {
        use oteryn_protocol_oteryn::item_view::{CharacterInventory, ItemEntry};
        let reference = std::num::NonZeroU32::new(DOUGH).ok_or("missing dough reference")?;
        let mut inventory = CharacterInventory {
            entries: vec![ItemEntry {
                appearance_id: 0,
                handle: std::num::NonZeroU64::MIN,
                item_definition_ref: reference,
                count: std::num::NonZeroU32::MIN,
                sub_type: 0,
            }],
            ..CharacterInventory::default()
        };
        let before = inventory.clone();
        let changes = [(reference, 0, 1)];
        assert!(assert_inventory_change(&before, &inventory, &changes).is_err());
        inventory.entries[0].count = std::num::NonZeroU32::new(2).ok_or("missing count")?;
        assert_inventory_change(&before, &inventory, &changes)
    }

    #[test]
    fn review_repair_oven_refusal_selects_only_rope() {
        assert!(!oven_refusal_source(DOUGH, 3003));
        assert!(!oven_refusal_source(6276, 3003));
        assert!(oven_refusal_source(3003, 3003));
    }

    #[test]
    fn oven_planning_uses_diagonal_reach_but_never_another_floor() {
        let at = TilePos {
            x: 10,
            y: 10,
            floor: -7,
        };
        let adjacent = TilePos {
            x: 11,
            y: 9,
            floor: -7,
        };
        let below = TilePos { floor: -8, ..at };
        let mut ovens = std::collections::BTreeMap::from([(below, 1)]);
        assert_eq!(nearby_station(at, &ovens), None);
        ovens.insert(adjacent, 2);
        assert_eq!(nearby_station(at, &ovens), Some((adjacent, 2)));
    }
}
