//! A18: refused attacks and shots, element resistance, protection zones and a summoner's children.

use super::full_row_a17::{Steps, leave_hunt, require, within};
use super::*;
use crate::map::view::{RoofFacts, compose_tile};
use oteryn_dev_client::{DevClientSession, EntityDetail, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::{
    attack::AttackIntentDisposition,
    chat::{ChatIntent, ChatSpeechMode},
    item_view::EquipmentSlot,
    presentation::{PresentationEventKind, PresentationValueKind},
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    num::NonZeroU32,
    ops::RangeInclusive,
};

const ROW: &str = "A18.full";
const SHOOTER: usize = 1;
const KNIGHT: usize = 0;
/// Both targets stand still, have no attack, and outlive every shot of the row.
const RESISTANT: &str = "oteryn:creature.control_tower";
const ENERGY_RESISTANCE: u64 = 55;
const DEATH_IMMUNE: &str = "oteryn:creature.cart_packed_with_gold";
const HOSTILE: &str = "oteryn:creature.troll";
const SUMMONER: &str = "oteryn:creature.munster";
const CHILD: &str = "rat";
const CHILDREN: usize = 2;
// Shots as in content/items/ranged-profiles.json.
const BOW: u32 = 3350;
const ARROW: u32 = 3447;
const BOW_RANGE: i16 = 6;
const ENERGY_WAND: u32 = 3073;
const ENERGY_MANA: u32 = 8;
const ENERGY_DAMAGE: RangeInclusive<u64> = 37..=53;
/// Every player has 5 % critical chance with 10 % extra damage (equipped_offence.rs).
const ENERGY_CRITICAL: u64 = 53 * 110 / 100;
const DEATH_WAND: u32 = 3072;
const DEATH_MANA: u32 = 5;
/// Personal light spells with their mana, the dearest first.
const DRAINS: [(&str, u32); 3] = [
    ("utevo vis lux", 140),
    ("utevo gran lux", 60),
    ("utevo lux", 20),
];
const ZONE_STEPS: &[&str] = &[
    "attack-into-protection-zone",
    "monster-hits-outside",
    "attack-from-protection-zone",
    "monster-stays-out",
];
const RANGE_STEPS: &[&str] = &[
    "wand-resisted",
    "attack-unknown-entity",
    "attack-stale-entity",
    "shot-out-of-range",
    "shot-in-range",
];
const WALL_STEPS: &[&str] = &[
    "wand-immune",
    "wand-unresisted",
    "wand-without-mana",
    "shot-through-wall",
];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A18");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("refused-attacks-shots-zones-summons");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((mut shooter, mut knight, gear)) =
        steps.check("fighters-online", 240, fighters(clients)).await
    else {
        steps.blocked(ZONE_STEPS, "fighters-online");
        steps.blocked(&["summoner-children"], "fighters-online");
        steps.blocked(RANGE_STEPS, "fighters-online");
        steps.blocked(WALL_STEPS, "fighters-online");
        return;
    };
    let world = match full_e2ef7::qualification_world(clients) {
        Ok(world) => world,
        Err(error) => {
            evidence(&format!("A18 world: {error}"));
            steps.blocked(ZONE_STEPS, "world-data");
            return;
        }
    };
    zones(steps, world, &mut shooter, &mut knight).await;
    steps
        .check(
            "summoner-children",
            200,
            full_e2ef4::keep_alive(&mut shooter, children(&mut knight, world)),
        )
        .await;
    range(steps, world, &mut shooter, &mut knight, &gear).await;
    wall(steps, world, &mut shooter, &mut knight, &gear).await;
    steps
        .check("fighters-logout", 200, async {
            full_e2ef4::keep_alive(&mut knight, leave_hunt(&mut shooter, world)).await?;
            leave_hunt(&mut knight, world).await
        })
        .await;
}

struct Gear {
    bow: NonZeroU32,
    arrow: NonZeroU32,
    energy: NonZeroU32,
    death: NonZeroU32,
}

async fn fighters(
    clients: &SeamClients<'_>,
) -> TestResult<(DevClientSession, DevClientSession, Gear)> {
    let (accounts, characters) = character_prep::dedicated_slots(
        clients,
        &[
            (SHOOTER, "NODE_BOOT_S04C_CLIENT_ACCOUNT"),
            (KNIGHT, "NODE_BOOT_M01_PEER_ACCOUNT"),
        ],
    )
    .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        ROW,
        "level 26 sorcerer with bow, arrows and two wands, level 100 knight, placed monsters",
        "the refusals need exact targets, weapons and a small mana pool, not the way to them",
    );
    // A small mana pool, so the light spells can empty it.
    character_prep::prepare_build(clients, SHOOTER, 26, "w20b-sorcerer").await?;
    character_prep::prepare_build(clients, KNIGHT, 100, "knight").await?;
    let mut supplied = connect_character(clients, 0xb8, SHOOTER).await?;
    character_prep::grant_items(
        &supplied,
        &[(DEATH_WAND, 1), (ENERGY_WAND, 1), (BOW, 1), (ARROW, 50)],
    )
    .await?;
    harness_support::seed_logout(&mut supplied).await?;
    drop(supplied);
    wait_character_released(clients, SHOOTER).await?;
    let mut shooter = connect_character(clients, 0xb9, SHOOTER).await?;
    let knight =
        full_e2ef4::keep_alive(&mut shooter, connect_character(clients, 0xba, KNIGHT)).await?;
    let index = provisioning::item_index()?;
    let gear = Gear {
        bow: provisioning::item_reference(&index, BOW)?,
        arrow: provisioning::item_reference(&index, ARROW)?,
        energy: provisioning::item_reference(&index, ENERGY_WAND)?,
        death: provisioning::item_reference(&index, DEATH_WAND)?,
    };
    require(full_row_c02::count(&shooter, gear.arrow)? >= 50, "arrows")?;
    full_e2ef7::qualification_world(clients)?;
    Ok((shooter, knight, gear))
}

pub(super) fn protected(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| tile.protection_zone())
}

pub(super) fn in_view(from: TilePos, to: TilePos) -> bool {
    from.floor == to.floor && from.x.abs_diff(to.x) <= 7 && from.y.abs_diff(to.y) <= 5
}

pub(super) fn position_of(client: &DevClientSession, entity: EntityRef) -> Option<TilePos> {
    tile(client.world_entities()?.get(&entity)?.position).ok()
}

/// The values that `attacker` did to `target` as this client is shown them.
fn damage(
    events: &[SessionEvent],
    kind: PresentationValueKind,
    attacker: EntityRef,
    target: EntityRef,
) -> Vec<u64> {
    events
        .iter()
        .filter_map(|event| match event {
            SessionEvent::Presentation(delta) => Some(&delta.value),
            _ => None,
        })
        .flatten()
        .filter_map(|event| match event.kind {
            PresentationEventKind::ValueText {
                kind: shown,
                attacker: Some(by),
                target: at,
                primary,
                secondary,
                ..
            } if shown == kind && by == attacker && at == target => {
                Some(primary.value + secondary.map_or(0, |value| value.value))
            }
            _ => None,
        })
        .filter(|value| *value > 0)
        .collect()
}

/// Attack `target`. The protection after a login ends by itself, so that answer is asked again.
pub(super) async fn attack(
    client: &mut DevClientSession,
    target: Option<&EntityRef>,
) -> TestResult<AttackIntentDisposition> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let answer = client
            .session_mut()
            .attack_target(target)
            .await?
            .disposition;
        if answer != AttackIntentDisposition::ReentryProtected
            || tokio::time::Instant::now() >= deadline
        {
            return Ok(answer);
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

fn held(client: &mut DevClientSession) -> Option<EntityRef> {
    client
        .session_mut()
        .combat_state()
        .and_then(|state| state.target)
}

async fn expect_held(client: &mut DevClientSession, target: Option<EntityRef>) -> TestResult {
    character_prep::await_state(client, "held attack target", |client, _| {
        (held(client) == target).then_some(())
    })
    .await
}

pub(super) async fn walk_to(
    client: &mut DevClientSession,
    world: &BundleWorld,
    goal: TilePos,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    if from.floor != goal.floor {
        let path = town_actions::town_action_route(world, from, |at| at == goal, true)
            .ok_or_else(|| format!("no way from {from:?} to {goal:?}"))?;
        return town_actions::walk_town_actions(client, world, &path).await;
    }
    // A creature on the way or on the goal moves on: wait for it, as a player does.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let path = loop {
        let blocked = visible_blocking_tiles(client);
        let from = tile(client.world_spatial().actor_position)?;
        if let Some(path) =
            route_avoiding(world, from, |at| at == goal, |at| !blocked.contains(&at))
        {
            break path;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("no way from {from:?} to {goal:?}, taken: {blocked:?}").into());
        }
        client.service_liveness(Duration::from_millis(500)).await?;
        client.take_events();
    };
    walk(client, world, &path).await
}

async fn zones(
    steps: &mut Steps,
    world: &BundleWorld,
    shooter: &mut DevClientSession,
    knight: &mut DevClientSession,
) {
    let ready = steps
        .check("hostile-monster-placed", 60, async {
            let troll = full_e2ef4::keep_alive(
                knight,
                full_row_p05::spawn_beside(shooter, world, HOSTILE, ROW),
            )
            .await?;
            let own = full_row_a07::own_actor(shooter)?;
            Ok((troll.entity, own))
        })
        .await;
    let Some((troll, own)) = ready else {
        steps.blocked(ZONE_STEPS, "hostile-monster-placed");
        return;
    };
    steps
        .check(
            "monster-hits-outside",
            40,
            full_e2ef4::keep_alive(knight, async {
                let deadline = tokio::time::Instant::now() + Duration::from_secs(35);
                loop {
                    shooter.service_liveness(Duration::from_millis(50)).await?;
                    let events = shooter.take_events();
                    if !damage(&events, PresentationValueKind::DamageReceived, troll, own)
                        .is_empty()
                    {
                        return Ok(());
                    }
                    if tokio::time::Instant::now() >= deadline {
                        return Err("the troll beside the character never hit".into());
                    }
                }
            }),
        )
        .await;
    steps
        .check("attack-into-protection-zone", 60, async {
            let outside = tile(shooter.world_spatial().actor_position)?;
            let blocked = visible_blocking_tiles(knight);
            let path = route_avoiding(
                world,
                tile(knight.world_spatial().actor_position)?,
                |at| protected(world, at) && in_view(outside, at),
                |at| !blocked.contains(&at),
            )
            .ok_or("no protected tile in view of the shooter")?;
            full_e2ef4::keep_alive(shooter, walk(knight, world, &path)).await?;
            let sheltered = full_row_a07::own_actor(knight)?;
            full_e2ef4::keep_alive(knight, async {
                character_prep::await_state(shooter, "knight in the zone", |client, _| {
                    position_of(client, sheltered)
                        .is_some_and(|at| protected(world, at))
                        .then_some(())
                })
                .await?;
                let answer = attack(shooter, Some(&sheltered)).await?;
                require(answer == AttackIntentDisposition::ProtectionZone, answer)?;
                expect_held(shooter, None).await
            })
            .await
        })
        .await;
    let sheltered = steps
        .check(
            "attack-from-protection-zone",
            60,
            full_e2ef4::keep_alive(knight, async {
                full_row_s15b::retreat_to_protection_zone(shooter, world).await?;
                require(position_of(shooter, troll).is_some(), "troll out of view")?;
                let answer = attack(shooter, Some(&troll)).await?;
                require(answer == AttackIntentDisposition::ProtectionZone, answer)?;
                expect_held(shooter, None).await
            }),
        )
        .await;
    if sheltered.is_some() {
        steps
            .check(
                "monster-stays-out",
                40,
                full_e2ef4::keep_alive(knight, stays_out(shooter, world, troll, own)),
            )
            .await;
    } else {
        steps.blocked(&["monster-stays-out"], "attack-from-protection-zone");
    }
    // Nobody checks this kill; it keeps the troll away from the later steps.
    let cleared = full_e2ef4::keep_alive(shooter, slay(knight, world, troll)).await;
    evidence(&format!("A18 troll cleared={cleared:?}"));
}

async fn stays_out(
    client: &mut DevClientSession,
    world: &BundleWorld,
    troll: EntityRef,
    own: EntityRef,
) -> TestResult {
    // A hit decided before the character entered the zone may still be on its way.
    client.service_liveness(Duration::from_millis(500)).await?;
    client.take_events();
    let until = tokio::time::Instant::now() + Duration::from_secs(12);
    let mut seen = 0;
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(100)).await?;
        let events = client.take_events();
        let hits = damage(&events, PresentationValueKind::DamageReceived, troll, own);
        require(hits.is_empty(), &hits)?;
        if let Some(at) = position_of(client, troll) {
            require(!protected(world, at), at)?;
            seen += 1;
        }
    }
    require(seen > 0, "the troll was never in view")
}

/// Hunt one placed monster down.
pub(super) async fn slay(
    client: &mut DevClientSession,
    world: &BundleWorld,
    target: EntityRef,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    while let Some(at) = position_of(client, target) {
        if tokio::time::Instant::now() >= deadline {
            return Err("the placed monster outlived its hunt".into());
        }
        // A swing from a protected tile is refused, so the hunter stands outside.
        let stands = |here: TilePos| here != at && within(here, at, 1) && !protected(world, here);
        let here = tile(client.world_spatial().actor_position)?;
        if !stands(here) {
            let blocked = visible_blocking_tiles(client);
            if let Some(path) = route_avoiding(world, here, stands, |at| !blocked.contains(&at)) {
                walk(client, world, &path).await?;
            }
        }
        if held(client) != Some(target) {
            attack(client, Some(&target)).await?;
        }
        client.service_liveness(Duration::from_millis(250)).await?;
        client.take_events();
    }
    Ok(())
}

fn alive_children(client: &DevClientSession, old: &BTreeSet<EntityRef>) -> BTreeSet<EntityRef> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.iter())
        .filter(|entry| {
            creature_sweep::creature_named(entry, CHILD)
                && !old.contains(&entry.entity)
                && matches!(entry.detail,
                    EntityDetail::Actor { health_percent, .. }
                    | EntityDetail::ActorWithIcons { health_percent, .. } if health_percent > 0)
        })
        .map(|entry| entry.entity)
        .collect()
}

/// Free tiles around `at`, where a child can appear.
fn free_beside(client: &DevClientSession, world: &BundleWorld, at: TilePos) -> usize {
    let blocked = visible_blocking_tiles(client);
    CARDINAL_STEPS
        .iter()
        .filter_map(|&step| destination(world, at, step))
        .filter(|at| !blocked.contains(at))
        .count()
}

async fn children(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let old = alive_children(client, &BTreeSet::new());
    let summoner = full_row_p05::spawn_beside(client, world, SUMMONER, ROW)
        .await?
        .entity;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(100);
    // Every child ever seen with its last tile and that of the master, for the failure text.
    let mut met = BTreeMap::new();
    // A summoner without a target it can reach calls nobody: the hits show that it fights.
    let mut health = client.actor_vitals().ok_or("no vitals")?.health;
    let mut hits = 0_u32;
    let mut hurt = tokio::time::Instant::now();
    let born = loop {
        client.service_liveness(Duration::from_millis(100)).await?;
        for event in client.take_events() {
            if let SessionEvent::ActorVitals(delta) = event {
                if delta.value.health < health {
                    hits += 1;
                    hurt = tokio::time::Instant::now();
                }
                health = delta.value.health;
            }
        }
        let master = position_of(client, summoner).ok_or("the summoner left")?;
        let born = alive_children(client, &old);
        for &child in &born {
            let at = position_of(client, child).ok_or("child without a position")?;
            require(within(at, master, 7), (at, master))?;
            met.insert(child, (at, master));
        }
        if born.len() >= CHILDREN {
            break born;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "children={} of {CHILDREN}; met={:?}; free tiles beside the master={}; knight at={:?} protected={} hits taken={hits} in the last={:?}",
                born.len(),
                met.values(),
                free_beside(client, world, master),
                tile(client.world_spatial().actor_position)?,
                protected(world, tile(client.world_spatial().actor_position)?),
                hurt.elapsed()
            )
            .into());
        }
    };
    // The authored maximum also holds while the master lives on.
    let until = tokio::time::Instant::now() + Duration::from_secs(8);
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
        let now = alive_children(client, &old);
        require(now == born, (&now, &born))?;
    }
    slay(client, world, summoner).await?;
    for child in born {
        slay(client, world, child).await?;
    }
    Ok(())
}

/// Every tile of this floor within a town walk, the nearest first.
pub(super) fn reachable(world: &BundleWorld, from: TilePos) -> Vec<TilePos> {
    let mut seen = BTreeSet::from([from]);
    let mut open = VecDeque::from([from]);
    let mut order = Vec::new();
    while let Some(at) = open.pop_front() {
        order.push(at);
        for direction in [
            StepDirection::North,
            StepDirection::East,
            StepDirection::South,
            StepDirection::West,
        ] {
            if let Some(next) = destination(world, at, direction)
                && next.floor == from.floor
                && within(next, from, 60)
                && seen.insert(next)
            {
                open.push_back(next);
            }
        }
    }
    order
}

pub(super) struct Site {
    pub(super) target: TilePos,
    /// In range with a free line.
    pub(super) near: TilePos,
    /// Where the shot must be refused.
    pub(super) refused: TilePos,
}

/// A target tile with one clear stand and one stand whose straight line fails `refused`.
pub(super) fn site(
    world: &BundleWorld,
    from: TilePos,
    taken: &BTreeSet<TilePos>,
    refused: impl Fn(i16, bool) -> bool,
) -> TestResult<Site> {
    let order = reachable(world, from);
    let near_town: BTreeSet<_> = order.iter().copied().collect();
    let usable = |at: TilePos| {
        near_town.contains(&at)
            && !taken.contains(&at)
            && !protected(world, at)
            && world.enterable(at)
    };
    let clear = |at: TilePos| {
        compose_tile(world.overlay(), world.facts(), at)
            .is_ok_and(|tile| RoofFacts::of(tile.as_ref()).look_through)
    };
    let find = |target: TilePos| {
        let at = |(dx, dy): (i16, i16), steps: i16| {
            Some(TilePos {
                x: target.x.checked_add_signed(dx * steps)?,
                y: target.y.checked_add_signed(dy * steps)?,
                floor: target.floor,
            })
        };
        let stand = |fits: &dyn Fn(i16, bool) -> bool| {
            [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .into_iter()
                .flat_map(|side| (2..=BOW_RANGE + 1).map(move |steps| (side, steps)))
                .find_map(|(side, steps)| {
                    let stand = at(side, steps)?;
                    let free = (1..steps).all(|step| at(side, step).is_some_and(clear));
                    (usable(stand) && in_view(stand, target) && fits(steps, free)).then_some(stand)
                })
        };
        Some(Site {
            target,
            near: stand(&|steps, free| steps == 2 && free)?,
            refused: stand(&refused)?,
        })
    };
    order
        .iter()
        .copied()
        .filter(|&at| usable(at) && clear(at))
        .filter_map(find)
        .find(|site| {
            route(world, from, |at| at == site.near).is_some()
                && route(world, from, |at| at == site.refused).is_some()
        })
        .ok_or_else(|| "no tile near the town has both stands".into())
}

/// Place `key` on the exact tile, as the stands around it were chosen for that tile.
pub(super) async fn place(
    client: &mut DevClientSession,
    key: &str,
    at: TilePos,
) -> TestResult<EntityRef> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let answer = loop {
        let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
        let placement = format!("{key} {} {} {} ordinary", at.x, at.y, -i16::from(at.floor));
        match request_fixture_control(session, "--spawn-forge", placement).await {
            Ok(answer) => break answer,
            // A busy holder changed nothing, and a passing creature leaves the tile again.
            Err(error)
                if (error == "holder_busy" || error.contains("no_free_tile"))
                    && tokio::time::Instant::now() < deadline =>
            {
                client.service_liveness(Duration::from_millis(500)).await?;
            }
            Err(error) => return Err(format!("{key} at {at:?}: {error}").into()),
        }
    };
    let entity = parse_spawned_entity(&answer)?;
    character_prep::await_state(client, "placed target", |client, _| {
        (position_of(client, entity) == Some(at)).then_some(())
    })
    .await?;
    Ok(entity)
}

pub(super) async fn wield(client: &mut DevClientSession, item: NonZeroU32) -> TestResult {
    full_row_c02::clear_bow_offhand(client).await?;
    full_row_c02::equip(client, item, EquipmentSlot::RightHand).await
}

async fn wield_bow(client: &mut DevClientSession, gear: &Gear) -> TestResult {
    wield(client, gear.bow).await?;
    let worn = client.inventory().is_some_and(|view| {
        view.equipment
            .iter()
            .any(|entry| entry.item.item_definition_ref == gear.arrow)
    });
    if !worn {
        full_row_c02::equip(client, gear.arrow, EquipmentSlot::Ammo).await?;
    }
    Ok(())
}

fn swing() -> TestResult<Duration> {
    Ok(Duration::from_micros(
        oteryn_gameplay_combat_rules::attack::AttackConstants::checked_in()
            .ok_or("attack constants missing")?
            .attack_interval_micros(),
    ))
}

/// The target is held, but no shot is paid or shown for three swings.
async fn no_shot(client: &mut DevClientSession, target: EntityRef, gear: &Gear) -> TestResult {
    let own = full_row_a07::own_actor(client)?;
    let before = full_row_c02::count(client, gear.arrow)?;
    client.take_events();
    let answer = attack(client, Some(&target)).await?;
    require(answer == AttackIntentDisposition::Ok, answer)?;
    expect_held(client, Some(target)).await?;
    let until = tokio::time::Instant::now() + swing()? * 3 + Duration::from_millis(500);
    let mut hits = Vec::new();
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(100)).await?;
        let events = client.take_events();
        hits.extend(damage(
            &events,
            PresentationValueKind::DamageDealt,
            own,
            target,
        ));
    }
    let after = full_row_c02::count(client, gear.arrow)?;
    require(
        after == before && hits.is_empty() && held(client) == Some(target),
        (before, after, hits),
    )?;
    release(client).await
}

pub(super) async fn release(client: &mut DevClientSession) -> TestResult {
    attack(client, None).await?;
    expect_held(client, None).await
}

async fn range(
    steps: &mut Steps,
    world: &BundleWorld,
    shooter: &mut DevClientSession,
    knight: &mut DevClientSession,
    gear: &Gear,
) {
    let placed = steps
        .check(
            "resistant-target-placed",
            90,
            full_e2ef4::keep_alive(knight, async {
                let from = tile(shooter.world_spatial().actor_position)?;
                let taken = visible_blocking_tiles(shooter);
                let site = site(world, from, &taken, |steps, free| steps > BOW_RANGE && free)?;
                walk_to(shooter, world, site.near).await?;
                let tower = place(shooter, RESISTANT, site.target).await?;
                Ok((site, tower))
            }),
        )
        .await;
    let Some((site, tower)) = placed else {
        steps.blocked(RANGE_STEPS, "resistant-target-placed");
        return;
    };
    let resisted = ENERGY_CRITICAL * (100 - ENERGY_RESISTANCE) / 100 + 1;
    steps
        .check(
            "wand-resisted",
            40,
            full_e2ef4::keep_alive(knight, async {
                wield(shooter, gear.energy).await?;
                let shots = shoot_wand(shooter, tower, ENERGY_MANA, 2, true).await?;
                require(
                    shots.iter().all(|value| (1..=resisted).contains(value)),
                    &shots,
                )
            }),
        )
        .await;
    for (name, stale) in [
        ("attack-unknown-entity", false),
        ("attack-stale-entity", true),
    ] {
        steps
            .check(
                name,
                30,
                full_e2ef4::keep_alive(knight, async {
                    let answer = attack(shooter, Some(&tower)).await?;
                    require(answer == AttackIntentDisposition::Ok, answer)?;
                    expect_held(shooter, Some(tower)).await?;
                    let mut absent = tower;
                    if stale {
                        absent.generation += 1;
                    } else {
                        absent.identity = absent.identity.map(|byte| !byte);
                    }
                    let answer = attack(shooter, Some(&absent)).await?;
                    require(answer == AttackIntentDisposition::TargetNotVisible, answer)?;
                    // The refusal must not have dropped the target a moment later either.
                    shooter.service_liveness(Duration::from_secs(1)).await?;
                    require(held(shooter) == Some(tower), held(shooter))?;
                    release(shooter).await
                }),
            )
            .await;
    }
    steps
        .check(
            "shot-out-of-range",
            60,
            full_e2ef4::keep_alive(knight, async {
                wield_bow(shooter, gear).await?;
                walk_to(shooter, world, site.refused).await?;
                no_shot(shooter, tower, gear).await
            }),
        )
        .await;
    steps
        .check(
            "shot-in-range",
            60,
            full_e2ef4::keep_alive(knight, async {
                walk_to(shooter, world, site.near).await?;
                let before = full_row_c02::count(shooter, gear.arrow)?;
                let answer = attack(shooter, Some(&tower)).await?;
                require(answer == AttackIntentDisposition::Ok, answer)?;
                let deadline = tokio::time::Instant::now() + Duration::from_secs(12);
                while full_row_c02::count(shooter, gear.arrow)? == before {
                    require(tokio::time::Instant::now() < deadline, before)?;
                    shooter.service_liveness(Duration::from_millis(100)).await?;
                }
                release(shooter).await
            }),
        )
        .await;
}

/// Fire until `paid` shots took their mana, and until a hit is shown where one is due.
async fn shoot_wand(
    client: &mut DevClientSession,
    target: EntityRef,
    cost: u32,
    paid: usize,
    hits: bool,
) -> TestResult<Vec<u64>> {
    let own = full_row_a07::own_actor(client)?;
    let mut mana = client.actor_vitals().ok_or("vitals missing")?.mana;
    client.take_events();
    let answer = attack(client, Some(&target)).await?;
    require(answer == AttackIntentDisposition::Ok, answer)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    let (mut debits, mut values) = (0, Vec::new());
    while debits < paid || (hits && values.is_empty()) {
        require(tokio::time::Instant::now() < deadline, (debits, &values))?;
        client.service_liveness(Duration::from_millis(50)).await?;
        let events = client.take_events();
        for event in &events {
            if let SessionEvent::ActorVitals(delta) = event {
                if mana.saturating_sub(delta.value.mana) == cost {
                    debits += 1;
                }
                mana = delta.value.mana;
            }
        }
        values.extend(damage(
            &events,
            PresentationValueKind::DamageDealt,
            own,
            target,
        ));
    }
    // The hit of the last paid shot may follow its mana.
    client.service_liveness(Duration::from_millis(500)).await?;
    let events = client.take_events();
    values.extend(damage(
        &events,
        PresentationValueKind::DamageDealt,
        own,
        target,
    ));
    release(client).await?;
    Ok(values)
}

async fn wall(
    steps: &mut Steps,
    world: &BundleWorld,
    shooter: &mut DevClientSession,
    knight: &mut DevClientSession,
    gear: &Gear,
) {
    let placed = steps
        .check(
            "immune-target-placed",
            90,
            full_e2ef4::keep_alive(knight, async {
                let from = tile(shooter.world_spatial().actor_position)?;
                let taken = visible_blocking_tiles(shooter);
                let site = site(world, from, &taken, |steps, free| {
                    steps < BOW_RANGE && !free
                })?;
                walk_to(shooter, world, site.near).await?;
                let cart = place(shooter, DEATH_IMMUNE, site.target).await?;
                Ok((site, cart))
            }),
        )
        .await;
    let Some((site, cart)) = placed else {
        steps.blocked(WALL_STEPS, "immune-target-placed");
        return;
    };
    steps
        .check(
            "wand-immune",
            40,
            full_e2ef4::keep_alive(knight, async {
                wield(shooter, gear.death).await?;
                let shots = shoot_wand(shooter, cart, DEATH_MANA, 3, false).await?;
                require(shots.is_empty(), &shots)
            }),
        )
        .await;
    steps
        .check(
            "wand-unresisted",
            40,
            full_e2ef4::keep_alive(knight, async {
                wield(shooter, gear.energy).await?;
                let shots = shoot_wand(shooter, cart, ENERGY_MANA, 2, true).await?;
                // The cart's mitigation takes less than two percent of the authored damage.
                let least = ENERGY_DAMAGE.start() * 98 / 100;
                require(
                    shots
                        .iter()
                        .all(|value| (least..=ENERGY_CRITICAL).contains(value)),
                    &shots,
                )
            }),
        )
        .await;
    steps
        .check(
            "wand-without-mana",
            200,
            full_e2ef4::keep_alive(knight, async {
                drain(shooter).await?;
                dry_wand(shooter, cart).await
            }),
        )
        .await;
    steps
        .check(
            "shot-through-wall",
            60,
            full_e2ef4::keep_alive(knight, async {
                wield_bow(shooter, gear).await?;
                walk_to(shooter, world, site.refused).await?;
                no_shot(shooter, cart, gear).await
            }),
        )
        .await;
}

async fn drain(client: &mut DevClientSession) -> TestResult {
    let mana = |client: &DevClientSession| -> TestResult<u32> {
        Ok(client.actor_vitals().ok_or("vitals missing")?.mana)
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    for (words, cost) in DRAINS {
        while mana(client)? >= cost {
            require(tokio::time::Instant::now() < deadline, mana(client)?)?;
            let before = mana(client)?;
            client
                .chat(&ChatIntent::Say {
                    mode: ChatSpeechMode::Say,
                    text: words.into(),
                })
                .await?;
            // The support group cools down for two seconds; an earlier try is only refused.
            let next = tokio::time::Instant::now() + Duration::from_millis(2_100);
            while tokio::time::Instant::now() < next {
                client.service_liveness(Duration::from_millis(100)).await?;
                client.take_events();
            }
            evidence(&format!("A18 drain {words}: {before}->{}", mana(client)?));
        }
    }
    Ok(())
}

/// Shoot until the pool is short of one shot, and watch two swings pass without a shot. Mana that
/// comes back in time pays the next shot, which starts the watch again.
async fn dry_wand(client: &mut DevClientSession, target: EntityRef) -> TestResult {
    let own = full_row_a07::own_actor(client)?;
    let answer = attack(client, Some(&target)).await?;
    require(answer == AttackIntentDisposition::Ok, answer)?;
    let quiet = swing()? * 2 + Duration::from_millis(500);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(80);
    // The hit of the shot that emptied the pool may follow its mana.
    let grace = Duration::from_millis(500);
    let mut dry: Option<tokio::time::Instant> = None;
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        let events = client.take_events();
        let hits = damage(&events, PresentationValueKind::DamageDealt, own, target);
        let mana = client.actor_vitals().ok_or("vitals missing")?.mana;
        let now = tokio::time::Instant::now();
        if mana >= ENERGY_MANA {
            dry = None;
        } else {
            let since = *dry.get_or_insert(now);
            require(hits.is_empty() || now < since + grace, (mana, &hits))?;
            if now >= since + quiet {
                require(held(client) == Some(target), held(client))?;
                return release(client).await;
            }
        }
        require(now < deadline, mana)?;
    }
}
