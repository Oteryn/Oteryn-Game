//! C01 — melee attacks, block/armor, fight modes, and chase.
//!
//! Concrete player scenario derived from the C01 audit/matrix row and the
//! ATTACK owner (`gameplay_transport/attack.rs`):
//! 1. Fund the dedicated character, walk to the authored Sam, and buy and
//!    equip the club, chain armor, and the morning star for the harder opponent.
//! 2. For offensive, balanced, and defensive mode, send SET_FIGHT_MODES with
//!    STAND and then CHASE; after every accepted reply require the exact combat
//!    state delta, send ATTACK_TARGET, and observe a lower target-HP delta.
//! 3. During the Bear encounters require server-attributed incoming damage and an
//!    equal ActorVitals HP delta while the character wears its ordinary armor;
//!    require a server receipt identifying an actual mitigated hit.
//! 4. Send ATTACK_TARGET naming the character itself; require the server's
//!    TargetNotACreature refusal and unchanged combat target/vitals.
//! 5. Kill an exact rat by native melee, require its exact XP credit, open its corpse, and
//!    move real rolled loot into the backpack (retrying only an empty loot roll).
//! 6. Clear the target (monster-target/follow disengage), logout, freshly admit
//!    with a different game session, and re-check the earned XP and exact loot
//!    inventory as durable state.
use super::*;
use oteryn_dev_client::{DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::analyser::{
    AnalyserDamageSource, AnalyserFact, AnalyserImpact, CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1,
    decode_attributed_analyser_facts,
};
use oteryn_protocol_oteryn::attack::{
    ActorCombatState, AttackIntentDisposition, ChaseMode, FightMode, FightModes,
};
use oteryn_protocol_oteryn::damage_element::DamageElement;
use oteryn_protocol_oteryn::item_view::{EquipmentSlot, ItemMoveOutcome};
use std::collections::{BTreeMap, BTreeSet};

const MELEE_KIT: [(u32, EquipmentSlot); 2] = [
    (3270, EquipmentSlot::RightHand),
    (3358, EquipmentSlot::Armor),
];
const MORNING_STAR: (u32, EquipmentSlot) = (3282, EquipmentSlot::RightHand);

const CASES: &[&str] = &[
    "sam-route",
    "offensive-stand",
    "offensive-chase",
    "balanced-stand",
    "balanced-chase",
    "defensive-stand",
    "defensive-chase",
    "armor-defence",
    "kill-xp",
    "corpse-loot",
    "relog-xp-loot",
    "monster-target-follow-disengage",
];

struct Row {
    passed: BTreeSet<&'static str>,
    started: std::time::Instant,
}
impl Row {
    fn new() -> Self {
        Self {
            passed: BTreeSet::new(),
            started: std::time::Instant::now(),
        }
    }
    fn pass(&mut self, case: &'static str, detail: impl std::fmt::Display) {
        if CASES.contains(&case) && self.passed.insert(case) {
            evidence(&format!("COMBAT_CHECK C01 {case} PASS {detail}"));
        }
    }
    fn finish(self, result: TestResult) {
        let error = result.as_ref().err().map(ToString::to_string);
        for case in CASES {
            if !self.passed.contains(case) {
                evidence(&format!(
                    "COMBAT_CHECK C01 {case} FAIL {}",
                    error
                        .as_deref()
                        .unwrap_or("required-action-not-run")
                        .replace([' ', '\n', '\r'], "-")
                ));
            }
        }
        let pass = self.passed.len();
        let fail = CASES.len() - pass;
        evidence(&format!(
            "COMBAT_SUMMARY row=C01 pass={pass} fail={fail} skipped=0"
        ));
        let status = if error.is_none() && pass == CASES.len() {
            "PASS"
        } else {
            "FAIL"
        };
        if let Some(error) = &error {
            evidence(&format!("C01_GAP {error}"));
        }
        evidence(&format!(
            "e2e_all scenario=C01.full status={status} seconds={:.3}",
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    // The authored walks and live respawn windows can exceed fifteen
    // minutes. Each individual mechanic still has its own deadline.
    let result = match verdict::indexed_timeout(
        Duration::from_secs(1_500),
        verdict::observe(journey(&mut row, clients)),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => Err("step=journey observed=timeout need=responsive-combat-lifecycle".into()),
    };
    row.finish(result);
}

fn target(client: &DevClientSession, name: &str) -> TestResult<oteryn_dev_client::EntityRef> {
    let here = client.world_spatial().actor_position;
    client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entry| {
                entry.kind == EntityKind::Creature
                    && entry
                        .display_name
                        .is_some_and(|label| label.as_str() == Ok(name))
                    && entry.position.floor == here.floor
                    && entry
                        .position
                        .x
                        .abs_diff(here.x)
                        .max(entry.position.y.abs_diff(here.y))
                        <= 1
            })
        })
        .map(|entry| entry.entity)
        .ok_or_else(|| format!("step=target no adjacent {name}").into())
}

fn own(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("step=own observed=no-entity-view")?;
    entities
        .iter()
        .find(|entry| entry.entity.identity == *entities.own_identity())
        .map(|entry| entry.entity)
        .ok_or("step=own observed=own-entity-absent".into())
}

async fn progress(client: &mut DevClientSession) -> TestResult<(u64, u32)> {
    use oteryn_protocol_oteryn::cyclopedia_character as wire;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
            wire::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[1, 0, 0, 1],
        )
        .await?;
    if reply.status != CommandStatus::Accepted
        || general_stats::validate(&reply.payload, general_stats::selected(client)).is_err()
        || reply.payload[0] != 1
    {
        return Err(format!("step=xp-query observed={reply:?} need=GeneralStats-frame").into());
    }
    Ok((
        u64::from_le_bytes(reply.payload[1..9].try_into()?),
        u32::from_le_bytes(reply.payload[9..13].try_into()?),
    ))
}

fn bear_health(detail: EntityDetail) -> TestResult<u32> {
    let (EntityDetail::Actor { health_percent, .. }
    | EntityDetail::ActorWithIcons { health_percent, .. }) = detail
    else {
        return Err("step=damage Bear has no health projection".into());
    };
    let percent = u32::from(health_percent);
    // The visibility owner floors the percent. With 80 HP it is injective.
    let health = (percent * BEAR_HEALTH).div_ceil(100);
    if !(1..=100).contains(&percent) || health * 100 / BEAR_HEALTH != percent {
        return Err(format!("step=damage impossible Bear health projection {percent}%").into());
    }
    Ok(health)
}

#[derive(Clone, Copy)]
enum ServerHealthChange {
    Bite {
        creature: EntityRef,
        requested: u32,
        applied: u32,
        after: u32,
        defence: u32,
        armor: u32,
    },
    Heal {
        before: u32,
        after: u32,
    },
}

// Publication can combine multiple committed vitals revisions in one frame.
fn server_health_changes(
    client: &DevClientSession,
    new_revision: u64,
) -> TestResult<BTreeMap<u64, ServerHealthChange>> {
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes()).replace('-', "");
    let file = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let mut changes = BTreeMap::new();
    for line in file.lines() {
        let is_bite = line.contains(" module=gameplay_transport event=qualification_c01_bite ");
        if !is_bite && !line.contains(" module=gameplay_transport event=qualification_c01_heal ") {
            continue;
        }
        let receipt = oteryn_error_codes::parse_line(line)
            .map_err(|_| "step=armor malformed server vitals receipt")?;
        let field = |name: &str| {
            receipt
                .fields
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
                .ok_or_else(|| format!("step=armor server vitals receipt missing {name}"))
        };
        if field("session")? != session {
            continue;
        }
        let revision = field("vitals")?.parse::<u64>()?;
        if revision > new_revision {
            continue;
        }
        let change = match (is_bite, receipt.fields.len()) {
            (true, 9) => {
                let applied = field("applied")?.parse()?;
                // A blocked bite does not advance vitals or count as an applied receipt.
                if applied == 0 {
                    continue;
                }
                ServerHealthChange::Bite {
                    creature: EntityRef {
                        identity: crate::node::operator_files::hex_bytes::<16>(field("source")?)
                            .map_err(|_| "step=armor malformed server bite source")?,
                        generation: field("generation")?.parse()?,
                    },
                    requested: field("requested")?.parse()?,
                    applied,
                    after: field("after")?.parse()?,
                    defence: field("defence")?.parse()?,
                    armor: field("armor")?.parse()?,
                }
            }
            (false, 4) => ServerHealthChange::Heal {
                before: field("before")?.parse()?,
                after: field("after")?.parse()?,
            },
            _ => return Err("step=armor unexpected server vitals receipt fields".into()),
        };
        if changes.insert(revision, change).is_some() {
            return Err(format!("step=armor duplicate server vitals revision {revision}").into());
        }
    }
    Ok(changes)
}

type BearHit = (EntityRef, u32);

fn native_bites(changes: &BTreeMap<u64, ServerHealthChange>) -> Vec<BearHit> {
    changes
        .values()
        .filter_map(|change| match *change {
            ServerHealthChange::Bite {
                creature, applied, ..
            } => Some((creature, applied)),
            ServerHealthChange::Heal { .. } => None,
        })
        .collect()
}

struct BearAttribution {
    race: std::num::NonZeroU32,
    revision: u64,
    hits: Vec<BearHit>,
}

impl BearAttribution {
    fn take_wire_facts(&mut self, client: &mut DevClientSession) -> TestResult {
        let raw_deltas = client
            .session_mut()
            .raw_analyser_deltas()
            .ok_or("step=damage analyser frame retention is absent")?;
        for raw in raw_deltas {
            if raw.new_revision <= self.revision {
                continue;
            }
            if raw.base_revision != self.revision {
                return Err("step=damage gap in native analyser frames".into());
            }
            let facts = decode_attributed_analyser_facts(&raw.payload)
                .map_err(|error| format!("step=damage malformed analyser facts: {error:?}"))?;
            for attributed in facts {
                match attributed.fact {
                    AnalyserFact::DamageInput {
                        value,
                        element: DamageElement::Physical,
                        source: AnalyserDamageSource::Creature(Some(race)),
                    } if race == self.race => {
                        let attacker = attributed
                            .attacker
                            .ok_or("step=damage Bear attacker absent")?;
                        self.hits.push((attacker, value.get()));
                    }
                    AnalyserFact::Dropped(_) => {
                        return Err("step=damage native analyser discarded facts".into());
                    }
                    _ => {}
                }
            }
            self.revision = raw.new_revision;
        }
        Ok(())
    }

    fn proves_hits(
        &self,
        client: &DevClientSession,
        through_vitals: &[BearHit],
    ) -> TestResult<bool> {
        // The analyser can publish ahead of the vitals. Check any ahead-of-vitals
        // facts against their native receipts too, without requiring those vitals yet.
        let current;
        let expected = if self.hits.len() > through_vitals.len() {
            current = native_bites(&server_health_changes(client, u64::MAX)?);
            if self.hits.len() > current.len() {
                return Ok(false);
            }
            current.as_slice()
        } else {
            through_vitals
        };
        for (served, wanted) in self.hits.iter().zip(expected) {
            if served != wanted {
                return Err(format!(
                    "step=damage expected attributed hit {wanted:?}, served {served:?}"
                )
                .into());
            }
        }
        Ok(self.hits.len() >= through_vitals.len())
    }
}

async fn mode_attack(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    modes: FightModes,
    attribution: &mut BearAttribution,
) -> TestResult<bool> {
    if !client
        .selected_capabilities()
        .contains(&CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
    {
        return Err("step=damage attributed native combat analyser was not negotiated".into());
    }
    let (creature, before) = prepare_bear(client, world, spawns, modes).await?;
    // A nearby Bear can enter us into combat before the mode command. Observe
    // that independent transition before taking the command's frame watermark.
    // Fully blocked native bites can precede the first applied hit.
    let deadline = tokio::time::Instant::now() + BEAR_BITE_WAIT;
    verdict::Harness::global().bounded_wait(deadline, "C01 await Bear combat engagement");
    loop {
        let state = client
            .session_mut()
            .combat_state()
            .ok_or("step=mode combat state absent")?;
        if state.target.is_some() {
            return Err("step=mode combat target set before selection".into());
        }
        if state.in_fight {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=mode Bear did not enter combat before the mode command".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    let sequence = client.last_server_sequence();
    let reply = client.session_mut().set_fight_modes(&modes).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step=mode expected {modes:?}, served {reply:?}").into());
    }
    let mode_state = ActorCombatState {
        modes,
        target: None,
        in_fight: true,
    };
    client_row_c01::first_combat_delta(client, sequence, mode_state).await?;
    let starting_hp = client
        .actor_vitals()
        .ok_or("step=armor vitals absent")?
        .health;
    client.take_events();
    let held = ActorCombatState {
        target: Some(creature),
        ..mode_state
    };
    // Observe the Bear's bite while it can still attack from its initial health.
    let mut attacking = false;
    let mut deadline = tokio::time::Instant::now() + BEAR_BITE_WAIT;
    verdict::Harness::global().bounded_wait(deadline, "C01 exact incoming bite");
    let mut target_hp = before;
    let mut dealt = 0_u32;
    let mut received = 0_u32;
    let mut expected_bites = Vec::new();
    let mut hp = starting_hp;
    let mut recovered = 0_u32;
    let mut mitigated = false;
    loop {
        for event in client.take_events() {
            match event {
                SessionEvent::WorldSpatialEntities(delta) => {
                    if let Some(updated) = delta
                        .value
                        .update
                        .iter()
                        .find(|entry| entry.entity == creature)
                    {
                        target_hp = bear_health(updated.detail)?;
                    }
                }
                SessionEvent::ActorVitals(delta) => {
                    let changes = server_health_changes(client, delta.new_revision)?;
                    expected_bites = native_bites(&changes);
                    for (&revision, &change) in changes.range((
                        std::ops::Bound::Excluded(delta.base_revision),
                        std::ops::Bound::Included(delta.new_revision),
                    )) {
                        match change {
                            ServerHealthChange::Bite {
                                creature: source,
                                requested,
                                applied,
                                after,
                                defence,
                                armor,
                            } => {
                                // Baseline mitigation also runs in the vitals owner.
                                let after_armor = requested
                                    .checked_sub(defence)
                                    .and_then(|hit| hit.checked_sub(armor));
                                if source != creature
                                    || applied == 0
                                    || hp.checked_sub(applied) != Some(after)
                                    || !(1..=25).contains(&requested)
                                    || after_armor.is_none_or(|remaining| applied > remaining)
                                {
                                    return Err(format!(
                                        "step=armor invalid server bite revision {revision}: {hp}->{after}, damage={applied}, raw={requested}, defence={defence}, armor={armor}"
                                    )
                                    .into());
                                }
                                hp = after;
                                received += applied;
                                mitigated |= defence > 0 || armor > 0;
                            }
                            ServerHealthChange::Heal { before, after } => {
                                if before != hp || after <= before || after > delta.value.max_health
                                {
                                    return Err(format!(
                                        "step=armor invalid server recovery revision {revision}: expected base {hp}, server {before}->{after}"
                                    )
                                    .into());
                                }
                                hp = after;
                                recovered += after - before;
                            }
                        }
                    }
                    if delta.value.health != hp {
                        return Err(format!(
                            "step=armor vitals revisions {}..={} reported health {}, committed health {hp}",
                            delta.base_revision, delta.new_revision, delta.value.health
                        )
                        .into());
                    }
                }
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    for fact in delta.value {
                        match fact.fact {
                            AnalyserFact::Impact(AnalyserImpact::Damage {
                                value,
                                element: DamageElement::Physical,
                            }) => {
                                dealt = dealt
                                    .checked_add(value.get())
                                    .ok_or("outgoing hit sum overflow")?;
                            }
                            AnalyserFact::DamageInput {
                                element: DamageElement::Physical,
                                source: AnalyserDamageSource::Creature(Some(source)),
                                ..
                            } if source == attribution.race && fact.attacker == Some(creature) => {}
                            AnalyserFact::Impact(AnalyserImpact::Damage { .. })
                            | AnalyserFact::DamageInput { .. }
                            | AnalyserFact::Dropped(_) => {
                                return Err(format!(
                                    "step=damage unexpected native fact: {fact:?}"
                                )
                                .into());
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        attribution.take_wire_facts(client)?;
        let matched_bites = received > 0 && attribution.proves_hits(client, &expected_bites)?;
        if !attacking {
            if dealt != 0 || target_hp != before {
                return Err("step=damage Bear lost health before attack selection".into());
            }
            if matched_bites {
                let sequence = client.last_server_sequence();
                let selected = client.session_mut().attack_target(Some(&creature)).await?;
                if selected.status != CommandStatus::Accepted
                    || selected.disposition != AttackIntentDisposition::Ok
                {
                    return Err(format!(
                        "step=attack exact target selection refused: {selected:?}"
                    )
                    .into());
                }
                client_row_c01::first_combat_delta(client, sequence, held).await?;
                attacking = true;
                deadline = tokio::time::Instant::now() + Duration::from_secs(35);
                verdict::Harness::global().bounded_wait(deadline, "C01 exact outgoing swing");
            }
        } else if matched_bites && dealt > 0 && before.checked_sub(dealt) == Some(target_hp) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=damage bear={before}->{target_hp} dealt={dealt} incoming={received} expected_hits={} attributed_hits={}",
                expected_bites.len(), attribution.hits.len()
            ).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    if client.session_mut().combat_state()
        != Some(&ActorCombatState {
            modes,
            target: Some(creature),
            in_fight: true,
        })
    {
        return Err("step=damage exact in-fight state missing".into());
    }
    evidence(&format!(
        "C01_DAMAGE bear={before}->{target_hp} dealt={dealt} player={starting_hp}->{hp} received={received} recovered={recovered} mitigated={mitigated}"
    ));
    chase_or_stand(client, world, creature, modes.chase).await?;
    let sequence = client.last_server_sequence();
    let cleared = client.session_mut().attack_target(None).await?;
    if cleared.status != CommandStatus::Accepted
        || cleared.disposition != AttackIntentDisposition::Ok
    {
        return Err(format!("step=disengage incorrect clear: {cleared:?}").into());
    }
    client_row_c01::first_combat_delta(
        client,
        sequence,
        ActorCombatState {
            modes,
            target: None,
            in_fight: true,
        },
    )
    .await?;
    Ok(mitigated)
}

/// Establish distance from the held target, then watch the player's position
/// with no further client step. CHASE must close the distance and STAND stays put.
async fn chase_or_stand(
    client: &mut DevClientSession,
    world: &BundleWorld,
    creature: oteryn_dev_client::EntityRef,
    chase: ChaseMode,
) -> TestResult {
    let at = |client: &DevClientSession| -> TestResult<TilePos> {
        let entry = client
            .world_entities()
            .and_then(|entities| entities.get(&creature))
            .ok_or("step=chase observed=target-vanished")?;
        tile(entry.position)
    };
    let gap = |a: TilePos, b: TilePos| {
        if a.floor == b.floor {
            a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
        } else {
            u16::MAX
        }
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    verdict::Harness::global().bounded_wait(deadline, "C01 establish actual chase separation");
    let left = loop {
        let here = tile(client.world_spatial().actor_position)?;
        let before = at(client)?;
        let away = route(world, here, |tile| {
            tile.floor == before.floor && gap(tile, before) == 5
        })
        .ok_or("step=chase observed=no-route-away-from-target")?;
        walk(client, world, &away).await.map_err(|error| {
            verdict::record_error(verdict::IndexedError::as_error(&error));
            verdict::context(format!("step=chase observed=step-away:{error}"), error)
        })?;
        let left = tile(client.world_spatial().actor_position)?;
        let after = at(client)?;
        if left.floor == after.floor && gap(left, after) >= 3 {
            break left;
        }
        if before == after || tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=chase failed to establish actual separation at {left:?} from {after:?}"
            )
            .into());
        }
        // The exact Bear moved during the walk. Plan a route from its new
        // observed cell before starting the no-input observation.
    };
    let deadline = tokio::time::Instant::now()
        + Duration::from_secs(if chase == ChaseMode::Chase { 20 } else { 6 });
    verdict::Harness::global().bounded_wait(deadline, "C01 observe chase movement");
    let mut moved = false;
    while tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
        let now = tile(client.world_spatial().actor_position)?;
        moved |= now != left;
        if chase == ChaseMode::Chase && moved && gap(now, at(client)?) <= 1 {
            return Ok(());
        }
    }
    match chase {
        ChaseMode::Stand if !moved => Ok(()),
        ChaseMode::Stand => Err(format!(
            "step=stand observed=player-moved-from-{left:?} need=no-server-step"
        )
        .into()),
        _ => Err(format!(
            "step=chase observed=moved-{moved}-from-{left:?} need=server-steps-back-next-to-target"
        )
        .into()),
    }
}

fn inventory_signature(client: &DevClientSession) -> TestResult<Vec<(u32, u32)>> {
    let mut values: Vec<_> = client
        .inventory()
        .ok_or("step=inventory observed=missing")?
        .entries
        .iter()
        .map(|entry| (entry.item_definition_ref.get(), entry.count.get()))
        .collect();
    values.sort_unstable();
    Ok(values)
}

async fn fixture_logout(client: &mut DevClientSession, step: &str) -> TestResult {
    use oteryn_protocol_oteryn::logout::LogoutResult;

    let position = client.world_spatial().actor_position;
    let vitals = client.actor_vitals().copied();
    let combat = client.session_mut().combat_state().copied();
    let inventory = client.inventory().cloned();
    let unchanged = |client: &mut DevClientSession| {
        client.world_spatial().actor_position == position
            && client.actor_vitals().copied() == vitals
            && client.session_mut().combat_state().copied() == combat
            && client.inventory() == inventory.as_ref()
    };
    let busy = |reply: &oteryn_dev_client::native_session::LogoutOutcome| {
        reply.status == CommandStatus::Rejected && reply.result == Some(LogoutResult::Busy)
    };
    let mut retry = false;
    let reply = harness_support::retry_busy(step, busy, async || {
        if retry {
            client.service_liveness(Duration::from_millis(250)).await?;
            if !unchanged(client) {
                return Err(format!("{step}: state changed after Busy").into());
            }
        }
        let sequence = client.last_server_sequence();
        let reply = client.session_mut().logout().await?;
        retry = busy(&reply);
        Ok(harness_support::RetryAttempt {
            reply,
            state_unchanged: sequence.checked_add(1) == Some(reply.result_server_sequence)
                && unchanged(client),
            server_ts: reply.result_server_sequence,
        })
    })
    .await?;
    if reply.result != Some(LogoutResult::Accepted) || reply.status != CommandStatus::Accepted {
        return Err(format!("{step}: logout refused {reply:?}").into());
    }
    Ok(())
}

async fn approach_sam(
    client: &mut DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
) -> TestResult<oteryn_dev_client::EntityRef> {
    use oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES;

    // Sam's native movement profile has a two-tile wander radius. Start close
    // enough to the authored cell to keep him in talk range over that radius.
    const WANDER: u16 = 2;
    let sam = npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.sam")
        .ok_or("step=sam-route authored Sam placement absent")?;
    let from = tile(client.world_spatial().actor_position)?;
    let walkable = route(world, from, |at| {
        sam.placements
            .iter()
            .any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) == 1)
    })
    .ok_or_else(|| {
        format!(
            "step=sam-route no walk from {from:?} to {:?}",
            sam.placements
        )
    })?;
    evidence(&format!(
        "C01_SAM_ROUTE state=walking steps={}",
        walkable.len()
    ));
    walk(client, world, &walkable).await?;

    let here = client.world_spatial().actor_position;
    let entities = client
        .world_entities()
        .ok_or("step=sam-route visibility absent")?;
    let mut candidates = entities.iter().filter(|entry| {
        entry.kind == EntityKind::Npc
            && entry
                .display_name
                .is_some_and(|name| name.as_str() == Ok("Sam"))
            && entry.position.floor == here.floor
            && entry
                .position
                .x
                .abs_diff(here.x)
                .max(entry.position.y.abs_diff(here.y))
                <= TALK_RANGE_TILES
            && tile(entry.position).is_ok_and(|at| {
                sam.placements.iter().any(|p| {
                    p.floor == at.floor && p.x.abs_diff(at.x).max(p.y.abs_diff(at.y)) <= WANDER
                })
            })
    });
    let actor = candidates
        .next()
        .ok_or("step=sam-route Sam absent in authored talk range")?
        .entity;
    if candidates.next().is_some() {
        return Err("step=sam-route ambiguous Sam actors".into());
    }
    harness_support::exact_visible_actor(entities.iter(), actor, "Sam")?;
    Ok(actor)
}

async fn sam_trade_window(
    client: &mut DevClientSession,
    sam: oteryn_dev_client::EntityRef,
) -> TestResult<oteryn_protocol_oteryn::npc_service::NpcTradeWindow> {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as wire;

    let greeting = tokio::time::timeout(
        Duration::from_secs(15),
        client_row_e01::talk(client, sam, "hi", None),
    )
    .await??;
    if greeting.open.map(|(actor, _)| actor) != Some(sam) {
        return Err("step=sam-route Sam did not open the conversation".into());
    }
    evidence("C01_SAM_ROUTE state=greeted actor=Sam");
    // The trade keyword publishes the window. Its accepted reply does not
    // promise a second conversation update.
    let trade = async {
        tokio::time::sleep(Duration::from_millis(260)).await;
        let disposition = npc_shop::talk(
            client.session_mut(),
            &wire::NpcTalkIntent {
                npc_actor: sam,
                text: "trade".into(),
            },
        )
        .await?;
        if disposition != wire::NpcIntentDisposition::Ok {
            return Err(format!("step=sam-trade talk refused: {disposition:?}").into());
        }
        Ok::<_, Box<dyn std::error::Error>>(
            client
                .session_mut()
                .read_gated_delta(wire::STATE_DOMAIN_NPC_TRADE_WINDOW, 1)
                .await?,
        )
    };
    let frame = tokio::time::timeout(Duration::from_secs(15), trade).await??;
    let details = client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1);
    let window = wire::decode_npc_trade_window_for(&frame.payload, details)
        .map_err(|error| format!("step=sam-trade bad window: {error:?}"))?;
    let (actor, _) = window.open.ok_or("step=sam-trade Sam window closed")?;
    if actor != sam {
        return Err("step=sam-trade window belongs to a different actor".into());
    }
    evidence("C01_SAM_ROUTE arrival=walk greeting=Sam window=Sam");
    Ok(window)
}

async fn acquire_from_sam(
    client: &mut DevClientSession,
    window: &oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
    item: std::num::NonZeroU32,
    price: u32,
) -> TestResult {
    use oteryn_dev_client::client_runtime::npc_shop;
    use oteryn_protocol_oteryn::npc_service as wire;

    let (sam, revision) = window.open.ok_or("step=sam-trade Sam window closed")?;
    let (index, offer) = window
        .offers
        .iter()
        .enumerate()
        .find(|(_, offer)| {
            offer.side == wire::NpcTradeSide::Buy && offer.item_definition_ref == item.get()
        })
        .ok_or("step=sam-trade required offer absent")?;
    if offer.unit_price != price || offer.count != 1 {
        return Err(format!("step=sam-trade unexpected offer for {item}: {offer:?}").into());
    }
    if full_e2ef7::units(client, item) != 0 {
        return Err(
            format!("step=sam-trade dedicated buyer already holds definition {item}").into(),
        );
    }
    let balance = full_e2ef7::player_gold(client).await?;
    let reply = npc_shop::buy(
        client.session_mut(),
        &wire::NpcTradeIntent {
            npc_actor: sam,
            catalogue_revision: revision,
            offer_index: u32::try_from(index)?,
            side: wire::NpcTradeSide::Buy,
            quantity: 1,
            expected_unit_price: price,
        },
    )
    .await?;
    if reply != wire::NpcIntentDisposition::Ok {
        return Err(format!("step=sam-trade purchase refused for {item}: {reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while full_e2ef7::units(client, item) == 0 {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=sam-trade no inventory credit for {item}").into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
    let remaining = full_e2ef7::player_gold(client).await?;
    if full_e2ef7::units(client, item) != 1
        || balance.checked_sub(u64::from(price)) != Some(remaining)
    {
        return Err(format!("step=sam-trade expected one item {item} and {price} gold debit, balance {balance}->{remaining}").into());
    }
    evidence(&format!(
        "C01_SAM_ROUTE state=purchased definition={item} price={price}"
    ));
    Ok(())
}

struct CreatureSite {
    key: &'static str,
    name: &'static str,
    position: TilePos,
}

const BEAR: CreatureSite = CreatureSite {
    key: "oteryn:creature.bear",
    name: "Bear",
    position: TilePos {
        x: 32336,
        y: 32076,
        floor: -7,
    },
};
const RAT: CreatureSite = CreatureSite {
    key: "oteryn:creature.rat",
    name: "Rat",
    position: TilePos {
        x: 32299,
        y: 32052,
        floor: -7,
    },
};

fn adjacent_creature_at_site(
    client: &DevClientSession,
    creature: &CreatureSite,
) -> TestResult<Option<TilePos>> {
    let Ok(id) = target(client, creature.name) else {
        return Ok(None);
    };
    let entities = client
        .world_entities()
        .ok_or("step=creature-route visibility absent")?;
    let actor = harness_support::exact_visible_actor(entities.iter(), id, creature.name)?;
    let at = tile(actor.position)?;
    let site = creature.position;
    Ok(
        (at.floor == site.floor && at.x.abs_diff(site.x).max(at.y.abs_diff(site.y)) <= 8)
            .then_some(at),
    )
}

async fn approach_creature(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &CreatureSite,
) -> TestResult {
    let site = creature.position;
    let name = creature.name;
    let point = spawns
        .sources
        .iter()
        .find_map(|source| {
            if source.floor != site.floor {
                return None;
            }
            source.points.iter().find(|point| {
                point.x == site.x
                    && point.y == site.y
                    && spawns
                        .creatures
                        .get(point.creature as usize)
                        .is_some_and(|entry| entry.key == creature.key)
            })
        })
        .ok_or_else(|| format!("step=creature-route authored {name} placement is missing"))?;
    if adjacent_creature_at_site(client, creature)?.is_some() {
        return Ok(());
    }
    let near_site = |at: TilePos| {
        at.floor == site.floor
            // Keep the authored spawn cell free during the respawn, with a
            // clear cardinal approach to the new actor.
            && u32::from(at.x.abs_diff(site.x)) + u32::from(at.y.abs_diff(site.y)) == 1
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
    };
    let from = tile(client.world_spatial().actor_position)?;
    let path = route(world, from, near_site)
        .ok_or_else(|| format!("step=creature-route authored {name} placement is unreachable"))?;
    if !path.is_empty() {
        evidence(&format!(
            "C01_CREATURE_ROUTE name={name} state=walking steps={} site={site:?}",
            path.len()
        ));
    }
    for direction in path {
        if adjacent_creature_at_site(client, creature)?.is_some() {
            return Ok(());
        }
        let before = client.world_spatial().actor_position;
        let expected = destination(world, tile(before)?, direction)
            .ok_or("step=creature-route map landing absent")?;
        let reply = client.step_retrying(direction).await?;
        let after = client.world_spatial().actor_position;
        let moved = reply.disposition == StepDisposition::Moved
            && reply.world_spatial_delta.is_some()
            && tile(after)? == expected;
        // The approaching creature can enter the planned landing on any
        // step. A refused move proves arrival only if the exact visible
        // actor occupies that cell and the player stayed still.
        let blocked_by_actor = reply.disposition == StepDisposition::Blocked
            && reply.world_spatial_delta.is_none()
            && after == before
            && adjacent_creature_at_site(client, creature)? == Some(expected);
        if reply.status != CommandStatus::Accepted || (!moved && !blocked_by_actor) {
            return Err(format!(
                "step=creature-route {direction:?} from {before:?} to {expected:?} served {after:?}: {reply:?}"
            )
            .into());
        }
        verdict::Harness::global().progress("C01 creature walk");
        client.take_events();
        if blocked_by_actor {
            evidence(&format!(
                "C01_CREATURE_ROUTE name={name} state=adjacent blocked_step_sequence={}",
                reply.result_server_sequence
            ));
            return Ok(());
        }
    }

    let deadline = tokio::time::Instant::now()
        + Duration::from_millis(u64::from(point.respawn_ms))
        + Duration::from_secs(35);
    verdict::Harness::global()
        .bounded_wait(deadline, "C01 observe live creature at authored placement");
    loop {
        if adjacent_creature_at_site(client, creature)?.is_some() {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=creature-route no adjacent live {name} before the authored respawn deadline"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}
// Admitted native profiles in content/creatures/definitions/spell-native-profiles.json.
const BEAR_HEALTH: u32 = 80;
const BEAR_FLEE_HEALTH: u32 = 15;
const BEAR_BITE_WAIT: Duration = Duration::from_secs(120);
const RAT_XP: u64 = 5;

async fn inspect_creature_damage(
    client: &DevClientSession,
    creature: oteryn_dev_client::EntityRef,
) -> TestResult<(u64, [u8; 16])> {
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let identity = uuid_text(&creature.identity).replace('-', "");
    let inspection = request_fixture_control(
        session,
        "--inspect-damage",
        format!("{identity} {}", creature.generation),
    )
    .await?;
    let fields: Vec<_> = inspection.split_ascii_whitespace().collect();
    let ["damage", total, corpse_identity] = fields.as_slice() else {
        return Err(format!("step=damage unexpected inspection {inspection:?}").into());
    };
    let corpse_identity = crate::node::operator_files::hex_bytes::<16>(corpse_identity)
        .map_err(|_| "step=damage malformed corpse ID")?;
    Ok((total.parse()?, corpse_identity))
}

async fn settled_bear_health(
    client: &mut DevClientSession,
    bear: oteryn_dev_client::EntityRef,
) -> TestResult<u32> {
    // A cleared target can still have an outgoing health publication from
    // the previous swing. Use the damage owner's total to settle that view.
    let (total, _) = inspect_creature_damage(client, bear).await?;
    let expected = BEAR_HEALTH
        .checked_sub(u32::try_from(total)?)
        .filter(|health| *health > 0)
        .ok_or("step=damage Bear has no remaining health in the owner ledger")?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    verdict::Harness::global().bounded_wait(deadline, "C01 settle the previous Bear swing");
    loop {
        let entities = client
            .world_entities()
            .ok_or("step=attack visibility absent")?;
        let state = harness_support::exact_visible_actor(entities.iter(), bear, BEAR.name)?;
        if bear_health(state.detail)? == expected {
            return Ok(expected);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(
                format!("step=damage exact Bear view did not settle at {expected} HP").into(),
            );
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

async fn prepare_bear(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    next: FightModes,
) -> TestResult<(oteryn_dev_client::EntityRef, u32)> {
    let bear = target(client, BEAR.name)?;
    let health = settled_bear_health(client, bear).await?;
    // Leave enough health above the authored flee threshold for the next
    // melee proof and movement check.
    if health > BEAR_FLEE_HEALTH + 25 {
        return Ok((bear, health));
    }
    retire_bear(client, bear, next).await?;
    approach_creature(client, world, spawns, &BEAR).await?;
    let fresh = target(client, BEAR.name)?;
    if fresh == bear || settled_bear_health(client, fresh).await? != BEAR_HEALTH {
        return Err(
            "step=bear-respawn expected a new healthy actor at the authored placement".into(),
        );
    }
    evidence("C01_BEAR_RESPAWN state=new-healthy-actor");
    Ok((fresh, BEAR_HEALTH))
}

async fn retire_bear(
    client: &mut DevClientSession,
    bear: oteryn_dev_client::EntityRef,
    next: FightModes,
) -> TestResult {
    let (_, corpse_identity) = inspect_creature_damage(client, bear).await?;
    let prior = *client
        .session_mut()
        .combat_state()
        .ok_or("step=bear-respawn combat state absent")?;
    if prior.target.is_some() || !prior.in_fight {
        return Err("step=bear-respawn expected cleared in-fight state".into());
    }
    let modes = FightModes {
        fight_mode: if next.fight_mode == FightMode::Offensive && next.chase == ChaseMode::Chase {
            FightMode::Balanced
        } else {
            FightMode::Offensive
        },
        chase: ChaseMode::Chase,
        secure: true,
    };
    let disengaged = ActorCombatState { modes, ..prior };
    if prior.modes != modes {
        let sequence = client.last_server_sequence();
        let reply = client.session_mut().set_fight_modes(&modes).await?;
        if reply.status != CommandStatus::Accepted
            || reply.disposition != AttackIntentDisposition::Ok
        {
            return Err(format!("step=bear-respawn hunting modes refused: {reply:?}").into());
        }
        client_row_c01::first_combat_delta(client, sequence, disengaged).await?;
    }
    let sequence = client.last_server_sequence();
    let reply = client.session_mut().attack_target(Some(&bear)).await?;
    if reply.status != CommandStatus::Accepted || reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step=bear-respawn attack refused: {reply:?}").into());
    }
    client_row_c01::first_combat_delta(
        client,
        sequence,
        ActorCombatState {
            target: Some(bear),
            ..disengaged
        },
    )
    .await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    verdict::Harness::global().bounded_wait(deadline, "C01 wait for the exact Bear corpse");
    loop {
        let corpse_visible = client.world_entities().is_some_and(|entities| {
            entities.get(&bear).is_none()
                && entities.iter().any(|entry| {
                    entry.kind == EntityKind::Corpse && entry.entity.identity == corpse_identity
                })
        });
        if corpse_visible && client.session_mut().combat_state() == Some(&disengaged) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=bear-respawn the exact injured actor did not die".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

async fn kill_and_loot(client: &mut DevClientSession, gold_coin: u32) -> TestResult<bool> {
    let rat = target(client, RAT.name)?;
    let (_, corpse_identity) = inspect_creature_damage(client, rat).await?;
    let race = full_row_p05::race_reference(RAT.key)?;
    let xp_before = progress(client).await?;
    let mut expected_inventory = full_row_w19a::quantities(client)?;
    client.take_events();
    let attacked = client.session_mut().attack_target(Some(&rat)).await?;
    if attacked.status != CommandStatus::Accepted
        || attacked.disposition != AttackIntentDisposition::Ok
    {
        return Err(format!("step=kill-attack refused {attacked:?}").into());
    }

    let mut kills = 0;
    let mut xp = None;
    let mut loot = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    verdict::Harness::global().bounded_wait(deadline, "C01 exact kill credit and corpse");
    let corpse = loop {
        for event in client.take_events() {
            let facts = match event {
                SessionEvent::AnalyserFacts(delta) => delta.value,
                SessionEvent::AnalyserAttributedFacts(delta) => {
                    delta.value.into_iter().map(|fact| fact.fact).collect()
                }
                _ => continue,
            };
            for fact in facts {
                match fact {
                    AnalyserFact::Kill { race: Some(served) } if served == race && kills == 0 => {
                        kills += 1
                    }
                    AnalyserFact::Experience {
                        raw: RAT_XP,
                        gained,
                    } if gained > 0 && xp.is_none() => xp = Some(gained),
                    AnalyserFact::KillLoot {
                        race: Some(served),
                        corpse_items,
                        gold,
                    } if served == race && loot.is_none() && !corpse_items.is_empty() => {
                        let mut items = BTreeMap::new();
                        for item in corpse_items {
                            if items
                                .insert(item.item_type.get(), u64::from(item.count.get()))
                                .is_some()
                            {
                                return Err("step=corpse-loot duplicate committed item type".into());
                            }
                        }
                        if gold != items.get(&gold_coin).copied().unwrap_or(0) {
                            return Err(
                                "step=corpse-loot committed gold differs from coin count".into()
                            );
                        }
                        loot = Some(items);
                    }
                    AnalyserFact::Kill { .. }
                    | AnalyserFact::Experience { .. }
                    | AnalyserFact::KillLoot { .. }
                    | AnalyserFact::Dropped(_) => {
                        return Err(
                            format!("step=kill-credit wrong or duplicate fact: {fact:?}").into(),
                        );
                    }
                    _ => {}
                }
            }
        }
        if kills == 1
            && xp.is_some()
            && let Some(corpse) = client.world_entities().and_then(|entities| {
                (entities.get(&rat).is_none()).then_some(())?;
                entities
                    .iter()
                    .find(|entry| {
                        entry.kind == EntityKind::Corpse && entry.entity.identity == corpse_identity
                    })
                    .copied()
            })
        {
            break corpse;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step=kill-credit expected one exact Rat corpse and {RAT_XP} base XP; kills={kills} xp={xp:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    let (EntityDetail::Object {
        item_handle: Some(handle),
        ..
    }
    | EntityDetail::ObjectWithAppearance {
        item_handle: Some(handle),
        ..
    }) = corpse.detail
    else {
        return Err("step=corpse-loot exact Rat corpse has no usable handle".into());
    };
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("step=corpse-loot USE refused {used:?}").into());
    }

    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let entries = loop {
        if let Some(view) = client
            .open_container()
            .filter(|view| view.container_handle == Some(handle))
        {
            break view.entries.clone();
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step=corpse-loot exact open-container delta missing".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    };
    let mut observed = BTreeMap::new();
    for entry in &entries {
        *observed
            .entry(entry.item_definition_ref.get())
            .or_insert(0_u64) += u64::from(entry.count.get());
    }
    // The native analyser emits no KillLoot fact for an empty committed roll.
    let loot = loot.unwrap_or_default();
    if loot != observed {
        return Err(format!(
            "step=corpse-loot committed loot {loot:?}, served corpse {observed:?}"
        )
        .into());
    }
    let donor_ranges = full_row_w22a::rat_ranges()?;
    for (&item, &count) in &loot {
        if !donor_ranges
            .get(&item)
            .is_some_and(|&(min, max)| (u64::from(min)..=u64::from(max)).contains(&count))
        {
            return Err(
                format!("step=corpse-loot unexpected native Rat item {item} x{count}").into(),
            );
        }
    }
    for (item, count) in loot {
        *expected_inventory.entry(item).or_insert(0) += count;
    }
    full_row_w22a::move_loot(client, &entries).await?;
    if full_row_w19a::quantities(client)? != expected_inventory
        || client
            .open_container()
            .is_none_or(|view| view.container_handle != Some(handle) || !view.entries.is_empty())
    {
        return Err(
            "step=corpse-loot exact inventory credit or corpse removal differs from committed loot"
                .into(),
        );
    }
    let actual_xp = progress(client).await?;
    if xp_before.0.checked_add(xp.ok_or("kill XP credit missing")?) != Some(actual_xp.0) {
        return Err(format!(
            "step=kill-xp expected {:?}+{xp:?}, served {actual_xp:?}",
            xp_before.0
        )
        .into());
    }
    evidence(&format!(
        "C01_RAT_KILL xp={}->{} earned={xp:?} committed_loot={observed:?}",
        xp_before.0, actual_xp.0
    ));
    Ok(!entries.is_empty())
}

async fn equip_weapon_or_armor(
    client: &mut DevClientSession,
    reference: std::num::NonZeroU32,
    slot: EquipmentSlot,
) -> TestResult {
    if client.inventory().is_none_or(|inventory| {
        !inventory
            .entries
            .iter()
            .any(|entry| entry.item_definition_ref == reference)
    }) {
        return Err(
            format!("step=equipment definition={reference} is absent from the backpack").into(),
        );
    }
    let outcome = client
        .session_mut()
        .equip_item_definition(reference)
        .await?;
    if outcome.status != CommandStatus::Accepted || outcome.outcome != ItemMoveOutcome::Moved {
        return Err(format!(
            "step=equipment definition={reference} slot={slot:?} expected Moved, served {outcome:?}"
        )
        .into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if client.inventory().is_some_and(|inventory| {
            inventory
                .equipment
                .iter()
                .any(|entry| entry.slot == slot && entry.item.item_definition_ref == reference)
        }) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "step=equipment definition={reference} slot={slot:?} exact delta absent"
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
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
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_C01_ACCOUNT").await?;
    let (accounts, characters) = dedicated.replace_slot(clients, 1)?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let mut client = connect_world(clients, 0xc1)
        .await
        .map_err(|error| admission_error("initial-admission", error))?;
    let mut attribution = BearAttribution {
        race: full_row_p05::race_reference(BEAR.key)?,
        revision: client
            .session_mut()
            .retain_analyser_replay()
            .ok_or("step=damage analyser snapshot absent")?,
        hits: Vec::new(),
    };
    let definitions = provisioning::item_index()?;
    let sam = approach_sam(&mut client, world, &metadata.npcs).await?;
    // Authored Sam SellToPlayer offers in content/services/trade/trade-00000-00323.json.
    let prices = [5, 200, 430];
    let funds = full_e2ef7::player_gold(&mut client).await?;
    let shortfall = prices
        .into_iter()
        .map(u64::from)
        .sum::<u64>()
        .saturating_sub(funds);
    if shortfall > 0 {
        // Only currency is prepared. The live shop must sell both equipment
        // definitions, and the row verifies each purchase's exact debit.
        let platinum = shortfall.div_ceil(100);
        character_prep::grant_item(&client, 3035, u32::try_from(platinum)?).await?;
        // The resource query reads the current durable inventory under the
        // same session's fence, including the committed qualification grant.
        let actual = full_e2ef7::player_gold(&mut client).await?;
        if funds.checked_add(platinum * 100) != Some(actual) {
            return Err(format!(
                "step=sam-funding expected {funds} + {platinum} platinum, served {actual}"
            )
            .into());
        }
    }
    let window = sam_trade_window(&mut client, sam).await?;
    for ((id, slot), price) in MELEE_KIT.into_iter().chain([MORNING_STAR]).zip(prices) {
        let reference = provisioning::item_reference(&definitions, id)?;
        acquire_from_sam(&mut client, &window, reference, price).await?;
        equip_weapon_or_armor(&mut client, reference, slot).await?;
    }
    row.pass(
        "sam-route",
        "real walks, greetings and exact purchases at authored Sam",
    );
    let mut saw_mitigation = false;
    for (name, fight) in [
        ("offensive", FightMode::Offensive),
        ("balanced", FightMode::Balanced),
        ("defensive", FightMode::Defensive),
    ] {
        for (suffix, chase) in [("stand", ChaseMode::Stand), ("chase", ChaseMode::Chase)] {
            approach_creature(&mut client, world, &metadata.spawns, &BEAR)
                .await
                .map_err(|error| {
                    verdict::record_error(verdict::IndexedError::as_error(&error));
                    verdict::context(
                        format!("step={name}-{suffix} observed={error} need=walk-to-live-bear"),
                        error,
                    )
                })?;
            let observed = mode_attack(
                &mut client,
                world,
                &metadata.spawns,
                FightModes {
                    fight_mode: fight,
                    chase,
                    secure: true,
                },
                &mut attribution,
            )
            .await?;
            saw_mitigation |= observed;
            let case = CASES
                .iter()
                .copied()
                .find(|case| *case == format!("{name}-{suffix}"))
                .ok_or("mode case registry")?;
            row.pass(
                case,
                format!("exact-combat-state-and-damage mitigated={observed}"),
            );
        }
    }
    if !saw_mitigation {
        return Err("step=armor-defence no receipt proved a reduced Bear hit".into());
    }
    row.pass(
        "armor-defence",
        "server bite receipt and exact health delta prove mitigation",
    );
    let me = own(&client)?;
    let before_vitals = *client
        .actor_vitals()
        .ok_or("step=refusal observed=no-vitals")?;
    let refused = client.session_mut().attack_target(Some(&me)).await?;
    if refused.disposition != AttackIntentDisposition::TargetNotACreature
        || client.actor_vitals() != Some(&before_vitals)
        || client
            .session_mut()
            .combat_state()
            .is_some_and(|state| state.target.is_some())
    {
        return Err(format!(
            "step=refusal observed={refused:?}/state={:?} need=TargetNotACreature-inert",
            client.session_mut().combat_state()
        )
        .into());
    }
    let (club, slot) = MELEE_KIT[0];
    let club = provisioning::item_reference(&definitions, club)?;
    equip_weapon_or_armor(&mut client, club, slot).await?;
    let before_xp = progress(&mut client).await?;
    let gold_coin = provisioning::item_reference(&definitions, 3031)?.get();
    let mut looted = false;
    for _ in 0..4 {
        approach_creature(&mut client, world, &metadata.spawns, &RAT).await?;
        if kill_and_loot(&mut client, gold_coin).await? {
            looted = true;
            break;
        }
    }
    let after_xp = progress(&mut client).await?;
    let after_loot = inventory_signature(&client)?;
    row.pass(
        "kill-xp",
        format!("xp={}->{},level={}", before_xp.0, after_xp.0, after_xp.1),
    );
    if !looted {
        return Err("step=corpse-loot four verified empty Rat rolls".into());
    }
    row.pass(
        "corpse-loot",
        "committed Rat loot exactly matches corpse and backpack deltas",
    );
    let clear = client.session_mut().attack_target(None).await?;
    if clear.disposition != AttackIntentDisposition::Ok
        || client
            .session_mut()
            .combat_state()
            .is_none_or(|state| state.target.is_some())
    {
        return Err(format!("step=disengage observed={clear:?} need=cleared-combat-state").into());
    }
    row.pass(
        "monster-target-follow-disengage",
        "target-selected-chase-exercised-and-cleared",
    );
    let safe = route(world, tile(client.world_spatial().actor_position)?, |at| {
        is_logout_rest_tile(world, at)
    })
    .ok_or("step=relog observed=no-reachable-protection-zone need=safe-combat-logout")?;
    evidence(&format!(
        "C01_LOGOUT_ROUTE state=walking steps={}",
        safe.len()
    ));
    walk(&mut client, world, &safe).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    verdict::Harness::global().bounded_wait(deadline, "C01 wait for combat state to settle");
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.target.is_some() || state.in_fight)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("step=relog target or in-fight state still set in protection zone".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    let old_session = client.join_snapshot().game_session_id;
    let (command_id, transport) = client.session_mut().begin_terminal_logout().await?;
    // The move's inventory and corpse deltas were required before this command.
    // No later inventory, container, quest, or NPC publication is expected.
    harness_support::drain_through_logout(transport, command_id, &[]).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xc2)
        .await
        .map_err(|error| admission_error("fresh-admission", error))?;
    let durable_xp = progress(&mut fresh).await?;
    let durable_loot = inventory_signature(&fresh)?;
    if fresh.join_snapshot().game_session_id == old_session
        || durable_xp != after_xp
        || durable_loot != after_loot
    {
        return Err(format!("step=relog observed=session/xp/loot-mismatch xp={after_xp:?}->{durable_xp:?} need=durable-state").into());
    }
    row.pass("relog-xp-loot", "fresh-session-identical-xp-and-loot");
    fixture_logout(&mut fresh, "C01 cleanup logout").await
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
    fn admission_gap_preserves_stage_and_error_source() -> TestResult {
        let source =
            "server closed the connection with E1200 (trace 01a2045f48737c4783bf7260050e72b6)";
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
        assert_ne!(
            provisioning::item_reference(&definitions, hand)?,
            provisioning::item_reference(&definitions, body)?
        );
        assert_eq!(hand_slot.semantic_key(), "WEAPON");
        assert_eq!(body_slot.semantic_key(), "TORSO");
        Ok(())
    }

    #[test]
    fn all_required_checks_are_distinct() {
        assert_eq!(
            CASES.iter().copied().collect::<BTreeSet<_>>().len(),
            CASES.len()
        );
    }
}
