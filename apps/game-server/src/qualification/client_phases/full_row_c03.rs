//! C03 full-row journey (Critical, life/mana leech, reflect, cleave, perfect shot and fatal).
//! Every mechanic is judged on its measured effect in attributed server frames, never on the
//! projection alone: a projection only says an effect may occur, so a zero projection means the
//! player holds no source and the step FAILs naming what is needed.
//!
//! A bootstrap knight and sorcerer of this row alone get their build and gear from the declared
//! seeded fixture; every hit, effect and vital is then produced by ordinary play.
//!
//! Confirm fresh admission, then observe the following steps.
//! 1. `tabs`: request the native Offence and Defence tabs; require revisioned projections and
//!    no projection from the starter equipment.
//! 2. `baseline`: attack a live monster with the starter axe; require attributed player hits and
//!    monster hits on the player.
//! 3. `critical`: a hit marked with the critical effect exceeds the ordinary axe damage ceiling.
//!    The equipped axe's seeded Critical Hit imbuement also projects chance and extra damage.
//! 4. `leech`: attacker health and mana rise beyond the rate observed without attacking, with
//!    the health attributed by the server.
//! 5. `reflect`: a monster hits the player, who does not attack, and takes the projected damage.
//! 6. `cleave`: a second monster beside the target takes player damage after one target command.
//! 7. `perfect-shot`: every wand hit at the projected distance carries the server's perfect-shot
//!    mark and at least its bonus; a hit one tile closer carries none.
//! 8. `fatal`: a hit whose tile the server marks with the fatal effect while the equipped tiered
//!    axe projects onslaught.
//! 9. `refusal-relog`: self-target is refused with no damage; after logout and fresh admission the
//!    tabs and equipment are unchanged.

use super::*;
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::analyser::{
    AnalyserDamageSource, AnalyserFact, AnalyserImpact, CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
};
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_protocol_oteryn::chat::{ChatDisposition, ChatIntent, ChatSpeechMode};
use oteryn_protocol_oteryn::cyclopedia_character::{CharacterTab, combat};
use oteryn_protocol_oteryn::damage_element::DamageElement;
use oteryn_protocol_oteryn::inventory_capacity::{
    CAPABILITY_INVENTORY_CAPACITY_V1, InventoryCapacity,
};
use oteryn_protocol_oteryn::item_view as items;
use oteryn_protocol_oteryn::presentation::{
    CAPABILITY_PERFECT_SHOT_PRESENTATION_V1, PresentationEventKind, PresentationValueKind,
};
use std::collections::BTreeMap;

use combat::CombatStat as Stat;

const STEPS: [&str; 10] = [
    "admission",
    "tabs",
    "baseline",
    "critical",
    "leech",
    "reflect",
    "cleave",
    "perfect-shot",
    "fatal",
    "refusal-relog",
];
/// Crystal 201189f8 src/utils/utils_definitions.hpp:141,195.
const CRITICAL_EFFECT: u32 = 173;
const FATAL_EFFECT: u32 = 230;
/// The server publishes a hit and its effect from one swing.
const SAME_SWING: Duration = Duration::from_millis(500);

/// Melee only, 5700 health: outlives the baseline and still hurts a level-650 knight.
const BRAWLER: &str = "oteryn:creature.fleshslicer";
/// A million health and no speed: it stays on the tile the geometry steps need.
const STATIONARY: &str = "oteryn:creature.training_machine";

/// Speed 0, no armor, defence, mitigation or resistance: the 3 % cleave part of a hit stays above
/// zero here, while the armor of the training machine can absorb all of it.
const FLANK: &str = "oteryn:creature.magma_crystal";

const SOULBITER: u32 = 34_084;
const ELDRITCH_GREATAXE: u32 = 36_661;
const ELDRITCH_WAND: u32 = 36_668;
const ELDRITCH_SHIELD: u32 = 36_656;
/// Fatal chance 9.05 % a swing; both axes are class 4, whose tier limit this is.
const TIER: u8 = 10;

struct Row {
    started: std::time::Instant,
    passed: Vec<&'static str>,
    failures: Vec<(&'static str, String)>,
}

impl Row {
    fn new() -> Self {
        Self {
            started: std::time::Instant::now(),
            passed: Vec::new(),
            failures: Vec::new(),
        }
    }

    fn pass(&mut self, step: &'static str, observed: impl std::fmt::Debug) {
        if STEPS.contains(&step)
            && !self.passed.contains(&step)
            && !self.failures.iter().any(|(s, _)| *s == step)
        {
            self.passed.push(step);
            evidence(&format!("C03_CHECK {step} PASS observed={observed:?}"));
        }
    }

    fn fail(&mut self, step: &'static str, observed: impl std::fmt::Display) {
        if STEPS.contains(&step)
            && !self.passed.contains(&step)
            && !self.failures.iter().any(|(s, _)| *s == step)
        {
            verdict::record_assertion(step);
            let observed = observed.to_string();
            evidence(&format!("C03_CHECK {step} FAIL observed={observed}"));
            self.failures.push((step, observed));
        }
    }

    fn complete(&self) -> bool {
        self.failures.is_empty() && STEPS.iter().all(|step| self.passed.contains(step))
    }

    fn finish(mut self, result: TestResult) {
        if let Err(error) = result {
            verdict::record_error(error.as_ref());
            match STEPS
                .iter()
                .copied()
                .find(|s| !self.passed.contains(s) && !self.failures.iter().any(|(f, _)| f == s))
            {
                Some(step) => self.fail(step, error),
                // An error after every step was judged (the final logout, say) still fails the row.
                None => {
                    let observed = error.to_string();
                    evidence(&format!("C03_CHECK journey FAIL observed={observed}"));
                    self.failures.push(("journey", observed));
                }
            }
        }
        let detail = if self.complete() {
            String::new()
        } else {
            let failed: Vec<String> = self
                .failures
                .iter()
                .map(|(step, why)| format!("{step}:{}", token(why)))
                .collect();
            let missing: Vec<_> = STEPS
                .iter()
                .filter(|s| !self.passed.contains(s) && !self.failures.iter().any(|(f, _)| f == *s))
                .copied()
                .collect();
            evidence(&format!(
                "C03_GAP row=C03 failed={} unexecuted={}",
                failed.join("|"),
                missing.join(","),
            ));
            format!(
                " evidence=failed:{};not-run:{}",
                failed.join("|"),
                missing.join(",")
            )
        };
        evidence(&format!(
            "e2e_all scenario=C03.full status={} seconds={:.3}{detail}",
            if self.complete() { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64()
        ));
    }
}

fn token(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.:/<>=;,".contains(c) {
                c
            } else {
                '-'
            }
        })
        .collect()
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = match verdict::indexed_timeout(
        Duration::from_secs(420),
        verdict::observe(journey(&mut row, clients)),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => Err("journey-timeout-420s-without-server-reply".into()),
    };
    row.finish(result);
}

pub(super) async fn tab(
    client: &mut DevClientSession,
    tab: CharacterTab,
) -> TestResult<combat::CombatStats> {
    use oteryn_dev_client::client_ui::cyclopedia_character::{
        CyclopediaCharacterPanel, Intent, request,
    };
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        tab,
        ..Default::default()
    };
    let command = request(&mut panel, Intent::Tab).ok_or("C03 combat page request unavailable")?;
    // A busy durable holder refuses the read before dispatch; the player opens the tab again.
    let opened = tokio::time::Instant::now();
    let deadline = opened + Duration::from_secs(10);
    let response = loop {
        let response = client
            .session_mut()
            .settled_reply(command.capability, command.kind, &command.payload)
            .await?;
        if !character_prep::is_busy_refusal(response.status, &response.payload)
            || tokio::time::Instant::now() >= deadline
        {
            break response;
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    require_mechanic_acceptance(
        response.status,
        &format!(
            "character-tab-{tab:?} payload={:02x?} elapsed_ms={}",
            response.payload,
            opened.elapsed().as_millis()
        ),
    )?;
    let stats = combat::CombatStats::decode(&response.payload)
        .map_err(|error| format!("tab-{tab:?}-decode:{error:?}"))?;
    if stats.tab() != tab {
        return Err(format!("C03 expected {tab:?} but received {:?}", stats.tab()).into());
    }
    Ok(stats)
}

struct Stats {
    offence: combat::CombatStats,
    defence: combat::CombatStats,
}

impl Stats {
    async fn read(client: &mut DevClientSession) -> TestResult<Self> {
        Ok(Self {
            offence: tab(client, CharacterTab::Offence).await?,
            defence: tab(client, CharacterTab::Defence).await?,
        })
    }

    fn off(&self, key: Stat) -> i64 {
        self.offence.get(key).unwrap_or(0)
    }

    fn def(&self, key: Stat) -> i64 {
        self.defence.get(key).unwrap_or(0)
    }

    fn perfect_shots(&self) -> Vec<(u32, i64)> {
        [
            Stat::PerfectShot1,
            Stat::PerfectShot2,
            Stat::PerfectShot3,
            Stat::PerfectShot4,
            Stat::PerfectShot5,
            Stat::PerfectShot6,
            Stat::PerfectShot7,
        ]
        .into_iter()
        .zip(1_u32..)
        .filter_map(|(key, distance)| {
            self.offence
                .get(key)
                .filter(|v| *v > 0)
                .map(|v| (distance, v))
        })
        .collect()
    }

    /// The offence and reflection projections that only equipment gives.
    fn gear_sources(&self) -> i64 {
        [
            Stat::CriticalChanceEquipment,
            Stat::CriticalDamageEquipment,
            Stat::LifeLeech,
            Stat::ManaLeech,
            Stat::Onslaught,
            Stat::Cleave,
        ]
        .iter()
        .map(|k| self.off(*k))
        .sum::<i64>()
            + self.perfect_shots().len() as i64
            + self.def(Stat::PhysicalReflection)
    }

    fn same(&self, other: &Self) -> bool {
        self.changes(other).is_empty()
    }

    /// Every stat of both tabs that differs, with its value here and in `other`.
    fn changes(&self, other: &Self) -> Vec<(Stat, Option<i64>, Option<i64>)> {
        let tabs = [
            (&self.offence, &other.offence, CharacterTab::Offence),
            (&self.defence, &other.defence, CharacterTab::Defence),
        ];
        tabs.iter()
            .flat_map(|(a, b, tab)| {
                Stat::for_tab(*tab)
                    .iter()
                    .map(|k| (*k, a.get(*k), b.get(*k)))
            })
            .filter(|(_, a, b)| a != b)
            .collect()
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Custody {
    main_backpack: (u32, u32, u32),
    items: BTreeMap<(Option<items::EquipmentSlot>, u32, u32), u64>,
}

fn custody(client: &DevClientSession) -> TestResult<Custody> {
    let inventory = client
        .inventory()
        .ok_or("C03 inventory projection absent")?;
    let pack = inventory
        .main_backpack
        .ok_or("C03 main backpack projection absent")?;
    let mut items = BTreeMap::new();
    for (slot, item) in inventory
        .equipment
        .iter()
        .map(|equipped| (Some(equipped.slot), &equipped.item))
        .chain(inventory.entries.iter().map(|item| (None, item)))
    {
        *items
            .entry((slot, item.item_definition_ref.get(), item.sub_type))
            .or_default() += u64::from(item.count.get());
    }
    Ok(Custody {
        main_backpack: (
            pack.item_definition_ref.get(),
            pack.count.get(),
            pack.sub_type,
        ),
        items,
    })
}

fn own(client: &DevClientSession) -> TestResult<EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("own-entity-snapshot-missing")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or_else(|| "own-entity-missing".into())
}

fn outside_protection(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|ground| !ground.protection_zone())
}

/// An ordinary walkable field tile a spawned creature can take.
fn open(world: &BundleWorld, at: TilePos) -> bool {
    outside_protection(world, at)
        && world.enterable(at)
        && full_e2ef3::route_available(at)
        && !world.floors().contains(at)
        && world.floors().teleport(at).is_none()
}

fn shifted(at: TilePos, dx: i16, dy: i16) -> Option<TilePos> {
    Some(TilePos {
        x: at.x.checked_add_signed(dx)?,
        y: at.y.checked_add_signed(dy)?,
        floor: at.floor,
    })
}

/// The nearest reachable tile whose eight neighbours are open.
fn arena(world: &BundleWorld, from: TilePos) -> Option<TilePos> {
    nearest(world, from, |at| {
        (-1..=1)
            .all(|dx| (-1..=1).all(|dy| shifted(at, dx, dy).is_some_and(|cell| open(world, cell))))
    })
}

/// The nearest reachable tile with `range` open tiles north of it, out of sight of the arena.
fn lane(world: &BundleWorld, from: TilePos, range: i16, arena: TilePos) -> Option<TilePos> {
    nearest(world, from, |at| {
        at.x.abs_diff(arena.x).max(at.y.abs_diff(arena.y)) >= 20
            && (0..=range).all(|step| shifted(at, 0, -step).is_some_and(|cell| open(world, cell)))
    })
}

fn nearest(world: &BundleWorld, from: TilePos, goal: impl Fn(TilePos) -> bool) -> Option<TilePos> {
    let path = route_avoiding(world, from, goal, full_e2ef3::route_available)?;
    path.into_iter()
        .try_fold(from, |at, direction| destination(world, at, direction))
}

/// Walk to an exact tile around the bodies in view; a refused step plans again from where it left
/// the player.
async fn go(client: &mut DevClientSession, world: &BundleWorld, goal: TilePos) -> TestResult {
    let mut refused = None;
    for _ in 0..4 {
        let from = tile(client.world_spatial().actor_position)?;
        if from == goal {
            return Ok(());
        }
        let occupied = full_e2ef3::occupied_tiles(client);
        let path = route_avoiding(
            world,
            from,
            |at| at == goal,
            |at| full_e2ef3::route_available(at) && !occupied.contains(&at),
        );
        match path {
            Some(path) => {
                refused = walk(client, world, &path)
                    .await
                    .err()
                    .map(|error| error.to_string())
            }
            None => refused = Some(format!("no route from {from:?}")),
        }
        client.service_liveness(Duration::from_millis(500)).await?;
    }
    if tile(client.world_spatial().actor_position)? == goal {
        return Ok(());
    }
    Err(format!("did not reach {goal:?}: {}", refused.unwrap_or_default()).into())
}

/// Place one creature on the tile north of the player, the first one the fixture tries, and wait
/// until the client sees it there.
async fn spawn_north(client: &mut DevClientSession, key: &str) -> TestResult<EntityRef> {
    let at = shifted(tile(client.world_spatial().actor_position)?, 0, -1).ok_or("spawn tile")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    let answer = loop {
        let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
        match request_spawn(session, key.to_owned()).await {
            Ok(answer) => break answer,
            Err(error) if tokio::time::Instant::now() >= deadline => {
                return Err(format!("{key} fixture spawn at {at:?}: {error}").into());
            }
            Err(_) => client.service_liveness(Duration::from_secs(1)).await?,
        }
    };
    let entity = parse_spawned_entity(&answer)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=C03.full creature={key} tile={at:?} entity={entity:?}"
    ));
    let seen = character_prep::await_state(client, "spawned C03 creature", |client, _| {
        let view = client.world_entities()?;
        view.get(&entity).map(|entry| entry.position)
    })
    .await?;
    // A creature with speed may already have stepped; the machines stay where they were put.
    if [STATIONARY, FLANK].contains(&key) && tile(seen)? != at {
        return Err(format!("{key} stands at {seen:?}; needed={at:?}").into());
    }
    Ok(entity)
}

/// The shortcut Equip of a forged copy. The session helper names the unforged copy, which the
/// server answers with Stale when only a forged one is carried.
async fn press_equip(
    client: &mut DevClientSession,
    definition: std::num::NonZeroU32,
    tier: u8,
) -> TestResult<(CommandStatus, items::ItemMoveOutcome)> {
    use oteryn_protocol_oteryn::{hotkey_equip, refusal_detail};
    if tier == 0 {
        let reply = provisioning::equip_prepared(client, definition).await?;
        return Ok((reply.status, reply.outcome));
    }
    let payload = hotkey_equip::TieredRequest {
        request: hotkey_equip::Request { definition },
        upgrade_tier: Some(tier),
    }
    .encode()
    .ok_or("C03 equip tier outside the wire range")?;
    let reply = client
        .session_mut()
        .settled_reply(
            // The tier is a longer form of this command; the command still belongs to the base one.
            hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1,
            hotkey_equip::COMMAND_TYPE_HOTKEY_EQUIP,
            &payload,
        )
        .await?;
    // A busy durable owner refuses the press before dispatch; the caller sends it again.
    if character_prep::is_busy_refusal(reply.status, &reply.payload) {
        return Ok((reply.status, items::ItemMoveOutcome::Rejected));
    }
    let detailed = client
        .selected_capabilities()
        .contains(&refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1);
    let payload = if detailed {
        refusal_detail::split_refusal_detail(&reply.payload)
            .map_err(|error| format!("C03 equip detail: {error:?}"))?
            .0
    } else {
        reply.payload.as_slice()
    };
    let outcome = hotkey_equip::decode_reply(payload)
        .map_err(|error| format!("C03 equip reply: {error:?}"))?;
    Ok((reply.status, outcome))
}

/// Equip a carried item and wait until the inventory shows it worn.
async fn equip(client: &mut DevClientSession, id: u32, tier: u8) -> TestResult {
    let reference = provisioning::item_reference(&provisioning::item_index()?, id)?;
    // A move built on an inventory the server has just replaced answers Stale and moves nothing:
    // read the new projection and equip from it. Every other refusal is final.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let (status, outcome) = loop {
        let reply = press_equip(client, reference, tier).await?;
        let again = reply.0 == CommandStatus::Rejected || reply.1 == items::ItemMoveOutcome::Stale;
        if !again || tokio::time::Instant::now() >= deadline {
            break reply;
        }
        evidence(&format!("C03_EQUIP item={id} repeated after {:?}", reply.1));
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    if status != CommandStatus::Accepted || outcome != items::ItemMoveOutcome::Moved {
        return Err(format!("equip item={id} tier={tier} observed={status:?}/{outcome:?}").into());
    }
    character_prep::await_state(client, "equipped C03 item", |client, _| {
        client
            .inventory()
            .is_some_and(|inv| {
                inv.equipment
                    .iter()
                    .any(|e| e.item.item_definition_ref == reference)
            })
            .then_some(())
    })
    .await
}

/// Read the tabs until `ready` holds; the last ones read are judged by the caller.
async fn projected(
    client: &mut DevClientSession,
    ready: impl Fn(&Stats) -> bool,
) -> TestResult<Stats> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let stats = Stats::read(client).await?;
        if ready(&stats) || tokio::time::Instant::now() >= deadline {
            return Ok(stats);
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

#[derive(Debug, Clone, Copy)]
struct Hit {
    at: tokio::time::Instant,
    position: ActorPosition,
    target: EntityRef,
    value: u64,
    perfect: bool,
}

/// What the server attributed to the player during one watched stretch.
#[derive(Default)]
struct Watch {
    /// Damage texts of the player's hits on others.
    hits: Vec<Hit>,
    /// Magic effects: when, where, which.
    effects: Vec<(tokio::time::Instant, ActorPosition, u32)>,
    self_damage: Vec<u64>,
    /// Analyser: damage the player dealt by attacking.
    outgoing: Vec<u64>,
    /// Analyser: damage without an element of its own, which a reflection deals.
    reflected: Vec<u64>,
    healed: u64,
    /// Analyser: hits of the watched monster on the player.
    taken: usize,
    health_up: u64,
    mana_up: u64,
    seconds: f64,
}

impl Watch {
    fn collect(
        &mut self,
        event: &SessionEvent,
        me: EntityRef,
        monster: EntityRef,
        at: tokio::time::Instant,
    ) {
        match event {
            SessionEvent::Presentation(delta) => {
                for event in &delta.value {
                    match &event.kind {
                        PresentationEventKind::ValueText {
                            kind:
                                PresentationValueKind::DamageDealt
                                | PresentationValueKind::DamageReceived
                                | PresentationValueKind::DamageOthers,
                            target,
                            attacker,
                            primary,
                            position,
                            perfect_shot,
                            ..
                        } if primary.value > 0 && *attacker == Some(me) => {
                            if *target == me {
                                self.self_damage.push(primary.value);
                            } else {
                                self.hits.push(Hit {
                                    at,
                                    position: *position,
                                    target: *target,
                                    value: primary.value,
                                    perfect: *perfect_shot,
                                });
                            }
                        }
                        PresentationEventKind::MagicEffect {
                            position,
                            effect_id,
                            ..
                        } => {
                            self.effects.push((at, *position, *effect_id));
                        }
                        _ => {}
                    }
                }
            }
            SessionEvent::AnalyserAttributedFacts(delta) => {
                for entry in &delta.value {
                    match &entry.fact {
                        AnalyserFact::Impact(AnalyserImpact::Damage {
                            value,
                            element: DamageElement::Untyped,
                        }) => {
                            self.reflected.push(u64::from(value.get()));
                        }
                        AnalyserFact::Impact(AnalyserImpact::Damage { value, .. }) => {
                            self.outgoing.push(u64::from(value.get()));
                        }
                        AnalyserFact::Impact(AnalyserImpact::Healing(value)) => {
                            self.healed += u64::from(value.get());
                        }
                        AnalyserFact::DamageInput {
                            source: AnalyserDamageSource::Creature(_),
                            ..
                        } if entry.attacker == Some(monster) => {
                            self.taken += 1;
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// The player's hits whose tile the server marked with `effect` in the same swing.
    fn marked(&self, effect: u32) -> Vec<u64> {
        self.hits
            .iter()
            .filter(|hit| {
                self.effects.iter().any(|(at, position, id)| {
                    *id == effect
                        && *position == hit.position
                        && at.max(&hit.at).duration_since(*at.min(&hit.at)) <= SAME_SWING
                })
            })
            .map(|hit| hit.value)
            .collect()
    }

    fn on(&self, target: EntityRef) -> Vec<u64> {
        self.hits
            .iter()
            .filter(|hit| hit.target == target)
            .map(|hit| hit.value)
            .collect()
    }
}

/// Watch the session until `done`, the time limit or the monster's end.
async fn watch(
    client: &mut DevClientSession,
    monster: EntityRef,
    limit: Duration,
    done: impl Fn(&Watch) -> bool,
) -> TestResult<Watch> {
    let me = own(client)?;
    client.take_events();
    let mut log = Watch::default();
    let began = tokio::time::Instant::now();
    verdict::Harness::global().bounded_wait(began + limit + SAME_SWING, "combat-watch");
    let mut last = *client.actor_vitals().ok_or("vitals-absent")?;
    let mut settled = None;
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        let at = tokio::time::Instant::now();
        let now = *client.actor_vitals().ok_or("vitals-absent")?;
        log.health_up += u64::from(now.health.saturating_sub(last.health));
        log.mana_up += u64::from(now.mana.saturating_sub(last.mana));
        last = now;
        for event in client.take_events() {
            log.collect(&event, me, monster, at);
        }
        let gone = client
            .world_entities()
            .is_some_and(|entities| entities.get(&monster).is_none());
        if settled.is_none() && (gone || began.elapsed() >= limit || done(&log)) {
            // The effect of the last hit may follow in the next frame.
            settled = Some(at + SAME_SWING);
        }
        if settled.is_some_and(|until| at >= until) {
            break;
        }
    }
    log.seconds = began.elapsed().as_secs_f64();
    Ok(log)
}

async fn fight(
    client: &mut DevClientSession,
    target: EntityRef,
    limit: Duration,
    done: impl Fn(&Watch) -> bool,
) -> TestResult<Watch> {
    let reply = client.session_mut().attack_target(Some(&target)).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("attack-target-reply:{reply:?}").into());
    }
    let log = watch(client, target, limit, done).await?;
    let stop = client.session_mut().attack_target(None).await?;
    if stop.disposition != AttackIntentDisposition::Ok {
        return Err(format!("attack-stop-reply:{stop:?}").into());
    }
    Ok(log)
}

/// Spend mana so that a mana gain can show.
async fn spend_mana(client: &mut DevClientSession) -> TestResult {
    let full = client.actor_vitals().ok_or("vitals-absent")?.max_mana;
    let cast = client
        .chat(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: "exura ico".into(),
        })
        .await?;
    if cast.status != CommandStatus::Accepted || cast.disposition != ChatDisposition::Ok {
        return Err(format!("exura ico observed={cast:?}").into());
    }
    character_prep::await_state(client, "spent mana", |client, _| {
        client
            .actor_vitals()
            .is_some_and(|vitals| vitals.mana < full)
            .then_some(())
    })
    .await
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    loop {
        let reply = client.session_mut().logout().await?;
        if reply.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("logout reply={:?}", reply.result).into());
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

fn needed(stat: &str, projection: i64) -> String {
    format!("needed=equipped-source-of-{stat};projection={projection}")
}

struct Town {
    world: &'static BundleWorld,
    arena: TilePos,
    lane: TilePos,
}

/// Perfect shot range of the eldritch wand, from the served projection's own oracle: the Global
/// Cyclopedia capture (items.jsonl rows 4297-4298), 65 extra damage at four tiles.
const SHOT_RANGE: i16 = 4;
const SHOT_BONUS: u64 = 65;

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let arena = arena(world, TOWN).ok_or("C03 needs a reachable open field")?;
    let lane = lane(world, TOWN, SHOT_RANGE, arena).ok_or("C03 needs a reachable open lane")?;
    let town = Town { world, arena, lane };
    let (knight, shot) = tokio::join!(knight(row, clients, &town), sorcerer(clients, &town));
    match shot {
        Ok(observed) => row.pass("perfect-shot", observed),
        Err(error) => row.fail("perfect-shot", error),
    }
    knight
}

/// The two characters are this row's own; the shared pair stays as it is.
async fn prepared<'a>(
    clients: &SeamClients<'a>,
    (accounts, characters): (&'a [String], &'a [[u8; 16]]),
    (level, profile): (u32, &'static str),
    gear: &[(u32, u32)],
) -> TestResult<(SeamClients<'a>, DevClientSession)> {
    let clients = SeamClients {
        accounts,
        characters,
        ..*clients
    };
    character_prep::declare_seeded(
        "C03.full",
        &format!("{profile}-level-{level};items={gear:?}"),
        "equipment of these levels and rarities exceeds the row budget",
    );
    character_prep::prepare_build(&clients, 1, level, profile).await?;
    let client = character_prep::connect_world_with_items(&clients, 0xc3, gear).await?;
    Ok((clients, client))
}

async fn sorcerer(clients: &SeamClients<'_>, town: &Town) -> TestResult<(Vec<Hit>, u64)> {
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C03_SORCERER_ACCOUNT")]).await?;
    let (clients, mut client) = prepared(
        clients,
        (&accounts, &characters),
        (300, "w09-aid-audit"),
        &[(ELDRITCH_WAND, 1)],
    )
    .await?;
    let result = shoot(&mut client, town).await;
    let left = full_row_s15b::retreat_and_logout(&mut client, town.world).await;
    drop(client);
    let observed = result?;
    left?;
    wait_character_released(&clients, 1).await?;
    Ok(observed)
}

async fn shoot(client: &mut DevClientSession, town: &Town) -> TestResult<(Vec<Hit>, u64)> {
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_PERFECT_SHOT_PRESENTATION_V1)
    {
        return Err("perfect-shot presentation capability absent".into());
    }
    equip(client, ELDRITCH_WAND, 0).await?;
    let stats = projected(client, |stats| !stats.perfect_shots().is_empty()).await?;
    let expected = (u32::try_from(SHOT_RANGE)?, i64::try_from(SHOT_BONUS)?);
    if stats.perfect_shots() != [expected] {
        return Err(format!(
            "projected={:?} expected={expected:?}",
            stats.perfect_shots()
        )
        .into());
    }
    let below = shifted(town.lane, 0, 1 - SHOT_RANGE).ok_or("lane end")?;
    go(client, town.world, below).await?;
    let target = spawn_north(client, STATIONARY).await?;
    go(client, town.world, town.lane).await?;
    let far = fight(client, target, Duration::from_secs(20), |log| {
        log.on(target).len() >= 3
    })
    .await?;
    let marked = far
        .hits
        .iter()
        .filter(|hit| hit.target == target)
        .all(|hit| hit.perfect && hit.value >= SHOT_BONUS);
    if far.on(target).len() < 3 || !marked {
        return Err(format!(
            "distance={SHOT_RANGE};hits={:?};needed=3-hits-all-marked-with-the-bonus",
            far.hits
        )
        .into());
    }
    walk(client, town.world, &[StepDirection::North]).await?;
    let near = fight(client, target, Duration::from_secs(20), |log| {
        !log.on(target).is_empty()
    })
    .await?;
    match near.hits.iter().find(|hit| hit.target == target) {
        Some(hit) if !hit.perfect => Ok((far.hits, hit.value)),
        other => Err(format!("one tile closer observed={other:?};needed=an-unmarked-hit").into()),
    }
}

async fn knight(row: &mut Row, clients: &SeamClients<'_>, town: &Town) -> TestResult {
    let (accounts, characters) =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C03_KNIGHT_ACCOUNT")]).await?;
    let gear = [(SOULBITER, 1), (ELDRITCH_GREATAXE, 1), (ELDRITCH_SHIELD, 1)];
    let (clients, mut seed) = prepared(
        clients,
        (&accounts, &characters),
        (650, "p04-task-board"),
        &gear,
    )
    .await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    character_prep::seed_released_tier(
        &clients,
        1,
        &[SOULBITER, ELDRITCH_GREATAXE],
        i16::from(TIER),
    )
    .await?;
    character_prep::declare_seeded(
        "C03.full",
        "forge-tier-10-axes",
        "a tier-10 forge needs ten tiers of class-4 items, dust and slivers",
    );
    character_prep::seed_released_strike(&clients, 1, ELDRITCH_GREATAXE).await?;
    character_prep::declare_seeded(
        "C03.full",
        "powerful-strike-on-the-greataxe",
        "no knight weapon with an own critical bonus has a native profile",
    );
    let mut client = connect_world(&clients, 0xc3).await?;
    let first_session = client.join_snapshot().game_session_id;
    row.pass("admission", first_session);
    let worn = match brawl(row, &mut client, town).await {
        Ok(worn) => worn,
        Err(error) => {
            // A character left in a fight would hold its session beyond this row.
            if let Err(left) = full_row_s15b::retreat_and_logout(&mut client, town.world).await {
                evidence(&format!("FIXTURE_CLEANUP row=C03.full logout={left}"));
            }
            return Err(error);
        }
    };

    // refusal and durability.
    let me = own(&client)?;
    let before_vitals = *client.actor_vitals().ok_or("vitals-absent")?;
    client.take_events();
    let refusal = client.session_mut().attack_target(Some(&me)).await?;
    client.service_liveness(Duration::from_millis(300)).await?;
    let mut after_refusal = Watch::default();
    for event in client.take_events() {
        after_refusal.collect(&event, me, me, tokio::time::Instant::now());
    }
    let self_damage = after_refusal.self_damage;
    let inventory = custody(&client)?;
    full_row_s15b::retreat_and_logout(&mut client, town.world).await?;
    drop(client);
    let mut fresh = connect_world(&clients, 0xc4).await?;
    // The Wheel of the new session is loaded after the admission.
    let settled = tokio::time::Instant::now() + Duration::from_secs(5);
    let after = loop {
        let read = Stats::read(&mut fresh).await?;
        if read.same(&worn) || tokio::time::Instant::now() >= settled {
            break read;
        }
        fresh.service_liveness(Duration::from_millis(250)).await?;
    };
    let new_session = fresh.join_snapshot().game_session_id != first_session;
    let carried = custody(&fresh)?;
    let revisions = |stats: &Stats| {
        (
            stats.offence.equipment_revision,
            stats.defence.equipment_revision,
        )
    };
    let durable = new_session
        && carried == inventory
        && after.same(&worn)
        && revisions(&after) == revisions(&worn);
    if refusal.disposition != AttackIntentDisposition::Ok && self_damage.is_empty() && durable {
        row.pass("refusal-relog", (refusal, before_vitals.health));
    } else {
        row.fail(
            "refusal-relog",
            format!(
                "self-target-reply={refusal:?};self-damage={self_damage:?};durable={durable};new-session={new_session};changed-stats(worn,relogged)={:?};equipment-revisions={:?}->{:?};custody-kept={};custody={inventory:?}->{carried:?}",
                worn.changes(&after),
                revisions(&worn),
                revisions(&after),
                carried == inventory,
            ),
        );
    }
    logout(&mut fresh).await?;
    drop(fresh);
    wait_character_released(&clients, 1).await
}

fn ordinary_greataxe_ceiling(
    stats: oteryn_protocol_oteryn::cyclopedia_character::GeneralStats,
) -> TestResult<u64> {
    use oteryn_gameplay_combat_rules::attack::{AttackConstants, player_melee_formula};

    let source: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content/items/definitions/items-21500-21999.json"
    )))?;
    let key = format!("oteryn:item.tibia.i{ELDRITCH_GREATAXE}");
    let attack = source["records"]
        .as_array()
        .and_then(|records| {
            records
                .iter()
                .find(|item| item["definition"]["identity"]["key"] == key)
        })
        .and_then(|item| {
            item["definition"]["semantics"]["weapon"]["value"]["attack"]["value"].as_u64()
        })
        .ok_or("missing authored Eldritch Greataxe attack")?;
    let constants = AttackConstants::checked_in().ok_or("missing attack constants")?;
    // The ordinary knight swing uses the intrinsic axe attack, the live axe skill and the
    // fixed player attack factor. The training machine's defenses can only lower this ceiling.
    let (_, ceiling) = player_melee_formula(constants)
        .bounds(&crate::spell::FormulaInputs {
            level: stats.level,
            magic_level: u32::from(stats.magic_level),
            base_power: None,
            attack_skill: u32::from(stats.skills[3]),
            attack_value: u32::try_from(attack)?,
            attack_factor: AttackConstants::PLAYER_ATTACK_FACTOR,
            shielding_skill: 0,
            shield_defense: None,
        })
        .map_err(|error| format!("ordinary axe damage bounds: {error:?}"))?;
    Ok(u64::try_from(ceiling)?)
}

/// Every melee step; returns the projections of the equipment worn at the end.
async fn brawl(row: &mut Row, client: &mut DevClientSession, town: &Town) -> TestResult<Stats> {
    let starter = Stats::read(client).await?;
    if starter.gear_sources() != 0 {
        row.fail(
            "tabs",
            format!(
                "starter equipment already projects {}",
                starter.gear_sources()
            ),
        );
        return Err("needed=clean-starter-equipment".into());
    }
    row.pass(
        "tabs",
        (
            starter.offence.character_revision,
            starter.offence.equipment_revision,
            starter.defence.equipment_revision,
        ),
    );
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
    {
        return Err("C03 baseline requires negotiated Analyser hit attribution".into());
    }

    character_prep::declare_seeded(
        "C03.full",
        &format!("placed-creatures={BRAWLER},{STATIONARY}"),
        "the melee and range steps need one known creature on a known tile",
    );
    go(client, town.world, town.arena).await?;
    let brawler = spawn_north(client, BRAWLER).await?;
    let base = fight(client, brawler, Duration::from_secs(35), |log| {
        log.outgoing.len() >= 6 && log.taken > 0
    })
    .await?;
    if base.outgoing.len() >= 6 && base.taken > 0 {
        row.pass("baseline", (&base.outgoing, base.taken));
    } else {
        row.fail(
            "baseline",
            format!(
                "attributed-player-hits={};monster-hits-on-player={};needed>=6-and>=1",
                base.outgoing.len(),
                base.taken
            ),
        );
    }

    // reflect: the player does not attack, so any damage it deals is reflected.
    equip(client, ELDRITCH_SHIELD, 0).await?;
    spend_mana(client).await?;
    let reflection = projected(client, |stats| stats.def(Stat::PhysicalReflection) > 0)
        .await?
        .def(Stat::PhysicalReflection);
    let idle = watch(client, brawler, Duration::from_secs(15), |_| false).await?;
    if reflection <= 0 {
        row.fail("reflect", needed("physical-reflection", reflection));
    } else if idle.taken > 0
        && idle.outgoing.is_empty()
        && idle
            .reflected
            .iter()
            .any(|value| i64::try_from(*value) == Ok(reflection))
    {
        row.pass("reflect", (reflection, idle.taken, &idle.reflected));
    } else {
        row.fail(
            "reflect",
            format!(
                "projection={reflection};monster-hits-on-player={};reflected={:?};own-hits={:?}",
                idle.taken, idle.reflected, idle.outgoing
            ),
        );
    }

    // leech: attacker vitals rise beyond the rate just watched without attacking.
    equip(client, SOULBITER, TIER).await?;
    let sharp = projected(client, |stats| {
        stats.off(Stat::LifeLeech) > 0 && stats.off(Stat::OnslaughtEquipment) > 0
    })
    .await?;
    let (life, mana) = (sharp.off(Stat::LifeLeech), sharp.off(Stat::ManaLeech));
    let mut fatal = sharp.off(Stat::OnslaughtEquipment);
    let drain = fight(client, brawler, Duration::from_secs(40), |log| {
        log.outgoing.len() >= 15
    })
    .await?;
    let dealt: u64 = drain.outgoing.iter().sum();
    let owed = |ppm: i64| dealt.saturating_mul(u64::try_from(ppm).unwrap_or(0)) / 1_000_000;
    let (idle_hp, idle_mp) = (
        idle.health_up as f64 / idle.seconds,
        idle.mana_up as f64 / idle.seconds,
    );
    if life <= 0 || mana <= 0 {
        row.fail(
            "leech",
            format!("needed=both-leech-sources;life={life};mana={mana}"),
        );
    } else if owed(life) >= 1
        && owed(mana) >= 1
        // Regeneration stops at full health, so its idle rate is no bound for the fight. The
        // server names every healing: the fight brings more of it, and the vitals rose by it.
        && drain.healed as f64 > idle.healed as f64 / idle.seconds * drain.seconds
        && drain.health_up >= drain.healed
        && drain.mana_up as f64 > idle_mp * drain.seconds
    {
        row.pass(
            "leech",
            (
                life,
                mana,
                drain.healed,
                drain.health_up,
                drain.mana_up,
                idle_hp,
                idle_mp,
            ),
        );
    } else {
        row.fail("leech", format!(
            "life-projection={life} healed={} health-up={} idle={idle_hp:.2}/s;mana-projection={mana} mana-up={} idle={idle_mp:.2}/s;dealt={dealt};seconds={:.1}",
            drain.healed, drain.health_up, drain.mana_up, drain.seconds
        ));
    }
    let mut fatal_hits = drain.marked(FATAL_EFFECT);

    // cleave: the greataxe also strikes the tile beside its target.
    equip(client, ELDRITCH_GREATAXE, TIER).await?;
    let wide = projected(client, |stats| {
        stats.off(Stat::Cleave) > 0 && stats.off(Stat::OnslaughtEquipment) > 0
    })
    .await?;
    let cleave = wide.off(Stat::Cleave);
    fatal = fatal.min(wide.off(Stat::OnslaughtEquipment));
    if client
        .world_entities()
        .is_some_and(|view| view.get(&brawler).is_some())
    {
        // Its tile is needed, and it would keep hitting the player.
        fight(client, brawler, Duration::from_secs(60), |_| false).await?;
    }
    // Side by side: the flank north of the arena centre, the target north of the tile east of it.
    character_prep::declare_seeded(
        "C03.full",
        &format!("placed-creatures={FLANK},{STATIONARY}"),
        "the cleave step needs two creatures without speed side by side",
    );
    go(client, town.world, town.arena).await?;
    let flank = spawn_north(client, FLANK).await?;
    let east = shifted(town.arena, 1, 0).ok_or("arena east")?;
    go(client, town.world, east).await?;
    let target = spawn_north(client, STATIONARY).await?;
    let beside = client
        .world_entities()
        .and_then(|view| view.get(&flank))
        .map(|entry| entry.position);
    let sweep = fight(client, target, Duration::from_secs(100), |log| {
        !log.on(flank).is_empty() && !(fatal_hits.is_empty() && log.marked(FATAL_EFFECT).is_empty())
    })
    .await?;
    if cleave <= 0 {
        row.fail("cleave", needed("cleave", cleave));
    } else if sweep.on(target).is_empty() || sweep.on(flank).is_empty() {
        row.fail(
            "cleave",
            format!(
                "projection={cleave};target-hits={:?};flank-hits={:?};flank={FLANK}@{beside:?};flank-effects={:?}",
                sweep.on(target),
                sweep.on(flank),
                sweep
                    .effects
                    .iter()
                    .filter(|(_, position, _)| Some(*position) == beside)
                    .map(|(_, _, effect)| *effect)
                    .collect::<Vec<_>>()
            ),
        );
    } else {
        row.pass("cleave", (cleave, sweep.on(flank)));
    }
    let swings = drain.outgoing.len() + sweep.on(target).len();
    fatal_hits.extend(sweep.marked(FATAL_EFFECT));
    if fatal <= 0 {
        row.fail("fatal", needed("onslaught-from-a-tiered-weapon", fatal));
    } else if fatal_hits.is_empty() {
        row.fail(
            "fatal",
            format!("projection={fatal};hits={swings};no-hit-marked-with-effect-{FATAL_EFFECT}"),
        );
    } else {
        row.pass("fatal", (fatal, swings, &fatal_hits));
    }

    // critical: the player's innate chance exists without gear, so the gear part must show.
    // The greataxe worn for the cleave carries the Critical Hit imbuement, which the server
    // projects apart from the item's own bonus (attack/cyclopedia.rs, CriticalChanceImbuement).
    let worn = projected(client, |stats| stats.off(Stat::CriticalChanceImbuement) > 0).await?;
    let (chance, damage) = (
        worn.off(Stat::CriticalChanceImbuement),
        worn.off(Stat::CriticalDamageImbuement),
    );
    let before = ordinary_greataxe_ceiling(full_e2ef18::stats(client).await?)?;
    let sharp = fight(client, target, Duration::from_secs(80), |log| {
        log.marked(CRITICAL_EFFECT)
            .into_iter()
            .any(|hit| hit > before)
    })
    .await?;
    let marked = sharp.marked(CRITICAL_EFFECT);
    // Training during this fight can raise the ordinary maximum. Compare against the
    // larger ceiling so ordinary skill gain cannot be mistaken for critical damage.
    let ceiling = before.max(ordinary_greataxe_ceiling(
        full_e2ef18::stats(client).await?,
    )?);
    if chance <= 0 || damage <= 0 {
        row.fail(
            "critical",
            needed("critical-chance-and-damage", chance.min(damage)),
        );
    } else if marked.is_empty() {
        row.fail(
            "critical",
            format!(
                "projection={chance}/{damage};hits={};no-hit-marked-with-effect-{CRITICAL_EFFECT}",
                sharp.on(target).len()
            ),
        );
    } else if !marked.iter().any(|hit| *hit > ceiling) {
        row.fail(
            "critical",
            format!("marked-hit-damage={marked:?};need=damage-above-ordinary-ceiling-{ceiling}"),
        );
    } else {
        row.pass("critical", (chance, damage, ceiling, marked));
    }
    Stats::read(client).await
}

// Capacity varies with committed build and weight. Derive it independently from
// the Global Formulae sorcerer curve and the carried item's reference weight.
pub(super) async fn capacity_baseline(
    clients: &SeamClients<'_>,
    client: &mut DevClientSession,
) -> TestResult<harness_support::CapacityAssertions> {
    use sqlx::Connection as _;
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_INVENTORY_CAPACITY_V1)
    {
        return Err("C03 capacity capability absent".into());
    }
    let first_sequence = client
        .last_server_sequence()
        .checked_add(1)
        .ok_or("capacity sequence overflow")?;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (vocation, level, backpack): (String, i64, String) = sqlx::query_as(
        "SELECT b.vocation, p.level, i.definition_production_key
         FROM game_character_build_state b
         JOIN game_character_progression_state p USING (character_id)
         JOIN game_item_container_slots c USING (character_id)
         JOIN game_item_instances i USING (item_instance_id)
         WHERE b.character_id=encode($1,'hex')::uuid",
    )
    .bind(clients.characters[1].as_slice())
    .fetch_one(&mut db)
    .await?;
    if vocation != "sorcerer" || backpack != "oteryn:item.tibia.i2854" || level < 1 {
        return Err(format!(
            "unexpected C03 committed capacity inputs {vocation} {level} {backpack}"
        )
        .into());
    }
    let capacity = u64::try_from(level)?
        .checked_mul(1_000)
        .and_then(|gain| gain.checked_add(59_000))
        .ok_or("sorcerer capacity overflow")?;
    let mut carried = 1_800_u64;
    for (_, _, _, key, quantity) in super::client_row_c03::stored_custody(clients).await? {
        // TibiaWiki item weights in centi-ounces. Scorcher uses the Newhaven donor
        // profile because the Global archive has no page for it.
        let weight = match key.strip_prefix("oteryn:item.tibia.i") {
            Some("266" | "268") => 270,
            Some("3003" | "3559") => 1_800,
            // Global Cyclopedia capture (2026-11-14), Gold Coin: 0.01 oz.
            Some("3031") => 1,
            Some("3457") => 3_500,
            Some("3578") => 520,
            Some("21351") => 210,
            Some("3355") => 2_200,
            Some("3561") => 2_400,
            Some("21348") => 1_500,
            Some("21400") => 1_400,
            Some("3552") => 900,
            Some("34017") => 500,
            _ => return Err(format!("C03 no independent capacity weight for {key}").into()),
        };
        carried = carried
            .checked_add(
                u64::try_from(quantity)?
                    .checked_mul(weight)
                    .ok_or("C03 item weight overflow")?,
            )
            .ok_or("C03 carried weight overflow")?;
    }
    let expected =
        InventoryCapacity::from_carried(capacity, carried).ok_or("C03 capacity out of range")?;
    let mut assertions = harness_support::CapacityAssertions::new(
        client.selected_capabilities(),
        expected,
        carried,
        first_sequence,
    )?;
    let events = loop {
        let mut events = client
            .wait_for_events(Duration::from_secs(10))
            .await
            .map_err(|error| {
                format!(
                    "C03 waiting for InventoryCapacity at {first_sequence}, last sequence {}: {error}",
                    client.last_server_sequence()
                )
            })?;
        // Local negotiation marker the session queues at join (no server sequence or domain).
        events.retain(|event| !matches!(event, SessionEvent::SpellParametersSelected));
        if !events.is_empty() {
            break events;
        }
    };
    if !matches!(events.first(), Some(SessionEvent::InventoryCapacity(delta)) if delta.server_sequence == first_sequence)
    {
        return Err(format!("C03 first post-admission event was not InventoryCapacity at {first_sequence}: {:?}, last sequence {}", events.first(), client.last_server_sequence()).into());
    }
    observe_no_custody_change(&mut assertions, &events)?;
    evidence(&format!(
        "C03_CAPACITY sequence={first_sequence} vocation={vocation} level={level} carried={carried} expected={expected:?}"
    ));
    Ok(assertions)
}

fn observe_no_custody_change(
    capacity: &mut harness_support::CapacityAssertions,
    events: &[SessionEvent],
) -> TestResult {
    for event in events {
        match event {
            SessionEvent::InventoryCapacity(delta) => {
                capacity.observe_capacity(delta.value, delta.server_sequence, &mut None)?
            }
            SessionEvent::Inventory(_)
            | SessionEvent::ContainerViews(_)
            | SessionEvent::OpenContainer(_)
            | SessionEvent::AchievementEarned(_) => {
                return Err(format!("C03 unexpected event {event:?}").into());
            }
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pass_requires_every_step_and_no_failure() {
        let mut row = Row::new();
        for step in STEPS {
            row.pass(step, "ok");
        }
        assert!(row.complete());
        let mut row = Row::new();
        for step in STEPS {
            row.pass(step, "ok");
        }
        row.failures.push(("cleave", "x".into()));
        assert!(!row.complete());
        let mut row = Row::new();
        row.pass("tabs", "ok");
        assert!(!row.complete());
    }

    #[test]
    fn a_failed_step_cannot_later_pass() {
        let mut row = Row::new();
        row.fail("leech", "no vitals increase");
        row.pass("leech", "late");
        assert!(row.passed.is_empty() && row.failures.len() == 1);
    }

    #[test]
    fn a_watch_separates_attacks_reflections_and_the_exact_monster() {
        use oteryn_dev_client::AppliedDelta;
        use oteryn_protocol_oteryn::analyser::AttributedFact;
        use std::num::NonZeroU32;

        let me = EntityRef {
            identity: [9; 16],
            generation: 1,
        };
        let target = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let another_generation = EntityRef {
            generation: 2,
            ..target
        };
        let damage = |element| AttributedFact {
            fact: AnalyserFact::Impact(AnalyserImpact::Damage {
                value: NonZeroU32::MIN,
                element,
            }),
            attacker: None,
            charm: None,
        };
        let incoming = |attacker| AttributedFact {
            fact: AnalyserFact::DamageInput {
                value: NonZeroU32::MIN,
                element: DamageElement::Physical,
                source: AnalyserDamageSource::Creature(None),
            },
            attacker,
            charm: None,
        };
        let event = SessionEvent::AnalyserAttributedFacts(AppliedDelta {
            server_sequence: 2,
            base_revision: 0,
            new_revision: 1,
            value: vec![
                damage(DamageElement::Physical),
                damage(DamageElement::Untyped),
                incoming(Some(target)),
                incoming(Some(another_generation)),
                incoming(None),
            ],
        });

        let mut watch = Watch::default();
        watch.collect(&event, me, target, tokio::time::Instant::now());
        assert_eq!(watch.outgoing, [1]);
        assert_eq!(watch.reflected, [1]);
        assert_eq!(watch.taken, 1);
    }

    #[test]
    fn a_mark_belongs_to_a_hit_on_its_tile_in_the_same_swing() {
        let now = tokio::time::Instant::now();
        let position = ActorPosition {
            x: 5,
            y: 5,
            floor: 7,
        };
        let hit = |value, position, at| Hit {
            at,
            position,
            target: EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            value,
            perfect: false,
        };
        let watch = Watch {
            hits: vec![
                hit(1, position, now),
                hit(2, ActorPosition { x: 6, ..position }, now),
                hit(3, position, now + Duration::from_secs(2)),
            ],
            effects: vec![(now, position, CRITICAL_EFFECT)],
            ..Watch::default()
        };
        assert_eq!(watch.marked(CRITICAL_EFFECT), [1]);
        assert!(watch.marked(FATAL_EFFECT).is_empty());
    }

    #[test]
    fn the_compiled_town_reaches_an_arena_and_a_lane() -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| check_compiled_town().map_err(|error| error.to_string()))?
            .join()
            .map_err(|_| "compiled town route test thread panicked")??;
        Ok(())
    }

    fn check_compiled_town() -> TestResult {
        use oteryn_world_bundle_compiler::{bundle::BuildClass, compile, source};

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let regions: Vec<_> =
            include_str!("../../../../../tools/qualification/node_boot/town-regions.txt")
                .trim()
                .split(';')
                .map(|region| -> TestResult<_> {
                    let (x, y) = region.split_once(',').ok_or("invalid town region")?;
                    Ok((x.parse()?, y.parse()?))
                })
                .collect::<TestResult<_>>()?;
        let project = source::project_regions(&root, &regions)?;
        let (registry, palette) = source::registry(&root, &project)?;
        let input = compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity: serde_json::from_slice(&std::fs::read(
                root.join("content/world/pins/oteryn.identity.json"),
            )?)?,
            world: source::world_extent(&root)?,
            build_class: BuildClass::NonProduction,
            draft_areas: oteryn_world_bundle_compiler::project::draft_areas(&project.index)?,
            families: &project.families,
        };
        let compiled = compile::compile(&input, &registry)?;
        let mut pin: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("content/world/pins/oteryn.json"))?)?;
        pin["digest"] = compiled
            .digest
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
            .into();
        let world = &boot_world(
            compiled.bytes,
            &pin,
            WorldId::decode(&v7(1, 2))?,
            ChannelId::decode(&v7(1, 3))?,
        )?
        .bundle;
        let arena = arena(world, TOWN).ok_or("C03 has no reachable arena")?;
        let lane = lane(world, TOWN, SHOT_RANGE, arena).ok_or("C03 has no reachable lane")?;
        for goal in [arena, lane] {
            let steps = route_avoiding(world, TOWN, |at| at == goal, full_e2ef3::route_available)
                .ok_or("C03 field unreachable")?
                .len();
            assert!(steps <= 120, "{goal:?} is {steps} steps from town");
        }

        Ok(())
    }

    #[test]
    fn failed_admission_remains_separate_from_unexecuted_tabs() {
        let mut row = Row::new();
        assert_eq!(STEPS.first(), Some(&"admission"));
        row.fail("admission", "fixture-release closed the connection");
        assert!(!row.complete());
        assert_eq!(
            row.failures,
            [(
                "admission",
                "fixture-release closed the connection".to_owned()
            )]
        );
        assert!(!row.passed.contains(&"tabs"));
    }

    #[test]
    fn evidence_token_has_no_whitespace() {
        assert!(!token("a b\"c\n").contains(char::is_whitespace));
    }
}
