//! W22a (monster base-loot chance and count), derived from the matrix, reaudit,
//! and the production `loot_plan` owner:
//!
//! 1. Walk from the provisioned character's saved position to an authored
//!    `oteryn:creature.rat`; expect every STEP reply to move by the compiled map.
//! 2. Send ATTACK_TARGET and expect acceptance, damage deltas, target removal,
//!    and a corpse projection. Repeat by ordinary hunting when the chance roll
//!    legitimately produces an empty corpse, until there is loot.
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
    DevClientSession, EntityDetail, EntityKind, EntityRef, ItemMoveDestination, SessionEvent,
};
use oteryn_protocol_oteryn::{
    analyser::{AnalyserFact, AnalyserImpact},
    item_view::{ItemEntry, ItemMoveOutcome},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const HUNTER: usize = 1;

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

fn quantity(client: &DevClientSession, definition: u32) -> TestResult<u64> {
    Ok(client
        .inventory()
        .ok_or("inventory-snapshot-missing")?
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref.get() == definition)
        .map(|entry| u64::from(entry.count.get()))
        .sum())
}

async fn logout(client: &mut DevClientSession) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    loop {
        let reply = client.session_mut().logout().await?;
        if reply.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("step-6-logout-timeout-observed={reply:?}").into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
}

fn shows_damage(detail: EntityDetail) -> bool {
    matches!(detail,
        EntityDetail::Actor { health_percent, .. } | EntityDetail::ActorWithIcons { health_percent, .. }
        if health_percent < 100
    )
}

pub(super) fn observes_kill(event: &SessionEvent) -> bool {
    let kill = |fact: &AnalyserFact| matches!(fact, AnalyserFact::Kill { .. });
    match event {
        SessionEvent::AnalyserFacts(delta) => delta.value.iter().any(kill),
        SessionEvent::AnalyserAttributedFacts(delta) => {
            delta.value.iter().any(|entry| kill(&entry.fact))
        }
        _ => false,
    }
}

fn observes_attack_damage(event: &SessionEvent, target: EntityRef) -> bool {
    let outgoing =
        |fact: &AnalyserFact| matches!(fact, AnalyserFact::Impact(AnalyserImpact::Damage { .. }));
    match event {
        SessionEvent::WorldSpatialEntities(delta) => delta
            .value
            .update
            .iter()
            .any(|entry| entry.entity == target && shows_damage(entry.detail)),
        SessionEvent::AnalyserFacts(delta) => delta.value.iter().any(outgoing),
        SessionEvent::AnalyserAttributedFacts(delta) => {
            delta.value.iter().any(|entry| outgoing(&entry.fact))
        }
        _ => false,
    }
}

pub(super) async fn kill_and_open(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    key: &str,
    name: &str,
) -> TestResult<Vec<ItemEntry>> {
    kill_and_open_reported(client, clients, key, name, &mut String::new()).await
}

/// Adds the served "Loot of ..." line of the creature `name`, which can span several messages.
fn note_loot_report(event: &SessionEvent, name: &str, report: &mut String) {
    use oteryn_protocol_oteryn::zones_nologout::ServerMessage;
    if let SessionEvent::ServerMessage(delta) = event
        && let ServerMessage::StatusText(text) = &delta.value
        && (names_loot_of(text, name) || (!report.is_empty() && !report.ends_with('.')))
    {
        if !report.is_empty() {
            report.push(' ');
        }
        report.push_str(text);
    }
}

/// Whether `text` starts the loot line of `name`, with or without an article: "Loot of a rat: ".
pub(super) fn names_loot_of(text: &str, name: &str) -> bool {
    text.strip_prefix("Loot of ")
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(creature, _)| {
            let creature = creature.to_ascii_lowercase();
            let name = name.to_ascii_lowercase();
            creature == name
                || ["a ", "an ", "the "]
                    .iter()
                    .any(|article| creature.strip_prefix(article) == Some(name.as_str()))
        })
}

/// As `kill_and_open`; `report` receives the loot line that the server sent for the kill.
pub(super) async fn kill_and_open_reported(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    key: &str,
    name: &str,
    report: &mut String,
) -> TestResult<Vec<ItemEntry>> {
    let position = client.world_spatial().actor_position;
    let target = client
        .world_entities()
        .and_then(|entities| {
            entities.iter().find(|entry| {
                entry.kind == EntityKind::Creature
                    && entry.display_name.is_some_and(|label| label.as_str().is_ok_and(|shown| shown.eq_ignore_ascii_case(name)))
                    && entry.position.floor == position.floor
                    && entry.position.x.abs_diff(position.x).max(entry.position.y.abs_diff(position.y)) <= 1
            })
        })
        .copied()
        .ok_or_else(|| format!("step-2-no-adjacent-creature-after-walk need={name}"))?;
    client.take_events();
    // A hurt rat runs away: a player who stands still never reaches it again.
    let modes = oteryn_protocol_oteryn::attack::FightModes {
        chase: oteryn_protocol_oteryn::attack::ChaseMode::Chase,
        ..oteryn_protocol_oteryn::attack::FightModes::DEFAULT
    };
    let chase = client.session_mut().set_fight_modes(&modes).await?;
    if chase.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("step-2-chase-mode-refused-observed={chase:?}").into());
    }
    let reply = client.session_mut().attack_target(Some(&target.entity)).await?;
    if reply.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok {
        return Err(format!("step-2-attack-refused-observed={reply:?}").into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(120);
    verdict::Harness::global().bounded_wait(deadline, "bounded-observation");
    let mut damaged = false;
    let mut removed = false;
    // A creature that leaves the view is not dead yet: only the credited kill says so.
    let mut killed = false;
    while !damaged || !removed || !killed {
        client.service_liveness(Duration::from_millis(100)).await?;
        let mut returned = false;
        for event in client.take_events() {
            note_loot_report(&event, name, report);
            // A lethal hit can skip the intermediate health update.
            damaged |= observes_attack_damage(&event, target.entity);
            killed |= observes_kill(&event);
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                removed |= delta.value.leave.contains(&target.entity);
                let back = delta.value.enter.iter().any(|entry| entry.entity == target.entity);
                returned |= back;
                removed &= !back;
            }
        }
        if returned {
            client.session_mut().attack_target(Some(&target.entity)).await?;
        }
        if (!damaged || !removed || !killed) && tokio::time::Instant::now() >= deadline {
            return Err(
                format!("step-2-kill-deltas-timed-out damage={damaged} removal={removed} kill={killed}").into(),
            );
        }
    }
    // Analyser impact has no target field. Correlate the credited death and its
    // corpse with the removed wire incarnation.
    let death = committed_hunt_death(
        client,
        clients,
        Some(clients.characters[HUNTER]),
        key,
        target.entity,
        deadline,
    )
    .await?;
    let corpse_ref = EntityRef {
        identity: death.actor.corpse_identity(),
        generation: 0,
    };
    let corpse = loop {
        if let Some(corpse) = client.world_entities().and_then(|entities| {
            entities
                .get(&corpse_ref)
                .filter(|entry| entry.kind == EntityKind::Corpse)
        }) {
            break *corpse;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step-2-death-timeout-observed=no-matching-corpse-frame".into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        for event in client.take_events() {
            note_loot_report(&event, name, report);
        }
    };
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
            evidence(&format!(
                "W22_HUNT creature={key} damage=observed removal=observed corpse=opened entries={}",
                view.entries.len()
            ));
            return Ok(view.entries.clone());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("step-3-open-timeout-observed=no-container-delta".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        for event in client.take_events() {
            note_loot_report(&event, name, report);
        }
    }
}

pub(super) async fn travel_to_named_spawn(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &str,
    name: &str,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = authored_spawn_path(world, from, spawns, creature)
        .ok_or_else(|| format!("no reachable {creature} spawn within town route budget"))?;
    walk_town_actions(client, world, &path).await?;
    // An earlier hunt may have killed the only one in view: its point fills again after the
    // authored minute.
    let respawned = tokio::time::Instant::now() + Duration::from_secs(70);
    let mut steps = 0;
    while steps < 32 {
        let here = client.world_spatial().actor_position;
        let target = client
            .world_entities()
            .and_then(|entities| {
                entities
                    .iter()
                    .filter(|entry| {
                        entry.kind == oteryn_dev_client::EntityKind::Creature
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
            .copied();
        let Some(target) = target else {
            if tokio::time::Instant::now() >= respawned {
                return Err(format!("spawn route has no visible {name}").into());
            }
            verdict::Harness::global().bounded_wait(respawned, "spawn-respawn");
            client.service_liveness(Duration::from_millis(250)).await?;
            continue;
        };
        steps += 1;
        let target = tile(target.position)?;
        let path = route(world, tile(here)?, |at| {
            at.floor == target.floor && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) <= 1
        })
        .ok_or("visible creature unreachable")?;
        let Some(direction) = path.first() else {
            return Ok(());
        };
        walk(client, world, &[*direction]).await?;
    }
    Err("could not approach a live creature within the route budget".into())
}

pub(super) async fn move_loot(client: &mut DevClientSession, entries: &[oteryn_protocol_oteryn::item_view::ItemEntry]) -> TestResult {
    for entry in entries {
        let definition = entry.item_definition_ref.get();
        let expected = quantity(client, definition)? + u64::from(entry.count.get());
        let (moved, payload, _) = character_prep::move_item_unless_busy(client, &oteryn_dev_client::ItemMoveIntent {
            source: entry.handle,
            destination: ItemMoveDestination::MainBackpack,
        }).await?;
        if moved.outcome != ItemMoveOutcome::Moved {
            return Err(format!("corpse-to-backpack move refused: {moved:?}; payload={payload:?}").into());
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
    let mut client = connect_character(clients, 0xb2, HUNTER).await?;
    travel_to_named_spawn(&mut client, world, &metadata.spawns, "oteryn:creature.rat", "Rat").await?;
    row.pass("walk-to-rat", "STEP replies moved to authored rat spawn");
    let mut attempts = 1_u8;
    let mut entries = kill_and_open(&mut client, clients, "oteryn:creature.rat", "Rat").await?;
    row.pass(
        "attack-and-death",
        "ATTACK accepted and damage/removal/corpse frames received",
    );
    while entries.is_empty() && attempts < 4 {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
        loop {
            client.service_liveness(Duration::from_millis(250)).await?;
            client.take_events();
            if travel_to_named_spawn(
                &mut client,
                world,
                &metadata.spawns,
                "oteryn:creature.rat",
                "Rat",
            )
            .await
            .is_ok()
            {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "step-3-empty-chance-roll-attempts={attempts}-observed=no-rat-respawn-within-70s"
                )
                .into());
            }
        }
        attempts += 1;
        entries = kill_and_open(&mut client, clients, "oteryn:creature.rat", "Rat").await?;
    }
    if entries.is_empty() {
        return Err(format!("step-3-empty-chance-roll-observed-after-attempts={attempts}").into());
    }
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
    let item = entries[0];
    let definition = item.item_definition_ref.get();
    let before = quantity(&client, definition)?;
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
    while quantity(&client, definition)? != before + u64::from(item.count.get()) {
        if tokio::time::Instant::now() >= deadline {
            return Err("step-4-observed-missing-inventory-delta".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
    if client.open_container().is_none_or(|view| view.entries.iter().any(|entry| entry.handle == item.handle)) {
        return Err("step-4-observed-missing-corpse-removal-delta".into());
    }
    row.pass("loot-pickup", format!("definition={definition} count={}", item.count));
    let refused = client
        .move_item(&oteryn_dev_client::ItemMoveIntent {
            source: item.handle,
            destination: ItemMoveDestination::MainBackpack,
        })
        .await?;
    if refused.outcome != ItemMoveOutcome::Stale || quantity(&client, definition)? != before + u64::from(item.count.get()) {
        return Err(format!("step-5-expected-stale-with-no-duplication-observed={refused:?}").into());
    }
    row.pass("stale-move-refusal", format!("outcome={:?}", refused.outcome));
    // Another sewer rat renews the combat lock for as long as it can reach the character.
    full_row_s15b::retreat_to_protection_zone(&mut client, world).await?;
    let saved_position = client.world_spatial().actor_position;
    let old_session = client.join_snapshot().game_session_id;
    let saved_quantity = quantity(&client, definition)?;
    logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_character(clients, 0xb3, HUNTER).await?;
    if fresh.join_snapshot().game_session_id == old_session
        || fresh.world_spatial().actor_position != saved_position
        || quantity(&fresh, definition)? != saved_quantity
    {
        return Err("step-6-fresh-admission-observed-session-position-or-loot-mismatch".into());
    }
    row.pass("fresh-admission", format!("definition={definition} durable-count={saved_quantity}"));
    logout(&mut fresh).await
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
    fn a_loot_line_belongs_to_the_creature_that_it_names() {
        assert!(names_loot_of("Loot of a rat: a cheese.", "Rat"));
        assert!(names_loot_of("Loot of Rat: nothing.", "Rat"));
        assert!(!names_loot_of("Loot of a cave rat: a cheese.", "Rat"));
        assert!(!names_loot_of("a rat: a cheese.", "Rat"));
    }

    #[test]
    fn named_rat_approach_uses_the_authored_sewer_entrance() -> TestResult {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                let (world, manifest, _) = compiled_town_bundle().map_err(|e| e.to_string())?;
                let path = authored_spawn_path(&world, TOWN, &manifest.spawns, "oteryn:creature.rat")
                    .ok_or("no ordinary route to a Rat")?;
                assert!(
                    path.iter().any(|action| matches!(
                        action,
                        TownAction::ChangeFloor { landing, .. } if landing.floor < TOWN.floor
                    )),
                    "the ordinary Rat route never used the sewer entrance: {} actions",
                    path.len()
                );
                Ok(())
            })?
            .join()
            .map_err(|_| "named Rat route check panicked")??;
        Ok(())
    }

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
    fn lethal_attack_damage_is_observed_without_a_health_update() {
        use oteryn_dev_client::AppliedDelta;
        use oteryn_protocol_oteryn::{
            analyser::{AnalyserDamageSource, AttributedFact},
            damage_element::DamageElement,
        };
        use std::num::NonZeroU32;

        let target = EntityRef {
            identity: [1; 16],
            generation: 1,
        };
        let damage = AnalyserFact::Impact(AnalyserImpact::Damage {
            value: NonZeroU32::MIN,
            element: DamageElement::Physical,
        });
        let ordinary = SessionEvent::AnalyserFacts(AppliedDelta {
            server_sequence: 2,
            base_revision: 0,
            new_revision: 1,
            value: vec![damage.clone()],
        });
        let attributed = |fact| {
            SessionEvent::AnalyserAttributedFacts(AppliedDelta {
                server_sequence: 2,
                base_revision: 0,
                new_revision: 1,
                value: vec![AttributedFact {
                    fact,
                    attacker: None,
                    charm: None,
                }],
            })
        };
        assert!(observes_attack_damage(&ordinary, target));
        assert!(observes_attack_damage(&attributed(damage), target));
        let incoming = AnalyserFact::DamageInput {
            value: NonZeroU32::MIN,
            element: DamageElement::Physical,
            source: AnalyserDamageSource::Creature(None),
        };
        assert!(!observes_attack_damage(&attributed(incoming), target));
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
