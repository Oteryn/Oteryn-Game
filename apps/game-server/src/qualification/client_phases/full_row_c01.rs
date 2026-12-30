//! C01 — melee attacks, block/armor, fight modes, and chase.
//!
//! Concrete player scenario derived from the C01 audit/matrix row and the
//! ATTACK owner (`gameplay_transport/attack.rs`):
//! 1. Admit the ordinary node-boot character, earn payment from real hunts if
//!    needed, and equip an acquired club and chain armor.
//! 2. For offensive, balanced, and defensive mode, send SET_FIGHT_MODES with
//!    STAND and then CHASE; after every accepted reply require the exact combat
//!    state delta, send ATTACK_TARGET, and observe a lower target-HP delta.
//! 3. During those encounters require server-attributed incoming damage and an
//!    equal ActorVitals HP delta while the character wears its ordinary armor;
//!    require a committed full armor block for those exact actors.
//! 4. Send ATTACK_TARGET naming the character itself; require the server's
//!    TargetNotACreature refusal and unchanged combat target/vitals.
//! 5. Kill a rat by native melee, require XP to increase, open its corpse, and
//!    move real rolled loot into the backpack (retrying only an empty loot roll).
//! 6. Clear the target (monster-target/follow disengage), logout, freshly admit
//!    with a different game session, and re-check the earned XP and exact loot
//!    inventory as durable state.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes};
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};
use oteryn_protocol_oteryn::presentation::PresentationEventKind;
use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
use std::collections::BTreeSet;

const MELEE_KIT: [(u32, EquipmentSlot); 2] = [
    (3270, EquipmentSlot::RightHand),
    (3358, EquipmentSlot::Armor),
];

const CASES: &[&str] = &[
    "offensive-stand", "offensive-chase", "balanced-stand", "balanced-chase",
    "defensive-stand", "defensive-chase", "armor-defence", "kill-xp",
    "corpse-loot", "relog-xp-loot", "monster-target-follow-disengage",
];

const ARMOR_GAP: &str =
    "step=armor-defence observed=no-attributed-block need=full-armor-block-from-selected-creature";

struct Row {
    passed: BTreeSet<&'static str>,
    armor_gap: Option<&'static str>,
    started: std::time::Instant,
}
impl Row {
    fn new() -> Self { Self { passed: BTreeSet::new(), armor_gap: None, started: std::time::Instant::now() } }
    fn pass(&mut self, case: &'static str, detail: impl std::fmt::Display) {
        if CASES.contains(&case) && self.passed.insert(case) {
            evidence(&format!("COMBAT_CHECK C01 {case} PASS {detail}"));
        }
    }
    fn failure_reason<'a>(&self, case: &str, journey_error: Option<&'a str>) -> &'a str {
        let specific = (case == "armor-defence").then_some(self.armor_gap).flatten();
        specific.or(journey_error).unwrap_or("required-action-not-run")
    }
    fn finish(self, result: TestResult) {
        let error = result.as_ref().err().map(ToString::to_string);
        for case in CASES {
            if !self.passed.contains(case) {
                evidence(&format!("COMBAT_CHECK C01 {case} FAIL {}", self.failure_reason(case, error.as_deref()).replace([' ', '\n', '\r'], "-")));
            }
        }
        let pass = self.passed.len();
        let fail = CASES.len() - pass;
        evidence(&format!("COMBAT_SUMMARY row=C01 pass={pass} fail={fail} skipped=0"));
        let status = if error.is_none() && pass == CASES.len() { "PASS" } else { "FAIL" };
        if let Some(error) = &error { evidence(&format!("C01_GAP {error}")); }
        evidence(&format!("e2e_all scenario=C01.full status={status} seconds={:.3}", self.started.elapsed().as_secs_f64()));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = match verdict::indexed_timeout(Duration::from_secs(900), verdict::observe(journey(&mut row, clients))).await {
        Ok(result) => result,
        Err(_) => Err("step=journey observed=timeout need=responsive-combat-lifecycle".into()),
    };
    row.finish(result);
}

fn target(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    let here = client.world_spatial().actor_position;
    client.world_entities().and_then(|entities| entities.iter().find(|entry| {
        entry.kind == EntityKind::Creature && entry.position.floor == here.floor
            // A corpse-to-be can stay in the view for a while after its death.
            && !matches!(entry.detail, EntityDetail::Actor { health_percent: 0, .. })
            && entry.position.x.abs_diff(here.x).max(entry.position.y.abs_diff(here.y)) <= 1
    })).map(|entry| entry.entity).ok_or("step=target observed=no-adjacent-creature".into())
}

fn own(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    let entities = client.world_entities().ok_or("step=own observed=no-entity-view")?;
    entities.iter().find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity).ok_or("step=own observed=own-entity-absent".into())
}

async fn progress(client: &mut DevClientSession) -> TestResult<(u64, u32)> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let reply = client.session_mut().settled_reply(wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, &[1, 0, 0, 1]).await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("step=xp-query observed={reply:?} need=GeneralStats-frame").into());
    }
    let (stats, _) = general_stats::decode_live(&reply, client.selected_capabilities())
        .ok_or("step=xp-query need=negotiated-GeneralStats-frame")?;
    Ok((stats.experience, stats.level))
}

/// The disposable node sends a private status for the committed bite. Match
/// both generations as well as identities so spell impacts and other hits cannot qualify.
struct ArmorObservation {
    expected: String,
    seen: bool,
}

impl ArmorObservation {
    fn new(attacker: EntityRef, target: EntityRef) -> Self {
        Self {
            expected: format!(
                "Armor block {:032x}/{} {:032x}/{}",
                u128::from_be_bytes(attacker.identity), attacker.generation,
                u128::from_be_bytes(target.identity), target.generation,
            ),
            seen: false,
        }
    }

    fn observe(&mut self, event: &SessionEvent) {
        self.seen |= matches!(event, SessionEvent::ServerMessage(delta)
            if matches!(&delta.value, ServerMessage::StatusText(text) if text == &self.expected));
    }
}

/// Rats one mode may use up: a good first hit can kill one before it bites back.
const MODE_TARGETS: usize = 8;

/// The chase ended while other creatures held every way to the held one.
const WAY_BLOCKED: &str = "step=chase observed=every-way-held-by-other-creatures";

/// Whether a chase from `from` finds a tile next to `target` without stepping on `occupied`.
/// The bounds are the server's: all eight directions, one floor, no protection zone, and at
/// most `CHASE_SEARCH_DISTANCE` (12) tiles from the start.
fn chase_way_open(
    world: &BundleWorld,
    from: TilePos,
    target: TilePos,
    occupied: &BTreeSet<TilePos>,
) -> bool {
    use oteryn_protocol_oteryn::world_spatial::StepDirection as Step;
    if from.floor != target.floor {
        return false;
    }
    let gap = |a: TilePos, b: TilePos| a.x.abs_diff(b.x).max(a.y.abs_diff(b.y));
    let mut seen = BTreeSet::from([from]);
    let mut open = vec![from];
    while let Some(at) = open.pop() {
        if gap(at, target) <= 1 {
            return true;
        }
        for step in [
            Step::North,
            Step::East,
            Step::South,
            Step::West,
            Step::NorthEast,
            Step::SouthEast,
            Step::SouthWest,
            Step::NorthWest,
        ] {
            let Some(next) = destination(world, at, step) else {
                continue;
            };
            // A stair or teleport lands elsewhere; a chase never takes one.
            let path_tile = next.floor == from.floor
                && gap(at, next) == 1
                && gap(from, next) <= 12
                && !occupied.contains(&next)
                && world
                    .base()
                    .tile(next.x, next.y, next.floor)
                    .is_some_and(|tile| !tile.protection_zone());
            if path_tile && seen.insert(next) {
                open.push(next);
            }
        }
    }
    false
}

/// The held creature left the view or shows no health.
fn target_died(client: &DevClientSession, creature: EntityRef) -> bool {
    client.world_entities().is_none_or(|entities| {
        entities.get(&creature).is_none_or(|entry| {
            matches!(
                entry.detail,
                EntityDetail::Actor {
                    health_percent: 0,
                    ..
                }
            )
        })
    })
}

/// Where the player, the held creature and every other adjacent creature stand. It tells a held
/// creature that left the player's side from an adjacent one that does not fight.
fn surroundings(client: &DevClientSession, creature: EntityRef) -> String {
    let here = client.world_spatial().actor_position;
    let mut held = "absent".to_owned();
    let mut others = Vec::new();
    for entry in client
        .world_entities()
        .into_iter()
        .flat_map(|view| view.iter())
    {
        let at = entry.position;
        let gap = at.x.abs_diff(here.x).max(at.y.abs_diff(here.y));
        let shown = format!(
            "{:032x}/{}@{},{},{} {:?}",
            u128::from_be_bytes(entry.entity.identity),
            entry.entity.generation,
            at.x,
            at.y,
            at.floor,
            entry.detail
        );
        if entry.entity == creature {
            held = format!("{shown} gap={gap}");
        } else if entry.kind == EntityKind::Creature && at.floor == here.floor && gap <= 1 {
            others.push(shown);
        }
    }
    format!(
        "player={},{},{} held=[{held}] other-adjacent={others:?}",
        here.x, here.y, here.floor
    )
}

/// The other live creature beside the player that `event` shows biting the player, with the
/// damage it dealt and whether the armor blocked the bite whole.
fn other_biter(
    client: &DevClientSession,
    held: EntityRef,
    own: EntityRef,
    event: &SessionEvent,
) -> Option<(EntityRef, u64, bool)> {
    let here = client.world_spatial().actor_position;
    client.world_entities()?.iter().find_map(|entry| {
        let at = entry.position;
        if entry.kind != EntityKind::Creature
            || entry.entity == held
            || at.floor != here.floor
            || at.x.abs_diff(here.x).max(at.y.abs_diff(here.y)) > 1
            || live_health(client, entry.entity).is_none()
        {
            return None;
        }
        let mut block = ArmorObservation::new(entry.entity, own);
        block.observe(event);
        let dealt = match event {
            SessionEvent::Presentation(delta) => delta
                .value
                .iter()
                .filter_map(|shown| match shown.kind {
                    PresentationEventKind::ValueText {
                        target,
                        attacker: Some(attacker),
                        primary,
                        ..
                    } if target == own && attacker == entry.entity => Some(primary.value),
                    _ => None,
                })
                .sum(),
            _ => 0_u64,
        };
        (dealt > 0 || block.seen).then_some((entry.entity, dealt, block.seen))
    })
}

fn live_health(client: &DevClientSession, creature: EntityRef) -> Option<u8> {
    match client.world_entities()?.get(&creature)?.detail {
        EntityDetail::Actor { health_percent, .. } if health_percent > 0 => Some(health_percent),
        _ => None,
    }
}

/// The damage the shown value texts of this event took from the player, whoever dealt it.
fn shown_damage(own: EntityRef, event: &SessionEvent) -> u64 {
    let SessionEvent::Presentation(delta) = event else {
        return 0;
    };
    delta
        .value
        .iter()
        .filter_map(|shown| match shown.kind {
            PresentationEventKind::ValueText {
                target,
                attacker: Some(_),
                primary,
                ..
            } if target == own => Some(primary.value),
            _ => None,
        })
        .sum()
}

/// The server sends a hit's value text and its vitals in separate deltas, in either order. Serve
/// the session until neither came for `HIT_SETTLES`, so that health and shown hits agree about
/// which hits are in. Returns the damage shown meanwhile.
async fn settle_hits(
    client: &mut DevClientSession,
    own: EntityRef,
    armor_block: &mut ArmorObservation,
) -> TestResult<u64> {
    const HIT_SETTLES: Duration = Duration::from_millis(1500);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut health = client.actor_vitals().map(|vitals| vitals.health);
    let mut last = tokio::time::Instant::now();
    let mut taken = 0_u64;
    loop {
        for event in client.take_events() {
            armor_block.observe(&event);
            let shown = shown_damage(own, &event);
            if shown > 0 {
                taken = taken.saturating_add(shown);
                last = tokio::time::Instant::now();
            }
        }
        let current = client.actor_vitals().map(|vitals| vitals.health);
        if current < health {
            last = tokio::time::Instant::now();
        }
        health = current;
        // Without a quiet moment the caller compares what it has, as strictly as ever.
        if last.elapsed() >= HIT_SETTLES || tokio::time::Instant::now() >= deadline {
            return Ok(taken);
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// `None`: the creature died, or others held every way to it, before the mode was proven, so the player needs another one.
/// The first value is the damage the creature dealt; zero when the armor blocked every bite.
async fn mode_attack(
    client: &mut DevClientSession,
    world: &BundleWorld,
    modes: FightModes,
) -> TestResult<Option<(u32, bool)>> {
    let mut creature = target(client)?;
    let own = own(client)?;
    client.take_events();
    // Only a settled health is a starting value: a hit before it is in neither count.
    settle_hits(client, own, &mut ArmorObservation::new(creature, own)).await?;
    if target_died(client, creature) {
        return Ok(None);
    }
    let starting_hp = client.actor_vitals().ok_or("step=armor observed=no-vitals")?.health;
    let counted_from = tokio::time::Instant::now();
    let mut taken = 0_u64;
    // One regenerated point can hide a one-point hit, so a shown hit also has to be seen as a drop.
    let mut last_hp = starting_hp;
    let mut fell = false;
    let EntityDetail::Actor { health_percent: mut before, .. } = client.world_entities()
        .and_then(|entities| entities.get(&creature)).ok_or("step=mode observed=target-vanished")?.detail
    else { return Err("step=mode observed=target-without-health".into()); };
    let reply = client.session_mut().set_fight_modes(&modes).await?;
    // The state delta can follow its reply in a later frame.
    let changed = character_prep::await_state(client, "fight modes", |client, events| {
        for event in &events {
            taken = taken.saturating_add(shown_damage(own, event));
        }
        client.session_mut().combat_state().is_some_and(|state| state.modes == modes).then_some(())
    }).await;
    if reply.disposition != AttackIntentDisposition::Ok || changed.is_err() {
        return Err(format!("step=mode observed={reply:?}/state={:?} need=accepted-exact-delta", client.session_mut().combat_state()).into());
    }
    let swing_hands = [EquipmentSlot::LeftHand, EquipmentSlot::RightHand].map(|slot| {
        client.inventory().and_then(|inventory| {
            inventory.equipment.iter().find(|entry| entry.slot == slot)
                .map(|entry| (entry.item.item_definition_ref.get(), entry.item.count.get()))
        })
    });
    let window = tokio::time::Instant::now();
    let deadline = window + Duration::from_secs(35);
    let mut target_damage = false;
    let mut attributed: Option<u64> = None;
    let mut attacking = None;
    let mut targeted = false;
    let mut armor_block = ArmorObservation::new(creature, own);
    let bite_wait = window + Duration::from_secs(10);
    loop {
        // The creature bites first: an offensive swing kills a rat before most of its bites land.
        // The kit's armor blocks most rat bites whole; the server names the biter of those too.
        let bitten = attributed.is_some() || armor_block.seen;
        // A creature that does not bite by itself is hit first and has to bite back.
        let idle = tokio::time::Instant::now() >= bite_wait;
        if (bitten || idle) && attacking.is_none() {
            let selected = client.session_mut().attack_target(Some(&creature)).await?;
            if selected.disposition != AttackIntentDisposition::Ok {
                return Err(format!(
                    "step=attack observed={selected:?} need=accepted-target-delta"
                )
                .into());
            }
            attacking = Some(tokio::time::Instant::now() + Duration::from_secs(5));
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        if let Some(vitals) = client.actor_vitals() {
            fell |= vitals.health < last_hp;
            last_hp = vitals.health;
        }
        targeted |= client
            .session_mut()
            .combat_state()
            .is_some_and(|state| state.target == Some(creature));
        let mut engaged = None;
        for event in client.take_events() {
            armor_block.observe(&event);
            // The vitals delta covers every hit taken in this window, whoever dealt it.
            taken = taken.saturating_add(shown_damage(own, &event));
            if attacking.is_none() && engaged.is_none() {
                engaged = other_biter(client, creature, own, &event);
            }
            if let SessionEvent::WorldSpatialEntities(delta) = &event {
                target_damage |= delta.value.update.iter().any(|entry| entry.entity == creature
                    && matches!(entry.detail, EntityDetail::Actor { health_percent, .. } if health_percent < before));
            }
            if let SessionEvent::Presentation(delta) = event {
                for shown in delta.value {
                    if let PresentationEventKind::ValueText { target, attacker: Some(attacker), primary, .. } = shown.kind
                        && target == own && attacker == creature && primary.value > 0 {
                        attributed = Some(attributed.map_or(primary.value, |sum| sum.saturating_add(primary.value)));
                    }
                }
            }
        }
        // The held creature stands by while another one fights the player: hold the one that
        // fights. Nothing was attacked yet, so both damage deltas still come from one creature.
        if attributed.is_none()
            && !armor_block.seen
            && let Some((other, dealt, blocked)) = engaged
            && let Some(health) = live_health(client, other)
        {
            evidence(&format!(
                "C01 held creature {creature:?} idle, now holding the biter {other:?}"
            ));
            creature = other;
            before = health;
            target_damage = false;
            targeted = false;
            attributed = (dealt > 0).then_some(dealt);
            armor_block = ArmorObservation::new(creature, own);
            armor_block.seen = blocked;
        }
        if target_damage && (attributed.is_some() || armor_block.seen) && targeted { break; }
        // Dead or gone from the view: neither can still give a damage delta.
        if target_died(client, creature) { return Ok(None); }
        if !targeted && attacking.is_some_and(|until| tokio::time::Instant::now() >= until) {
            return Err("step=attack observed=no-target-delta need=accepted-target-delta".into());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=damage observed=target:{target_damage}/incoming:{attributed:?}/blocked:{} attack-sent:{}/targeted:{targeted} {} left_hand_ref_and_count={:?} right_hand_ref_and_count={:?} need=both-damage-deltas", armor_block.seen, attacking.is_some(), surroundings(client, creature), swing_hands[0], swing_hands[1]).into());
        }
    }
    let shown = u32::try_from(attributed.unwrap_or(0))?;
    // Natural regeneration heals without a shown event. The server completes one health tick per
    // `FED_HEALTH_PERIOD_MS` at the fastest (gameplay progression `credit_second`), and one tick
    // gives a character of this size at most one point (`credit_pool`). A window of that many
    // periods holds one tick more than its whole periods. Nothing else may differ.
    // One half of the last hit can still be on its way, so a difference is judged once settled.
    let mut settled = false;
    loop {
        let ending_hp = client
            .actor_vitals()
            .ok_or("step=armor observed=post-vitals-absent")?
            .health;
        fell |= ending_hp < last_hp;
        last_hp = ending_hp;
        let elapsed_ms = counted_from.elapsed().as_millis();
        let regenerated = u32::try_from(
            elapsed_ms
                / u128::from(oteryn_gameplay_progression::regeneration::FED_HEALTH_PERIOD_MS),
        )? + 1;
        let expected_hp = starting_hp.checked_sub(u32::try_from(taken)?);
        if (taken == 0 || fell)
            && expected_hp
                .is_some_and(|low| (low..=low.saturating_add(regenerated)).contains(&ending_hp))
        {
            break;
        }
        if settled {
            return Err(format!("step=armor observed=hp-{starting_hp}->{ending_hp}/shown-{taken}/fell-{fell}/elapsed-ms-{elapsed_ms} need=matching-observed-delta-plus-at-most-{regenerated}-regenerated").into());
        }
        taken = taken.saturating_add(settle_hits(client, own, &mut armor_block).await?);
        settled = true;
    }
    if let Err(error) = chase_or_stand(client, world, creature, modes.chase, &mut armor_block).await
    {
        // A STAND failure is a server step and counts whatever happened to the creature.
        if target_died(client, creature) && !error.to_string().starts_with("step=stand") {
            return Ok(None);
        }
        if error.to_string().starts_with(WAY_BLOCKED) {
            evidence(&format!("C01 {error}"));
            return Ok(None);
        }
        return Err(error);
    }
    let cleared = client.session_mut().attack_target(None).await?;
    if cleared.disposition != AttackIntentDisposition::Ok { return Err(format!("step=disengage observed={cleared:?}").into()); }
    for event in client.take_events() {
        armor_block.observe(&event);
    }
    Ok(Some((shown, armor_block.seen)))
}

/// Step two tiles away from the held target, then watch the player's own position with no
/// further client step: CHASE must walk the player back next to the target, STAND must not move.
async fn chase_or_stand(
    client: &mut DevClientSession,
    world: &BundleWorld,
    creature: oteryn_dev_client::EntityRef,
    chase: ChaseMode,
    armor_block: &mut ArmorObservation,
) -> TestResult {
    let at = |client: &DevClientSession| -> TestResult<TilePos> {
        let entry = client.world_entities().and_then(|entities| entities.get(&creature)).ok_or("step=chase observed=target-vanished")?;
        tile(entry.position)
    };
    let gap = |a: TilePos, b: TilePos| if a.floor == b.floor { a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) } else { u16::MAX };
    // A creature can come back to the player first. Then the server has nothing to chase, so the
    // player steps away again; only a server step ever passes CHASE.
    let mut closed_in = 0;
    loop {
        let here = tile(client.world_spatial().actor_position)?;
        let target = at(client)?;
        let away = route(world, here, |tile| gap(tile, target) >= 3).ok_or("step=chase observed=no-route-away-from-target")?;
        walk_with_landing_budget(
            client,
            &away,
            |at, direction| destination(world, at, direction),
            None,
            None,
            None,
            |event| armor_block.observe(event),
        )
        .await
        .map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            verdict::context(format!("step=chase observed=step-away:{error}"), error)
        })?;
        // The walk fights a creature that stands in the way and then drops its target, so the
        // compared creature is selected again before CHASE or STAND is watched.
        let selected = client.session_mut().attack_target(Some(&creature)).await?;
        if selected.disposition != AttackIntentDisposition::Ok {
            return Err(format!("step=chase observed=reselect:{selected:?}").into());
        }
        let left = tile(client.world_spatial().actor_position)?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(6);
        let mut moved = false;
        while tokio::time::Instant::now() < deadline {
            client.service_liveness(Duration::from_millis(100)).await?;
            for event in client.take_events() {
                armor_block.observe(&event);
            }
            let now = tile(client.world_spatial().actor_position)?;
            moved |= now != left;
            if chase == ChaseMode::Chase && moved && gap(now, at(client)?) <= 1 {
                return Ok(());
            }
        }
        let target = at(client)?;
        let now = tile(client.world_spatial().actor_position)?;
        // Other creatures that hold every way to the target say nothing about CHASE, so the
        // caller proves the mode on another creature. With a detour open, the chase is at fault.
        if chase == ChaseMode::Chase
            && chase_way_open(world, now, target, &BTreeSet::new())
            && !chase_way_open(world, now, target, &visible_blocking_tiles(client))
        {
            return Err(format!("{WAY_BLOCKED} moved-{moved}-from-{left:?} player={now:?} target={target:?}").into());
        }
        return match chase {
            ChaseMode::Stand if !moved => Ok(()),
            ChaseMode::Stand => Err(format!("step=stand observed=player-moved-from-{left:?} need=no-server-step").into()),
            _ if !moved && gap(left, target) <= 1 && closed_in < 4 => {
                closed_in += 1;
                continue;
            }
            _ => Err(format!("step=chase observed=moved-{moved}-from-{left:?} player={now:?} target={target:?} closed-in={closed_in} need=server-steps-back-next-to-target").into()),
        };
    }
}

fn inventory_signature(client: &DevClientSession) -> TestResult<Vec<(u32, u32)>> {
    let mut values: Vec<_> = client.inventory().ok_or("step=inventory observed=missing")?.entries.iter()
        .map(|entry| (entry.item_definition_ref.get(), entry.count.get())).collect();
    values.sort_unstable();
    Ok(values)
}

/// The worn items that can block a whole rat bite. The club stays in the hand for the swings.
const BLOCKING: [EquipmentSlot; 5] = [
    EquipmentSlot::LeftHand,
    EquipmentSlot::Head,
    EquipmentSlot::Armor,
    EquipmentSlot::Legs,
    EquipmentSlot::Feet,
];

/// Every fight and chase mode against live rats. At least one bite must deal damage. The kit
/// blocks most rat bites whole, so when the armor block is proven and no bite got through yet,
/// the player takes the blocking items off for the last two modes.
async fn prove_modes(
    row: &mut Row,
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    let mut dealt = 0_u64;
    for (name, fight) in [("offensive", FightMode::Offensive), ("balanced", FightMode::Balanced), ("defensive", FightMode::Defensive)] {
        if fight == FightMode::Defensive && dealt == 0 && row.passed.contains("armor-defence") {
            full_e2ef5::unequip(client, &BLOCKING)
                .await
                .map_err(|error| format!("step=damage observed={error} need=blocking-items-off"))?;
            evidence("C01 no bite dealt damage yet; armor and shield are off for the last modes");
        }
        for (suffix, chase) in [("stand", ChaseMode::Stand), ("chase", ChaseMode::Chase)] {
            let mut fought = None;
            for _ in 0..MODE_TARGETS {
                travel_to_spawn(client, world, spawns, "oteryn:creature.rat")
                    .await
                    .map_err(|error| {
                        verdict::record_error(verdict::IndexedError::as_error(&error));
                        verdict::context(
                            format!("step={name}-{suffix} observed={error} need=walk-to-live-rat"),
                            error,
                        )
                    })?;
                fought = mode_attack(
                    client,
                    world,
                    FightModes {
                        fight_mode: fight,
                        chase,
                        secure: true,
                    },
                )
                .await?;
                if fought.is_some() {
                    break;
                }
                evidence(&format!(
                    "C01 mode={name}-{suffix} target-lost-before-proof"
                ));
            }
            let (incoming, blocked) = fought
                .ok_or_else(|| format!("step={name}-{suffix} observed={MODE_TARGETS}-targets-lost-before-proof need=both-damage-deltas"))?;
            dealt += u64::from(incoming);
            if blocked {
                row.pass("armor-defence", "server-attributed-full-armor-block");
            }
            let case = CASES.iter().copied().find(|case| *case == format!("{name}-{suffix}")).ok_or("mode case registry")?;
            row.pass(case, format!("accepted-state-and-target-hp-delta incoming={incoming}"));
        }
    }
    if dealt == 0 {
        return Err("step=damage observed=every-bite-blocked need=incoming-damage-delta".into());
    }
    Ok(())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = crate::qualification::client_world::served_walk(&bytes)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(bytes, &pin, WorldId::decode(&clients.world)?, ChannelId::decode(&clients.channel)?)?;
    character_prep::declare_seeded(
        "C01.full",
        "3 carried platinum coins",
        "the melee kit costs 205 gold, past the rat hunt",
    );
    let mut client = character_prep::connect_world_with_items(clients, 0xc1, &[(3035, 3)])
        .await
        .map_err(|error| admission_error("initial-admission", error))?;
    let definitions = provisioning::item_index()?;
    for (id, slot) in MELEE_KIT {
        let key = format!("oteryn:item.tibia.i{id}");
        let reference = full_e2ef7::acquire_from_vendor(&mut client, world, &definitions, &key, "sam")
            .await
            .map_err(|error| format!("step=equipment item={id} observed={error} need=earned-melee-kit"))?;
        if client.inventory().is_some_and(|inventory| inventory.equipment.iter().any(
            |entry| entry.slot == slot && entry.item.item_definition_ref == reference
        )) {
            continue;
        }
        if client.inventory().is_none_or(|inventory| !inventory.entries.iter()
            .any(|entry| entry.item_definition_ref == reference))
        {
            return Err(format!("step=equipment item={id} observed=no-carried-item").into());
        }
        let outcome = provisioning::equip_prepared(&mut client, reference).await?;
        if outcome.status != CommandStatus::Accepted || outcome.outcome != ItemMoveOutcome::Moved {
            return Err(format!("step=equipment item={id} slot={slot:?} observed={outcome:?} need=Moved").into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        loop {
            if client.inventory().is_some_and(|inventory| inventory.equipment.iter().any(
                |entry| entry.slot == slot && entry.item.item_definition_ref == reference
            )) {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("step=equipment item={id} slot={slot:?} observed=no-equipped-item-delta").into());
            }
            client.service_liveness(Duration::from_millis(25)).await?;
        }
    }
    if let Err(error) = prove_modes(row, &mut client, world, &metadata.spawns).await {
        // Left among the rats, the lost character stays in combat and holds the next rows.
        let left = tokio::time::timeout(
            Duration::from_secs(150),
            full_row_s15b::retreat_and_logout(&mut client, world),
        )
        .await;
        evidence(&format!("C01 failed-mode-retreat={left:?}"));
        return Err(error);
    }
    if !row.passed.contains("armor-defence") {
        row.armor_gap = Some(ARMOR_GAP);
    }
    let me = own(&client)?;
    let before_vitals = *client.actor_vitals().ok_or("step=refusal observed=no-vitals")?;
    let refused = client.session_mut().attack_target(Some(&me)).await?;
    if refused.disposition != AttackIntentDisposition::TargetNotACreature
        || client.actor_vitals() != Some(&before_vitals)
        || client.session_mut().combat_state().is_some_and(|state| state.target.is_some()) {
        return Err(format!("step=refusal observed={refused:?}/state={:?} need=TargetNotACreature-inert", client.session_mut().combat_state()).into());
    }
    let before_xp = progress(&mut client).await?;
    let before_loot = inventory_signature(&client)?;
    let mut after_loot = before_loot.clone();
    for _ in 0..4 {
        travel_to_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat").await?;
        client_hunt::hunt(&mut client).await?;
        after_loot = inventory_signature(&client)?;
        if after_loot != before_loot { break; }
    }
    let after_xp = progress(&mut client).await?;
    if after_xp.0 <= before_xp.0 { return Err(format!("step=kill-xp observed={before_xp:?}->{after_xp:?} need=increased-xp").into()); }
    row.pass("kill-xp", format!("xp={}->{},level={}", before_xp.0, after_xp.0, after_xp.1));
    if after_loot == before_loot { return Err("step=corpse-loot observed=four-empty-rolls need=rolled-loot-inventory-delta".into()); }
    row.pass("corpse-loot", "corpse-use-and-item-move-inventory-delta");
    let clear = client.session_mut().attack_target(None).await?;
    if clear.disposition != AttackIntentDisposition::Ok || client.session_mut().combat_state().is_none_or(|state| state.target.is_some()) {
        return Err(format!("step=disengage observed={clear:?} need=cleared-combat-state").into());
    }
    row.pass("monster-target-follow-disengage", "target-selected-chase-exercised-and-cleared");
    let safe = rat_followup_route(world, tile(client.world_spatial().actor_position)?, |at| {
        world.base().tile(at.x, at.y, at.floor).is_some_and(|tile| tile.protection_zone())
    }).ok_or("step=relog observed=no-reachable-protection-zone need=safe-combat-logout")?;
    walk_town_actions(&mut client, world, &safe).await?;
    let old_session = client.join_snapshot().game_session_id;
    if logout_once(&mut client).await?.0 != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err("step=relog observed=logout-refused".into());
    }
    drop(client);
    let mut fresh = connect_world(clients, 0xc2)
        .await
        .map_err(|error| admission_error("fresh-admission", error))?;
    let durable_xp = progress(&mut fresh).await?;
    let durable_loot = inventory_signature(&fresh)?;
    if fresh.join_snapshot().game_session_id == old_session || durable_xp != after_xp || durable_loot != after_loot {
        return Err(format!("step=relog observed=session/xp/loot-mismatch xp={after_xp:?}->{durable_xp:?} need=durable-state").into());
    }
    let modes = fresh.session_mut().combat_state().map(|state| state.modes);
    if modes != Some(oteryn_protocol_oteryn::attack::FightModes::DEFAULT) {
        return Err(format!("step=relog observed=fight-modes-{modes:?} need=default-modes").into());
    }
    row.pass("relog-xp-loot", "fresh-session-identical-xp-and-loot");
    super::full_row_p05::logout_after_combat(&mut fresh).await?;
    if let Some(gap) = row.armor_gap {
        return Err(gap.into());
    }
    Ok(())
}

pub(super) fn admission_error(
    stage: &str,
    error: Box<dyn std::error::Error>,
) -> Box<dyn std::error::Error> {
    verdict::context(format!("step={stage} observed={error}"), error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armor_notice_before_successful_step_result_is_observed() -> TestResult {
        use super::super::full_e2ef7::logout_cleanup_tests::{
            FIRST_COMMAND_ID, JOIN_SEQUENCE, connect_peer_from, expect_command, run_transport, send,
        };
        use crate::map::boot::{
            boot,
            tests::{floor_bundle, floor_items, floor_pins},
        };
        use oteryn_protocol_oteryn::{
            self as wire, attack, world_spatial as movement, world_spatial_entities as spatial,
            zones_nologout::{STATE_DOMAIN_SERVER_MESSAGES, encode_server_message},
        };

        fn position_delta(
            sequence: u64,
            base: u64,
            player: spatial::WorldSpatialEntity,
        ) -> TestResult<Vec<u8>> {
            let payload =
                spatial::encode_world_spatial_entities_delta(&spatial::WorldSpatialEntitiesDelta {
                    content_generation: [0x11; 32],
                    actor_position: player.position,
                    enter: vec![],
                    update: vec![player],
                    leave: vec![],
                })
                .map_err(|error| format!("{error:?}"))?;
            Ok(wire::encode_state_delta(
                1,
                sequence,
                movement::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
                base,
                base + 1,
                spatial::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
                &payload,
            )?)
        }

        run_transport(|| async {
            let (bytes, pins) = floor_bundle();
            let world = boot(
                &bytes,
                &floor_pins(pins),
                WorldId::decode(&v7(2, 2))?,
                ChannelId::decode(&v7(3, 3))?,
                floor_items,
            )?;
            let position = |x| ActorPosition { x, y: 0, floor: 8 };
            let actor = move |entity, kind, x| spatial::WorldSpatialEntity {
                entity,
                kind,
                position: position(x),
                motion: None,
                display_name: None,
                detail: EntityDetail::Actor {
                    direction: StepDirection::East,
                    appearance_ref: 1,
                    health_percent: 100,
                },
            };
            let attacker = EntityRef {
                identity: v7(5, 5),
                generation: 2,
            };
            let target = EntityRef {
                identity: v7(4, 4),
                generation: 1,
            };
            let mut observation = ArmorObservation::new(attacker, target);
            let status = ServerMessage::StatusText(observation.expected.clone());
            let (close, keep_open) = tokio::sync::oneshot::channel();
            let (mut client, peer) = connect_peer_from(
                position(3),
                Some(actor(attacker, EntityKind::Creature, 2)),
                move |mut stream| async move {
                    let mut sequence = JOIN_SEQUENCE;
                    for (offset, x) in [(0, 4), (1, 5)] {
                        let command_id = FIRST_COMMAND_ID + offset;
                        expect_command(
                            &mut stream,
                            command_id,
                            movement::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
                            &movement::encode_step_intent(StepDirection::East),
                        )
                        .await?;
                        if offset == 0 {
                            sequence += 1;
                            send(
                                &mut stream,
                                &wire::encode_state_delta(
                                    1,
                                    sequence,
                                    STATE_DOMAIN_SERVER_MESSAGES,
                                    0,
                                    1,
                                    1,
                                    &encode_server_message(&status)
                                        .map_err(|error| format!("{error:?}"))?,
                                )?,
                            )
                            .await?;
                        }
                        sequence += 1;
                        send(
                            &mut stream,
                            &wire::encode_command_result(
                                1,
                                sequence,
                                command_id,
                                CommandStatus::Accepted,
                                &movement::encode_step_result(StepDisposition::Moved),
                            )?,
                        )
                        .await?;
                        sequence += 1;
                        send(
                            &mut stream,
                            &position_delta(
                                sequence,
                                offset,
                                actor(target, EntityKind::Player, x),
                            )?,
                        )
                        .await?;
                    }
                    // Away from the creature, the client selects it again before it watches CHASE.
                    let command_id = FIRST_COMMAND_ID + 2;
                    expect_command(
                        &mut stream,
                        command_id,
                        attack::COMMAND_TYPE_ATTACK_TARGET_INTENT,
                        &attack::encode_attack_target_intent(Some(&attacker))
                            .map_err(|error| format!("{error:?}"))?,
                    )
                    .await?;
                    sequence += 1;
                    send(
                        &mut stream,
                        &wire::encode_command_result(
                            1,
                            sequence,
                            command_id,
                            CommandStatus::Accepted,
                            &attack::encode_attack_intent_result(AttackIntentDisposition::Ok),
                        )?,
                    )
                    .await?;
                    sequence += 1;
                    send(
                        &mut stream,
                        &position_delta(sequence, 2, actor(target, EntityKind::Player, 3))?,
                    )
                    .await?;
                    keep_open.await?;
                    Ok(())
                },
            )
            .await?;
            chase_or_stand(
                &mut client,
                &world,
                attacker,
                ChaseMode::Chase,
                &mut observation,
            )
            .await?;
            let _ = close.send(());
            peer.await??;
            assert!(
                observation.seen,
                "walk dropped the armor notice received before the step result"
            );
            Ok(())
        })
    }

    #[test]
    fn armor_evidence_requires_both_exact_actors() {
        let attacker = EntityRef { identity: [1; 16], generation: 2 };
        let target = EntityRef { identity: [3; 16], generation: 4 };
        let mut observation = ArmorObservation::new(attacker, target);
        let status = |text: &str| SessionEvent::ServerMessage(oteryn_dev_client::AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: ServerMessage::StatusText(text.to_owned()),
        });
        observation.observe(&status("Armor block 01010101010101010101010101010101/1 03030303030303030303030303030303/4"));
        observation.observe(&status("Armor block 01010101010101010101010101010101/2 03030303030303030303030303030303/3"));
        assert!(!observation.seen);
        observation.observe(&status("Armor block 01010101010101010101010101010101/2 03030303030303030303030303030303/4"));
        assert!(observation.seen);
    }

    #[test]
    fn armor_failure_reason_survives_a_later_loot_failure() {
        let mut row = Row::new();
        row.armor_gap = Some(ARMOR_GAP);
        let loot_error = Some("step=corpse-loot observed=four-empty-rolls");
        assert_eq!(row.failure_reason("armor-defence", loot_error), ARMOR_GAP);
        assert_eq!(
            row.failure_reason("corpse-loot", loot_error),
            "step=corpse-loot observed=four-empty-rolls"
        );
    }

    #[test]
    fn admission_gap_preserves_stage_and_error_source() -> TestResult {
        let source = "server closed the connection with E1200 (trace 01a2045f48737c4783bf7260050e72b6)";
        for stage in ["initial-admission", "fresh-admission", "target-admission"] {
            let error = admission_error(stage, std::io::Error::other(source).into());
            assert_eq!(error.to_string(), format!("step={stage} observed={source}"));
            let cause = error.source().ok_or("missing original error")?;
            assert!(cause.is::<std::io::Error>());
            assert_eq!(cause.to_string(), source);
        }
        Ok(())
    }

    #[test]
    fn melee_kit_contains_distinct_hand_and_body_items() -> TestResult {
        let definitions = provisioning::item_index()?;
        let [(hand, hand_slot), (body, body_slot)] = MELEE_KIT;
        assert_ne!(provisioning::item_reference(&definitions, hand)?, provisioning::item_reference(&definitions, body)?);
        assert_eq!(hand_slot.semantic_key(), "WEAPON");
        assert_eq!(body_slot.semantic_key(), "TORSO");
        Ok(())
    }

    #[test]
    fn all_required_checks_are_distinct() {
        assert_eq!(CASES.iter().copied().collect::<BTreeSet<_>>().len(), CASES.len());
    }
}
