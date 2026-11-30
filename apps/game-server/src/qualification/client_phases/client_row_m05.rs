//! Live basic and unlocked key door transitions, followed by raw map frame replay.

use super::*;
use harness_support::CapacityAssertions;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::world_map::{MapOrigin, MapTile, WorldMapViewDelta};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use sqlx::Connection;
use std::path::PathBuf;

#[derive(Clone, Copy)]
struct Door {
    at: TilePos,
    ordinal: u8,
    appearance: u16,
}

fn doors(bytes: &[u8], world: &BundleWorld) -> TestResult<Vec<Door>> {
    let mut found = Vec::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles.into_iter().filter(|tile| tile.house == 0) {
            for (ordinal, item) in tile.items.iter().filter(|item| item.depth == 0).enumerate() {
                let appearance =
                    crate::map::palette_appearance(&manifest.palette[item.palette as usize].key);
                let at = TilePos {
                    x: tile.x,
                    y: tile.y,
                    floor: sector.floor,
                };
                if let Some(appearance @ (2177 | 1629)) = appearance {
                    let ordinal = u8::try_from(ordinal).map_err(|_| {
                        oteryn_world_bundle::Error::Limit("M05 client door ordinal".into())
                    })?;
                    if crate::map::view::placement_key(at, ordinal)
                        .is_some_and(|key| world.facts().doors().contains(key))
                    {
                        found.push(Door {
                            at,
                            ordinal,
                            appearance,
                        });
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok(found)
}

fn fixed_door(doors: &[Door], at: TilePos, appearance: u16) -> Option<Door> {
    let mut matches = doors
        .iter()
        .copied()
        .filter(|door| door.at == at && door.appearance == appearance);
    let door = matches.next()?;
    matches.next().is_none().then_some(door)
}

fn placement(world: &BundleWorld, door: Door) -> TestResult<Vec<u8>> {
    let key = crate::map::view::placement_key(door.at, door.ordinal)
        .ok_or("M05 client door placement")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(placement)
}

fn door_state(tiles: &[MapTile], door: Door) -> TestResult<(u16, u64)> {
    let position = door_position(door);
    tiles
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
        .ok_or_else(|| format!("M05 missing exact door at {position:?}").into())
}

fn door_position(door: Door) -> ActorPosition {
    ActorPosition {
        x: i32::from(door.at.x),
        y: i32::from(door.at.y),
        floor: -i16::from(door.at.floor),
    }
}
fn door_update(delta: &WorldMapViewDelta, door: Door) -> TestResult<Option<(u16, u64)>> {
    let at = door_position(door);
    if delta.cleared.contains(&at)
        || !oteryn_protocol_oteryn::world_map::in_window(delta.header.origin, at)
    {
        return Err(format!("M05 map cleared exact door tile {at:?}").into());
    }
    if delta.tiles.iter().any(|tile| tile.position == at) {
        return door_state(&delta.tiles, door).map(Some);
    }
    Ok(None)
}

async fn toggle(
    client: &mut DevClientSession,
    world: &BundleWorld,
    door: Door,
    before: (u16, u64),
    appearance: u16,
    action: (&str, TilePos),
    capacity: &mut CapacityAssertions,
) -> TestResult<(u16, u64)> {
    let (label, landing) = action;
    let origin = tile(client.world_spatial().actor_position)?;
    let session = client.session_mut();
    let map = session
        .world_map_snapshot()
        .ok_or("M05 invalid map baseline")?;
    if door_state(&map.tiles, door)? != before || before.0 == appearance {
        return Err(format!("M05 {label} has wrong pre-state, expected {before:?}").into());
    }
    let expected = (
        appearance,
        before
            .1
            .checked_add(1)
            .ok_or("M05 door revision overflow")?,
    );
    check_collateral(client.take_events(), Some((door, before)), capacity)?;
    let result = client
        .use_object(&placement(world, door)?, before.1)
        .await?;
    if result.disposition != UseDisposition::Committed {
        evidence(&format!("M05_REFUSAL step={label} reply={result:?}"));
        return Err(format!("M05 {label} observed {result:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut changed = None;
    let observed_sequence = loop {
        for event in client.take_events() {
            match event {
                SessionEvent::WorldMap(delta) => {
                    if let Some(state) = door_update(&delta.value, door)? {
                        let required = if delta.server_sequence > result.result_server_sequence {
                            expected
                        } else {
                            before
                        };
                        if state != required {
                            return Err(format!(
                                "M05 {label} unexpected state {state:?} at sequence {}",
                                delta.server_sequence
                            )
                            .into());
                        }
                        if state == expected {
                            changed.get_or_insert(delta.server_sequence);
                        }
                    }
                }
                SessionEvent::WorldMapSnapshot(_) => {
                    return Err("M05 unexpected map replacement during toggle".into());
                }
                event => check_collateral([event], None, capacity)?,
            }
        }
        let position = tile(client.world_spatial().actor_position)?;
        if position != origin && position != landing {
            return Err(
                format!("M05 {label} displaced to {position:?}, expected {landing:?}").into(),
            );
        }
        if let Some(changed) = changed
            && position == landing
        {
            break changed;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "M05 {label} timed out waiting for exact door state and landing {landing:?}"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    };
    verdict::Harness::global().progress("m05-map-transition");
    evidence(&format!(
        "M05_MAP step={label} sequence={observed_sequence} before={before:?} after={expected:?}"
    ));
    Ok(expected)
}

fn check_collateral(
    events: impl IntoIterator<Item = SessionEvent>,
    door: Option<(Door, (u16, u64))>,
    capacity: &mut CapacityAssertions,
) -> TestResult {
    for event in events {
        match event {
            SessionEvent::WorldMap(delta) => {
                if let Some((door, expected)) = door
                    && let Some(observed) = door_update(&delta.value, door)?
                    && observed != expected
                {
                    return Err(format!(
                        "M05 unexpected door publication at sequence {}: {observed:?}, expected {expected:?}",
                        delta.server_sequence
                    ).into());
                }
            }
            SessionEvent::InventoryCapacity(delta) => {
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?;
            }
            SessionEvent::Inventory(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::QuestLog(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("M05 unexpected collateral publication: {event:?}").into());
            }
            _ => {}
        }
    }
    Ok(())
}

fn require_empty_door(client: &DevClientSession, door: Door) -> TestResult {
    let entities = client.world_entities().ok_or("M05 entity view missing")?;
    if let Some(entity) = entities.iter().find(|entity| {
        tile(entity.position).ok() == Some(door.at)
            && matches!(
                entity.kind,
                oteryn_dev_client::EntityKind::Player
                    | oteryn_dev_client::EntityKind::Creature
                    | oteryn_dev_client::EntityKind::Npc
            )
    }) {
        return Err(format!(
            "M05 door collision cannot be isolated: occupant {:?} at {:?}",
            entity.entity, entity.position
        )
        .into());
    }
    Ok(())
}

async fn durable_items(
    database: &mut sqlx::PgConnection,
    character: &str,
) -> TestResult<serde_json::Value> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(jsonb_agg(jsonb_build_array(
             to_jsonb(i), to_jsonb(o), to_jsonb(slot), to_jsonb(equipment),
             to_jsonb(entry), to_jsonb(nested)
         ) ORDER BY i.item_instance_id), '[]'::jsonb)
         FROM game_item_instances i
         CROSS JOIN LATERAL game_item_loop_owner(i.item_instance_id) o
         LEFT JOIN game_item_container_slots slot USING(item_instance_id)
         LEFT JOIN game_character_equipment_slots equipment USING(item_instance_id)
         LEFT JOIN game_item_container_entries entry USING(item_instance_id)
         LEFT JOIN game_item_nested_entries nested USING(item_instance_id)
         WHERE o.owner_character = $1::uuid OR equipment.character_id = $1::uuid",
    )
    .bind(character)
    .fetch_one(database)
    .await?)
}

fn visible_inventory(client: &DevClientSession) -> TestResult<Vec<(u8, u32, u32, u32)>> {
    let inventory = client
        .inventory()
        .ok_or("M05 missing inventory on admission")?;
    let item = |slot, entry: &oteryn_dev_client::ItemEntry| {
        (
            slot,
            entry.item_definition_ref.get(),
            entry.count.get(),
            entry.sub_type,
        )
    };
    let mut entries: Vec<_> = inventory
        .main_backpack
        .iter()
        .map(|entry| item(u8::MAX, entry))
        .chain(inventory.entries.iter().map(|entry| item(0, entry)))
        .chain(
            inventory
                .equipment
                .iter()
                .map(|entry| item(entry.slot as u8, &entry.item)),
        )
        .collect();
    if entries.is_empty() {
        return Err("M05 empty inventory on admission".into());
    }
    entries.sort_unstable();
    Ok(entries)
}

async fn committed_capacity(
    database: &mut sqlx::PgConnection,
    character: &str,
    items: &serde_json::Value,
) -> TestResult<(u64, u64)> {
    let (level, vocation): (i64, String) = sqlx::query_as(
        "SELECT p.level, coalesce(b.vocation, 'none')
         FROM game_character_progression_state p
         LEFT JOIN game_character_build_state b USING(character_id)
         WHERE p.character_id = $1::uuid",
    )
    .bind(character)
    .fetch_one(database)
    .await?;
    if level <= 0 {
        return Err("M05 character has invalid committed level".into());
    }
    // The default disposable sorcerer kit is all this selector needs. The
    // known centi-ounce facts come from the individual Global item pages and
    // the admitted definition records for the Scorcher and the committed coin weight.
    let capacity = match vocation.as_str() {
        "sorcerer" => 59_000 + 1_000 * u64::try_from(level)?,
        "none" => 56_000 + 2_000 * u64::try_from(level)?,
        _ => return Err(format!("M05 requires a sorcerer starter, observed {vocation}").into()),
    };
    let mut carried = 0;
    for record in items.as_array().ok_or("M05 committed item list")? {
        let item = &record[0];
        let key = item["definition_production_key"]
            .as_str()
            .ok_or("M05 committed item definition")?;
        let quantity = item["quantity"]
            .as_u64()
            .ok_or("M05 committed item quantity")?;
        let weight = match key.strip_prefix("oteryn:item.tibia.i") {
            Some("21348") => 1_500, // Scorcher
            Some("21351") => 210,   // Light Stone Shower Rune
            Some("21400") => 1_400, // Spellbook of the Novice
            Some("266" | "268") => 270,
            Some("2854" | "3003" | "3559") => 1_800,
            Some("3031") => 10, // Admitted source weight for this committed definition.
            Some("3355") => 2_200,
            Some("34017") => 500,
            Some("3457") => 3_500,
            Some("3552") => 900,
            Some("3561") => 2_400,
            Some("3578") => 520,
            _ => return Err(format!("M05 no committed weight for {key}").into()),
        };
        carried += quantity * weight;
    }
    Ok((capacity, carried))
}

async fn assert_admission_capacity(
    client: &mut DevClientSession,
    total: u64,
    carried: u64,
) -> TestResult<CapacityAssertions> {
    let mut capacity = harness_support::capacity_baseline(client, total, carried)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        let events = client.wait_for_events(remaining).await?;
        let arrived = events
            .iter()
            .any(|event| matches!(event, SessionEvent::InventoryCapacity(_)));
        check_collateral(events, None, &mut capacity)?;
        if arrived {
            break;
        }
    }
    capacity.require_admission()?;
    evidence(&format!(
        "M05_CAPACITY capacity={total} carried={carried} free={}",
        total - carried
    ));
    Ok(capacity)
}

async fn await_route_clear(
    client: &mut DevClientSession,
    landing: TilePos,
    capacity: &mut CapacityAssertions,
) -> TestResult {
    use oteryn_dev_client::EntityKind;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(35);
    let mut previous = None;
    loop {
        let occupant = client
            .world_entities()
            .ok_or("M05 route visibility absent")?
            .iter()
            .find(|entity| {
                matches!(
                    entity.kind,
                    EntityKind::Npc | EntityKind::Player | EntityKind::Creature
                ) && tile(entity.position).ok() == Some(landing)
            })
            .map(|entity| entity.entity);
        let Some(occupant) = occupant else {
            if let Some(entity) = previous {
                evidence(&format!(
                    "M05_ROUTE_CLEAR entity={entity:?} landing={landing:?}"
                ));
            }
            return Ok(());
        };
        if previous != Some(occupant) {
            evidence(&format!(
                "M05_ROUTE_WAIT entity={occupant:?} landing={landing:?}"
            ));
            previous = Some(occupant);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                format!("M05 planned landing {landing:?} still occupied by {occupant:?}").into(),
            );
        }
        client.service_liveness(Duration::from_millis(25)).await?;
        check_collateral(client.take_events(), None, capacity)?;
    }
}

async fn walk_to_door(
    client: &mut DevClientSession,
    world: &BundleWorld,
    approach: TilePos,
    capacity: &mut CapacityAssertions,
) -> TestResult {
    // Exclude Gorn's authored placement when planning the route.
    let gorn = TilePos {
        x: 32377,
        y: 32200,
        floor: -7,
    };
    let mut planned = tile(client.world_spatial().actor_position)?;
    let path = route_avoiding(world, planned, |at| at == approach, |at| at != gorn)
        .ok_or_else(|| format!("M05 no fixed route to door approach {approach:?}"))?;
    for direction in path {
        planned = destination(world, planned, direction).ok_or("M05 missing route landing")?;
        await_route_clear(client, planned, capacity).await?;
        harness_support::route_step(client, direction, planned, StepDisposition::Moved).await?;
        verdict::Harness::global().progress("m05-verified-walk");
        check_collateral(client.take_events(), None, capacity)?;
    }
    if tile(client.world_spatial().actor_position)? != approach {
        return Err("M05 route missed fixed approach".into());
    }
    Ok(())
}

async fn assert_locked_door(
    client: &mut DevClientSession,
    world: &BundleWorld,
    capacity: &mut CapacityAssertions,
) -> TestResult {
    // Bind the locked refusal to the authored placement. The pre-command appearance
    // is compared only for preservation, while the expected reply is always Locked.
    let at = TilePos {
        x: 32396,
        y: 32225,
        floor: -7,
    };
    let ordinal = 2;
    let appearance = world
        .base()
        .tile(at.x, at.y, at.floor)
        .and_then(|tile| tile.appearance(ordinal))
        .ok_or("M05 authored locked door missing")?;
    let door = Door {
        at,
        ordinal,
        appearance,
    };
    let approach = TilePos {
        y: 32226,
        ..door.at
    };
    walk_to_door(client, world, approach, capacity).await?;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("M05 locked door map absent")?;
    let before = door_state(&map.tiles, door)?;
    if before != (appearance, 0) {
        return Err(
            format!("M05 locked door did not match its authored placement: {before:?}").into(),
        );
    }
    let result = client.use_object(&placement(world, door)?, 0).await?;
    evidence(&format!(
        "M05_LOCKED target={door_at:?} reply={result:?}",
        door_at = door.at
    ));
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("M05 locked door map absent after use")?;
    if result.disposition != UseDisposition::Locked
        || result.world_spatial_delta.is_some()
        || result.world_object_overlay_delta.is_some()
        || tile(client.world_spatial().actor_position)? != approach
        || door_state(&map.tiles, door)? != before
    {
        return Err(
            format!("M05 locked door did not refuse without changing state: {result:?}").into(),
        );
    }
    check_collateral(client.take_events(), Some((door, before)), capacity)
}

async fn journey(clients: &SeamClients<'_>, full: bool) -> TestResult {
    let database_url = required("NODE_BOOT_DATABASE_URL")?;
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
    let character = uuid_text(&clients.characters[1]);
    let mut database = sqlx::PgConnection::connect(&database_url).await?;
    let original_items = durable_items(&mut database, &character).await?;
    if original_items.as_array().is_none_or(Vec::is_empty) {
        return Err("M05 admission has no committed starter inventory".into());
    }
    let (total, carried) = committed_capacity(&mut database, &character, &original_items).await?;
    let original_visible = visible_inventory(&client)?;
    let mut capacity = assert_admission_capacity(&mut client, total, carried).await?;
    if full {
        assert_locked_door(&mut client, world, &mut capacity).await?;
    }
    // TibiaWiki/Fandom Door describes player-operated passage and locked
    // variants. Crystal 201189f8 supplies the numeric appearance pairs.
    for (appearance, opened, family, target, approach) in [
        (
            2177,
            2178,
            "basic",
            TilePos {
                x: 32402,
                y: 32235,
                floor: -7,
            },
            TilePos {
                x: 32401,
                y: 32235,
                floor: -7,
            },
        ),
        (
            1629,
            1630,
            "key",
            TilePos {
                x: 32379,
                y: 32198,
                floor: -7,
            },
            TilePos {
                x: 32378,
                y: 32198,
                floor: -7,
            },
        ),
    ] {
        let enter = StepDirection::East;
        let door = fixed_door(&doors, target, appearance)
            .ok_or_else(|| format!("M05 authored {family} door missing at {target:?}"))?;
        walk_to_door(&mut client, world, approach, &mut capacity).await?;
        let at = approach;
        require_empty_door(&client, door)?;
        harness_support::route_step(&mut client, enter, at, StepDisposition::Blocked).await?;
        check_collateral(
            client.take_events(),
            Some((door, (appearance, 0))),
            &mut capacity,
        )?;
        let id = *client.join_snapshot().game_session_id.as_bytes();
        let open = toggle(
            &mut client,
            world,
            door,
            (appearance, 0),
            opened,
            ("open", approach),
            &mut capacity,
        )
        .await?;
        require_empty_door(&client, door)?;
        harness_support::route_step(&mut client, enter, target, StepDisposition::Moved).await?;
        check_collateral(client.take_events(), Some((door, open)), &mut capacity)?;
        // Crystal checks east, south, north and west in that order.
        // Both authored east landings are traversable.
        let at = TilePos {
            x: target.x + 1,
            ..target
        };
        let toward_closed = StepDirection::West;
        let close = toggle(
            &mut client,
            world,
            door,
            open,
            appearance,
            ("occupied-close", at),
            &mut capacity,
        )
        .await?;
        require_empty_door(&client, door)?;
        evidence(&format!(
            "M05_OCCUPIED_CLOSE family={family} threshold={target:?} landing={at:?}"
        ));
        harness_support::route_step(&mut client, toward_closed, at, StepDisposition::Blocked)
            .await?;
        check_collateral(client.take_events(), Some((door, close)), &mut capacity)?;
        let (at, toward_closed, close) = if family == "basic" {
            // The basic door encloses the east landing. Return through the
            // same authored threshold before the journey continues west.
            client.service_liveness(Duration::from_millis(200)).await?;
            check_collateral(client.take_events(), Some((door, close)), &mut capacity)?;
            let reopened = toggle(
                &mut client,
                world,
                door,
                close,
                opened,
                ("return-open", at),
                &mut capacity,
            )
            .await?;
            require_empty_door(&client, door)?;
            harness_support::route_step(
                &mut client,
                StepDirection::West,
                target,
                StepDisposition::Moved,
            )
            .await?;
            check_collateral(client.take_events(), Some((door, reopened)), &mut capacity)?;
            harness_support::route_step(
                &mut client,
                StepDirection::West,
                approach,
                StepDisposition::Moved,
            )
            .await?;
            check_collateral(client.take_events(), Some((door, reopened)), &mut capacity)?;
            require_empty_door(&client, door)?;
            let closed = toggle(
                &mut client,
                world,
                door,
                reopened,
                appearance,
                ("return-close", approach),
                &mut capacity,
            )
            .await?;
            harness_support::route_step(
                &mut client,
                StepDirection::East,
                approach,
                StepDisposition::Blocked,
            )
            .await?;
            check_collateral(client.take_events(), Some((door, closed)), &mut capacity)?;
            (approach, StepDirection::East, closed)
        } else {
            (at, toward_closed, close)
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
        while client
            .session_mut()
            .combat_state()
            .is_some_and(|state| state.in_fight)
        {
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("M05 {family} combat lock did not clear before logout").into());
            }
            client.service_liveness(Duration::from_millis(25)).await?;
            check_collateral(client.take_events(), Some((door, close)), &mut capacity)?;
            verdict::Harness::global().progress("m05-awaiting-combat-unlock");
        }
        if tile(client.world_spatial().actor_position)? != at {
            return Err(format!("M05 {family} logout approach changed before release").into());
        }
        evidence(&format!(
            "M05_LOGOUT_READY family={family} position={at:?} combat_lock=clear"
        ));
        harness_support::asserted_logout(&mut client, &database_url).await?;
        check_collateral(client.take_events(), Some((door, close)), &mut capacity)?;
        drop(client);
        if durable_items(&mut database, &character).await? != original_items {
            return Err(format!("M05 {family} changed durable inventory custody").into());
        }
        client = connect_world(clients, 0xc6).await?;
        capacity = assert_admission_capacity(&mut client, total, carried).await?;
        if visible_inventory(&client)? != original_visible
            || durable_items(&mut database, &character).await? != original_items
        {
            return Err(format!("M05 {family} fresh admission changed inventory custody").into());
        }
        let position: (i32, i32, i16) = sqlx::query_as(
            "SELECT tile_x, tile_y, tile_floor FROM game_character_last_positions
             WHERE character_id = $1::uuid AND world_id = $2::uuid",
        )
        .bind(&character)
        .bind(uuid_text(&clients.world))
        .fetch_one(&mut database)
        .await?;
        // Last position stores the same coordinate frame as the wire actor.
        let (x, y, floor) = position;
        if tile(ActorPosition { x, y, floor })? != at {
            return Err(
                format!("M05 {family} durable position {position:?} differs from {at:?}").into(),
            );
        }
        let map = client
            .session_mut()
            .world_map_snapshot()
            .ok_or("M05 relog map absent")?;
        if client.join_snapshot().game_session_id.as_bytes() == &id
            || tile(client.world_spatial().actor_position)? != at
            || door_state(&map.tiles, door)? != close
        {
            return Err(
                format!("M05 {family} relog did not retain position and door revision").into(),
            );
        }
        require_empty_door(&client, door)?;
        harness_support::route_step(&mut client, toward_closed, at, StepDisposition::Blocked)
            .await?;
        check_collateral(client.take_events(), Some((door, close)), &mut capacity)?;
        evidence(&format!(
            "M05_RELOG_COLLISION family={family} landing={at:?} result=Blocked"
        ));
        evidence(&format!(
            "M05_RELOG family={family} position={at:?} door={:?}",
            close
        ));
        verdict::Harness::global().progress("m05-verified-relog");
    }
    harness_support::asserted_logout(&mut client, &database_url).await?;
    check_collateral(client.take_events(), None, &mut capacity)?;
    if durable_items(&mut database, &character).await? != original_items {
        return Err("M05 final relog changed durable inventory custody".into());
    }
    Ok(())
}

pub(super) async fn run_full_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::observe(journey(clients, true)).await;
    evidence(&format!(
        "e2e_all scenario=M05.full status={} seconds={:.3}{}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        result
            .err()
            .map(|error| format!(" evidence={}", error.to_string().replace(' ', "-")))
            .unwrap_or_default()
    ));
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result: TestResult = verdict::observe(async {
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let capture = PathBuf::from(required("E2E_ALL_CAPTURE_DIR")?);
        std::fs::File::create_new(capture.join("m05.character"))?
            .write_all(&clients.characters[1])?;
        let wire = std::fs::File::create_new(capture.join("m05.wire"))?;
        oteryn_dev_client::native_session::test_support::record_qualification_wire(
            wire,
            journey(clients, false),
        )
        .await?;
        let wire = Sha256::digest(std::fs::read(capture.join("m05.wire"))?);
        let character = Sha256::digest(clients.characters[1]);
        evidence(&format!(
            "M05_CAPTURE wire_sha256={} character_sha256={}",
            crate::node::operator_files::hex(&wire),
            crate::node::operator_files::hex(&character),
        ));
        Ok(())
    })
    .await;

    let marker = if result.is_ok() {
        "e2e_capture scenario=M05.client status=CAPTURED"
    } else {
        "e2e_all scenario=M05.client status=FAIL"
    };
    evidence(&format!(
        "{marker} seconds={:.3}{}",
        started.elapsed().as_secs_f64(),
        result
            .err()
            .map(|error| format!(" evidence={}", error.to_string().replace(' ', "-")))
            .unwrap_or_default()
    ));
}

#[test]
fn m05_detects_missing_or_ambiguous_door() {
    use oteryn_protocol_oteryn::world_map::MapViewHeader;
    let at = TilePos {
        x: 20,
        y: 20,
        floor: -7,
    };
    let door = Door {
        at,
        ordinal: 1,
        appearance: 2177,
    };
    let position = door_position(door);
    let mut delta = WorldMapViewDelta {
        header: MapViewHeader {
            content_generation: [1; 32],
            bundle_digest: [2; 32],
            reset_epoch: 0,
            origin: position,
            first_visible_floor: 0,
        },
        tiles: Vec::new(),
        cleared: vec![position],
    };
    assert!(door_update(&delta, door).is_err());
    delta.cleared.clear();
    delta.tiles.push(MapTile {
        position,
        items: Vec::new(),
        more: false,
        ground_speed: 150,
    });
    assert!(door_update(&delta, door).is_err());
    let approach = TilePos { x: 19, ..at };
    assert!(fixed_door(&[door], approach, door.appearance).is_none());
    assert!(fixed_door(&[door, door], at, door.appearance).is_none());
}
