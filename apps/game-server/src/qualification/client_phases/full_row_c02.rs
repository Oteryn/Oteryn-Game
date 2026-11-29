//! C02 full-row journey, derived from the matrix, re-audit, and `attack/ranged.rs` owner.
//!
//! 1. Admit the dedicated character and load its qualification purchase funds,
//!    walk to compiled-world sellers, say `hi` and `trade`, and buy a bow, ten arrows, a Wand of
//!    Vortex; require every accepted trade reply and exact inventory delta.
//! 2. Equip the bow and arrows with ITEM_MOVE, send ATTACK against a live rat, and require an Ok
//!    attack reply, an exact one-arrow inventory decrement, and a damage presentation attributed
//!    from this character to that rat. Continue firing until all arrows are consumed, then send
//!    ATTACK again and require the Ok intent reply but no damage presentation, mana debit, or
//!    inventory change during a complete attack interval (the server's no-ammunition refusal).
//! 3. Equip the Wand of Vortex, attack a live rat, and check the Ok reply, Global mana
//!    behavior, attributed energy-coloured damage without item consumption, and kill XP.
//! 4. Buy a Snakebite Rod on a separate Druid, equip it, and check the corresponding
//!    earth-coloured damage, Global mana behavior, and kill XP.
//! 5. Check each Character on fresh admission for new session identity and durable custody,
//!    ammunition, mana, and kill XP.

use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, SessionEvent};
use oteryn_protocol_oteryn::{
    attack::AttackIntentDisposition,
    item_view::{self as items, EquipmentSlot},
    npc_service as npc,
    presentation::{PresentationColor, PresentationEventKind, PresentationValueKind},
};
use std::{collections::BTreeSet, num::NonZeroU32};

const BOW: u32 = 3350;
const ARROW: u32 = 3447;
const WAND: u32 = 3074;
const ROD: u32 = 3066;
const FIXTURE_APPROACH_STEPS: usize = 8;

// These packet callers use the local signer in world::connect_character.
// Gameplay checks can still run, but no packet can attest to the Platform issuer.
pub(super) const PLATFORM_ADMISSION_GAP: &str =
    "need=platform-issued-admission-grant;observed=qualification-local-signer";

struct Row {
    started: std::time::Instant,
    step: usize,
}
fn durable_rewards_match(earned_xp: u64, admitted_xp: u64) -> bool {
    earned_xp == admitted_xp
}

impl Row {
    fn pass(&mut self, step: usize, observed: impl std::fmt::Debug) {
        self.step = step;
        evidence(&format!("C02_CHECK step={step} PASS observed={observed:?}"));
    }
    fn finish(self, result: TestResult) {
        let result = result.and_then(|()| {
            if self.step == 5 {
                Ok(())
            } else {
                Err("missing-required-ranged-step".into())
            }
        });
        if let Err(error) = &result {
            evidence(&format!(
                "C02_GAP step={} observed={error} need=accepted-native-reply-and-required-exact-deltas",
                self.step + 1
            ));
        }
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C02.full status={} seconds={:.3}{}",
            if result.is_ok() && self.step == 5 {
                "PASS"
            } else {
                "FAIL"
            },
            self.started.elapsed().as_secs_f64(),
            if result.is_ok() {
                ""
            } else {
                " evidence=required-step-failed-see-C02_GAP"
            }
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row {
        started: std::time::Instant::now(),
        step: 0,
    };
    let result = verdict::indexed_timeout(
        Duration::from_secs(420),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err(format!("timeout-after-step-{}", row.step).into()),
    };
    row.finish(result);
}

pub(super) fn reference(id: u32) -> TestResult<NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}
pub(super) fn count(client: &DevClientSession, key: NonZeroU32) -> TestResult<u64> {
    Ok(inventory_count(
        client.inventory().ok_or("inventory-frame-absent")?,
        key,
    ))
}

fn inventory_count(inventory: &items::CharacterInventory, key: NonZeroU32) -> u64 {
    inventory
        .entries
        .iter()
        .chain(inventory.equipment.iter().map(|e| &e.item))
        .filter(|e| e.item_definition_ref == key)
        .map(|e| u64::from(e.count.get()))
        .sum()
}
pub(super) fn durable_inventory_matches(
    expected: &items::CharacterInventory,
    actual: &items::CharacterInventory,
) -> bool {
    let item = |entry: &items::ItemEntry| {
        (
            entry.item_definition_ref,
            entry.count,
            entry.sub_type,
            entry.appearance_id,
        )
    };
    let carried = |inventory: &items::CharacterInventory| {
        let mut entries: Vec<_> = inventory.entries.iter().map(item).collect();
        entries.sort_unstable();
        entries
    };
    expected.main_backpack.as_ref().map(item) == actual.main_backpack.as_ref().map(item)
        && carried(expected) == carried(actual)
        && expected
            .equipment
            .iter()
            .map(|entry| (entry.slot, item(&entry.item)))
            .eq(actual
                .equipment
                .iter()
                .map(|entry| (entry.slot, item(&entry.item))))
}

async fn wait_count(
    client: &mut DevClientSession,
    key: NonZeroU32,
    wanted: u64,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        for event in client.take_events() {
            if let SessionEvent::Inventory(delta) = event
                && inventory_count(&delta.value, key) == wanted
            {
                return Ok(delta.server_sequence);
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "inventory-delta-timeout:item={key}:observed={}:wanted={wanted}",
                count(client, key)?
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

fn coin_references() -> TestResult<[(NonZeroU32, u64); 3]> {
    let index = provisioning::item_index()?;
    Ok([
        (provisioning::item_reference(&index, 3031)?, 1),
        (provisioning::item_reference(&index, 3035)?, 100),
        (provisioning::item_reference(&index, 3043)?, 10_000),
    ])
}

fn carried_gold(client: &DevClientSession, coins: &[(NonZeroU32, u64); 3]) -> TestResult<u64> {
    Ok(client
        .inventory()
        .ok_or("gold-inventory-absent")?
        .entries
        .iter()
        .map(|entry| {
            coins
                .iter()
                .find(|(key, _)| *key == entry.item_definition_ref)
                .map_or(0, |(_, value)| u64::from(entry.count.get()) * value)
        })
        .sum())
}

pub(super) async fn earn_gold(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    needed: u64,
) -> TestResult {
    let coins = coin_references()?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    while carried_gold(client, &coins)? < needed {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "gold-combat-budget:observed={}:needed={needed}",
                carried_gold(client, &coins)?
            )
            .into());
        }
        travel_to_spawn(client, world, spawns, "oteryn:creature.rat").await?;
        client_hunt::hunt(client).await?;
    }
    Ok(())
}

pub(super) fn ranged_route(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
) -> Option<Vec<StepDirection>> {
    // Town chokepoints with standing NPC or spawn occupancy on the C02 route.
    const OCCUPIED: [(u16, u16); 3] = [(32444, 32177), (32471, 32220), (32478, 32222)];
    route_avoiding(world, from, goal, |at| {
        at.floor != -7 || !OCCUPIED.contains(&(at.x, at.y))
    })
}

pub(super) async fn walk_ranged_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    let mut path = VecDeque::from(path.to_vec());
    let mut blocked_tiles = BTreeSet::new();
    let landing = |at, direction| destination(world, at, direction);
    while let Some(direction) = path.pop_front() {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = landing(from, direction);
        let step = client.step(direction).await?;
        let arrived = tile(client.world_spatial().actor_position)?;
        let session = client.join_snapshot().game_session_id;
        evidence(&format!(
            "C02_ROUTE_STEP session={session:?} from={from:?} planned={expected:?} arrived={arrived:?} reply={step:?}"
        ));
        if step.disposition == StepDisposition::Blocked {
            let occupied = expected.ok_or("C02 blocked step has no compiled destination")?;
            let occupant = {
                let entities = client.world_entities().ok_or("C02 occupancy view absent")?;
                let mut occupants = entities
                    .iter()
                    .filter(|entity| {
                        matches!(
                            entity.kind,
                            EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                        ) && &entity.entity.identity != entities.own_identity()
                            && tile(entity.position).ok() == Some(occupied)
                    })
                    .map(|entity| entity.entity);
                let occupant = harness_support::route_occupant(
                    arrived == from && step.world_spatial_delta.is_none(),
                    occupants.by_ref(),
                ).map_err(|error| format!("C02 blocked route step: from={from:?} tile={occupied:?} reply={step:?}: {error}"))?;
                if occupants.next().is_some() {
                    return Err(format!(
                        "C02 blocked route has ambiguous occupancy at {occupied:?}"
                    )
                    .into());
                }
                occupant
            };
            evidence(&format!(
                "C02_WALK_BLOCKED occupant={occupant:?} tile={occupied:?} reply={step:?}"
            ));
            if !blocked_tiles.insert(occupied) {
                return Err(format!("C02 route revisited occupied tile {occupied:?}").into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
            let refreshed = client
                .world_entities()
                .ok_or("C02 refreshed occupancy view absent")?;
            let mut occupied_now = BTreeSet::new();
            let mut current = None;
            for entity in refreshed.iter() {
                if !matches!(
                    entity.kind,
                    EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                ) || &entity.entity.identity == refreshed.own_identity()
                {
                    continue;
                }
                let at = tile(entity.position)?;
                occupied_now.insert(at);
                if entity.entity == occupant {
                    current = Some(at);
                }
            }
            path = route_around_occupant(
                from,
                from,
                occupied,
                &path,
                |at| !blocked_tiles.contains(&at) && !occupied_now.contains(&at),
                landing,
            )
            .ok_or("C02 original destination has no route around the tracked occupant")?
            .into();
            evidence(&format!(
                "C02_WALK_DETOUR occupant={occupant:?} current={current:?} steps={}",
                path.len()
            ));
            continue;
        }
        if step.disposition != StepDisposition::Moved
            || step.world_spatial_delta.is_none()
            || expected != Some(arrived)
        {
            return Err(format!(
                "C02 step refused or misplaced: direction={direction:?} from={from:?} expected={expected:?} actual={arrived:?} reply={step:?}"
            ).into());
        }
        verdict::Harness::global().progress("walk");
        client
            .service_liveness(Duration::from_millis(u64::from(step.step_wait_ms)))
            .await?;
        client.take_events();
    }
    Ok(())
}

pub(super) async fn approach_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    range: u16,
) -> TestResult {
    approach_rat_excluding(client, world, spawns, range, None).await
}

async fn approach_rat_excluding(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    range: u16,
    excluded: Option<oteryn_dev_client::EntityRef>,
) -> TestResult {
    if target_excluding(client, excluded).is_ok() {
        return Ok(());
    }
    let from = tile(client.world_spatial().actor_position)?;
    let visible = client.world_entities().ok_or("C02 Rat visibility absent")?;
    let rats: Vec<_> = visible
        .iter()
        .filter(|entity| {
            Some(entity.entity) != excluded
                && entity.kind == EntityKind::Creature
                && entity.display_name.is_some_and(|name| {
                    name.as_str()
                        .is_ok_and(|name| name.eq_ignore_ascii_case("rat"))
                })
        })
        .filter_map(|entity| tile(entity.position).ok())
        .collect();
    let path = ranged_route(world, from, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|cell| !cell.protection_zone())
            && rats.iter().any(|rat| {
                at.floor == rat.floor && at.x.abs_diff(rat.x).max(at.y.abs_diff(rat.y)) <= range
            })
    })
    .map_or_else(|| rat_approach(world, spawns, from, range, true), Ok)?;
    walk_ranged_route(client, world, &path).await
}

fn rat_approach(
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    from: TilePos,
    range: u16,
    exclude_origin_spawn: bool,
) -> TestResult<Vec<StepDirection>> {
    let rat_points: Vec<_> = spawns
        .sources
        .iter()
        .flat_map(|source| source.points.iter().map(move |point| (source.floor, point)))
        .filter(|(_, point)| {
            spawns
                .creatures
                .get(point.creature as usize)
                .is_some_and(|entry| entry.key == "oteryn:creature.rat")
        })
        .collect();
    ranged_route(world, from, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|cell| !cell.protection_zone())
            && rat_points.iter().any(|(floor, point)| {
                (!exclude_origin_spawn
                    || from.floor != *floor
                    || from.x.abs_diff(point.x).max(from.y.abs_diff(point.y)) > range)
                    && at.floor == *floor
                    && at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) <= range
            })
    })
    .ok_or_else(|| "C02 no reachable native firing position for an authored Rat spawn".into())
}

pub(super) struct PurchaseApproach<'a> {
    seller: &'a oteryn_world_bundle::npc::Npc,
    path: Vec<StepDirection>,
}

fn purchase_approach<'a>(
    world: &BundleWorld,
    npcs: &'a oteryn_world_bundle::npc::Table,
    here: TilePos,
    id: u32,
) -> TestResult<PurchaseApproach<'a>> {
    // TibiaWiki lists Galuna for Bow and Arrow and Xodet for both starter implements in Thais.
    let seller_key = match id {
        BOW | ARROW => "oteryn:npc.galuna",
        WAND | ROD => "oteryn:npc.xodet",
        _ => return Err(format!("missing Global Thais merchant for C02 item {id}").into()),
    };
    let seller = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == seller_key)
        .ok_or_else(|| format!("C02 merchant not in the compiled town: {seller_key}"))?;
    // Xodet is inside a closed shop. Plan to the exterior at the protocol's
    // talk range and still bind the live actor and its actual range before speaking.
    let approach_range = if seller_key == "oteryn:npc.xodet" {
        npc::TALK_RANGE_TILES
    } else {
        npc::TALK_RANGE_TILES - 2
    };
    let path = ranged_route(world, here, |at| {
        seller.placements.iter().any(|placement| {
            placement.floor == at.floor
                && u32::from(at.x.abs_diff(placement.x).max(at.y.abs_diff(placement.y)))
                    <= approach_range
        })
    })
    .ok_or_else(|| format!("C02 merchant unreachable: {seller_key} item={id}"))?;
    Ok(PurchaseApproach { seller, path })
}

pub(super) async fn buy(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    id: u32,
    quantity: u32,
    prepared: Option<PurchaseApproach<'_>>,
) -> TestResult<u64> {
    use oteryn_dev_client::client_runtime::npc_shop;
    let key = reference(id)?;
    let PurchaseApproach { seller, path } = match prepared {
        Some(approach) => approach,
        None => purchase_approach(
            world,
            npcs,
            tile(client.world_spatial().actor_position)?,
            id,
        )?,
    };
    walk_ranged_route(client, world, &path).await?;
    let seller_name = roaming_seller_name(&seller.key).ok_or("C02 Global merchant name missing")?;
    let player = client.world_spatial().actor_position;
    let actor = client
        .world_entities()
        .and_then(|view| {
            let mut candidates = view.iter().filter(|entity| {
                entity.kind == EntityKind::Npc
                    && entity.position.floor == player.floor
                    && distance(entity.position, player) <= npc::TALK_RANGE_TILES
                    && seller.placements.iter().any(|p| {
                        let home = ActorPosition {
                            x: i32::from(p.x),
                            y: i32::from(p.y),
                            floor: -i16::from(p.floor),
                        };
                        seller_position_matches(&seller.key, home, entity.position)
                            && entity.display_name.is_some_and(|name| {
                                name.as_str().is_ok_and(|name| name == seller_name)
                            })
                    })
            });
            let candidate = candidates.next()?;
            candidates.next().is_none().then_some(candidate.entity)
        })
        .ok_or_else(|| {
            format!(
                "need=unique-visible-seller-within-talk-range;seller={}",
                seller.key
            )
        })?;
    for text in ["hi", "trade"] {
        let reply = npc_shop::talk(
            client.session_mut(),
            &npc::NpcTalkIntent {
                npc_actor: actor,
                text: text.into(),
            },
        )
        .await?;
        if reply != npc::NpcIntentDisposition::Ok {
            return Err(format!("trade-talk:{text}:reply={reply:?}").into());
        }
    }
    let delta = client
        .session_mut()
        .read_gated_delta(npc::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
        .await?;
    let details = client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = npc::decode_npc_trade_window_for(&delta.payload, details)
        .map_err(|e| format!("trade-window:{e:?}"))?;
    let mut offers = window.offers.iter().enumerate().filter(|(_, offer)| {
        offer.side == npc::NpcTradeSide::Buy && offer.item_definition_ref == key.get()
    });
    let (index, offer) = offers.next().ok_or("live-offer-absent")?;
    if offers.next().is_some() {
        return Err(format!("duplicate live offer: seller={} item={id}", seller.key).into());
    }
    // TibiaWiki Global NPC sale prices (Bow, Arrow, Wand of Vortex, Snakebite Rod).
    let unit_price = match id {
        BOW => 400,
        ARROW => 3,
        WAND | ROD => 500,
        _ => return Err(format!("missing Global price for C02 item {id}").into()),
    };
    if offer.unit_price != unit_price || offer.count != 1 {
        return Err(format!(
            "C02 Global offer mismatch: seller={} item={id} expected={unit_price}x1 observed={}x{}",
            seller.key, offer.unit_price, offer.count,
        )
        .into());
    }
    let before = count(client, key)?;
    let coins = coin_references()?;
    let gold_before = carried_gold(client, &coins)?;
    let (seller_actor, catalogue_revision) = window.open.ok_or("trade-window-closed")?;
    if seller_actor != actor {
        return Err("C02 trade window belongs to a different seller".into());
    }
    let reply = npc_shop::buy(
        client.session_mut(),
        &npc::NpcTradeIntent {
            npc_actor: actor,
            catalogue_revision,
            offer_index: u32::try_from(index)?,
            side: offer.side,
            quantity,
            expected_unit_price: unit_price,
        },
    )
    .await?;
    if reply != npc::NpcIntentDisposition::Ok {
        return Err(format!("trade-buy:item={id}:reply={reply:?}").into());
    }
    let sequence = wait_count(client, key, before + u64::from(quantity)).await?;
    let paid = u64::from(unit_price) * u64::from(quantity);
    let gold_after = carried_gold(client, &coins)?;
    if gold_before.checked_sub(paid) != Some(gold_after) {
        return Err(format!(
            "C02 trade debit mismatch: item={id} gold={gold_before}->{gold_after} expected_debit={paid}"
        ).into());
    }
    Ok(sequence)
}

fn distance(a: ActorPosition, b: ActorPosition) -> u32 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn roaming_seller_name(key: &str) -> Option<&'static str> {
    match key {
        "oteryn:npc.galuna" => Some("Galuna"),
        "oteryn:npc.xodet" => Some("Xodet"),
        _ => None,
    }
}

fn seller_position_matches(key: &str, home: ActorPosition, position: ActorPosition) -> bool {
    position.floor == home.floor
        && (position == home
            || (roaming_seller_name(key).is_some() && distance(home, position) <= 2))
}

pub(super) fn frame_follows_result(frame: u64, result: u64) -> bool {
    frame > result
}

async fn wait_moved_inventory(
    client: &mut DevClientSession,
    result_server_sequence: u64,
    matches_destination: impl Fn(&items::CharacterInventory) -> bool,
) -> TestResult {
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            for event in client.take_events() {
                if let SessionEvent::Inventory(delta) = event
                    && frame_follows_result(delta.server_sequence, result_server_sequence)
                    && matches_destination(&delta.value)
                {
                    return TestResult::Ok(());
                }
            }
            client.service_liveness(Duration::from_millis(25)).await?;
        }
    })
    .await
    .map_err(|_| {
        format!(
            "inventory-destination-delta-missing-after={}",
            result_server_sequence
        )
    })?
}

async fn drag_item(
    client: &mut DevClientSession,
    item: items::ItemEntry,
    equipped: bool,
    destination: items::ItemMoveDestination,
) -> TestResult<u64> {
    use oteryn_dev_client::client_runtime::inventory;
    use oteryn_dev_client::client_ui::inventory::movement::{DragItem, Movement};

    let mut movement = Movement::default();
    if !movement.begin(DragItem {
        equipped,
        handle: item.handle,
        count: item.count.get(),
    }) {
        return Err("C02 inventory drag did not start".into());
    }
    let request = movement
        .drop_on(
            Some(destination),
            client.selected_capabilities().contains(&61),
        )
        .ok_or("C02 inventory drop did not produce a movement request")?;
    client.take_events();
    let reply = inventory::send(client.session_mut(), request)
        .await?
        .ok_or("C02 inventory drop capability unavailable")?;
    if reply.outcome != items::ItemMoveOutcome::Moved || reply.detail.is_some() {
        return Err(format!("item-move-refused:{reply:?}").into());
    }
    Ok(client.last_server_sequence())
}

pub(super) async fn clear_bow_offhand(client: &mut DevClientSession) -> TestResult {
    let inventory = client.inventory().ok_or("bow-offhand-inventory-absent")?;
    let Some(offhand) = inventory
        .equipment
        .iter()
        .find(|entry| entry.slot == EquipmentSlot::LeftHand)
        .map(|entry| entry.item)
    else {
        return Ok(());
    };
    let sequence = drag_item(
        client,
        offhand,
        true,
        items::ItemMoveDestination::MainBackpack,
    )
    .await?;
    wait_moved_inventory(client, sequence, |view| {
        !view
            .equipment
            .iter()
            .any(|entry| entry.slot == EquipmentSlot::LeftHand)
            && view
                .entries
                .iter()
                .any(|entry| entry.handle == offhand.handle)
    })
    .await
}

pub(super) async fn equip(
    client: &mut DevClientSession,
    key: NonZeroU32,
    slot: EquipmentSlot,
) -> TestResult {
    let mut panel = oteryn_dev_client::client_ui::inventory::InventoryPanel::default();
    panel.open = true;
    panel.apply(client.inventory().cloned());
    let item = panel
        .rows()
        .into_iter()
        .find(|entry| entry.item_definition_ref == key)
        .ok_or_else(|| format!("carried-item-absent:{key}"))?;
    if !panel.select(item.handle) {
        return Err("C02 inventory panel did not select the carried item".into());
    }
    let selected = panel
        .selected_item()
        .ok_or("C02 selected inventory item absent")?;
    let sequence = drag_item(
        client,
        selected,
        false,
        items::ItemMoveDestination::Equipment(slot),
    )
    .await?;
    wait_moved_inventory(client, sequence, |view| {
        view.equipment
            .iter()
            .any(|entry| entry.slot == slot && entry.item.item_definition_ref == key)
    })
    .await
}

fn own(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    let view = client.world_entities().ok_or("entity-view-absent")?;
    view.iter()
        .find(|e| &e.entity.identity == view.own_identity())
        .map(|e| e.entity)
        .ok_or_else(|| "own-entity-absent".into())
}
fn target(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    target_excluding(client, None)
}

fn target_excluding(
    client: &DevClientSession,
    excluded: Option<oteryn_dev_client::EntityRef>,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let here = client.world_spatial().actor_position;
    client
        .world_entities()
        .and_then(|v| {
            v.iter()
                .filter(|e| {
                    Some(e.entity) != excluded
                        && e.kind == EntityKind::Creature
                        && e.position.floor == here.floor
                        && distance(e.position, here) <= 1
                        && e.display_name.is_some_and(|name| {
                            name.as_str()
                                .is_ok_and(|name| name.eq_ignore_ascii_case("rat"))
                        })
                })
                .min_by_key(|e| {
                    e.position
                        .x
                        .abs_diff(here.x)
                        .max(e.position.y.abs_diff(here.y))
                })
        })
        .map(|e| e.entity)
        .ok_or_else(|| "live-target-absent".into())
}
fn target_health(client: &DevClientSession, target: oteryn_dev_client::EntityRef) -> Option<u8> {
    match client.world_entities()?.get(&target)?.detail {
        oteryn_dev_client::EntityDetail::Actor { health_percent, .. } => Some(health_percent),
        _ => None,
    }
}

// Vocation Adjustments 15.25.3a4a52 removed mana costs and added restoration.
// https://www.tibiawiki.com.br/wiki/Updates/15.25.3a4a52
fn global_mana_observation(before: u32, after: u32, maximum: u32) -> bool {
    after <= maximum && (after > before || (after == before && after == maximum))
}

async fn attack_damage(
    client: &mut DevClientSession,
    color: Option<PresentationColor>,
) -> TestResult<(u64, u32, u32)> {
    let attacker = own(client)?;
    let victim = target(client)?;
    let before_health = target_health(client, victim).ok_or("target-health-absent")?;
    let before_mana = client
        .actor_vitals()
        .ok_or("pre-attack-vitals-absent")?
        .mana;
    client.take_events();
    let reply = client.session_mut().attack_target(Some(&victim)).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("attack-reply={reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    let mut damage_sequence = None;
    loop {
        client.service_liveness(Duration::from_millis(40)).await?;
        for event in client.take_events() {
            if let SessionEvent::Presentation(delta) = event
                && delta.value.iter().any(|event| matches!(event.kind,
                    PresentationEventKind::ValueText { attacker: Some(a), target: t, primary, secondary, .. }
                        if a == attacker && t == victim && primary.value > 0
                            && color.is_none_or(|c| primary.color == c || secondary.is_some_and(|v| v.color == c))))
            {
                damage_sequence = Some(delta.server_sequence);
            }
        }
        if let Some(sequence) = damage_sequence
            && target_health(client, victim).is_none_or(|health| health < before_health)
        {
            let after = client
                .actor_vitals()
                .ok_or("post-damage-vitals-absent")?
                .mana;
            return Ok((sequence, before_mana, after));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("damage-or-hp-delta-timeout:attacker={attacker:?}:target={victim:?}:color={color:?}:reply={reply:?}").into());
        }
    }
}
fn bow_debit(previous: &mut u64, current: u64) -> bool {
    if previous.checked_sub(current) != Some(1) {
        return false;
    }
    *previous = current;
    true
}

#[test]
fn bow_miss_then_hit_spends_one_arrow_per_attempt() {
    let mut remaining = 10;
    assert!(bow_debit(&mut remaining, 9));
    assert!(bow_debit(&mut remaining, 8));
    assert!(!bow_debit(&mut remaining, 6));
    assert!(!bow_debit(&mut remaining, 9));
    assert_eq!(remaining, 8);
}

async fn bow_shot(client: &mut DevClientSession, arrows: NonZeroU32) -> TestResult<(u64, u64)> {
    // Global Rat: 20 HP, so the wire's whole health percentage is exact.
    const RAT_HP: u64 = 20;
    let attacker = own(client)?;
    let victim = target(client)?;
    let before_health = u64::from(target_health(client, victim).ok_or("bow-target-health-absent")?);
    if before_health != 100 {
        return Err(
            format!("bow-target-not-at-full-health:target={victim:?}:hp={before_health}").into(),
        );
    }
    let before = count(client, arrows)?;
    client.take_events();
    let reply = client.session_mut().attack_target(Some(&victim)).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("bow-attack-reply={reply:?}").into());
    }
    let session = client.join_snapshot().game_session_id;
    evidence(&format!(
        "C02_BOW_FRAME kind=ATTACK_ACCEPTED session={session:?} command_id={} wire_type={} sequence={} attacker={attacker:?} target={victim:?}",
        reply.command_id,
        oteryn_protocol_oteryn::attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
        reply.result_server_sequence,
    ));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    let mut debit_sequence = reply.result_server_sequence;
    let mut remaining = before;
    let mut damage_sequence = 0;
    let mut health = RAT_HP;
    let mut unmatched_damage = None;
    let mut available_debit = None;
    let mut kill_sequence = None;
    loop {
        client.service_liveness(Duration::from_millis(25)).await?;
        for event in client.take_events() {
            match event {
                SessionEvent::Inventory(delta) => {
                    let observed = inventory_count(&delta.value, arrows);
                    if observed != remaining {
                        if delta.server_sequence <= debit_sequence
                            || !bow_debit(&mut remaining, observed)
                        {
                            return Err(format!("bow-invalid-arrow-debit:remaining={remaining}:observed={observed}:sequence={}", delta.server_sequence).into());
                        }
                        debit_sequence = delta.server_sequence;
                        if unmatched_damage.take().is_none() {
                            available_debit = Some(debit_sequence);
                        }
                        evidence(&format!(
                            "C02_BOW_FRAME kind=ARROW_DEBIT sequence={debit_sequence} remaining={remaining}"
                        ));
                    }
                }
                SessionEvent::Presentation(delta) => {
                    for presentation in delta.value {
                        let PresentationEventKind::ValueText {
                            kind,
                            attacker: source,
                            target,
                            primary,
                            secondary,
                            ..
                        } = presentation.kind
                        else {
                            continue;
                        };
                        if target != victim {
                            continue;
                        }
                        if kind != PresentationValueKind::DamageDealt
                            || source != Some(attacker)
                            || secondary.is_some()
                            || unmatched_damage.is_some()
                            || delta.server_sequence <= reply.result_server_sequence
                            || delta.server_sequence <= damage_sequence
                            || kill_sequence.is_some()
                        {
                            return Err(format!("bow-invalid-damage-order-or-attribution:source={source:?}:target={target:?}:debit={debit_sequence}:damage={}", delta.server_sequence).into());
                        }
                        let amount = primary.value;
                        if amount == 0 {
                            return Err("bow-invalid-damage-amount".into());
                        }
                        health = health
                            .checked_sub(amount)
                            .ok_or("bow-damage-exceeds-remaining-hp")?;
                        damage_sequence = delta.server_sequence;
                        if available_debit.take().is_none() {
                            unmatched_damage = Some(damage_sequence);
                        }
                        evidence(&format!(
                            "C02_BOW_FRAME kind=WORLD_PRESENTATION sequence={damage_sequence} attacker={attacker:?} target={victim:?} damage={amount} expected_hp={health}"
                        ));
                    }
                }
                SessionEvent::WorldSpatialEntities(delta) => {
                    if delta.value.leave.contains(&victim) {
                        let removal_sequence = delta.server_sequence;
                        if health != 0
                            || damage_sequence == 0
                            || damage_sequence >= removal_sequence
                            || kill_sequence.is_some()
                        {
                            return Err(format!("bow-invalid-kill-order:target={victim:?}:remaining-hp={health}:damage={damage_sequence}:kill={removal_sequence}").into());
                        }
                        evidence(&format!(
                            "C02_BOW_FRAME kind=KILL sequence={removal_sequence} target={victim:?}"
                        ));
                        kill_sequence = Some(removal_sequence);
                    }
                }
                _ => {}
            }
        }
        if let Some(kill) = kill_sequence
            && unmatched_damage.is_none()
        {
            use harness_support::{
                DamageKey, DamageValue, ServerDamageEvidence, server_damage_oracle,
            };
            let key = DamageKey {
                target: victim,
                command_id: reply.command_id,
                server_sequence: damage_sequence,
            };
            let hp_loss = before_health * RAT_HP / 100;
            server_damage_oracle(
                key,
                DamageValue::Hit(RAT_HP - health),
                &[ServerDamageEvidence {
                    key,
                    value: DamageValue::Hit(hp_loss),
                }],
            )?;
            return Ok((damage_sequence, kill));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("bow-shot-timeout:unmatched-damage={unmatched_damage:?}:reply={reply:?}:before={before}:after={remaining}:inventory-sequence={debit_sequence}:damage-sequence={damage_sequence}:remaining-hp={health}").into());
        }
    }
}
async fn consume_one_arrow(
    client: &mut DevClientSession,
    victim: oteryn_dev_client::EntityRef,
    arrows: NonZeroU32,
) -> TestResult {
    let before = count(client, arrows)?;
    client.take_events();
    let reply = client.session_mut().attack_target(Some(&victim)).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("arrow-drain-attack-reply:target={victim:?}:reply={reply:?}").into());
    }
    let debit = wait_count(client, arrows, before - 1).await?;
    if debit <= reply.result_server_sequence {
        return Err(format!("C02 arrow debit {debit} did not follow {reply:?}").into());
    }
    stop(client).await
}

async fn replacement_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    previous: oteryn_dev_client::EntityRef,
    spawn: TilePos,
    respawn_ms: u32,
) -> TestResult<oteryn_dev_client::EntityRef> {
    if let Ok(live) = target_excluding(client, Some(previous)) {
        evidence(&format!(
            "C02_LIVE_REPLACEMENT previous={previous:?} target={live:?} sequence={}",
            client.last_server_sequence()
        ));
        return Ok(live);
    }
    let from = tile(client.world_spatial().actor_position)?;
    let path = ranged_route(world, from, |at| {
        at.floor == spawn.floor
            && at.x.abs_diff(spawn.x).max(at.y.abs_diff(spawn.y)) == 1
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|cell| !cell.protection_zone())
    })
    .ok_or("C02 no firing position adjacent to authored spawn")?;
    walk_ranged_route(client, world, &path).await?;
    if let Ok(live) = target_excluding(client, Some(previous)) {
        evidence(&format!(
            "C02_LIVE_REPLACEMENT previous={previous:?} target={live:?} sequence={}",
            client.last_server_sequence()
        ));
        return Ok(live);
    }
    wait_rat_respawn(client, previous, spawn, respawn_ms).await
}

async fn wait_rat_respawn(
    client: &mut DevClientSession,
    victim: oteryn_dev_client::EntityRef,
    spawn: TilePos,
    respawn_ms: u32,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let deadline =
        tokio::time::Instant::now() + Duration::from_millis(u64::from(respawn_ms) + 5_000);
    verdict::Harness::global().bounded_wait(deadline, "C02 authored Rat respawn");
    loop {
        let here = client.world_spatial().actor_position;
        if let Some(entity) = client
            .world_entities()
            .into_iter()
            .flat_map(|view| view.iter())
            .find(|entity| {
                entity.kind == EntityKind::Creature
                    && entity.entity.identity == victim.identity
                    && entity.entity.generation > victim.generation
                    && entity.position.floor == here.floor
                    && distance(entity.position, here) <= 1
            })
        {
            evidence(&format!(
                "C02_RAT_RESPAWN spawn={spawn:?} old={victim:?} new={:?} sequence={}",
                entity.entity,
                client.last_server_sequence()
            ));
            return Ok(entity.entity);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("C02 respawn not in range: spawn={spawn:?} victim={victim:?} authored_delay_ms={respawn_ms} sequence={}", client.last_server_sequence()).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        for event in client.take_events() {
            if let SessionEvent::Inventory(_) = event {
                return Err("unexpected inventory mutation while awaiting Rat respawn".into());
            }
        }
    }
}
pub(super) async fn stop(client: &mut DevClientSession) -> TestResult {
    let target = client
        .session_mut()
        .combat_state()
        .ok_or("C02 combat state absent")?
        .target;
    let Some(target) = target else {
        return Ok(());
    };
    let reply = client.session_mut().attack_target(None).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("stop-reply={reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    loop {
        for event in client.take_events() {
            if let SessionEvent::ActorCombatState(delta) = event
                && delta.server_sequence > reply.result_server_sequence
                && delta.value.target.is_none()
            {
                evidence(&format!(
                    "C02_ATTACK_CLEARED target={target:?} sequence={}",
                    delta.server_sequence
                ));
                return Ok(());
            }
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("C02 attack target {target:?} did not clear").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

fn fixture_route_start(
    world: &BundleWorld,
    origin: TilePos,
    path: &mut Vec<StepDirection>,
) -> TestResult<TilePos> {
    let prefix_steps = path.len().saturating_sub(FIXTURE_APPROACH_STEPS);
    path.drain(..prefix_steps)
        .try_fold(origin, |at, direction| {
            destination(world, at, direction)
                .ok_or_else(|| "C02 fixture route prefix has no compiled landing".into())
        })
}

async fn place_position_fixture(
    clients: &SeamClients<'_>,
    before: TilePos,
    at: TilePos,
) -> TestResult {
    wait_character_released(clients, 0).await?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let updated = sqlx::query(
        "UPDATE game_character_last_positions
         SET tile_x=$1, tile_y=$2, tile_floor=$3, write_sequence=write_sequence+1
         WHERE character_id=encode($4,'hex')::uuid AND world_id=encode($5,'hex')::uuid
           AND tile_x=$6 AND tile_y=$7 AND tile_floor=$8",
    )
    .bind(i32::from(at.x))
    .bind(i32::from(at.y))
    .bind(-i16::from(at.floor))
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(before.x))
    .bind(i32::from(before.y))
    .bind(-i16::from(before.floor))
    .execute(&mut db)
    .await?;
    if updated.rows_affected() != 1 {
        return Err("C02 placement fixture needs the exact released position".into());
    }
    Ok(())
}

// Keep the selected merchant and walk the final approach on the live connection.
fn purchase_placement_evidence(
    row: &str,
    purpose: &str,
    before: TilePos,
    at: TilePos,
    approach: &PurchaseApproach<'_>,
) {
    evidence(&format!(
        "FIXTURE_PLACEMENT row={row} purpose={purpose} seller={} from={before:?} tile={at:?} remaining_steps={}",
        approach.seller.key,
        approach.path.len(),
    ));
}

pub(super) async fn prepare_ranged_character<'a>(
    clients: &SeamClients<'_>,
    row: &str,
    profile: &'static str,
    vocation: &str,
    platinum: u32,
    tag: u8,
    first_purchase: (&BundleWorld, &'a oteryn_world_bundle::npc::Table, u32),
) -> TestResult<(DevClientSession, PurchaseApproach<'a>)> {
    if !requires_platform_grant(&clients.accounts[0]) {
        return Err(PLATFORM_ADMISSION_GAP.into());
    }
    let mut client = connect_character(clients, tag, 0).await?;
    let (world, npcs, id) = first_purchase;
    let origin = tile(client.world_spatial().actor_position)?;
    let mut approach = purchase_approach(world, npcs, origin, id)?;
    let fixture_tile = fixture_route_start(world, origin, &mut approach.path)?;
    let old_session = client.join_snapshot().game_session_id;
    let platinum_ref = reference(3035)?;
    if count(&client, platinum_ref)? != 0 {
        return Err("C02 starting character already has platinum".into());
    }
    request_fixture_control(
        uuid_text(old_session.as_bytes()),
        "--profile",
        profile.to_owned(),
    )
    .await?;
    evidence(&format!("FIXTURE row={row} profile={profile}"));
    client.take_events();
    character_prep::grant_item(&client, 3035, platinum).await?;
    evidence(&format!("FIXTURE row={row} item=3035 quantity={platinum}"));
    let sequence = wait_count(&mut client, platinum_ref, u64::from(platinum)).await?;
    evidence(&format!(
        "C02_FIXTURE_OBSERVED row={row} item=3035 server_sequence={sequence}"
    ));
    logout(&mut client, clients.url).await?;
    drop(client);
    if fixture_tile != origin {
        place_position_fixture(clients, origin, fixture_tile).await?;
        purchase_placement_evidence(row, "initial-purchase", origin, fixture_tile, &approach);
    }
    let mut fresh = connect_character(clients, tag, 0).await?;
    let (stats, _) = general_stats(&mut fresh).await?;
    let vitals = fresh.actor_vitals().ok_or("seeded ranged vitals absent")?;
    let experience = crate::qualification_spell_character::source_experience(8)?;
    if fresh.join_snapshot().game_session_id == old_session
        || tile(fresh.world_spatial().actor_position)? != fixture_tile
        || stats.last().copied()
            != oteryn_protocol_oteryn::cyclopedia_character::vocation_id(vocation)
        || stats.get(1..9) != Some(experience.to_le_bytes().as_slice())
        || stats.get(9..13) != Some(8_u32.to_le_bytes().as_slice())
        || (vitals.max_health, vitals.max_mana) != (185, 90)
        || count(&fresh, reference(3035)?)? != u64::from(platinum)
    {
        return Err(format!(
            "seeded ranged character mismatch: vocation={vocation} vitals={vitals:?}"
        )
        .into());
    }
    evidence(&format!(
        "C02_PREPARED vocation={vocation} level=8 xp={experience} max_health=185 max_mana=90 platinum={platinum}"
    ));
    Ok((fresh, approach))
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    character_prep::declare_seeded(
        "C02.full",
        "separate level-8 Sorcerer and Druid with NPC purchase funds",
        "ordinary leveling and funding exceed the ranged row budget",
    );
    let sorcerer = character_prep::dedicated_named_character(
        clients,
        "NODE_BOOT_C02_ACCOUNT",
        Some("Ranged Sorcerer"),
    )
    .await?;
    let sorcerer_clients = sorcerer.clients(clients);
    let (mut client, wand_approach) = prepare_ranged_character(
        &sorcerer_clients,
        "C02.full",
        "c02-sorcerer",
        "sorcerer",
        10,
        0xc2,
        (world, &metadata.npcs, WAND),
    )
    .await?;
    let wand_purchase = buy(
        &mut client,
        world,
        &metadata.npcs,
        WAND,
        1,
        Some(wand_approach),
    )
    .await
    .map_err(|error| format!("purchase-item-{WAND}: {error}"))?;
    let bow_purchase = buy(&mut client, world, &metadata.npcs, BOW, 1, None)
        .await
        .map_err(|error| format!("purchase-item-{BOW}: {error}"))?;
    let arrow_purchase = buy(&mut client, world, &metadata.npcs, ARROW, 10, None)
        .await
        .map_err(|error| format!("purchase-item-{ARROW}: {error}"))?;
    row.pass(1, (wand_purchase, bow_purchase, arrow_purchase));
    let origin = tile(client.world_spatial().actor_position)?;
    let first_rat_approach = rat_approach(world, &metadata.spawns, origin, 1, false)?;
    let bow = reference(BOW)?;
    let arrow = reference(ARROW)?;
    let wand = reference(WAND)?;
    let rod = reference(ROD)?;
    clear_bow_offhand(&mut client).await?;
    equip(&mut client, bow, EquipmentSlot::RightHand).await?;
    equip(&mut client, arrow, EquipmentSlot::Ammo).await?;
    walk_ranged_route(&mut client, world, &first_rat_approach).await?;
    let bow_xp_before = experience(&mut client).await?;
    let first_rat = target(&client)?;
    let rat_position = tile(
        client
            .world_entities()
            .and_then(|view| view.get(&first_rat))
            .ok_or("C02 bound Rat absent")?
            .position,
    )?;
    let (spawn, respawn_ms) = metadata
        .spawns
        .sources
        .iter()
        .flat_map(|source| {
            source.points.iter().filter_map(|point| {
                metadata
                    .spawns
                    .creatures
                    .get(point.creature as usize)
                    .filter(|creature| creature.key == "oteryn:creature.rat")
                    .map(|_| {
                        (
                            TilePos {
                                x: point.x,
                                y: point.y,
                                floor: source.floor,
                            },
                            point.respawn_ms,
                        )
                    })
            })
        })
        .filter(|(spawn, _)| spawn.floor == rat_position.floor)
        .min_by_key(|(spawn, _)| {
            spawn
                .x
                .abs_diff(rat_position.x)
                .max(spawn.y.abs_diff(rat_position.y))
        })
        .ok_or("C02 authored Rat spawn absent")?;
    evidence(&format!(
        "C02_RAT_SPAWN spawn={spawn:?} victim={first_rat:?} authored_respawn_ms={respawn_ms}"
    ));
    let damage = bow_shot(&mut client, arrow).await?;
    stop(&mut client).await?;
    // Tibia's Rat has 5 base XP. At level 8 the Global low-level bonus is
    // 1050/1200, with one final truncation. This fixture has neutral stamina,
    // no Prey, XP boost, party split, mastery or scheduled XP bonus.
    // Server formula: crates/gameplay/characters/src/hunting_experience.rs:8.
    const RAT_XP: u64 = 5 * (1200 + 1050) / 1200;
    let session = client.join_snapshot().game_session_id;
    let (kill_xp, xp_sequence) = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let (xp, sequence) = experience_frame(&mut client).await?;
            if sequence <= damage.1 || xp < bow_xp_before || xp > bow_xp_before + RAT_XP {
                return Err(format!("bow-invalid-xp-frame:session={session:?}:xp={bow_xp_before}->{xp}:kill={}:xp-sequence={sequence}", damage.1).into());
            }
            if xp == bow_xp_before + RAT_XP {
                return Ok::<_, Box<dyn std::error::Error>>((xp, sequence));
            }
            client.service_liveness(Duration::from_millis(250)).await?;
            client.take_events();
        }
    })
    .await
    .map_err(|_| format!("bow-xp-settlement-timeout:session={session:?}:before={bow_xp_before}:expected-increase={RAT_XP}:kill-sequence={}", damage.1))??;
    evidence(&format!(
        "C02_BOW_FRAME kind=XP sequence={xp_sequence} xp={bow_xp_before}->{kill_xp}"
    ));
    let mut rat = replacement_rat(&mut client, world, first_rat, spawn, respawn_ms).await?;
    while count(&client, arrow)? > 0 {
        consume_one_arrow(&mut client, rat, arrow).await?;
        if target_health(&client, rat).is_none_or(|health| health == 0) {
            rat = replacement_rat(&mut client, world, rat, spawn, respawn_ms).await?;
        }
    }
    let bow_xp = experience(&mut client).await?;
    if bow_xp <= bow_xp_before {
        return Err(
            format!("bow-kill-unproven:arrows-exhausted:xp={bow_xp_before}->{bow_xp}").into(),
        );
    }
    let state = client.inventory().cloned();
    let mana = client.actor_vitals().ok_or("no-ammo-vitals-absent")?.mana;
    client.take_events();
    let refusal_target = rat;
    let refusal_health =
        target_health(&client, refusal_target).ok_or("no-ammo-target-health-absent")?;
    let refusal_attacker = own(&client)?;
    let refusal = client
        .session_mut()
        .attack_target(Some(&refusal_target))
        .await?;
    if refusal.disposition != AttackIntentDisposition::Ok {
        return Err(format!("no-ammo-intent-reply={refusal:?}").into());
    }
    client.service_liveness(Duration::from_secs(2)).await?;
    let attributed=client.take_events().iter().any(|e| matches!(e,SessionEvent::Presentation(d) if d.value.iter().any(|p| matches!(p.kind,PresentationEventKind::ValueText{attacker:Some(a),..} if a==refusal_attacker))));
    if attributed
        || target_health(&client, refusal_target) != Some(refusal_health)
        || client.actor_vitals().is_none_or(|v| v.mana != mana)
        || client.inventory() != state.as_ref()
    {
        return Err(
            format!("no-ammo-refusal-mutated:reply={refusal:?}:damage={attributed}").into(),
        );
    }
    stop(&mut client).await?;
    row.pass(2, (damage, refusal.disposition, bow_xp));
    equip(&mut client, wand, EquipmentSlot::RightHand).await?;
    approach_rat(&mut client, world, &metadata.spawns, 1).await?;
    let wand_count = count(&client, wand)?;
    let wand_xp_before = experience(&mut client).await?;
    let wand_hit = attack_damage(&mut client, Some(PresentationColor::Purple)).await?;
    let maximum = client
        .actor_vitals()
        .ok_or("C02 wand vitals absent")?
        .max_mana;
    if !global_mana_observation(wand_hit.1, wand_hit.2, maximum)
        || count(&client, wand)? != wand_count
    {
        return Err(format!(
            "C02_GLOBAL_MANA item={WAND} expected_cost=0 expected_restoration=true damage_sequence={} before={} after={} maximum={maximum}",
            wand_hit.0, wand_hit.1, wand_hit.2,
        ).into());
    }
    let wand_xp = finish_kill(&mut client, wand_xp_before, "wand").await?;
    row.pass(3, (wand_hit, wand_xp));
    retreat_from_combat(&mut client, world).await?;
    let old = client.join_snapshot().game_session_id;
    let expected_position = client.world_spatial().actor_position;
    let inventory = client
        .inventory()
        .ok_or("C02 Sorcerer inventory absent at logout")?
        .clone();
    let equipment = super::client_row_c02::persisted_equipment(&sorcerer_clients).await?;
    let expected_mana = client.actor_vitals().ok_or("logout-vitals-absent")?.mana;
    logout(&mut client, clients.url).await?;
    if client.inventory() != Some(&inventory) {
        return Err("C02 Sorcerer inventory changed through logout".into());
    }
    drop(client);
    let mut fresh = connect_character(&sorcerer_clients, 0xc3, 0).await?;
    let admitted_xp = experience(&mut fresh).await?;
    verify_durable_readback(
        &sorcerer_clients,
        &fresh,
        &inventory,
        equipment,
        wand_xp,
        expected_position,
    )
    .await?;
    if fresh.join_snapshot().game_session_id == old
        || !durable_rewards_match(wand_xp, admitted_xp)
        || count(&fresh, arrow)? != 0
        || [bow, wand]
            .into_iter()
            .any(|k| count(&fresh, k).ok() != Some(1))
        || fresh.actor_vitals().is_none_or(|v| v.mana != expected_mana)
    {
        return Err(
            format!("fresh-admission-durable-state-mismatch:xp={wand_xp}->{admitted_xp}").into(),
        );
    }
    logout(&mut fresh, clients.url).await?;
    drop(fresh);

    // The rod leg uses a distinct character and proves its own purchase and XP.
    let druid = character_prep::dedicated_named_character(
        clients,
        "NODE_BOOT_C02_ACCOUNT",
        Some("Ranged Druid"),
    )
    .await?;
    let druid_clients = druid.clients(clients);
    let (mut client, rod_approach) = prepare_ranged_character(
        &druid_clients,
        "C02.full",
        "c02-druid",
        "druid",
        5,
        0xc4,
        (world, &metadata.npcs, ROD),
    )
    .await?;
    require_eligible_druid(&mut client).await?;
    buy(
        &mut client,
        world,
        &metadata.npcs,
        ROD,
        1,
        Some(rod_approach),
    )
    .await?;
    equip(&mut client, rod, EquipmentSlot::RightHand)
        .await
        .map_err(|error| {
            format!("equip-Snakebite-Rod-{ROD}: {error}; need=rod-eligible-druid-level-6")
        })?;
    approach_rat(&mut client, world, &metadata.spawns, 1).await?;
    let rod_count = count(&client, rod)?;
    let rod_xp_before = experience(&mut client).await?;
    let rod_hit = attack_damage(&mut client, Some(PresentationColor::LightGreen)).await?;
    let maximum = client
        .actor_vitals()
        .ok_or("C02 rod vitals absent")?
        .max_mana;
    if !global_mana_observation(rod_hit.1, rod_hit.2, maximum) || count(&client, rod)? != rod_count
    {
        return Err(format!(
            "C02_GLOBAL_MANA item={ROD} expected_cost=0 expected_restoration=true damage_sequence={} before={} after={} maximum={maximum}",
            rod_hit.0, rod_hit.1, rod_hit.2,
        ).into());
    }
    let rod_xp = finish_kill(&mut client, rod_xp_before, "rod").await?;
    row.pass(4, (rod_hit, rod_xp));
    retreat_from_combat(&mut client, world).await?;
    let old = client.join_snapshot().game_session_id;
    let expected_position = client.world_spatial().actor_position;
    let inventory = client
        .inventory()
        .ok_or("C02 Druid inventory absent at logout")?
        .clone();
    let equipment = super::client_row_c02::persisted_equipment(&druid_clients).await?;
    let expected_mana = client
        .actor_vitals()
        .ok_or("rod-logout-vitals-absent")?
        .mana;
    logout(&mut client, clients.url).await?;
    if client.inventory() != Some(&inventory) {
        return Err("C02 Druid inventory changed through logout".into());
    }
    drop(client);
    let mut fresh = connect_character(&druid_clients, 0xc5, 0).await?;
    let admitted_xp = experience(&mut fresh).await?;
    verify_durable_readback(
        &druid_clients,
        &fresh,
        &inventory,
        equipment,
        rod_xp,
        expected_position,
    )
    .await?;
    if fresh.join_snapshot().game_session_id == old
        || !durable_rewards_match(rod_xp, admitted_xp)
        || count(&fresh, rod)? != rod_count
        || fresh.actor_vitals().is_none_or(|v| v.mana != expected_mana)
    {
        return Err(format!(
            "druid-fresh-admission-durable-state-mismatch:xp={rod_xp}->{admitted_xp}"
        )
        .into());
    }
    row.pass(5, (wand_xp, rod_xp, admitted_xp));
    logout(&mut fresh, clients.url).await
}

async fn verify_durable_readback(
    clients: &SeamClients<'_>,
    fresh: &DevClientSession,
    expected_inventory: &items::CharacterInventory,
    expected_equipment: Vec<super::client_row_c02::PersistedEquipment>,
    expected_xp: u64,
    expected_position: ActorPosition,
) -> TestResult {
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let (xp, x, y, floor): (i64, i32, i32, i16) = sqlx::query_as(
        "SELECT p.total_experience, l.tile_x, l.tile_y, l.tile_floor
         FROM game_character_progression_state p
         JOIN game_character_last_positions l USING (character_id)
         WHERE p.character_id=encode($1,'hex')::uuid AND l.world_id=encode($2,'hex')::uuid",
    )
    .bind(clients.characters[0].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut database)
    .await?;
    let position = ActorPosition { x, y, floor };
    let equipment = super::client_row_c02::persisted_equipment(clients).await?;
    if u64::try_from(xp)? != expected_xp
        || equipment != expected_equipment
        || position != expected_position
        || fresh.world_spatial().actor_position != expected_position
        || !fresh
            .inventory()
            .is_some_and(|inventory| durable_inventory_matches(expected_inventory, inventory))
    {
        return Err(format!(
            "C02 durable readback mismatch: expected_xp={expected_xp} database_xp={xp} position={position:?} expected_position={expected_position:?} equipment={equipment:?} expected_equipment={expected_equipment:?}"
        ).into());
    }
    evidence(&format!(
        "C02_POSTGRES_READMISSION xp={xp} position={position:?} equipment={equipment:?}"
    ));
    Ok(())
}

async fn general_stats(client: &mut DevClientSession) -> TestResult<(Vec<u8>, u64)> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let tab = wire::CharacterTab::GeneralStats as u8;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[tab, 0, 0, 50],
        )
        .await?;
    if reply.status != CommandStatus::Accepted || reply.payload.first() != Some(&tab) {
        return Err(format!("GeneralStats refused: {reply:?}").into());
    }
    Ok((reply.payload, reply.server_sequence))
}

async fn require_eligible_druid(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1)
    {
        return Err("need=served-vocation-for-separate-level-6-druid".into());
    }
    let (stats, _) = general_stats(client).await?;
    let vocation = stats.last().copied();
    let level = u32::from_le_bytes(
        stats
            .get(9..13)
            .ok_or("GeneralStats level missing")?
            .try_into()?,
    );
    if !["druid", "elder_druid"]
        .into_iter()
        .any(|name| wire::vocation_id(name) == vocation)
        || level < 6
    {
        return Err(format!(
            "need=separate-level-6-druid;observed-vocation={vocation:?};level={level}"
        )
        .into());
    }
    Ok(())
}

async fn experience(client: &mut DevClientSession) -> TestResult<u64> {
    Ok(experience_frame(client).await?.0)
}

async fn experience_frame(client: &mut DevClientSession) -> TestResult<(u64, u64)> {
    let (payload, sequence) = general_stats(client).await?;
    let xp = u64::from_le_bytes(
        payload
            .get(1..9)
            .ok_or("GeneralStats XP missing")?
            .try_into()?,
    );
    Ok((xp, sequence))
}

async fn finish_kill(client: &mut DevClientSession, before: u64, weapon: &str) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let xp = experience(client).await?;
        if xp > before {
            stop(client).await?;
            return Ok(xp);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{weapon}-kill-unproven:xp={before}->{xp}:deadline=20s").into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        client.take_events();
    }
}

pub(super) async fn retreat_from_combat(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let here = tile(client.world_spatial().actor_position)?;
    let path = ranged_route(world, here, |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|cell| cell.protection_zone())
    })
    .ok_or("C02 no reachable protection zone for logout")?;
    walk_ranged_route(client, world, &path).await
}

pub(super) async fn logout(client: &mut DevClientSession, url: &str) -> TestResult {
    use oteryn_protocol_oteryn::logout::{LogoutResult, MAX_LOGOUT_RETRY_AFTER_MS};
    let duration = Duration::from_millis(u64::from(MAX_LOGOUT_RETRY_AFTER_MS));
    let deadline = tokio::time::Instant::now() + duration;
    while client
        .session_mut()
        .combat_state()
        .ok_or("C02 combat state absent before logout")?
        .in_fight
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("C02 combat lock did not clear before the logout deadline".into());
        }
        verdict::Harness::global().bounded_wait(deadline, "combat-logout-lock");
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    client.take_events();
    let (result, detail, attempts, _) = harness_support::asserted_logout(client, url).await?;
    if result != Some(LogoutResult::Accepted) || attempts != 1 {
        return Err(format!("logout-reply={detail}").into());
    }
    harness_support::validate_session_logout_tail(client)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c02_rejects_lost_kill_experience_after_readmission() {
        assert!(durable_rewards_match(105, 105));
        assert!(!durable_rewards_match(105, 100));
    }

    #[test]
    fn ranged_ids_are_distinct_and_resolve() -> TestResult {
        let ids = [BOW, ARROW, WAND, ROD].map(reference);
        let ids: Vec<_> = ids.into_iter().collect::<Result<_, _>>()?;
        assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), 4);
        Ok(())
    }
}

#[test]
fn c02_global_wand_and_rod_mana_requires_restoration_or_an_already_full_pool() {
    assert!(global_mana_observation(89, 90, 90));
    assert!(global_mana_observation(90, 90, 90));
    assert!(!global_mana_observation(89, 89, 90));
    assert!(!global_mana_observation(90, 88, 90));
    assert!(!global_mana_observation(89, 91, 90));
}

#[test]
fn c02_roaming_sellers_stay_on_their_authored_floor() {
    let home = ActorPosition {
        x: 33196,
        y: 32817,
        floor: 7,
    };
    let moved = ActorPosition {
        x: home.x + 2,
        ..home
    };
    assert!(seller_position_matches("oteryn:npc.xodet", home, moved));
    assert!(seller_position_matches("oteryn:npc.galuna", home, moved));
    assert!(!seller_position_matches("oteryn:npc.other", home, moved));
    assert!(!seller_position_matches(
        "oteryn:npc.xodet",
        home,
        ActorPosition { floor: 8, ..moved }
    ));
}

#[test]
fn c02_destination_proof_requires_a_newer_frame() {
    assert!(!frame_follows_result(9, 10));
    assert!(!frame_follows_result(10, 10));
    assert!(frame_follows_result(11, 10));
}
