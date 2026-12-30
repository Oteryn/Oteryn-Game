//! C07 full-row journey, derived from the matrix, the Crystal reaudit, and the
//! `rune_use_bridge`/field owner exercised by `postgres_tests/field_runes.rs`.
//!
//! 1. Admit the node-boot character, walk to a compiled-world rune seller, say
//!    `hi` and `trade`, buy two Fire Field runes (3188), and require the trade
//!    reply plus the pushed inventory delta.
//! 2. While still on a protection-zone tile, send a real rune USE at an adjacent
//!    tile. Require `ProtectionZone`, unchanged vitals, and unchanged rune count.
//! 3. Walk to a reachable non-PZ two-tile corridor and send the same USE at its
//!    adjacent tile. Require `Committed`, a pushed map delta containing field
//!    item 2118, and the exact one-rune inventory debit.
//! 4. Send STEP onto that safe field. Require movement and no health debit.
//!    This world lets no player burn another, so the rune's field stays harmless.
//! 5. Wait on native liveness for the server-owned decay and require a pushed
//!    map delta removing item 2118; step off and back on, requiring movement
//!    but no further field-contact health loss.
//! 6. Logout, perform a fresh admission, and require a different game session,
//!    the retained position, and the remaining rune count. This re-checks the
//!    durable payment/custody state; the expired field must not reappear.
//! 7. Stand beside a fire of the authored map (declared placement) and step into it.
//!    Require its first hit, the Burning condition, and after stepping out the next
//!    tick of the same burning.

use super::full_row_c01::admission_error;
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::world_map::MapDefinition;

const RUNE_ID: u32 = 3188;
const FIELD_ID: u32 = 2118;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(Duration::from_secs(870), verdict::observe(journey(clients))).await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err("step=journey observed=timeout-870s need=server-complete-field-lifecycle".into()),
    };
    if let Err(error) = &result {
        evidence(&format!("C07_GAP {error}"));
    }
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C07.full status={} seconds={:.3}{}",
        if result.is_ok() { "PASS" } else { "FAIL" },
        started.elapsed().as_secs_f64(),
        if result.is_ok() { "" } else { " evidence=required-actions-unproven-see-C07_GAP" },
    ));
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // The two halves need nothing from each other, so the second runs even after a failure.
    let own = character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C19B_SORCERER_ACCOUNT")]);
    let (accounts, characters) = own.await?;
    let clients = &SeamClients { accounts: &accounts, characters: &characters, ..*clients };
    let rune = character_prep::part("C07", "field-rune", 700, field_rune(clients, world, &metadata.npcs)).await;
    let fire = character_prep::part("C07", "map-fire", 150, burn_on_map_fire(clients, world)).await;
    if rune.is_none() || fire.is_none() {
        return Err(format!("step=journey observed=failed-parts field-rune={} map-fire={}", rune.is_some(), fire.is_some()).into());
    }
    Ok(())
}

async fn field_rune(clients: &SeamClients<'_>, world: &BundleWorld, npcs: &oteryn_world_bundle::npc::Table) -> TestResult {
    // Read the content and choose the shop before the login: a client that is silent that long is
    // logged out by the server.
    let index = provisioning::item_index()?;
    let reference = provisioning::item_reference(&index, RUNE_ID)?;
    let field = provisioning::item_reference(&index, FIELD_ID)?;
    let seller = rune_seller(world, npcs)?;
    character_prep::declare_seeded(
        "C07",
        "a level 100 sorcerer and bank gold for the two runes",
        "the rune needs a magic level, and the loot of a rat hunt is random",
    );
    character_prep::prepare_build(clients, 1, 100, "rune-sorcerer").await?;
    let budget = i64::try_from(rune_budget(seller.1)?)?;
    full_row_e06::deposit_bank_gold(clients, 1, "C07", budget).await?;
    let mut client = connect_world(clients, 0xc7)
        .await
        .map_err(|error| admission_error("initial-admission", error))?;
    let purchase_sequence = acquire(&mut client, world, seller, reference).await?;
    check("acquire", purchase_sequence);

    use oteryn_protocol_oteryn::actor_spell_catalog as spell_wire;
    let catalogue = client.session_mut().gated_snapshot(spell_wire::STATE_DOMAIN_ACTOR_SPELL_CATALOG)
        .ok_or("step=rune-eligibility observed=no-served-spell-catalog")?;
    let entry = spell_wire::decode_catalog(&catalogue.payload)
        .map_err(|error| format!("step=rune-eligibility observed=invalid-catalog:{error:?}"))?
        .into_iter().find(|entry| entry.rune_item == Some(RUNE_ID))
        .ok_or("step=rune-eligibility observed=fire-field-absent need=served-fire-field-rune")?;
    if !entry.available {
        return Err(format!("step=rune-eligibility item={RUNE_ID} observed=unavailable required-level={} need=player-earned-fire-field-level-and-magic-level", entry.level).into());
    }

    let before_count = quantity(&client, reference)?;
    let refused = character_prep::part("C07", "pz-refusal", 90, pz_refusal(&mut client, world, reference)).await;

    let site_path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        world.base().tile(at.x, at.y, at.floor).is_some_and(|t| !t.protection_zone())
            && adjacent(world, at).is_some_and(|(_, next)| world.base().tile(next.x, next.y, next.floor).is_some_and(|t| !t.protection_zone()))
    }).ok_or("step=field-cast observed=no-reachable-non-pz-corridor need=compiled-field-site")?;
    walk(&mut client, world, &site_path).await?;
    let from = tile(client.world_spatial().actor_position)?;
    let (direction, target_tile) = adjacent(world, from).ok_or("step=field-cast observed=no-adjacent-target need=walkable-target")?;
    let target = actor_position(target_tile);
    let map = client.session_mut().world_map_snapshot().ok_or("step=field-site observed=no-live-map")?;
    if map.tiles.iter().find(|tile| tile.position == target).is_none_or(|tile| tile.more || tile.items.len() != 1) {
        return Err("step=field-site observed=nonempty-target-stack need=bare-ground-before-placement".into());
    }
    // The refused rune in the protection zone also costs the 2 s cooldown of the next rune.
    client.service_liveness(Duration::from_secs(2)).await?;
    client.take_events();
    let (disposition, cast_sequence) = use_rune(&mut client, reference, target).await?;
    if disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed {
        return Err(format!("step=field-cast observed={disposition:?} need=Committed-and-field-delta").into());
    }
    let placed = field_frame(&mut client, target, field, true, cast_sequence, Duration::from_secs(5)).await?;
    // The debit frame may have come before the field frame, so the held count is read, not the frame.
    character_prep::await_state(&mut client, "the spent rune", |client, _| {
        (quantity(client, reference).ok()? == before_count - 1).then_some(())
    })
    .await?;
    check("attack-rune", placed);

    use oteryn_protocol_oteryn::condition_status as condition;
    let conditions = client.session_mut().settled_reply(
        condition::CAPABILITY_CONDITION_STATUS_V1, condition::COMMAND_TYPE_CONDITION_STATUS_QUERY, &[],
    ).await?;
    if conditions.status != CommandStatus::Accepted
        || condition::ConditionStatus::decode(&conditions.payload).is_none_or(|status| !status.conditions.is_empty())
        || !field_site_isolated(&client, target)
    {
        return Err("step=field-step observed=unisolated-site need=no-other-actors-or-active-conditions".into());
    }
    let health_before = client.actor_vitals().ok_or("step=field-step observed=no-vitals need=vitals-frame")?.health;
    client.take_events();
    let step = client.step_retrying(direction).await?;
    if step.disposition != StepDisposition::Moved || tile(client.world_spatial().actor_position)? != target_tile {
        return Err(format!("step=field-step observed={step:?} need=Moved-position-delta").into());
    }
    observe_safe_contact(&mut client, health_before, target, step.result_server_sequence).await?;
    let after = client.session_mut().settled_reply(
        condition::CAPABILITY_CONDITION_STATUS_V1, condition::COMMAND_TYPE_CONDITION_STATUS_QUERY, &[],
    ).await?;
    if after.status != CommandStatus::Accepted
        || condition::ConditionStatus::decode(&after.payload).is_none_or(|status| !status.conditions.is_empty())
        || client.actor_vitals().is_none_or(|vitals| !safe_field_health(health_before, vitals.health))
    {
        return Err("step=safe-field-contact observed=condition-or-vital-debit need=harmless-2118".into());
    }
    check("safe-field-contact-no-damage", client.last_server_sequence());
    // Regular Fire decays through 200 s, 148 s and 98 s stages.
    let expired = field_frame(&mut client, target, field, false, placed, Duration::from_secs(465)).await?;
    check("field-expiry", expired);

    let back = route(world, target_tile, |at| at == from).ok_or("step=post-expiry-step observed=no-return-route need=adjacent-route")?;
    walk(&mut client, world, &back).await?;
    let stable = client.actor_vitals().ok_or("step=post-expiry-step observed=no-vitals need=vitals-frame")?.health;
    walk(&mut client, world, &[direction]).await?;
    client.service_liveness(Duration::from_millis(250)).await?;
    if client.actor_vitals().is_none_or(|v| v.health != stable) {
        return Err("step=post-expiry-step observed=health-changed need=expired-field-no-contact-tick".into());
    }
    check("field-step-expiry", client.last_server_sequence());

    let old_session = client.join_snapshot().game_session_id;
    let retained_position = client.world_spatial().actor_position;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xc8)
        .await
        .map_err(|error| admission_error("fresh-admission", error))?;
    if fresh.join_snapshot().game_session_id == old_session
        || fresh.world_spatial().actor_position != retained_position
        || quantity(&fresh, reference)? != before_count - 1
    {
        return Err("step=fresh-admission observed=session-position-or-rune-mismatch need=durable-payment-custody".into());
    }
    let map = fresh.session_mut().world_map_snapshot()
        .ok_or("step=fresh-admission observed=no-map-snapshot need=world-map-view")?;
    let former_field = map.tiles.iter().find(|tile| tile.position == target)
        .ok_or("step=fresh-admission observed=expired-field-tile-not-visible need=observed-retired-site")?;
    if former_field.items.iter().any(|item| item.definition == MapDefinition::Item(field)) {
        return Err("step=fresh-admission observed=expired-field-present need=decay-remain-retired".into());
    }
    check("fresh-admission", fresh.last_server_sequence());
    logout(&mut fresh).await?;
    refused.ok_or_else(|| "step=protection-zone-refusal observed=failed-see-its-gap".into())
}

async fn pz_refusal(client: &mut DevClientSession, world: &BundleWorld, reference: std::num::NonZeroU32) -> TestResult {
    let pz_path = route(world, tile(client.world_spatial().actor_position)?, |at| {
        world.base().tile(at.x, at.y, at.floor).is_some_and(|t| t.protection_zone())
            && adjacent(world, at).is_some()
    })
    .ok_or("step=protection-zone-refusal observed=no-reachable-pz-corridor need=compiled-pz-route")?;
    walk(client, world, &pz_path).await?;
    let pz_target = adjacent(world, tile(client.world_spatial().actor_position)?)
        .ok_or("step=protection-zone-refusal observed=no-adjacent-tile need=walkable-pz-target")?.1;
    let before_count = quantity(client, reference)?;
    let before_vitals = *client.actor_vitals().ok_or("step=protection-zone-refusal observed=no-vitals-frame need=actor-vitals")?;
    let (disposition, refusal_sequence) =
        use_rune(client, reference, actor_position(pz_target)).await?;
    if disposition != oteryn_protocol_oteryn::world_object::UseDisposition::ProtectionZone {
        return Err(format!("step=protection-zone-refusal observed={disposition:?} need=ProtectionZone").into());
    }
    later_frame(client).await?;
    if quantity(client, reference)? != before_count || client.actor_vitals() != Some(&before_vitals) {
        return Err("step=protection-zone-refusal observed=state-changed need=no-payment-or-vitals-delta".into());
    }
    check("pz-refusal", refusal_sequence);
    Ok(())
}

/// Authored fires with their first hit and the hit of each later tick, nine seconds apart
/// (`content/combat/field-damage.json`).
const MAP_FIRES: [(&str, u32, u32); 5] = [
    ("oteryn:item.tibia.i1998", 19, 9),
    ("oteryn:item.tibia.i2123", 19, 9),
    ("oteryn:item.tibia.i1999", 9, 9),
    ("oteryn:item.tibia.i2000", 9, 9),
    ("oteryn:item.tibia.i2124", 9, 9),
];
const BURNING: u8 = 2;
const PLAYER: usize = 1;

struct MapFire {
    start: TilePos,
    step: StepDirection,
    hits: [u32; 2],
}

/// A fire that a player can enter with one step from a harmless tile.
fn map_fire(bytes: &[u8], world: &BundleWorld) -> TestResult<MapFire> {
    let mut fires = std::collections::BTreeMap::new();
    oteryn_world_bundle::bundle::visit(bytes, |manifest, sector| {
        for tile in sector.tiles {
            for item in tile.items.iter().filter(|item| item.depth == 0) {
                let key = &manifest.palette[item.palette as usize].key;
                if let Some(&(_, first, later)) = MAP_FIRES.iter().find(|(fire, ..)| fire == key) {
                    let at = TilePos { x: tile.x, y: tile.y, floor: sector.floor };
                    fires.insert((at.x, at.y, at.floor), (at, [first, later]));
                }
            }
        }
        Ok(())
    })?;
    let open = |at: TilePos| {
        world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| !tile.protection_zone())
    };
    fires
        .values()
        .filter(|(at, _)| open(*at) && world.enterable(*at))
        .find_map(|&(at, hits)| {
            [
                (StepDirection::North, 0_i16, 1_i16),
                (StepDirection::South, 0, -1),
                (StepDirection::West, 1, 0),
                (StepDirection::East, -1, 0),
            ]
            .into_iter()
            .find_map(|(step, dx, dy)| {
                let start = TilePos {
                    x: at.x.checked_add_signed(dx)?,
                    y: at.y.checked_add_signed(dy)?,
                    floor: at.floor,
                };
                (open(start)
                    && world.enterable(start)
                    && !fires.contains_key(&(start.x, start.y, start.floor))
                    && destination(world, start, step) == Some(at))
                .then_some(MapFire { start, step, hits })
            })
        })
        .ok_or_else(|| {
            format!("step=map-fire observed=no-enterable-fire fires={} need=authored-map-fire", fires.len()).into()
        })
}

async fn burning(client: &mut DevClientSession) -> TestResult<bool> {
    use oteryn_protocol_oteryn::condition_status as condition;
    let reply = client.session_mut().settled_reply(
        condition::CAPABILITY_CONDITION_STATUS_V1, condition::COMMAND_TYPE_CONDITION_STATUS_QUERY, &[],
    ).await?;
    condition::ConditionStatus::decode(&reply.payload)
        .filter(|_| reply.status == CommandStatus::Accepted)
        .map(|status| status.conditions.iter().any(|entry| entry.icon == BURNING))
        .ok_or_else(|| format!("step=map-fire observed=condition-status-{:?}", reply.status).into())
}

/// Every loss of health in the served vitals until `wait` is over or `enough` losses came.
async fn losses(
    client: &mut DevClientSession,
    health: &mut u32,
    enough: usize,
    wait: Duration,
) -> TestResult<Vec<u32>> {
    let deadline = tokio::time::Instant::now() + wait;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut lost = Vec::new();
    while lost.len() < enough && tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(50)).await?;
        for event in client.take_events() {
            if let SessionEvent::ActorVitals(delta) = event {
                if delta.value.health < *health {
                    lost.push(*health - delta.value.health);
                }
                *health = delta.value.health;
            }
        }
    }
    Ok(lost)
}

async fn burn_on_map_fire(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let fire = map_fire(&std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?, world)?;
    character_prep::declare_seeded(
        "C07.full",
        "released-position-beside-an-authored-map-fire",
        "The rune's field cannot hurt on this world, a fire of the map can",
    );
    character_prep::place_released_character(clients, PLAYER, "C07.full", fire.start, "map-fire").await?;
    let mut client = connect_world(clients, 0xc9)
        .await
        .map_err(|error| admission_error("map-fire-admission", error))?;
    character_prep::owe_town_start(clients, PLAYER);
    if burning(&mut client).await? {
        return Err("step=map-fire observed=burning-before-contact".into());
    }
    client.take_events();
    let mut health = client.actor_vitals().ok_or("step=map-fire observed=no-vitals")?.health;
    let step = client.step_retrying(fire.step).await?;
    if step.disposition != StepDisposition::Moved {
        return Err(format!("step=map-fire observed={step:?} need=Moved").into());
    }
    let first = losses(&mut client, &mut health, 1, Duration::from_secs(3)).await?;
    let alight = burning(&mut client).await?;
    if first != [fire.hits[0]] || !alight {
        return Err(format!(
            "step=map-fire-contact observed={first:?} burning={alight} health={health} at={:?} need={}+burning",
            client.world_spatial().actor_position, fire.hits[0]
        ).into());
    }
    check("map-fire-contact", client.last_server_sequence());
    let back = match fire.step {
        StepDirection::North => StepDirection::South,
        StepDirection::South => StepDirection::North,
        StepDirection::East => StepDirection::West,
        _ => StepDirection::East,
    };
    let step = client.step_retrying(back).await?;
    if step.disposition != StepDisposition::Moved {
        return Err(format!("step=map-fire-leave observed={step:?} need=Moved").into());
    }
    let next = losses(&mut client, &mut health, 1, Duration::from_secs(12)).await?;
    if next != [fire.hits[1]] {
        return Err(format!("step=map-fire-tick observed={next:?} need={}", fire.hits[1]).into());
    }
    check("map-fire-tick", client.last_server_sequence());
    logout(&mut client).await
}

fn adjacent(world: &BundleWorld, at: TilePos) -> Option<(StepDirection, TilePos)> {
    [StepDirection::North, StepDirection::East, StepDirection::South, StepDirection::West]
        .into_iter().find_map(|direction| destination(world, at, direction).filter(|next| next.floor == at.floor).map(|next| (direction, next)))
}
fn actor_position(at: TilePos) -> ActorPosition { ActorPosition { x: i32::from(at.x), y: i32::from(at.y), floor: -i16::from(at.floor) } }
fn check(step: &str, sequence: u64) { evidence(&format!("C07_CHECK {step} PASS server_sequence={sequence}")); }
fn quantity(client: &DevClientSession, reference: std::num::NonZeroU32) -> TestResult<u64> {
    Ok(client.inventory().ok_or("C07 inventory absent")?.entries.iter().filter(|e| e.item_definition_ref == reference).map(|e| u64::from(e.count.get())).sum())
}
fn handle(client: &DevClientSession, reference: std::num::NonZeroU32) -> TestResult<oteryn_protocol_oteryn::item_view::ItemHandle> {
    client.inventory().and_then(|v| v.entries.iter().find(|e| e.item_definition_ref == reference)).map(|e| e.handle).ok_or_else(|| "step=rune-use observed=no-carried-handle need=purchased-rune-inventory-frame".into())
}

fn rune_budget(unit_price: u64) -> TestResult<u64> {
    unit_price.checked_mul(2).ok_or_else(|| "step=acquire observed=price-overflow".into())
}

fn route_to_vendor(world: &BundleWorld, here: TilePos, npc: &oteryn_world_bundle::npc::Npc) -> Option<Vec<StepDirection>> {
    route(world, here, |at| npc.placements.iter().any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3))
}

/// The cheapest rune seller that can be reached from the town start, with the price of one rune.
fn rune_seller<'a>(world: &BundleWorld, npcs: &'a oteryn_world_bundle::npc::Table) -> TestResult<(&'a oteryn_world_bundle::npc::Npc, u64)> {
    let trades: serde_json::Value = crate::qualification::authored_trade_catalogue()?;
    let key = format!("oteryn:item.tibia.i{RUNE_ID}");
    let sellers: std::collections::BTreeMap<String, u64> = trades["records"].as_array().ok_or("C07 trade records absent")?.iter().filter_map(|r| {
        let offer = r["declaration"]["offers"].as_array()?.iter().find(|o| o["direction"] == "SellToPlayer" && o["item"]["key"] == key)?;
        let name = r["declaration"]["identity"]["key"].as_str()?.strip_prefix("oteryn:service.trade.")?;
        Some((format!("oteryn:npc.{name}"), offer["unit_price"].as_u64()?))
    }).collect();
    let (npc, price, _) = npcs.npcs.iter().filter_map(|npc| {
        let price = *sellers.get(&npc.key)?;
        Some((npc, price, route_to_vendor(world, TOWN, npc)?.len()))
    }).min_by_key(|&(_, price, length)| (price, length))
        .ok_or("step=acquire observed=no-reachable-rune-seller need=compiled-vendor-route")?;
    Ok((npc, price))
}

async fn acquire(client: &mut DevClientSession, world: &BundleWorld, (npc, price): (&oteryn_world_bundle::npc::Npc, u64), reference: std::num::NonZeroU32) -> TestResult<u64> {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as wire;
    let budget = rune_budget(price)?;
    full_e2ef7::earn_gold(client, world, budget).await
        .map_err(|error| format!("step=acquire-funds item={RUNE_ID} price={budget} observed={error} need=rat-loot-gold"))?;
    let path = route_to_vendor(world, tile(client.world_spatial().actor_position)?, npc)
        .ok_or("step=acquire observed=no-route-from-hunting-ground need=compiled-vendor-route")?;
    walk(client, world, &path).await?;
    let actor = npc_lookup::live_npc(client, world, npc).await?;
    for text in ["hi", "trade"] {
        let reply = npc_shop::talk(client.session_mut(), &wire::NpcTalkIntent { npc_actor: actor, text: text.into() }).await?;
        if reply != wire::NpcIntentDisposition::Ok { return Err(format!("step=acquire-{text} observed={reply:?} need=Ok").into()); }
    }
    let delta = client.session_mut().read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1).await?;
    let window = qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
        .map_err(|e| format!("C07 trade window: {e:?}"))?;
    let (index, offer) = window.offers.iter().enumerate().find(|(_,o)| o.side == wire::NpcTradeSide::Buy && o.item_definition_ref == reference.get()).ok_or("step=acquire observed=rune-not-offered need=live-3188-offer")?;
    let before = quantity(client, reference)?;
    let reply = npc_shop::buy(client.session_mut(), &wire::NpcTradeIntent { npc_actor: actor, catalogue_revision: window.open.ok_or("C07 trade closed")?.1, offer_index: u32::try_from(index)?, side: offer.side, quantity: 2, expected_unit_price: offer.unit_price }).await?;
    if reply != wire::NpcIntentDisposition::Ok { return Err(format!("step=acquire-buy observed={reply:?} need=Ok-and-earned-funds unit_price={}", offer.unit_price).into()); }
    inventory_count(client, reference, before + u64::from(offer.count) * 2).await
}

async fn use_rune(client: &mut DevClientSession, reference: std::num::NonZeroU32, target: ActorPosition) -> TestResult<(oteryn_protocol_oteryn::world_object::UseDisposition,u64)> {
    use oteryn_protocol_oteryn::{actor_spell::SpellTargetPosition, world_object as wire};
    let payload = wire::encode_item_use_intent(&wire::UseIntent { target: wire::UseTarget::Item(handle(client, reference)?), use_with: None, use_with_map_item: None, use_with_position: Some(SpellTargetPosition { x: target.x, y: target.y, floor: target.floor }) }).map_err(|e| format!("C07 rune encode: {e:?}"))?;
    let reply = client.session_mut().world_context_use(&payload).await?;
    let (payload, _) = oteryn_protocol_oteryn::refusal_detail::split_refusal_detail(&reply.payload).map_err(|e| format!("C07 refusal: {e:?}"))?;
    let disposition = wire::decode_use_result(payload).map_err(|e| format!("C07 use result: {e:?}"))?;
    if reply.status != CommandStatus::Accepted { return Err(format!("step=rune-use observed=status:{:?}/disposition:{disposition:?} need=Accepted-command-frame", reply.status).into()); }
    Ok((disposition, reply.server_sequence))
}

async fn inventory_count(client: &mut DevClientSession, reference: std::num::NonZeroU32, expected: u64) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop { for event in client.take_events() { if let SessionEvent::Inventory(delta) = event && quantity(client, reference)? == expected { return Ok(delta.server_sequence); } } if tokio::time::Instant::now() >= deadline { return Err(format!("step=inventory-delta observed={} need={expected}", quantity(client, reference)?).into()); } client.service_liveness(Duration::from_millis(20)).await?; }
}
async fn later_frame(client: &mut DevClientSession) -> TestResult { client.service_liveness(Duration::from_millis(100)).await.map_err(Into::into) }
fn field_actor_interferes(
    entry: &oteryn_protocol_oteryn::world_spatial_entities::WorldSpatialEntity,
    own_identity: &[u8; 16],
    at: ActorPosition,
) -> bool {
    entry.entity.identity != *own_identity
        && matches!(entry.kind, oteryn_dev_client::EntityKind::Creature | oteryn_dev_client::EntityKind::Player)
        && entry.position.floor == at.floor
        && entry.position.x.abs_diff(at.x).max(entry.position.y.abs_diff(at.y)) <= 8
}

fn field_site_isolated(client: &DevClientSession, at: ActorPosition) -> bool {
    client.world_entities().is_some_and(|entities| {
        entities.iter().all(|entry| !field_actor_interferes(entry, entities.own_identity(), at))
    })
}

async fn observe_safe_contact(client: &mut DevClientSession, mut health: u32, at: ActorPosition, step_sequence: u64) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(1);
    loop {
        let isolated = field_site_isolated(client, at) && client.world_spatial().actor_position == at;
        if !isolated {
            return Err("step=field-step observed=other-actor-or-movement need=isolated-field-contact".into());
        }
        let own_identity = *client.world_entities().ok_or("step=field-step observed=no-spatial-entities")?.own_identity();
        let events = client.take_events();
        if events.iter().any(|event| match event {
            SessionEvent::WorldSpatialEntities(delta) => delta.value.enter.iter().chain(&delta.value.update)
                .any(|entry| field_actor_interferes(entry, &own_identity, at)),
            _ => false,
        }) {
            return Err("step=field-step observed=other-actor-entered-observation need=isolated-field-contact".into());
        }
        for event in events {
            if let SessionEvent::ActorVitals(delta) = event
                && delta.server_sequence > step_sequence
            {
                if !safe_field_health(health, delta.value.health) {
                    return Err("step=safe-field-contact observed=health-debit need=harmless-2118".into());
                }
                health = delta.value.health;
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Ok(());
        }
        client.service_liveness(Duration::from_millis(20)).await?;
    }
}
async fn field_frame(client: &mut DevClientSession, at: ActorPosition, reference: std::num::NonZeroU32, present: bool, after: u64, wait: Duration) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + wait;
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    loop { for event in client.take_events() { if let SessionEvent::WorldMap(delta) = event && delta.server_sequence > after && let Some(tile) = delta.value.tiles.iter().find(|t| t.position == at) && (if present { tile.items.iter().any(|item| item.definition == MapDefinition::Item(reference)) } else { !tile.more && tile.items.len() == 1 }) { return Ok(delta.server_sequence); } } if tokio::time::Instant::now() >= deadline { return Err(format!("step={} observed=missing-map-delta tile={at:?} need=field-{present}", if present {"field-cast"} else {"field-expiry"}).into()); } client.service_liveness(Duration::from_millis(25)).await?; }
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    loop { let reply = client.session_mut().logout().await?; if reply.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) { return Ok(()); } else if tokio::time::Instant::now() >= deadline { return Err(format!("step=logout observed={:?} need=Accepted", reply.result).into()); } client.service_liveness(Duration::from_millis(250)).await?; }
}

fn safe_field_health(before: u32, after: u32) -> bool { after >= before }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_review_c07_rejects_false_evidence() {
        assert!(safe_field_health(100, 100));
        assert!(!safe_field_health(100, 95));
    }

    #[test]
    fn budget_pays_for_both_runes_and_refuses_overflow() -> TestResult {
        assert_eq!(rune_budget(28)?, 56);
        assert!(rune_budget(u64::MAX).is_err());
        Ok(())
    }

    #[test]
    fn field_ids_resolve_from_the_production_item_index() -> TestResult { let index = provisioning::item_index()?; let rune = provisioning::item_reference(&index, RUNE_ID)?; let field = provisioning::item_reference(&index, FIELD_ID)?; assert_ne!(rune, field); Ok(()) }
}
