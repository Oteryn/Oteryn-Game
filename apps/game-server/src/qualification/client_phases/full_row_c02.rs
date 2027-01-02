//! C02 full-row journey, derived from the matrix, re-audit, and `attack/ranged.rs` owner.
//!
//! 1. Admit a dedicated level-100 Sorcerer holding seeded (declared) platinum, walk to compiled-world sellers, say `hi` and `trade`, and buy a bow, twenty arrows, a Wand of
//!    Vortex; require every accepted trade reply and exact inventory delta.
//! 2. Equip the bow and arrows with ITEM_MOVE, send ATTACK against a live rat, and require an Ok
//!    attack reply, an exact one-arrow inventory decrement, and a damage presentation attributed
//!    from this character to that rat. Continue firing until all arrows are consumed, then send
//!    ATTACK again and require the Ok intent reply but no damage presentation, mana debit, or
//!    inventory change during a complete attack interval (the server's no-ammunition refusal).
//! 3. Equip the Wand of Vortex, send ATTACK against a live rat, and require the Ok reply, an exact
//!    one-mana debit, attributed energy-coloured damage without inventory consumption, and kill XP.
//! 4. Buy a Snakebite Rod with seeded platinum on a separate level-100 Druid, equip it, and send ATTACK. Require an exact
//!    two-mana debit, attributed earth-coloured damage without inventory consumption, and kill XP.
//! 5. Check each Character on fresh admission for new session identity and durable custody,
//!    ammunition, mana, and kill XP.

use super::*;
use oteryn_dev_client::{DevClientSession, EntityKind, SessionEvent};
use oteryn_protocol_oteryn::{
    attack::AttackIntentDisposition,
    item_view::{self as items, EquipmentSlot},
    npc_service as npc,
    presentation::{PresentationColor, PresentationEventKind},
};
use std::{collections::BTreeSet, num::NonZeroU32};

const BOW: u32 = 3350;
const ARROW: u32 = 3447;
const WAND: u32 = 3074;
const ROD: u32 = 3066;
const WAND_MANA: u32 = 1;
const ROD_MANA: u32 = 2;

// The verdict of a journey admitted by the local signer instead of the Platform issuer.
pub(super) const PLATFORM_ADMISSION_GAP: &str =
    "need=platform-issued-admission-grant;observed=qualification-local-signer";

struct Row {
    started: std::time::Instant,
    step: usize,
    bow_miss: bool,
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
            if self.step != 5 {
                return Err("missing-required-ranged-step".into());
            }
            if !self.bow_miss {
                return Err("bow-miss observed=no-isolated-paid-shot-without-damage".into());
            }
            Ok(())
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
        bow_miss: false,
    };
    let result = verdict::indexed_timeout(
        Duration::from_secs(420),
        verdict::observe(with_platform_admission(journey(&mut row, clients))),
    )
    .await;
    let result = match result {
        Ok(result) => result,
        Err(_) => Err(format!("timeout-after-step-{}", row.step).into()),
    };
    row.finish(result);
}

fn reference(id: u32) -> TestResult<NonZeroU32> {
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
fn carried(client: &DevClientSession, key: NonZeroU32) -> TestResult<items::ItemHandle> {
    client
        .inventory()
        .and_then(|v| v.entries.iter().find(|e| e.item_definition_ref == key))
        .map(|e| e.handle)
        .ok_or_else(|| format!("carried-item-absent:{key}").into())
}
async fn wait_count(
    client: &mut DevClientSession,
    key: NonZeroU32,
    wanted: u64,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
    loop {
        for event in client.take_events() {
            // Two shots can arrive in one batch, so the count comes from the frame itself.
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

pub(super) async fn earn_gold(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    needed: u64,
) -> TestResult {
    let gold = [
        (reference(3031)?, 1),
        (reference(3035)?, 100),
        (reference(3043)?, 10_000),
    ];
    let value = |client: &DevClientSession| -> TestResult<u64> {
        Ok(client
            .inventory()
            .ok_or("gold-inventory-absent")?
            .entries
            .iter()
            .map(|e| {
                gold.iter()
                    .find(|(k, _)| *k == e.item_definition_ref)
                    .map_or(0, |(_, v)| u64::from(e.count.get()) * v)
            })
            .sum())
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    while value(client)? < needed {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "gold-combat-budget:observed={}:needed={needed}",
                value(client)?
            )
            .into());
        }
        client_hunt::hunt_rat(client, world, spawns).await?;
    }
    Ok(())
}

async fn buy(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    id: u32,
    quantity: u32,
) -> TestResult<u64> {
    use oteryn_dev_client::client_runtime::npc_shop;
    let key = reference(id)?;
    let catalog: serde_json::Value = crate::qualification::authored_trade_catalogue()?;
    let item_key = format!("oteryn:item.tibia.i{id}");
    let sellers: BTreeSet<String> = catalog["records"]
        .as_array()
        .ok_or("trade-records-absent")?
        .iter()
        .filter_map(|r| {
            r["declaration"]["offers"]
                .as_array()?
                .iter()
                .any(|o| o["direction"] == "SellToPlayer" && o["item"]["key"] == item_key)
                .then(|| {
                    r["declaration"]["identity"]["key"]
                        .as_str()?
                        .strip_prefix("oteryn:service.trade.")
                        .map(|n| format!("oteryn:npc.{n}"))
                })?
        })
        .collect();
    let here = tile(client.world_spatial().actor_position)?;
    let sellers: Vec<_> = npcs.npcs.iter().filter(|n| sellers.contains(&n.key)).collect();
    let (seller, path) = town_actions::nearest_town_goal(world, here, |at| {
        sellers.iter().copied().find(|n| {
            // Reachable at two tiles, the seller stays in talk range while it wanders.
            let approach = npc::TALK_RANGE_TILES - if n.key == "oteryn:npc.xodet" { 2 } else { 0 };
            n.placements.iter().any(|p| {
                p.floor == at.floor
                    && u32::from(at.x.abs_diff(p.x).max(at.y.abs_diff(p.y))) <= approach
            })
        })
    })
        .ok_or_else(|| format!("reachable-seller-absent:item={id}"))?;
    walk_town_actions(client, world, &path).await?;
    let actor = npc_lookup::live_npc(client, world, seller).await?;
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
    let window =
        qualification_npc_trade_window(&delta.payload, client.selected_capabilities())
            .map_err(|e| format!("trade-window:{e:?}"))?;
    let (index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, o)| o.side == npc::NpcTradeSide::Buy && o.item_definition_ref == key.get())
        .ok_or("live-offer-absent")?;
    let before = count(client, key)?;
    let reply = npc_shop::buy(
        client.session_mut(),
        &npc::NpcTradeIntent {
            npc_actor: actor,
            catalogue_revision: window.open.ok_or("trade-window-closed")?.1,
            offer_index: u32::try_from(index)?,
            side: offer.side,
            quantity,
            expected_unit_price: offer.unit_price,
        },
    )
    .await?;
    if reply != npc::NpcIntentDisposition::Ok {
        return Err(format!("trade-buy:item={id}:reply={reply:?}").into());
    }
    wait_count(
        client,
        key,
        before + u64::from(offer.count) * u64::from(quantity),
    )
    .await
}

pub(super) fn frame_follows_result(frame: u64, result: u64) -> bool {
    frame > result
}

async fn wait_moved_inventory(
    client: &mut DevClientSession,
    reply: oteryn_dev_client::ItemMoveOutcomeResult,
    matches_destination: impl Fn(&items::CharacterInventory) -> bool,
) -> TestResult {
    if reply.status != CommandStatus::Accepted || reply.outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("item-move-refused:{reply:?}").into());
    }
    tokio::time::timeout(Duration::from_secs(6), async {
        loop {
            for event in client.take_events() {
                if let SessionEvent::Inventory(delta) = event
                    && frame_follows_result(delta.server_sequence, reply.result_server_sequence)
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
            reply.result_server_sequence
        )
    })?
}

pub(super) async fn clear_bow_offhand(client: &mut DevClientSession) -> TestResult {
    let inventory = client.inventory().ok_or("bow-offhand-inventory-absent")?;
    let Some(offhand) = inventory
        .equipment
        .iter()
        .find(|entry| entry.slot == EquipmentSlot::LeftHand)
    else {
        return Ok(());
    };
    let handle = offhand.item.handle;
    client.take_events();
    let (moved, _, _) = character_prep::move_item_unless_busy(
        client,
        &items::ItemMoveIntent {
            source: handle,
            destination: items::ItemMoveDestination::MainBackpack,
        },
    )
    .await?;
    wait_moved_inventory(client, moved, |view| {
        !view
            .equipment
            .iter()
            .any(|entry| entry.slot == EquipmentSlot::LeftHand)
            && view.entries.iter().any(|entry| entry.handle == handle)
    })
    .await
}

pub(super) async fn equip(
    client: &mut DevClientSession,
    key: NonZeroU32,
    slot: EquipmentSlot,
) -> TestResult {
    let source = carried(client, key)?;
    client.take_events();
    let (reply, _, _) = character_prep::move_item_unless_busy(
        client,
        &items::ItemMoveIntent {
            source,
            destination: items::ItemMoveDestination::Equipment(slot),
        },
    )
    .await?;
    wait_moved_inventory(client, reply, |view| {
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
    let here = client.world_spatial().actor_position;
    client
        .world_entities()
        .and_then(|v| {
            v.iter()
                .filter(|e| e.kind == EntityKind::Creature && e.position.floor == here.floor)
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

async fn attack_damage(
    client: &mut DevClientSession,
    color: Option<PresentationColor>,
) -> TestResult<(u64, u32, u32)> {
    // Returns the damage frame, the mana before the attack and the mana that the first swing took.
    // The cost is the drop between two served vitals frames, because natural regeneration raises
    // the same pool between the attack and its damage frame. A swing can miss, so later swings may
    // take mana too: every debit is kept, and `swing_cost` allows one per swing the time gives.
    let attacker = own(client)?;
    let victim = target(client)?;
    let before_health = target_health(client, victim).ok_or("target-health-absent")?;
    let before_mana = client
        .actor_vitals()
        .ok_or("pre-attack-vitals-absent")?
        .mana;
    client.take_events();
    let opened = tokio::time::Instant::now();
    let reply = client.session_mut().attack_target(Some(&victim)).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("attack-reply={reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    let mut damage_sequence = None;
    let mut last_mana = before_mana;
    let mut debits = Vec::new();
    let mut shown = Vec::new();
    loop {
        client.service_liveness(Duration::from_millis(40)).await?;
        for event in client.take_events() {
            if let SessionEvent::ActorVitals(delta) = &event {
                let spent = last_mana.saturating_sub(delta.value.mana);
                if spent > 0 {
                    debits.push(spent);
                }
                last_mana = delta.value.mana;
            }
            if let SessionEvent::Presentation(delta) = &event {
                shown.extend(
                    delta
                        .value
                        .iter()
                        .filter(|event| {
                            matches!(event.kind,
                                PresentationEventKind::ValueText { attacker: by, target: at, .. }
                                    if by == Some(attacker) || at == victim)
                        })
                        .map(|event| format!("{:?}", event.kind)),
                );
                let excess = shown.len().saturating_sub(4);
                shown.drain(..excess);
            }
            if let SessionEvent::Presentation(delta) = event
                && delta.value.iter().any(|event| matches!(event.kind,
                    PresentationEventKind::ValueText { attacker: Some(a), target: t, primary, secondary, .. }
                        if a == attacker && t == victim && primary.value > 0
                            && color.is_none_or(|c| primary.color == c || secondary.is_some_and(|v| v.color == c))))
            {
                damage_sequence = Some(delta.server_sequence);
            }
        }
        if let (Some(sequence), false) = (damage_sequence, debits.is_empty())
            && target_health(client, victim).is_none_or(|health| health < before_health)
        {
            let spent = swing_cost(&debits, most_shots(opened.elapsed())?)?;
            return Ok((sequence, before_mana, spent));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("damage-or-hp-delta-timeout:attacker={attacker:?}:target={victim:?}:color={color:?}:reply={reply:?}:from={:?}:target-at={:?}:health={before_health}->{:?}:mana={before_mana}->{:?}:debits={debits:?}:shown={shown:?}",
                client.world_spatial().actor_position,
                client.world_entities().and_then(|view| view.get(&victim)).map(|entry| entry.position),
                target_health(client, victim),
                client.actor_vitals().map(|vitals| vitals.mana),
            ).into());
        }
    }
}
/// The mana of one swing: every debit is the same, and there are no more debits than swings.
fn swing_cost(debits: &[u32], swings: u64) -> TestResult<u32> {
    let cost = *debits.first().ok_or("no-mana-debit")?;
    if u64::try_from(debits.len())? > swings || debits.iter().any(|debit| *debit != cost) {
        return Err(format!("mana-debits={debits:?}:swings-at-most={swings}").into());
    }
    Ok(cost)
}
fn attack_interval() -> TestResult<Duration> {
    let constants = oteryn_gameplay_combat_rules::attack::AttackConstants::checked_in()
        .ok_or("attack-constants-absent")?;
    Ok(Duration::from_micros(constants.attack_interval_micros()))
}
/// The most shots an attack that was open for `open` can have fired: one at once and one more per
/// full attack interval of the server (`swing` in `gameplay_transport/attack/drain.rs`).
fn most_shots(open: Duration) -> TestResult<u64> {
    let intervals = u64::try_from(open.as_micros())?
        .checked_div(u64::try_from(attack_interval()?.as_micros())?)
        .ok_or("attack-interval-is-zero")?;
    Ok(intervals.saturating_add(1))
}

/// Takes the new arrow count. A shot costs one arrow, but the inventory view can come late and
/// show several shots in one frame: no more arrows may be gone than `shots` can have been fired.
fn bow_debit(previous: &mut u64, current: u64, start: u64, shots: u64) -> bool {
    if current >= *previous || start.checked_sub(current).is_none_or(|spent| spent > shots) {
        return false;
    }
    *previous = current;
    true
}

#[test]
fn bow_miss_then_hit_spends_one_arrow_per_attempt() {
    let mut remaining = 10;
    assert!(!bow_debit(&mut remaining, 8, 10, 1));
    assert!(bow_debit(&mut remaining, 9, 10, 1));
    assert!(bow_debit(&mut remaining, 8, 10, 2));
    assert!(!bow_debit(&mut remaining, 6, 10, 3));
    assert!(!bow_debit(&mut remaining, 9, 10, 3));
    assert_eq!(remaining, 8);
    // One late frame shows two shots, which need a full attack interval between them.
    assert!(bow_debit(&mut remaining, 6, 10, 4));
}

#[test]
fn a_second_shot_needs_a_full_attack_interval() -> TestResult {
    assert_eq!(most_shots(Duration::from_millis(1_999))?, 1);
    assert_eq!(most_shots(Duration::from_millis(2_000))?, 2);
    Ok(())
}

/// The first shot, up to its accepted stop. The last value is the number of shots that can still
/// be missing in the inventory view then.
async fn bow_shot(
    client: &mut DevClientSession,
    arrows: NonZeroU32,
) -> TestResult<((u64, u64), u64)> {
    let attacker = own(client)?;
    let victim = target(client)?;
    let before_health = target_health(client, victim).ok_or("bow-target-health-absent")?;
    let before = count(client, arrows)?;
    client.take_events();
    let opened = tokio::time::Instant::now();
    let reply = client.session_mut().attack_target(Some(&victim)).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("bow-attack-reply={reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
    let mut inventory_sequence = 0;
    let mut remaining = before;
    let mut damage_sequence = 0;
    loop {
        client.service_liveness(Duration::from_millis(25)).await?;
        for event in client.take_events() {
            match event {
                SessionEvent::Inventory(delta) => {
                    let observed = inventory_count(&delta.value, arrows);
                    if observed != remaining {
                        let shots = most_shots(opened.elapsed())?;
                        if !bow_debit(&mut remaining, observed, before, shots) {
                            return Err(format!("bow-invalid-arrow-debit:before={before}:remaining={remaining}:observed={observed}:most-shots={shots}").into());
                        }
                        inventory_sequence = delta.server_sequence;
                    }
                }
                SessionEvent::Presentation(delta)
                    if delta.value.iter().any(|event| matches!(event.kind,
                        PresentationEventKind::ValueText { attacker: Some(a), target: t, primary, .. }
                            if a == attacker && t == victim && primary.value > 0)) =>
                {
                    damage_sequence = delta.server_sequence;
                }
                _ => {}
            }
        }
        if inventory_sequence != 0
            && damage_sequence != 0
            && target_health(client, victim).is_none_or(|health| health < before_health)
        {
            stop(client).await?;
            let unseen = most_shots(opened.elapsed())?.saturating_sub(before - remaining);
            return Ok(((inventory_sequence, damage_sequence), unseen));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("bow-shot-timeout:reply={reply:?}:before={before}:after={}:inventory-sequence={inventory_sequence}:damage-sequence={damage_sequence}", count(client,arrows)?).into());
        }
    }
}
/// Attacks until the arrow count falls, then stops. `unseen` is the number of shots of the attack
/// before this one that its inventory frames may not have shown yet. Return this attack's
/// outstanding shot bound and whether it produced an isolated paid miss.
async fn consume_arrows(
    client: &mut DevClientSession,
    arrows: NonZeroU32,
    unseen: u64,
    watch_miss: bool,
) -> TestResult<(u64, bool)> {
    let victim = target(client)?;
    let attacker = own(client)?;
    let before_health = target_health(client, victim);
    let rat_position = |client: &DevClientSession| {
        client
            .world_entities()?
            .get(&victim)
            .filter(|entry| creature_sweep::creature_named(entry, "rat"))
            .map(|entry| entry.position)
    };
    let before_position = rat_position(client);
    let shooter_position = client.world_spatial().actor_position;
    let before = count(client, arrows)?;
    client.take_events();
    let opened = tokio::time::Instant::now();
    let reply = client.session_mut().attack_target(Some(&victim)).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("arrow-drain-attack-reply={reply:?}").into());
    }
    let deadline = opened + Duration::from_secs(6);
    let mut remaining = before;
    let mut failure = None;
    let mut dealt_damage = false;
    let mut target_moved = false;
    while remaining == before && failure.is_none() {
        for event in client.take_events() {
            dealt_damage |= shows_bow_damage(&event, attacker, victim);
            if let SessionEvent::WorldSpatialEntities(delta) = &event {
                target_moved |= delta.value.leave.contains(&victim)
                    || delta.value.update.iter().any(|entry| {
                        entry.entity == victim && Some(entry.position) != before_position
                    });
            }
            let SessionEvent::Inventory(delta) = event else {
                continue;
            };
            let observed = inventory_count(&delta.value, arrows);
            if observed == remaining {
                continue;
            }
            let shots = most_shots(opened.elapsed())?.saturating_add(unseen);
            if !bow_debit(&mut remaining, observed, before, shots) {
                failure = Some(format!(
                    "invalid-arrow-debit:remaining={remaining}:observed={observed}:most-shots={shots}"
                ));
                break;
            }
        }
        if remaining == before && failure.is_none() {
            if tokio::time::Instant::now() >= deadline {
                failure = Some(format!(
                    "inventory-delta-timeout:item={arrows}:observed={}",
                    count(client, arrows)?
                ));
            } else {
                client.service_liveness(Duration::from_millis(25)).await?;
            }
        }
    }
    if let Some(error) = failure {
        // An accepted attack that never shoots: say which target it was and where it stands.
        let target = client
            .world_entities()
            .and_then(|entities| entities.get(&victim))
            .copied();
        let here = client.world_spatial().actor_position;
        return Err(format!(
            "arrow-drain:{error}:before={before}:attack-reply={reply:?}:own-position={here:?}:target={target:?}:combat-state={:?}",
            client.session_mut().combat_state()
        )
        .into());
    }
    stop(client).await?;
    let late = most_shots(opened.elapsed())?.saturating_sub(before - remaining);
    let mut missed = false;
    if watch_miss
        && before_position.is_some()
        && unseen == 0
        && late == 0
        && before - remaining == 1
        && before_health.is_some()
        && !dealt_damage
        && !target_moved
    {
        // C02's level-100 shooter has a positive damage floor and the ordinary rat
        // cannot fully block it. One settled arrow, unchanged target HP and no attributed
        // damage therefore identify a miss. Watch one cadence after the accepted stop
        // so an inventory frame ahead of its impact cannot falsely qualify.
        let until = tokio::time::Instant::now() + attack_interval()?;
        loop {
            dealt_damage = client
                .take_events()
                .iter()
                .any(|event| shows_bow_damage(event, attacker, victim));
            if dealt_damage
                || count(client, arrows)? != remaining
                || target_health(client, victim) != before_health
                || rat_position(client) != before_position
                || client.world_spatial().actor_position != shooter_position
            {
                break;
            }
            if tokio::time::Instant::now() >= until {
                missed = true;
                break;
            }
            client.service_liveness(Duration::from_millis(25)).await?;
        }
    }
    Ok((late, missed))
}

fn shows_bow_damage(
    event: &SessionEvent,
    attacker: oteryn_dev_client::EntityRef,
    victim: oteryn_dev_client::EntityRef,
) -> bool {
    matches!(event, SessionEvent::Presentation(delta) if delta.value.iter().any(|event| {
        matches!(event.kind, PresentationEventKind::ValueText {
            attacker: Some(by), target, primary, ..
        } if by == attacker && target == victim && primary.value > 0)
    }))
}

async fn stop(client: &mut DevClientSession) -> TestResult {
    let r = client.session_mut().attack_target(None).await?;
    if r.disposition != AttackIntentDisposition::Ok {
        return Err(format!("stop-reply={r:?}").into());
    }
    Ok(())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    // The ranged leg runs on a dedicated Sorcerer (wand) and the rod leg on a dedicated Druid,
    // both at level 100 with seeded platinum for the purchases.
    character_prep::declare_seeded("C02", "level-100-sorcerer-and-druid-with-gold", "buy and wield");
    let sorcerer =
        character_prep::dedicated_character(clients, "NODE_BOOT_C02_SORCERER_ACCOUNT").await?;
    let (accounts, characters) = sorcerer.replace_slot(clients, 1)?;
    let scope = SeamClients { accounts: &accounts, characters: &characters, ..*clients };
    let druid = character_prep::dedicated_character(&scope, "NODE_BOOT_C02_DRUID_ACCOUNT").await?;
    let (accounts, characters) = druid.replace_slot(&scope, 0)?;
    let clients = &SeamClients { accounts: &accounts, characters: &characters, ..scope };
    character_prep::prepare_build(clients, 1, 100, "sorcerer").await?;
    character_prep::prepare_build(clients, 0, 100, "druid").await?;
    let mut client =
        character_prep::connect_world_with_items(clients, 0xc2, &[(3035, 10)]).await?;
    let mut purchase_sequences = Vec::new();
    for (id, n) in [(BOW, 1), (ARROW, 20), (WAND, 1)] {
        purchase_sequences.push(
            buy(&mut client, world, &metadata.npcs, id, n)
                .await
                .map_err(|error| format!("purchase-item-{id}: {error}"))?,
        );
    }
    row.pass(1, purchase_sequences);
    let bow = reference(BOW)?;
    let arrow = reference(ARROW)?;
    let wand = reference(WAND)?;
    let rod = reference(ROD)?;
    clear_bow_offhand(&mut client).await?;
    equip(&mut client, bow, EquipmentSlot::RightHand).await?;
    equip(&mut client, arrow, EquipmentSlot::Ammo).await?;
    travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
    let bow_xp_before = experience(&mut client).await?;
    let (damage, mut unseen) = bow_shot(&mut client, arrow).await?;
    while count(&client, arrow)? > 0 {
        travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
        if !row.bow_miss {
            // The next shot waits for the interval of the last one, and two shots in one attack
            // cannot prove a miss. After a full interval the next shot is due at once.
            client.service_liveness(attack_interval()? + Duration::from_millis(250)).await?;
            unseen = 0;
        }
        let (late, missed) = consume_arrows(&mut client, arrow, unseen, !row.bow_miss).await?;
        unseen = late;
        if missed {
            row.bow_miss = true;
            evidence("C02_CHECK step=bow-miss PASS observed=one-arrow-spent-without-target-damage");
        }
    }
    travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
    let bow_xp = experience(&mut client).await?;
    if bow_xp <= bow_xp_before {
        return Err(
            format!("bow-kill-unproven:arrows-exhausted:xp={bow_xp_before}->{bow_xp}").into(),
        );
    }
    let state = client.inventory().cloned();
    let mana = client.actor_vitals().ok_or("no-ammo-vitals-absent")?.mana;
    client.take_events();
    let refusal_target = target(&client)?;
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
    client.service_liveness(Duration::from_millis(2200)).await?;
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
    travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
    let wand_count = count(&client, wand)?;
    let wand_xp_before = experience(&mut client).await?;
    let wand_hit = attack_damage(&mut client, Some(PresentationColor::Purple)).await?;
    if wand_hit.2 != WAND_MANA || count(&client, wand)? != wand_count
    {
        return Err(format!("wand-cost-or-custody:observed={wand_hit:?}").into());
    }
    let wand_xp = finish_kill(&mut client, world, wand_xp_before, "wand").await?;
    row.pass(3, (wand_hit, wand_xp));
    let old = client.join_snapshot().game_session_id;
    let wand_xp = retreat_with_final_xp(&mut client, world, wand_xp).await?;
    full_row_s15b::retreat_and_logout(&mut client, world).await?;
    let expected_mana = client.actor_vitals().ok_or("logout-vitals-absent")?.mana;
    drop(client);
    let mut fresh = connect_world(clients, 0xc3).await?;
    let admitted_xp = experience(&mut fresh).await?;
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
    logout(&mut fresh).await?;
    drop(fresh);

    // The rod leg uses a distinct Character and its own earned purchase and XP.
    let mut seed = connect_character(clients, 0xc4, 0).await?;
    character_prep::grant_items(&seed, &[(3035, 5)]).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    let mut client = connect_character(clients, 0xc6, 0).await?;
    require_eligible_druid(&mut client).await?;
    buy(&mut client, world, &metadata.npcs, ROD, 1).await?;
    equip(&mut client, rod, EquipmentSlot::RightHand)
        .await
        .map_err(|error| {
            format!("equip-Snakebite-Rod-{ROD}: {error}; need=rod-eligible-druid-level-6")
        })?;
    travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
    let rod_count = count(&client, rod)?;
    let rod_xp_before = experience(&mut client).await?;
    let rod_hit = attack_damage(&mut client, Some(PresentationColor::LightGreen)).await?;
    if rod_hit.2 != ROD_MANA || count(&client, rod)? != rod_count {
        return Err(format!("rod-cost-or-custody:observed={rod_hit:?}").into());
    }
    let rod_xp = finish_kill(&mut client, world, rod_xp_before, "rod").await?;
    row.pass(4, (rod_hit, rod_xp));
    let old = client.join_snapshot().game_session_id;
    let rod_xp = retreat_with_final_xp(&mut client, world, rod_xp).await?;
    full_row_s15b::retreat_and_logout(&mut client, world).await?;
    let expected_mana = client
        .actor_vitals()
        .ok_or("rod-logout-vitals-absent")?
        .mana;
    drop(client);
    let mut fresh = connect_character(clients, 0xc5, 0).await?;
    let admitted_xp = experience(&mut fresh).await?;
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
    logout(&mut fresh).await
}

async fn general_stats(
    client: &mut DevClientSession,
) -> TestResult<(oteryn_protocol_oteryn::cyclopedia_character::GeneralStats, Option<u8>)> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let tab = wire::CharacterTab::GeneralStats as u8;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[tab, 0, 0, 50],
        )
        .await?;
    if reply.status != CommandStatus::Accepted || reply.payload.first() != Some(&tab) {
        return Err(format!("GeneralStats refused: {reply:?}").into());
    }
    general_stats::decode_live(&reply, client.selected_capabilities())
        .ok_or_else(|| "invalid negotiated GeneralStats reply".into())
}

async fn require_eligible_druid(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    if !client
        .selected_capabilities()
        .contains(&wire::CAPABILITY_CYCLOPEDIA_CHARACTER_VOCATION_V1)
    {
        return Err("need=served-vocation-for-separate-level-6-druid".into());
    }
    let (stats, vocation) = general_stats(client).await?;
    let level = stats.level;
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
    let (stats, _) = general_stats(client).await?;
    Ok(stats.experience)
}

/// Walks to the protection zone and reads the XP the logout must store. The way out may kill
/// a rat that blocks it, so the XP of the proven kill is only a lower bound here.
async fn retreat_with_final_xp(
    client: &mut DevClientSession,
    world: &BundleWorld,
    kill_xp: u64,
) -> TestResult<u64> {
    full_row_s15b::retreat_to_protection_zone(client, world).await?;
    let xp = experience(client).await?;
    if xp < kill_xp {
        return Err(format!("xp-lost-before-logout:xp={kill_xp}->{xp}").into());
    }
    Ok(xp)
}

/// The range of both weapons (Wand of Vortex and Snakebite Rod).
const WEAPON_RANGE: i32 = 3;
/// A rat with little health flees, and a player in STAND mode stays: the weapon falls silent.
/// Shoot the nearest creature in range, or step after the target when there is none. A `silent`
/// weapon has no clear shot at a target in range, for example around a corner.
async fn keep_in_range(
    client: &mut DevClientSession,
    world: &BundleWorld,
    aim: &mut Option<oteryn_dev_client::EntityRef>,
    silent: bool,
) -> TestResult {
    let here = client.world_spatial().actor_position;
    let near: Vec<_> = client
        .world_entities()
        .into_iter()
        .flat_map(|view| view.iter())
        .filter(|entry| entry.kind == EntityKind::Creature && entry.position.floor == here.floor)
        .filter(|entry| target_health(client, entry.entity).is_some_and(|health| health > 0))
        .map(|entry| {
            let at = entry.position;
            let gap = (at.x - here.x).abs().max((at.y - here.y).abs());
            (gap, entry.entity, at)
        })
        .collect();
    let aimed = near.iter().find(|(_, entity, _)| Some(*entity) == *aim);
    // A target that is gone can be the kill whose XP is not committed yet: the caller waits.
    let Some(&(gap, fled, at)) = aimed else {
        return Ok(());
    };
    if gap <= WEAPON_RANGE && !silent {
        return Ok(());
    }
    if let Some(&(_, next, _)) = near
        .iter()
        .filter(|(gap, entity, _)| *gap <= WEAPON_RANGE && *entity != fled)
        .min_by_key(|(gap, ..)| *gap)
    {
        let reply = client.session_mut().attack_target(Some(&next)).await?;
        evidence(&format!(
            "C02 target {fled:?} fled to {at:?}, now shooting {next:?}: {:?}",
            reply.disposition
        ));
        if reply.disposition == AttackIntentDisposition::Ok {
            *aim = Some(next);
        }
        return Ok(());
    }
    let goal = tile(at)?;
    let path = route(world, tile(here)?, |tile| {
        tile.floor == goal.floor
            && i32::from(tile.x.abs_diff(goal.x).max(tile.y.abs_diff(goal.y))) < WEAPON_RANGE
    });
    if let Some(direction) = path.as_deref().and_then(<[_]>::first) {
        walk(client, world, &[*direction]).await?;
    }
    Ok(())
}

async fn finish_kill(
    client: &mut DevClientSession,
    world: &BundleWorld,
    before: u64,
    weapon: &str,
) -> TestResult<u64> {
    let attacker = own(client)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let mut aim = client
        .session_mut()
        .combat_state()
        .and_then(|state| state.target);
    let mut reads = 0_u32;
    let mut shown = Vec::new();
    let mut last_shot = tokio::time::Instant::now();
    loop {
        let xp = experience(client).await?;
        reads += 1;
        if xp > before {
            stop(client).await?;
            return Ok(xp);
        }
        if tokio::time::Instant::now() >= deadline {
            // Tells a target that never died from a kill whose XP is not committed yet.
            let creatures: Vec<_> = client
                .world_entities()
                .into_iter()
                .flat_map(|view| view.iter())
                .filter(|entry| entry.kind == EntityKind::Creature)
                .map(|entry| {
                    let health = target_health(client, entry.entity);
                    (entry.entity, entry.position, health)
                })
                .collect();
            let combat = client.session_mut().combat_state().copied();
            return Err(format!(
                "{weapon}-kill-unproven:xp={before}->{xp}:deadline=20s:xp-reads={reads}:at={:?}:vitals={:?}:combat={combat:?}:hits-since-first={shown:?}:creatures={creatures:?}",
                client.world_spatial().actor_position,
                client.actor_vitals(),
            )
            .into());
        }
        // Two attack turns without a hit.
        let silent = last_shot.elapsed() >= Duration::from_secs(5);
        if silent {
            last_shot = tokio::time::Instant::now();
        }
        keep_in_range(client, world, &mut aim, silent).await?;
        let hits = shown.len();
        client.service_liveness(Duration::from_millis(250)).await?;
        for event in client.take_events() {
            if let SessionEvent::Presentation(delta) = event {
                shown.extend(delta.value.iter().filter_map(|event| match event.kind {
                    PresentationEventKind::ValueText {
                        attacker: Some(by),
                        target,
                        primary,
                        ..
                    } if by == attacker => Some((target, primary.value)),
                    _ => None,
                }));
            }
        }
        if shown.len() > hits {
            last_shot = tokio::time::Instant::now();
        }
    }
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    loop {
        let r = client.session_mut().logout().await?;
        if r.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("logout-reply={:?}", r.result).into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mana_debit_needs_its_own_swing_and_the_same_cost() -> TestResult {
        assert_eq!(swing_cost(&[1], 1)?, 1);
        assert_eq!(swing_cost(&[2, 2], 2)?, 2);
        assert!(swing_cost(&[], 1).is_err());
        assert!(swing_cost(&[1, 1], 1).is_err());
        assert!(swing_cost(&[1, 2], 2).is_err());
        Ok(())
    }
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
fn c02_wand_and_rod_use_their_own_mana_costs() {
    assert_eq!((WAND_MANA, ROD_MANA), (1, 2));
}

#[test]
fn c02_destination_proof_requires_a_newer_frame() {
    assert!(!frame_follows_result(9, 10));
    assert!(!frame_follows_result(10, 10));
    assert!(frame_follows_result(11, 10));
}
