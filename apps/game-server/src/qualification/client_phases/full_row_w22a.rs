//! W22a (monster base-loot chance and count), derived from the matrix, reaudit,
//! and the production `loot_plan` owner:
//!
//! 1. Walk from the provisioned character's saved position to an authored
//!    `oteryn:creature.rat`; expect every STEP reply to move by the compiled map.
//! 2. Send ATTACK_TARGET and expect acceptance, damage deltas, target removal,
//!    and a corpse projection. An empty roll cannot qualify pickup.
//! 3. Send USE for the corpse handle; expect a committed reply and an open-
//!    container delta. Assert every rolled definition belongs to the production
//!    rat table and every count is within that entry's admitted min..=max range.
//! 4. Send ITEM_MOVE for one rolled stack into the main backpack; expect MOVED
//!    plus conserving corpse and inventory deltas.
//! 5. Send the same ITEM_MOVE again; expect the stale-handle refusal and no
//!    inventory change (the negative path must not duplicate loot).
//! 6. Logout, make a fresh admission, and re-check that the picked definition's
//!    count and the character position are durable under a new game session.

use super::*;
use oteryn_dev_client::{
    DevClientSession, EntityDetail, EntityKind, ItemMoveDestination, SessionEvent,
};
use oteryn_protocol_oteryn::item_view::{ItemEntry, ItemMoveOutcome};
use std::collections::{BTreeMap, BTreeSet};

const ACTIONS: &[&str] = &[
    "walk-to-rat",
    "attack-and-death",
    "base-roll-bounds",
    "loot-pickup",
    "stale-move-refusal",
    "fresh-admission",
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

    fn pass(&mut self, action: &'static str, detail: impl std::fmt::Display) {
        if ACTIONS.contains(&action) && self.passed.insert(action) {
            evidence(&format!(
                "W22A_CHECK action={action} status=PASS observed={detail}"
            ));
        }
    }

    fn finish(self, result: TestResult) {
        let complete = ACTIONS.iter().all(|action| self.passed.contains(action));
        let error = result.as_ref().err().map(ToString::to_string);
        if let Some(error) = &error {
            evidence(&format!("W22A_GAP observed={error}"));
        }
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=W22a.full status={} seconds={:.3}{}",
            if result.is_ok() && complete { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64(),
            error
                .as_deref()
                .map(|error| format!(" evidence={}", evidence_token(error)))
                .unwrap_or_default(),
        ));
    }
}

fn evidence_token(error: &str) -> String {
    error
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || "-._:/".contains(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

fn rat_ranges() -> TestResult<BTreeMap<u32, (u32, u32)>> {
    let index = provisioning::item_index()?;
    [("oteryn:item.tibia.i3607", 1, 1), ("oteryn:item.tibia.i3031", 1, 4)]
        .into_iter()
        .map(|(key, min, max)| {
            let revision = index.revision(key).ok_or("step-3-rat-item-revision-missing")?;
            let reference = index
                .definition_ref("Item", key, revision)
                .ok_or("step-3-rat-item-reference-missing")?;
            Ok((reference.get(), (min, max)))
        })
        .collect()
}

pub(super) fn quantity(client: &DevClientSession, definition: u32) -> TestResult<u64> {
    Ok(client
        .inventory()
        .ok_or("inventory-snapshot-missing")?
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref.get() == definition)
        .map(|entry| u64::from(entry.count.get()))
        .sum())
}

fn combat_log_field<'a>(line: &'a str, field: &str) -> Option<&'a str> {
    line.split_whitespace().find_map(|word| word.strip_prefix(field))
}

fn last_aggression(log: &str, session: &str) -> Option<u64> {
    log.lines()
        .filter(|line| line.starts_with("QUALIFICATION_COMBAT_AGGRESSION "))
        .filter(|line| combat_log_field(line, "session=") == Some(session))
        .filter_map(|line| combat_log_field(line, "at_us=")?.parse().ok())
        .max()
}

pub(super) async fn assert_combat_lock_expiry(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult {
    let position = client.world_spatial().actor_position;
    let here = tile(position)?;
    let nearby_creature = client.world_entities().is_some_and(|entities| entities.iter().any(|entry| {
        entry.kind == EntityKind::Creature
            && entry.position.floor == position.floor
            && entry.position.x.abs_diff(position.x).max(entry.position.y.abs_diff(position.y)) <= 2
    }));
    if nearby_creature && !is_logout_rest_tile(world, here) {
        let path = route(world, here, |at| is_logout_rest_tile(world, at))
            .ok_or("Rat hunter has no reachable safe tile before idle")?;
        walk_rat_route(client, world, &path).await?;
        let safe = tile(client.world_spatial().actor_position)?;
        if !is_logout_rest_tile(world, safe) {
            return Err(format!("Rat hunter did not reach a safe idle tile: {safe:?}").into());
        }
        evidence(&format!("W22A_SAFE_IDLE tile={safe:?} server_sequence={}", client.last_server_sequence()));
    }
    let path = std::env::var_os("NODE_BOOT_ASSERTED_LOGOUT_LOG")
        .ok_or("missing live node log for combat deadline assertion")?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let beginning = tokio::fs::read_to_string(&path).await?;
    let aggression = last_aggression(&beginning, &session)
        .ok_or("missing server-timestamped aggression for Rat hunter")?;
    let expected = aggression + 60_000_000;
    let position = client.world_spatial().actor_position;
    let mut health = client.actor_vitals().ok_or("missing Rat hunter health before idle")?.health;
    let timeout = tokio::time::Instant::now() + Duration::from_secs(60);
    verdict::Harness::global().bounded_wait(timeout, "logout-combat-lock");
    while tokio::time::Instant::now() < timeout {
        let state = client.session_mut().combat_state().ok_or("missing idle combat state")?;
        if state.target.is_some() || client.world_spatial().actor_position != position {
            return Err("Rat hunter had a target or moved during the idle combat check".into());
        }
        for event in client.take_events() {
            if let Some(vitals) = event.actor_vitals() {
                if vitals.value.health < health {
                    return Err(format!("Rat hunter took damage during idle at sequence {}", vitals.server_sequence).into());
                }
                health = vitals.value.health;
            }
        }
        if !client.session_mut().combat_state().ok_or("missing idle combat state")?.in_fight {
            break;
        }
        client.service_liveness(Duration::from_millis(100)).await?;
    }
    let log = tokio::fs::read_to_string(path).await?;
    if last_aggression(&log, &session) != Some(aggression) {
        return Err("Rat hunter had another server aggression event during idle".into());
    }
    let mut latest = None;
    for line in log.lines().filter(|line| line.starts_with("QUALIFICATION_COMBAT_PUBLICATION ")) {
        if combat_log_field(line, "session=") != Some(session.as_str()) {
            continue;
        }
        let at = combat_log_field(line, "at_us=").ok_or("missing combat timestamp")?.parse::<u64>()?;
        if at < aggression {
            continue;
        }
        latest = Some(line);
        let in_fight = combat_log_field(line, "in_fight=");
        if in_fight == Some("false") || at >= expected {
            if in_fight == Some("false") && at == expected {
                evidence(&format!("W22A_COMBAT_EXPIRY last_aggression_us={aggression} expected_us={expected} {line}"));
                return Ok(());
            }
            evidence(&format!("W22A_COMBAT_DEADLINE_FAILURE last_aggression_us={aggression} expected_us={expected} {line}"));
            return Err(format!("BLOCKER-SERVER combat-lock deadline last_aggression_us={aggression} expected_us={expected} {line}").into());
        }
    }
    Err(format!("combat deadline lacks a server observation last_aggression_us={aggression} expected_us={expected} last_server_sequence={} latest={latest:?}", client.last_server_sequence()).into())
}

pub(super) async fn logout(client: &mut DevClientSession, url: &str) -> TestResult {
    client.take_events();
    super::harness_support::asserted_logout(client, url).await?;
    if let Some(event) = client.take_events().into_iter().find(|event| {
        matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::InventoryCapacity(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
        )
    }) {
        return Err(format!("step-6-unexpected-logout-delta={event:?}").into());
    }
    Ok(())
}

pub(super) async fn prepare_rat_hunter(clients: &SeamClients<'_>) -> TestResult<DevClientSession> {
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;

    const CLUB: u32 = 3270;
    // Tibia Global Club: 25.00 oz (capacity is expressed in centi-ounces).
    const CLUB_WEIGHT: u32 = 2_500;
    let index = provisioning::item_index()?;
    let key = "oteryn:item.tibia.i3270";
    let revision = index.revision(key).ok_or("Rat hunter club revision missing")?;
    let reference = index.definition_ref("Item", key, revision).ok_or("Rat hunter club definition missing")?;
    let mut client = connect_character(clients, 0xb1, 0).await?;
    if quantity(&client, reference.get())? != 0 {
        return Err("Rat hunter started with the fixture club".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let admission_capacity = loop {
        if let Some(capacity) = client.take_events().into_iter().find_map(|event| match event {
            SessionEvent::InventoryCapacity(delta) => Some(delta.value),
            _ => None,
        }) {
            break capacity;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("Rat hunter admission capacity missing before club grant".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    };
    let expected_capacity = InventoryCapacity {
        capacity: admission_capacity.capacity,
        free: admission_capacity.free.saturating_sub(CLUB_WEIGHT),
    };
    character_prep::grant_item(&client, CLUB, 1).await?;
    evidence("W22A_FIXTURE account=q_w22a purpose=kill-input item=3270 count=1");
    let observe_fixture = |events: Vec<SessionEvent>,
                           inventory_published: &mut bool,
                           capacity_published: &mut bool| -> TestResult {
        for event in events {
            match event {
                SessionEvent::Inventory(delta) => {
                    let mut club = delta.value.entries.iter()
                        .filter(|entry| entry.item_definition_ref == reference);
                    if *inventory_published || club.next().map(|entry| entry.count.get()) != Some(1) || club.next().is_some() {
                        return Err(format!("Unexpected club fixture inventory at sequence {}", delta.server_sequence).into());
                    }
                    *inventory_published = true;
                    evidence(&format!("W22A_FIXTURE purpose=club-inventory-publication server_sequence={}", delta.server_sequence));
                }
                SessionEvent::InventoryCapacity(delta) => {
                    if *capacity_published || delta.value != expected_capacity {
                        return Err(format!("Unexpected club fixture capacity at sequence {}: expected {expected_capacity:?}, got {:?}", delta.server_sequence, delta.value).into());
                    }
                    *capacity_published = true;
                    evidence(&format!("W22A_FIXTURE purpose=club-capacity-publication server_sequence={} free={}", delta.server_sequence, delta.value.free));
                }
                SessionEvent::OpenContainer(_) | SessionEvent::ContainerViews(_) => {
                    return Err(format!("Unexpected club fixture container event: {event:?}").into());
                }
                _ => {}
            }
        }
        Ok(())
    };
    // Control-socket grants commit externally. Their inventory is guaranteed on
    // fresh admission; validate any earlier publication and require the weight
    // update before sending the one setup logout request.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut inventory_published = false;
    let mut capacity_published = false;
    while !capacity_published {
        observe_fixture(client.take_events(), &mut inventory_published, &mut capacity_published)?;
        if capacity_published {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("Rat hunter club fixture capacity missing before logout".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    let session = client.join_snapshot().game_session_id;
    super::harness_support::asserted_logout(&mut client, clients.url).await?;
    observe_fixture(client.take_events(), &mut inventory_published, &mut capacity_published)?;
    drop(client);

    let mut client = connect_character(clients, 0xb2, 0).await?;
    let equipped = |client: &DevClientSession| {
        client.inventory().is_some_and(|inventory| {
            inventory.equipment.iter().any(|entry| {
                entry.slot == EquipmentSlot::RightHand && entry.item.item_definition_ref == reference
            })
        })
    };
    if client.join_snapshot().game_session_id == session
        || quantity(&client, reference.get())? != 1
        || equipped(&client)
    {
        return Err("Rat hunter fixture club was not carried by fresh admission".into());
    }
    let reply = client.session_mut().equip_item_definition(reference).await?;
    if reply.status != CommandStatus::Accepted || reply.outcome != ItemMoveOutcome::Moved {
        return Err(format!("Rat hunter club equip refused: {reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !equipped(&client) || quantity(&client, reference.get())? != 0 {
        if tokio::time::Instant::now() >= deadline {
            return Err("Rat hunter club did not move from backpack to right hand".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    Ok(client)
}

pub(super) async fn prepare_rat_attack(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, ChaseMode, FightMode, FightModes};

    let wanted = FightModes {
        fight_mode: FightMode::Offensive,
        chase: ChaseMode::Chase,
        secure: true,
    };
    let before = client
        .session_mut()
        .combat_state()
        .ok_or("step-2-missing-combat-state-before-mode-change")?
        .modes;
    if before == wanted {
        return Err("step-2-combat-modes-already-match".into());
    }
    let reply = client.session_mut().set_fight_modes(&wanted).await?;
    if reply.disposition != AttackIntentDisposition::Ok {
        return Err(format!("step-2-offensive-chase-mode-refused observed={reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while client
        .session_mut()
        .combat_state()
        .is_none_or(|state| state.modes != wanted)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step-2-offensive-chase-mode-missing observed={reply:?}").into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    Ok(())
}

pub(super) fn log_rat_attack(
    client: &DevClientSession,
    target: oteryn_dev_client::EntityRef,
    server_sequence: u64,
) {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;

    let equipment = |slot| {
        client.inventory().and_then(|inventory| {
            inventory.equipment.iter().find(|entry| entry.slot == slot)
                .map(|entry| (entry.item.item_definition_ref.get(), entry.item.count.get()))
        })
    };
    evidence(&format!(
        "W22A_ATTACK server_sequence={server_sequence} target={target:?} left_hand_ref_and_count={:?} right_hand_ref_and_count={:?} ammo_ref_and_count={:?}",
        equipment(EquipmentSlot::LeftHand),
        equipment(EquipmentSlot::RightHand),
        equipment(EquipmentSlot::Ammo)
    ));
}

fn shows_damage(detail: EntityDetail) -> bool {
    matches!(detail,
        EntityDetail::Actor { health_percent, .. } | EntityDetail::ActorWithIcons { health_percent, .. }
        if health_percent < 100
    )
}

pub(super) async fn kill_and_open(
    client: &mut DevClientSession,
    name: &str,
) -> TestResult<Vec<ItemEntry>> {
    Ok(kill_and_open_tracked(client, name, None).await?.entries)
}

struct OpenedCorpse {
    target: oteryn_dev_client::EntityRef,
    corpse: oteryn_dev_client::EntityRef,
    entries: Vec<ItemEntry>,
}

async fn kill_and_open_tracked(
    client: &mut DevClientSession,
    name: &str,
    selected: Option<oteryn_dev_client::EntityRef>,
) -> TestResult<OpenedCorpse> {
    let position = client.world_spatial().actor_position;
    let target = client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entry| {
                entry.kind == EntityKind::Creature
                    && selected.is_none_or(|target| entry.entity == target)
                    && entry.display_name.is_some_and(|label| label.as_str().is_ok_and(|shown| shown.eq_ignore_ascii_case(name)))
                    && entry.position.floor == position.floor
                    && entry.position.x.abs_diff(position.x).max(entry.position.y.abs_diff(position.y)) <= 1
            })
        })
        .copied()
        .ok_or_else(|| format!("step-2-no-adjacent-creature-after-walk need={name}"))?;
    let old_corpses: BTreeSet<_> = client.world_entities().into_iter()
        .flat_map(|entities| entities.iter())
        .filter(|entry| entry.kind == EntityKind::Corpse)
        .map(|entry| entry.entity)
        .collect();
    let reply = client.session_mut().attack_target(Some(&target.entity)).await?;
    if reply.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("step-2-attack-refused-observed={reply:?}").into());
    }
    if selected.is_some() {
        log_rat_attack(client, target.entity, reply.result_server_sequence);
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut damaged = false;
    let mut last_position = target.position;
    let corpse = loop {
        client.service_liveness(Duration::from_millis(100)).await?;
        for event in client.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                if let Some(update) = delta.value.update.iter().find(|entry| entry.entity == target.entity) {
                    last_position = update.position;
                }
                damaged |= delta.value.update.iter().any(|entry| {
                    entry.entity == target.entity
                        && shows_damage(entry.detail)
                });
            }
        }
        if let Some(corpse) = client.world_entities().and_then(|entities| {
            entities
                .iter()
                .find(|entry| entry.kind == EntityKind::Corpse && entry.position == last_position && !old_corpses.contains(&entry.entity))
        }) {
            break *corpse;
        }
        if tokio::time::Instant::now() >= deadline {
            if selected.is_some() {
                let seen = client.world_entities().and_then(|entities| entities.get(&target.entity)).copied();
                let combat = client.session_mut().combat_state();
                evidence(&format!("W22A_DEATH_WAIT_DIAG target={:?} entity={seen:?} combat={combat:?} damaged={damaged}", target.entity));
            }
            return Err("step-2-death-timeout-observed=no-corpse-frame".into());
        }
    };
    if !damaged || client.world_entities().is_some_and(|entities| entities.get(&target.entity).is_some()) {
        return Err("step-2-observed-missing-damage-or-target-removal-delta".into());
    }
    let (EntityDetail::Object { item_handle: Some(handle), .. } | EntityDetail::ObjectWithAppearance { item_handle: Some(handle), .. }) = corpse.detail else {
        return Err("step-2-observed-corpse-without-item-handle".into());
    };
    let used = client.use_item(handle).await?;
    if used.status != CommandStatus::Accepted
        || used.disposition != oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    {
        return Err(format!("step-3-corpse-use-refused-observed={used:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(view) = client.open_container().filter(|view| view.container_handle == Some(handle)) {
            return Ok(OpenedCorpse {
                target: target.entity,
                corpse: corpse.entity,
                entries: view.entries.clone(),
            });
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step-3-open-timeout-observed=no-container-delta".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

pub(super) async fn travel_to_named_spawn(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &str,
    name: &str,
) -> TestResult {
    travel_to_spawn_with_steps(client, world, spawns, creature, name, false).await.map(drop)
}

pub(super) async fn travel_to_rat(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult<oteryn_dev_client::EntityRef> {
    travel_to_spawn_with_steps(client, world, spawns, "oteryn:creature.rat", "Rat", true).await
}

async fn travel_to_spawn_with_steps(
    client: &mut DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &str,
    name: &str,
    strict: bool,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let from = tile(client.world_spatial().actor_position)?;
    let points: Vec<_> = spawns
        .sources
        .iter()
        .flat_map(|source| source.points.iter().map(move |point| (source.floor, point)))
        .filter(|(_, point)| {
            spawns
                .creatures
                .get(point.creature as usize)
                .is_some_and(|entry| entry.key == creature)
        })
        .collect();
    let path = route(world, from, |at| {
        !world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_none_or(|tile| tile.protection_zone())
            && points.iter().any(|(floor, point)| {
                at.floor == *floor && at.x.abs_diff(point.x) <= 1 && at.y.abs_diff(point.y) <= 1
            })
    })
    .ok_or_else(|| format!("no reachable {creature} spawn within town route budget"))?;
    if strict {
        walk_rat_route(client, world, &path).await?;
    } else {
        walk(client, world, &path).await?;
    }
    let mut selected = None;
    for _ in 0..32 {
        let here = client.world_spatial().actor_position;
        let target = client
            .world_entities()
            .and_then(|entities| {
                entities
                    .iter()
                    .filter(|entry| {
                        entry.kind == oteryn_dev_client::EntityKind::Creature
                            && selected.is_none_or(|target| entry.entity == target)
                            && entry.position.floor == here.floor
                            && entry.display_name.is_some_and(|label| label.as_str().is_ok_and(|shown| shown.eq_ignore_ascii_case(name)))
                    })
                    .min_by_key(|entry| {
                        entry
                            .position
                            .x
                            .abs_diff(here.x)
                            .max(entry.position.y.abs_diff(here.y))
                    })
            })
            .copied()
            .ok_or_else(|| format!("spawn route has no visible {name}"))?;
        if strict {
            selected = Some(target.entity);
        }
        let target_id = target.entity;
        let target = tile(target.position)?;
        let path = route(world, tile(here)?, |at| {
            at.floor == target.floor && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) <= 1
        })
        .ok_or("visible creature unreachable")?;
        let Some(direction) = path.first() else {
            return Ok(target_id);
        };
        if strict {
            walk_rat_route(client, world, &[*direction]).await?;
        } else {
            walk(client, world, &[*direction]).await?;
        }
    }
    Err("could not approach a live creature within the route budget".into())
}

pub(super) async fn walk_rat_route(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    let mut remaining = VecDeque::from(path.to_vec());
    let mut detours = 0;
    while let Some(direction) = remaining.pop_front() {
        let before = client.world_spatial().actor_position;
        let from = tile(before)?;
        let expected = destination(world, from, direction).ok_or("rat route step has no landing")?;
        let outcome = client.step(direction).await?;
        if outcome.disposition == StepDisposition::Blocked && client.world_spatial().actor_position == before {
            let occupant = client.world_entities().and_then(|entities| {
                entities.iter().find(|entry| entry.kind == EntityKind::Creature && tile(entry.position).ok() == Some(expected))
            }).copied();
            let occupant_id = super::harness_support::route_occupant(
                client.world_spatial().actor_position == before,
                occupant.iter().map(|entry| entry.entity),
            ).map_err(|error| format!("{error}: from={from:?} to={expected:?} reply={outcome:?}"))?;
            evidence(&format!("W22A_MOVE_BLOCKED creature={occupant_id:?} tile={expected:?} reply={outcome:?}"));
            if detours >= 4 {
                return Err("rat route exhausted its four tracked-occupant detours".into());
            }
            detours += 1;
            if let Some(detour) = route_around_occupant(
                from,
                from,
                expected,
                &remaining,
                |at| client.world_entities().is_some_and(|entities| entities.iter().all(|entry| tile(entry.position).ok() != Some(at))),
                |at, step| destination(world, at, step),
            ) {
                remaining = detour.into();
            } else {
                let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
                while client.world_entities().is_some_and(|entities| entities.iter().any(|entry| {
                    entry.kind == EntityKind::Creature && tile(entry.position).ok() == Some(expected)
                })) {
                    if tokio::time::Instant::now() >= deadline {
                        return Err(format!("rat route wait expired creature={occupant_id:?} tile={expected:?}").into());
                    }
                    client.service_liveness(Duration::from_millis(100)).await?;
                }
                evidence(&format!("W22A_MOVE_TILE_CLEARED creature={occupant_id:?} tile={expected:?} server_sequence={}", client.last_server_sequence()));
                remaining.push_front(direction);
            }
            continue;
        }
        if outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != expected
        {
            return Err(format!("rat route step mismatch from={from:?} expected={expected:?} reply={outcome:?}").into());
        }
        verdict::Harness::global().progress("walk");
        client.take_events();
    }
    Ok(())
}

pub(super) async fn move_loot(client: &mut DevClientSession, entries: &[oteryn_protocol_oteryn::item_view::ItemEntry]) -> TestResult {
    for entry in entries {
        let definition = entry.item_definition_ref.get();
        let expected = quantity(client, definition)? + u64::from(entry.count.get());
        let moved = client.move_item(&oteryn_dev_client::ItemMoveIntent {
            source: entry.handle,
            destination: ItemMoveDestination::MainBackpack,
        }).await?;
        if moved.outcome != ItemMoveOutcome::Moved {
            return Err(format!("corpse-to-backpack move refused: {moved:?}").into());
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while quantity(client, definition)? != expected {
            if tokio::time::Instant::now() >= deadline {
                return Err(format!("corpse-to-backpack custody missing: definition={definition} expected={expected}").into());
            }
            client.service_liveness(Duration::from_millis(50)).await?;
            client.take_events();
        }
    }
    Ok(())
}

async fn verify_rat_roll(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    rewards: &crate::content::creature_reward::CreatureRewardTable,
    opened: &OpenedCorpse,
) -> TestResult {
    const RAT: &str = "oteryn:creature.rat";
    let death = committed_hunt_death(
        client,
        clients,
        Some(clients.characters[0]),
        RAT,
        opened.target,
        tokio::time::Instant::now() + Duration::from_secs(5),
    )
    .await?;
    let actor = death.actor;
    let channel = actor.channel_id().ok_or("step-3-rat-death-outside-channel")?;
    if opened.corpse.identity != actor.corpse_identity() {
        return Err("step-3-opened-corpse-does-not-belong-to-attacked-rat".into());
    }
    let seed = crate::combat::LootPlanDeathKey::new(
        *actor.world_id().as_bytes(),
        *channel.as_bytes(),
        actor.scope_generation().get(),
        actor.actor_local_id(),
        actor.actor_local_generation(),
    );
    let row = rewards.row(RAT).map_err(|error| format!("step-3-rat-loot-definition: {error:?}"))?;
    let reference = row.loot_table_ref.as_ref().ok_or("step-3-rat-loot-table-missing")?;
    // These are the admitted estimates from the retained Global Rat loot sample.
    // Source: https://tibia.fandom.com/wiki/Loot_Statistics:Rat
    let rates = BTreeMap::from([
        ("oteryn:item.tibia.i3031", (1, 4, Some(903_036))),
        ("oteryn:item.tibia.i3607", (1, 1, Some(356_433))),
    ]);
    for entry in &row.loot_table.entries {
        if rates.get(entry.item.production_key.as_str())
            != Some(&(entry.min_count, entry.max_count, entry.probability_ppm))
        {
            return Err(format!("step-3-wrong-base-loot-entry: {entry:?}").into());
        }
    }
    if row.loot_table.entries.len() != rates.len() {
        return Err("step-3-wrong-base-loot-table-size".into());
    }
    let plan = crate::combat::plan_creature_loot(seed, reference, &row.loot_table)
        .map_err(|error| format!("step-3-rat-loot-plan: {error:?}"))?;
    let index = provisioning::item_index()?;
    let mut expected = BTreeMap::new();
    for entry in plan.entries {
        let reference = index
            .definition_ref(&entry.item.family, &entry.item.production_key, &entry.item.revision_ref)
            .ok_or("step-3-rat-loot-plan-item-missing")?;
        *expected.entry(reference).or_insert(0_u64) += u64::from(entry.quantity);
    }
    let mut observed = BTreeMap::new();
    for entry in &opened.entries {
        *observed.entry(entry.item_definition_ref).or_insert(0_u64) += u64::from(entry.count.get());
    }
    if observed != expected {
        return Err(format!("step-3-rat-roll-mismatch expected={expected:?} observed={observed:?}").into());
    }
    Ok(())
}

async fn journey(row: &mut Row, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let generation = load_world_generation(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let world = &generation.bundle;
    let dedicated = character_prep::dedicated_character(clients, "NODE_BOOT_W22A_ACCOUNT").await?;
    let clients = &dedicated.clients(clients);
    let mut client = prepare_rat_hunter(clients).await?;
    let start = client.world_spatial().actor_position;
    let target = travel_to_rat(&mut client, world, &metadata.spawns).await?;
    let arrived = client.world_spatial().actor_position;
    if arrived == start {
        return Err("step-1-rat-route-did-not-move-the-player".into());
    }
    row.pass("walk-to-rat", format!("from={start:?} to={arrived:?} rat={target:?}"));
    prepare_rat_attack(&mut client).await?;
    let opened = kill_and_open_tracked(&mut client, "Rat", Some(target)).await?;
    row.pass(
        "attack-and-death",
        "ATTACK accepted and damage/removal/corpse frames received",
    );
    verify_rat_roll(&mut client, clients, &generation.rewards, &opened).await?;
    let entries = opened.entries;
    let item = *entries
        .first()
        .ok_or("step-3-empty-first-roll-cannot-qualify-pickup")?;
    let ranges = rat_ranges()?;
    for entry in &entries {
        let (min, max) = ranges
            .get(&entry.item_definition_ref.get())
            .ok_or_else(|| format!("step-3-unexpected-loot-definition-observed={}", entry.item_definition_ref))?;
        if !(*min..=*max).contains(&entry.count.get()) {
            return Err(format!(
                "step-3-count-out-of-range-observed={}:{}-expected={min}..={max}",
                entry.item_definition_ref, entry.count
            )
            .into());
        }
    }
    row.pass("base-roll-bounds", format!("entries={} all definitions/counts admitted", entries.len()));
    let definition = item.item_definition_ref.get();
    let before = quantity(&client, definition)?;
    let expected_quantity = before + u64::from(item.count.get());
    let mut expected_corpse = client
        .open_container()
        .ok_or("step-4-pre-move-corpse-view-missing")?
        .clone();
    if expected_corpse.entries != entries {
        return Err("step-4-pre-move-corpse-view-changed".into());
    }
    expected_corpse.entries.remove(0);
    let moved = client
        .move_item(&oteryn_dev_client::ItemMoveIntent {
            source: item.handle,
            destination: ItemMoveDestination::MainBackpack,
        })
        .await?;
    if moved.outcome != ItemMoveOutcome::Moved {
        return Err(format!("step-4-item-move-refused-observed={moved:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while quantity(&client, definition)? != expected_quantity
        || client.open_container() != Some(&expected_corpse)
    {
        if tokio::time::Instant::now() >= deadline {
            return Err("step-4-observed-inventory-or-corpse-mismatch".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    row.pass(
        "loot-pickup",
        format!("definition={definition} count={}", item.count),
    );
    let inventory_after_pickup = client
        .inventory()
        .ok_or("step-5-inventory-missing")?
        .clone();
    let refused = client
        .move_item(&oteryn_dev_client::ItemMoveIntent {
            source: item.handle,
            destination: ItemMoveDestination::MainBackpack,
        })
        .await?;
    if refused.outcome != ItemMoveOutcome::Stale
        || client.inventory() != Some(&inventory_after_pickup)
        || client.open_container() != Some(&expected_corpse)
    {
        return Err(
            format!("step-5-expected-stale-with-no-duplication-observed={refused:?}").into(),
        );
    }
    row.pass(
        "stale-move-refusal",
        format!("outcome={:?}", refused.outcome),
    );
    assert_combat_lock_expiry(&mut client, world).await?;
    let saved_position = client.world_spatial().actor_position;
    let old_session = client.join_snapshot().game_session_id;
    let saved_quantity = quantity(&client, definition)?;
    logout(&mut client, clients.url).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xb3, 0).await?;
    if fresh.join_snapshot().game_session_id == old_session
        || fresh.world_spatial().actor_position != saved_position
        || quantity(&fresh, definition)? != saved_quantity
    {
        return Err("step-6-fresh-admission-observed-session-position-or-loot-mismatch".into());
    }
    row.pass("fresh-admission", format!("definition={definition} durable-count={saved_quantity}"));
    logout(&mut fresh, clients.url).await
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = match verdict::indexed_timeout(Duration::from_secs(480), verdict::observe(journey(&mut row, clients))).await {
        Ok(result) => result,
        Err(_) => Err("journey-timeout-observed-before-full-lifecycle".into()),
    };
    row.finish(result);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journey_regression_recognizes_damage_in_actor_icons_projection() {
        assert!(shows_damage(EntityDetail::ActorWithIcons {
            direction: StepDirection::North,
            appearance_ref: 1,
            health_percent: 50,
            icons: Default::default(),
        }));
    }

    #[test]
    fn evidence_is_one_report_safe_token() {
        assert_eq!(evidence_token("step 3: Rejected { x }"), "step-3:-Rejected---x--");
    }

    #[test]
    fn verdict_requires_every_declared_action() {
        let mut row = Row::new();
        for action in &ACTIONS[..ACTIONS.len() - 1] {
            row.pass(action, "test");
        }
        assert!(!ACTIONS.iter().all(|action| row.passed.contains(action)));
        row.pass(ACTIONS[ACTIONS.len() - 1], "test");
        assert!(ACTIONS.iter().all(|action| row.passed.contains(action)));
    }
}
