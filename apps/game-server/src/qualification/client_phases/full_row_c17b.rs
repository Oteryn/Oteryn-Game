//! E2E-C17b — Invisibility and targeting, derived from the C17b matrix/audit row
//! and the ordinary-combat/monster-AI owners named there.
//!
//! Stage a live Rat, prove its attributed hit, then check `utana vid`, its cooldown,
//! and the Rat's loss of damage while the condition is active. Global Invisible keeps
//! the caster visible to players: https://tibia.fandom.com/wiki/Invisible.
use super::*;
use oteryn_dev_client::{DevClientSession, SessionEvent};
use oteryn_protocol_oteryn::actor_spell::{SpellCastDisposition, SpellTarget};
use std::collections::BTreeSet;

const ACTIONS: &[&str] = &[
    "monster-targets-visible",
    "player-sees-visible",
    "cast-and-cost",
    "monster-drops-invisible",
    "player-sees-invisible",
    "cooldown-no-cost",
    "caster-damages-rat",
    "fresh-admission-condition",
];

struct Row {
    passed: std::collections::BTreeSet<&'static str>,
    started: std::time::Instant,
}
impl Row {
    fn new() -> Self {
        Self {
            passed: std::collections::BTreeSet::new(),
            started: std::time::Instant::now(),
        }
    }
    fn pass(&mut self, action: &'static str, sequence: u64) -> TestResult {
        if sequence == 0 || !ACTIONS.contains(&action) || !self.passed.insert(action) {
            return Err(format!(
                "C17b invalid/duplicate receipt for step {action}: sequence={sequence}"
            )
            .into());
        }
        evidence(&format!(
            "C17B_CHECK invisible-targeting PASS step={action} server_sequence={sequence}"
        ));
        Ok(())
    }
    fn finish(self, result: &TestResult) {
        if let Err(error) = result {
            evidence(&format!("C17B_GAP step-failure observed={error}"));
        }
        for action in ACTIONS {
            if !self.passed.contains(action) {
                evidence(&format!("C17B_GAP step={action} observed=not-reached"));
            }
        }
        let pass = result.is_ok() && ACTIONS.iter().all(|a| self.passed.contains(a));
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C17b.full status={} seconds={:.3}{}",
            if pass { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64(),
            if pass {
                ""
            } else {
                " evidence=runtime-step-failure-see-C17B_GAP"
            }
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Row::new();
    let result = match verdict::indexed_timeout(
        Duration::from_secs(1200),
        verdict::observe(journey(&mut row, clients)),
    )
    .await
    {
        Ok(result) => result,
        Err(_) => Err(
            "step=journey observed=timeout-after-1200s need=responsive-spell/AI/visibility-path"
                .into(),
        ),
    };
    row.finish(&result);
}

pub(super) fn spell_book() -> TestResult<crate::spell::SpellBook> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let input = crate::content::native_gameplay::NativeGameplayInput::from_manifest(
        &root.join("content/spells.manifest.json"),
    )?;
    let catalog =
        crate::spell::executable_catalog::compile(&input.catalog.bytes, &input.catalog.sha256)?;
    let selections = crate::spell::executable_catalog::compile_source_selection(
        &input.source_selection.bytes,
        &input.source_selection.sha256,
        &catalog,
    )?;
    Ok(catalog.into_spell_book_with_selections(&selections)?)
}
pub(super) fn spell_index(book: &crate::spell::SpellBook) -> TestResult<std::num::NonZeroU32> {
    (1..=book.source_len())
        .filter_map(|i| u32::try_from(i).ok().and_then(std::num::NonZeroU32::new))
        .find(|i| {
            book.indexed(*i)
                .is_some_and(|s| s.name.eq_ignore_ascii_case("Invisibility"))
        })
        .ok_or_else(|| "step=cast observed=served-Invisibility-absent need=pinned-spell".into())
}
fn own(client: &DevClientSession) -> TestResult<oteryn_dev_client::EntityRef> {
    let entities = client
        .world_entities()
        .ok_or("step=visibility observed=entity-snapshot-absent")?;
    entities
        .iter()
        .find(|e| &e.entity.identity == entities.own_identity())
        .map(|e| e.entity)
        .ok_or_else(|| "step=visibility observed=own-entity-absent".into())
}
fn visible(client: &DevClientSession, target: oteryn_dev_client::EntityRef) -> bool {
    client
        .world_entities()
        .is_some_and(|entities| entities.iter().any(|e| e.entity == target))
}
fn rat_damage(client: &mut DevClientSession, rat: oteryn_dev_client::EntityRef) -> Option<(u64, u32)> {
    use oteryn_protocol_oteryn::analyser::{AnalyserDamageSource, AnalyserFact};
    client.take_events().into_iter().find_map(|event| {
        let SessionEvent::AnalyserAttributedFacts(delta) = event else { return None };
        delta.value.iter().find_map(|event| match event.fact {
            AnalyserFact::DamageInput { value, source: AnalyserDamageSource::Creature(_), .. }
                if event.attacker == Some(rat) => Some((delta.server_sequence, value.get())),
            _ => None,
        })
    })
}
pub(super) async fn wait_visible(
    client: &mut DevClientSession,
    target: oteryn_dev_client::EntityRef,
    expected: bool,
) -> TestResult<u64> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    let mut sequence = 0;
    loop {
        for event in client.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                let matches = if expected {
                    delta.value.enter.iter().any(|entry| entry.entity == target)
                } else {
                    delta.value.leave.contains(&target)
                };
                if matches {
                    sequence = delta.server_sequence;
                }
            }
        }
        if sequence != 0 && visible(client, target) == expected {
            return Ok(sequence);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("C17b missing visibility transition target={target:?} expected={expected} last_sequence={}", client.last_server_sequence()).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

pub(super) async fn invisibility_remaining(
    client: &mut DevClientSession,
) -> TestResult<Option<i64>> {
    Ok(invisibility_sample(client).await?.0)
}

pub(super) async fn invisibility_sample(client: &mut DevClientSession) -> TestResult<(Option<i64>, u64)> {
    let (remaining, sequence, _, _) = condition_sample(client).await?;
    Ok((remaining, sequence))
}

pub(super) fn server_clock(session: &str, command: u64, marker: &str, field: &str) -> TestResult<u64> {
    let session = session.replace('-', "");
    let prefix = format!("SEAM_EVIDENCE {marker} session={session} command={command} {field}=");
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let mut matches = log.lines().filter_map(|line| line.strip_prefix(&prefix));
    let clock = matches.next().ok_or_else(|| format!("C17b missing clock marker {prefix}"))?.parse()?;
    if matches.next().is_some() {
        return Err(format!("C17b duplicate clock marker {prefix}").into());
    }
    Ok(clock)
}

/// A Rat hit can commit while the caster is still visible and its vitals
/// publication can be overtaken by the cast receipt. Check health at the owner
/// boundary immediately before the approved cast is installed.
pub(super) fn authoritative_cast_health(
    session: &str,
    command: u64,
    mut before: oteryn_protocol_oteryn::actor_spell::ActorVitals,
) -> TestResult<oteryn_protocol_oteryn::actor_spell::ActorVitals> {
    let owner_health = u32::try_from(server_clock(session, command, "c17b_cast_pre_health", "value")?)?;
    if owner_health == 0 || owner_health > before.max_health {
        return Err(format!("C17b invalid pre-cast health {owner_health}").into());
    }
    evidence(&format!("C17B_CAST_HEALTH session={session} command={command} last_visible={} before_debit={owner_health}", before.health));
    before.health = owner_health;
    Ok(before)
}

pub(super) async fn require_online_invisibility(client: &mut DevClientSession) -> TestResult<(i64, u64)> {
    // Global Invisible lasts 3 minutes and 20 seconds.
    require_invisibility_lifetime(client, 200_000_000).await
}

pub(super) async fn require_invisibility_lifetime(
    client: &mut DevClientSession,
    lifetime_us: u64,
) -> TestResult<(i64, u64)> {
    let (remaining, sequence, sampled_us, started_us) = condition_sample(client).await?;
    let started_us = started_us.ok_or("C17b missing authoritative Invisible start")?;
    let deadline = started_us.checked_add(lifetime_us).ok_or("C17b condition deadline overflow")?;
    if sampled_us < started_us || sampled_us >= deadline {
        return Err(format!("C17b condition sample {sampled_us} outside {started_us}..{deadline}").into());
    }
    let expected = i64::try_from((deadline - sampled_us).div_ceil(1_000))?;
    if remaining != Some(expected) {
        return Err(format!("C17b condition deadline {deadline} sampled at {sampled_us}: expected {expected}ms, got {remaining:?}").into());
    }
    Ok((expected, sequence))
}

async fn condition_sample(client: &mut DevClientSession) -> TestResult<(Option<i64>, u64, u64, Option<u64>)> {
    use oteryn_protocol_oteryn::condition_status as wire;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_CONDITION_STATUS_V1,
            wire::COMMAND_TYPE_CONDITION_STATUS_QUERY,
            &[],
        )
        .await?;
    require_mechanic_acceptance(reply.status, "C17b condition status")?;
    let state = wire::ConditionStatus::decode(&reply.payload).ok_or("C17b malformed condition status")?;
    let mut invisible = state.conditions.iter().filter(|condition| condition.icon == 9);
    let remaining = invisible.next().map(|condition| condition.remaining_ms);
    if invisible.next().is_some() {
        return Err("C17b duplicate Invisible condition".into());
    }
    let sampled_us = server_clock(&session, reply.command_id, "c17b_condition_clock", "sampled_us")?;
    let started_us = remaining.map(|_| server_clock(
        &session, reply.command_id, "c17b_condition_start", "started_us",
    )).transpose()?;
    Ok((remaining, reply.server_sequence, sampled_us, started_us))
}

pub(super) async fn connect_with_capacity(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<DevClientSession> {
    let mut client = connect_character(clients, tag, index).await?;
    client.session_mut().begin_capacity_audit();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if client.session_mut().capacity_audit().is_some_and(|(_, records)| !records.is_empty()) {
            verify_capacity(&mut client, None)?;
            return Ok(client);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17b missing first capacity publication after admission".into());
        }
        client.service_liveness(Duration::from_millis(25)).await?;
    }
}

pub(super) async fn logout_with_capacity(
    client: &mut DevClientSession,
    url: &str,
    change: Option<harness_support::CapacityChange>,
) -> TestResult {
    harness_support::asserted_logout(client, url).await?;
    verify_capacity(client, change)
}

fn verify_capacity(
    client: &mut DevClientSession,
    mut change: Option<harness_support::CapacityChange>,
) -> TestResult {
    use harness_support::CapacityAssertions;
    use oteryn_protocol_oteryn::inventory_capacity::InventoryCapacity;
    let session = u128::from_be_bytes(*client.join_snapshot().game_session_id.as_bytes());
    let prefix = format!("SEAM_EVIDENCE capacity_committed session={session:032x} capacity=");
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let (capacity, carried) = log.lines().find_map(|line| line.strip_prefix(&prefix))
        .and_then(|record| record.split_once(" carried="))
        .ok_or("C17b missing committed admission capacity")?;
    let capacity = capacity.parse::<u64>()?;
    let carried = carried.parse::<u64>()?;
    let committed = InventoryCapacity::from_carried(capacity, carried)
        .ok_or("C17b invalid committed admission capacity")?;
    let session = client.session_mut();
    let (admission, records) = session.capacity_audit()
        .ok_or("C17b missing connection capacity audit")?;
    if records.is_empty() {
        return Err("C17b missing admission capacity publication".into());
    }
    let mut assertions = CapacityAssertions::new(
        session.selected_capabilities(), committed, carried, admission.checked_add(1).ok_or("capacity sequence overflow")?,
    )?;
    for &(sequence, capacity) in records {
        assertions.observe_capacity(capacity, sequence, &mut change)?;
    }
    if change.is_some() {
        return Err("C17b committed food consumption did not publish capacity".into());
    }
    evidence(&format!("C17B_CAPACITY admission={admission} records={records:?}"));
    Ok(())
}

pub(super) fn require_no_inventory_changes(events: &[SessionEvent]) -> TestResult {
    for event in events {
        if matches!(
            event,
            SessionEvent::Inventory(_)
                | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_)
                | SessionEvent::GatedSnapshotReplaced(_)
        ) {
            return Err(format!("C17b unexpected publication without an item command: {event:?}").into());
        }
    }
    Ok(())
}

pub(super) async fn wait_rat_combat_end(caster: &mut DevClientSession) -> TestResult<(u32, u32)> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(75);
    loop {
        let state = caster
            .session_mut()
            .combat_state()
            .ok_or("C17b combat state absent before logout")?;
        if !state.in_fight {
            let vitals = caster
                .actor_vitals()
                .ok_or("C17b vitals absent before logout")?;
            return Ok((vitals.mana, vitals.soul));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("C17b combat protection did not clear before first logout".into());
        }
        caster.service_liveness(Duration::from_millis(100)).await?;
        require_no_inventory_changes(&caster.take_events())?;
    }
}

pub(super) async fn persisted_invisibility(
    clients: &SeamClients<'_>,
    position: ActorPosition,
    vitals: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    light_expected: bool,
) -> TestResult<u64> {
    use sqlx::Connection;
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let (x, y, floor, health, mana, soul, snapshot): (i32, i32, i16, i32, i32, i32, serde_json::Value) =
        sqlx::query_as(
            "SELECT p.tile_x, p.tile_y, p.tile_floor, p.health, p.mana, p.rest[1], c.snapshot
             FROM game_character_last_positions p JOIN game_character_condition_snapshots c USING (character_id)
             WHERE p.character_id=encode($1,'hex')::uuid",
        )
        .bind(clients.characters[0].as_slice())
        .fetch_one(&mut db)
        .await?;
    if (x, y, floor) != (position.x, position.y, position.floor)
        || (u32::try_from(health)?, u32::try_from(mana)?, u32::try_from(soul)?)
            != (vitals.health, vitals.mana, vitals.soul)
    {
        return Err(format!(
            "C17b durable position or resources differ: position={x},{y},{floor} health={health} mana={mana} soul={soul}; expected {position:?} {vitals:?}"
        ).into());
    }
    let entries = snapshot["conditions"].as_array().ok_or("C17b invalid persisted conditions")?;
    let expected_count = 2 + usize::from(light_expected);
    let food = entries.iter().find(|entry| entry["definition"]["values"].get("FoodRegeneration").is_some())
        .ok_or("C17b missing persisted fed condition")?;
    if food["definition"]["values"]["FoodRegeneration"]["added_ms"] != 144_000 {
        return Err(format!("C17b wrong persisted fish duration: {food}").into());
    }
    if entries.len() != expected_count {
        return Err(format!("C17b expected {expected_count} persisted conditions, got {}", entries.len()).into());
    }
    let mut invisible = entries.iter().filter(|entry| entry["definition"]["values"].get("Invisible").is_some());
    let entry = invisible.next().ok_or("C17b missing persisted Invisible")?;
    if invisible.next().is_some() {
        return Err("C17b duplicate persisted Invisible".into());
    }
    if light_expected {
        let light = entries.iter().find(|entry| entry["definition"]["values"].get("SpellLight").is_some())
            .ok_or("C17b missing persisted Light from the cooldown probe")?;
        if light["definition"]["values"]["SpellLight"]["duration_ms"] != 370_000
            || light["ends_at"].as_u64().filter(|time| *time != 0)
                .and_then(|remaining| remaining.checked_add(light["elapsed_before_start"].as_u64()?)) != Some(370_000_000)
        {
            return Err(format!("C17b invalid persisted Light: {light}").into());
        }
    }
    if snapshot["schema"] != 1 || entry["definition"]["values"]["Invisible"]["duration_ms"] != 200_000 {
        return Err(format!("C17b wrong persisted condition: {entry}").into());
    }
    let remaining = entry["ends_at"].as_u64()
        .filter(|value| *value != 0).ok_or("C17b invalid persisted Invisible time")?;
    let elapsed = entry["elapsed_before_start"].as_u64().ok_or("C17b missing persisted Invisible age")?;
    if remaining.checked_add(elapsed) != Some(200_000_000) {
        return Err(format!("C17b persisted Invisible remaining={remaining}us elapsed={elapsed}us").into());
    }
    Ok(remaining)
}

pub(super) async fn seeded_caster(
    clients: &SeamClients<'_>,
    row: &str,
    tag: u8,
    spell: &crate::spell::SpellDefinition,
    admission_capture: &oteryn_dev_client::native_session::test_support::WireCapture,
) -> TestResult<DevClientSession> {
    prepare_caster(clients, row, tag, spell, None, Some(admission_capture)).await
}

const SPEAR: u32 = 3277;
const SPEAR_COUNT: u32 = 5;

async fn prepare_caster(
    clients: &SeamClients<'_>,
    row: &str,
    tag: u8,
    spell: &crate::spell::SpellDefinition,
    weapon: Option<(u32, u32)>,
    admission_capture: Option<&oteryn_dev_client::native_session::test_support::WireCapture>,
) -> TestResult<DevClientSession> {
    character_prep::declare_seeded(row, "sorcerer-level-35", "Invisibility cast prerequisites");
    let mut initial = connect_with_capacity(clients, tag, 0).await?;
    let previous = initial.join_snapshot().game_session_id;
    request_fixture_control(
        uuid_text(previous.as_bytes()),
        "--profile",
        "c17b-sorcerer".into(),
    )
    .await?;
    if let Some((id, count)) = weapon {
        character_prep::grant_item(&initial, id, count).await?;
        evidence(&format!(
            "FIXTURE row={row} source=item-profile session={} item={id} quantity={count}",
            uuid_text(previous.as_bytes())
        ));
    }
    logout_with_capacity(&mut initial, clients.url, None).await?;
    drop(initial);
    let connect = connect_with_capacity(clients, tag, 0);
    let mut caster = match admission_capture {
        Some(wire) => wire.observe(connect).await?,
        None => connect.await?,
    };
    if caster.join_snapshot().game_session_id == previous {
        return Err("C17b caster preparation reused the original session".into());
    }
    let level = full_e2ef5::prepare_spell_access(&mut caster, spell).await?;
    let vocation = full_e2ef5::current_vocation(&mut caster).await?;
    if vocation != crate::spell::Vocation::Sorcerer {
        return Err(format!("C17b regeneration fixture requires base Sorcerer, received {vocation:?}").into());
    }
    let vitals = caster.actor_vitals().ok_or("C17b caster vitals absent")?;
    if level != 35 || vitals.mana != vitals.max_mana || vitals.max_mana < 440 {
        return Err(format!("C17b seeded caster has level={level} vitals={vitals:?}").into());
    }
    use oteryn_protocol_oteryn::item_view::{ItemMoveDestination, ItemMoveIntent};
    let equipment = caster
        .inventory()
        .ok_or("C17b caster inventory absent")?
        .equipment
        .clone();
    for equipped in equipment {
        require_no_inventory_changes(&caster.take_events())?;
        let mut expected = caster.inventory().cloned().ok_or("C17b unequip baseline absent")?;
        expected.equipment.retain(|entry| entry.slot != equipped.slot);
        expected.entries.push(equipped.item);
        let result = caster.move_item(&ItemMoveIntent {
            source: equipped.item.handle,
            destination: ItemMoveDestination::MainBackpack,
        }).await?;
        require_equipment_move(&mut caster, result, expected).await?;
    }
    Ok(caster)
}

async fn require_equipment_move(
    caster: &mut DevClientSession,
    result: oteryn_dev_client::native_session::ItemMoveOutcomeResult,
    expected: oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> TestResult {
    use oteryn_protocol_oteryn::{CommandStatus, item_view::ItemMoveOutcome};
    evidence(&format!("FIXTURE C17b equipment move command={} sequence={} outcome={result:?}",
        result.command_id, result.result_server_sequence));
    if result.status != CommandStatus::Accepted || result.outcome != ItemMoveOutcome::Moved {
        return Err(format!("C17b equipment move refused: {result:?}").into());
    }
    require_inventory_publication(caster, result.result_server_sequence, expected).await
}

async fn require_inventory_publication(
    caster: &mut DevClientSession,
    result_sequence: u64,
    mut expected: oteryn_protocol_oteryn::item_view::CharacterInventory,
) -> TestResult {
    expected.entries.sort_unstable_by_key(|item| item.handle);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let mut publication = None;
        for event in caster.take_events() {
            match event {
                SessionEvent::Inventory(mut delta) => {
                    delta.value.entries.sort_unstable_by_key(|item| item.handle);
                    if delta.server_sequence <= result_sequence
                        || delta.value != expected || publication.replace(delta.server_sequence).is_some()
                    {
                        return Err(format!("C17b incorrect or duplicate inventory publication: {delta:?}; expected {expected:?}").into());
                    }
                }
                event => require_no_inventory_changes(&[event])?,
            }
        }
        if publication.is_some() {
            evidence(&format!("C17B_INVENTORY_PUBLICATION result_sequence={result_sequence} frame_sequence={publication:?}"));
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("C17b missing first inventory publication for command result sequence {result_sequence}").into());
        }
        caster.service_liveness(Duration::from_millis(25)).await?;
    }
}

/// Consume the one fish already supplied by ordinary starter admission.
/// Global Fish (3578) supplies 144 seconds of food and weighs 5.20 oz.
pub(super) async fn feed_caster(caster: &mut DevClientSession) -> TestResult<harness_support::CapacityChange> {
    use oteryn_dev_client::native_session::test_support::capture_command_results;
    use oteryn_protocol_oteryn::{CommandStatus, rest_status as wire, world_object::UseDisposition};
    let fish = provisioning::item_reference(&provisioning::item_index()?, 3578)?;
    require_no_inventory_changes(&caster.take_events())?;
    let mut expected = caster.inventory().cloned().ok_or("C17b fish inventory absent")?;
    let mut matches = expected.entries.iter().enumerate().filter(|(_, item)| item.item_definition_ref == fish);
    let (index, item) = matches.next().ok_or("C17b starter fish absent")?;
    if item.count.get() != 1 || matches.next().is_some() {
        return Err("C17b expected exactly one starter fish".into());
    }
    let handle = expected.entries.remove(index).handle;
    let (used, receipts) = capture_command_results(caster.use_item(handle)).await;
    let used = used?;
    if used.status != CommandStatus::Accepted || used.disposition != UseDisposition::Committed {
        return Err(format!("C17b fish USE refused: {used:?}").into());
    }
    let [receipt] = receipts.as_slice() else {
        return Err("C17b fish USE requires exactly one command receipt".into());
    };
    let capacity = harness_support::CapacityChange::from_command(receipt, used.command_id, -520)?;
    require_inventory_publication(caster, used.result_server_sequence, expected).await?;
    let reply = caster.session_mut().gated_command(
        wire::CAPABILITY_REST_STATUS_V1, wire::COMMAND_TYPE_REST_STATUS_QUERY, &[],
    ).await?;
    require_mechanic_acceptance(reply.status, "C17b fed status")?;
    let fed = wire::RestStatus::decode(&reply.payload).ok_or("C17b malformed fed status")?;
    if reply.server_sequence <= used.result_server_sequence || !(1..=144_000).contains(&fed.food_remaining_ms) {
        return Err(format!("C17b fish did not establish fed state: {fed:?}").into());
    }
    evidence(&format!("C17B_FOOD item=3578 handle={handle} command={} sequence={} fed_ms={}",
        used.command_id, used.result_server_sequence, fed.food_remaining_ms));
    Ok(capacity)
}

/// Fold the authoritative, session-bound tick stream over the asserted cast debit.
/// Global Sorcerer credits are one HP per 12 seconds and two mana per 3 seconds.
pub(super) fn reconcile_fed_vitals(
    session: &str,
    cast_us: u64,
    next_cast_us: Option<u64>,
    mut expected: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    observed: oteryn_protocol_oteryn::actor_spell::ActorVitals,
) -> TestResult {
    let session = session.replace('-', "");
    let prefix = format!("SEAM_EVIDENCE c17b_periodic_mana session={session} now_us=");
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let mut last_tick = cast_us;
    let mut last_mana = None::<u64>;
    let mut last_health = None::<u64>;
    let mut count = 0;
    for record in log.lines().filter_map(|line| line.strip_prefix(&prefix)) {
        let mut fields = record.split_ascii_whitespace();
        let tick_us = fields.next().ok_or("C17b missing tick clock")?.parse::<u64>()?;
        if tick_us <= cast_us || next_cast_us.is_some_and(|end| tick_us >= end) {
            continue;
        }
        if fields.next() != Some("food=true") || tick_us <= last_tick {
            return Err(format!("C17b unordered or unfed resource tick: {record}").into());
        }
        let mut read = |key: &str| -> TestResult<u32> {
            Ok(fields.next().and_then(|field| field.strip_prefix(key))
                .ok_or_else(|| format!("C17b missing tick field {key}: {record}"))?.parse()?)
        };
        let mana_before = read("mana_before=")?;
        let mana_after = read("mana_after=")?;
        let health_before = read("health_before=")?;
        let health_after = read("health_after=")?;
        if fields.next().is_some() || (mana_before, health_before) != (expected.mana, expected.health)
            || (mana_before, health_before) == (mana_after, health_after)
        {
            return Err(format!("C17b discontinuous fed tick: {record}; expected {expected:?}").into());
        }
        if mana_after != mana_before {
            if mana_after != mana_before.saturating_add(2).min(expected.max_mana)
                || last_mana.is_some_and(|prior| tick_us - prior < 3_000_000)
            {
                return Err(format!("C17b incorrect fed mana credit: {record}").into());
            }
            last_mana = Some(tick_us);
        }
        if health_after != health_before {
            if health_after != health_before.saturating_add(1).min(expected.max_health)
                || last_health.is_some_and(|prior| tick_us - prior < 12_000_000)
            {
                return Err(format!("C17b incorrect fed health credit: {record}").into());
            }
            last_health = Some(tick_us);
        }
        expected.mana = mana_after;
        expected.health = health_after;
        last_tick = tick_us;
        count += 1;
    }
    if expected != observed {
        return Err(format!("C17b unexplained vitals after {count} fed ticks: expected {expected:?}, got {observed:?}").into());
    }
    evidence(&format!("C17B_FED_VITALS session={session} cast_us={cast_us} ticks={count} last_tick_us={last_tick} vitals={observed:?}"));
    Ok(())
}

// Plan with occupancy before sending STEP. An unsuccessful STEP ends the
// journey. It cannot select another tile or another spawn.
pub(super) struct Staging<'a> {
    world: &'a BundleWorld,
    spawn_cells: BTreeSet<TilePos>,
}

impl<'a> Staging<'a> {
    pub(super) fn new(world: &'a BundleWorld, spawns: &oteryn_world_bundle::spawn::Table) -> Self {
        let spawn_cells = spawns
            .sources
            .iter()
            .flat_map(|source| {
                source.points.iter().map(|point| TilePos {
                    x: point.x,
                    y: point.y,
                    floor: source.floor,
                })
            })
            .collect();
        Self { world, spawn_cells }
    }

    fn path(
        &self,
        client: &DevClientSession,
        peer: Option<&DevClientSession>,
        goal: impl Fn(TilePos) -> bool,
    ) -> TestResult<Vec<StepDirection>> {
        let from = tile(client.world_spatial().actor_position)?;
        let occupied = Self::occupied(client, peer)?;
        route_avoiding(self.world, from, goal, |at| {
            !self.spawn_cells.contains(&at) && !occupied.contains(&at)
        })
        .ok_or_else(|| format!("C17b no eligible route from {from:?}").into())
    }

    fn occupied(
        client: &DevClientSession,
        peer: Option<&DevClientSession>,
    ) -> TestResult<BTreeSet<TilePos>> {
        let view = client
            .world_entities()
            .ok_or("C17b route needs an entity snapshot")?;
        Ok(view
            .iter()
            .filter(|entry| &entry.entity.identity != view.own_identity())
            .chain(
                peer.and_then(DevClientSession::world_entities)
                    .into_iter()
                    .flat_map(|view| view.iter()),
            )
            .filter_map(|entry| tile(entry.position).ok())
            .collect())
    }

    async fn return_to_town(&self, client: &mut DevClientSession) -> TestResult {
        let from = tile(client.world_spatial().actor_position)?;
        let occupied = Self::occupied(client, None)?;
        let path = find_route(
            from,
            |at| at == TOWN,
            |at, direction| {
                destination(self.world, at, direction)
                    .filter(|next| in_return_search(*next, from) && !occupied.contains(next))
            },
        ).map_err(|error| format!("C17b no eligible return route from {from:?} to {TOWN:?}: {error}"))?;
        self.walk(client, &path).await
    }

    async fn walk(&self, client: &mut DevClientSession, path: &[StepDirection]) -> TestResult {
        for &direction in path {
            let from = tile(client.world_spatial().actor_position)?;
            let expected =
                destination(self.world, from, direction).ok_or("C17b planned landing absent")?;
            Self::wait_for_free_landing(client, expected).await?;
            let (outcome, _attempts) = harness_support::route_step(client, direction).await?;
            let actual = tile(client.world_spatial().actor_position)?;
            if outcome.status != oteryn_protocol_oteryn::CommandStatus::Accepted
                || outcome.disposition != StepDisposition::Moved
                || outcome.world_spatial_delta.is_none()
                || outcome.step_wait_ms == 0
                || actual != expected
                || actual == from
            {
                let ground = self
                    .world
                    .base()
                    .tile(expected.x, expected.y, expected.floor);
                let occupants = client
                    .world_entities()
                    .into_iter()
                    .flat_map(|view| view.iter())
                    .filter(|entity| tile(entity.position).ok() == Some(expected))
                    .map(|entity| (entity.entity, entity.kind))
                    .collect::<Vec<_>>();
                evidence(&format!(
                    "C17B_STEP_TILE command={} sequence={} at={expected:?} ground={:?} items={:?} walkable={} enterable={} no_logout={} protection_zone={} view_occupants={occupants:?}",
                    outcome.command_id,
                    outcome.result_server_sequence,
                    ground.as_ref().and_then(|tile| tile.ground()),
                    ground.as_ref().map(|tile| tile.ids()),
                    ground.as_ref().is_some_and(|tile| tile.walkable()),
                    self.world.enterable(expected),
                    ground.as_ref().is_some_and(|tile| tile.no_logout()),
                    ground.as_ref().is_some_and(|tile| tile.protection_zone())
                ));
                if outcome.disposition == StepDisposition::Blocked {
                    harness_support::route_occupant(
                        actual == from,
                        occupants.iter().map(|(entity, _)| *entity),
                    )?;
                }
                return Err(format!(
                    "C17b first STEP {direction:?} from={from:?} expected={expected:?} actual={actual:?}: {outcome:?}"
                ).into());
            }
            verdict::Harness::global().progress("walk");
            require_no_inventory_changes(&client.take_events())?;
            client.service_liveness(Duration::from_millis(u64::from(outcome.step_wait_ms))).await?;
            require_no_inventory_changes(&client.take_events())?;
        }
        Ok(())
    }

    async fn wait_for_free_landing(client: &mut DevClientSession, landing: TilePos) -> TestResult {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let mut reported = false;
        loop {
            let view = client
                .world_entities()
                .ok_or("C17b fixture step requires an entity view")?;
            let occupant = view.iter().find(|entity| {
                &entity.entity.identity != view.own_identity()
                    && tile(entity.position).ok() == Some(landing)
            });
            let Some(occupant) = occupant else {
                return Ok(());
            };
            if !reported {
                evidence(&format!(
                    "FIXTURE_PLACEMENT C17b waiting for landing={landing:?} occupant={:?}",
                    occupant.entity
                ));
                reported = true;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(format!(
                    "FIXTURE_PLACEMENT C17b landing={landing:?} remains occupied by {:?} at sequence={}",
                    occupant.entity,
                    client.last_server_sequence()
                )
                .into());
            }
            client.service_liveness(Duration::from_millis(100)).await?;
        }
    }

    pub(super) async fn encounter(
        &self,
        caster: &mut DevClientSession,
        observer: &mut DevClientSession,
        capture: &oteryn_dev_client::native_session::test_support::WireCapture,
    ) -> TestResult {
        // At the north exit, the adjacent observer can see the caster from
        // the protection zone without becoming a second target for the Rat.
        let caster_site = TilePos {
            x: 32369,
            y: 32230,
            floor: -7,
        };
        let observer_site = TilePos {
            y: 32231,
            ..caster_site
        };
        for (site, protected) in [(caster_site, false), (observer_site, true)] {
            let ground = self.world.base().tile(site.x, site.y, site.floor);
            if !self.world.enterable(site)
                || !ground
                    .is_some_and(|tile| tile.walkable() && tile.protection_zone() == protected)
                || self.spawn_cells.contains(&site)
            {
                return Err(format!("C17b staging tile ineligible: {site:?}").into());
            }
        }
        let path = self.path(caster, None, |tile| tile == caster_site)?;
        super::mp::observations::while_servicing_liveness(self.walk(caster, &path), async || {
            capture
                .observe(observer.service_liveness(Duration::from_millis(25)))
                .await?;
            require_no_inventory_changes(&observer.take_events())?;
            Ok(())
        })
        .await??;
        let path = self.path(observer, Some(caster), |tile| tile == observer_site)?;
        provisioning::with_peer_liveness(caster, capture.observe(self.walk(observer, &path)))
            .await?;
        if tile(caster.world_spatial().actor_position)? != caster_site
            || tile(observer.world_spatial().actor_position)? != observer_site
        {
            return Err("C17b staging did not land at the fixed adjacent tiles".into());
        }
        evidence(&format!(
            "FIXTURE_PLACEMENT C17b encounter caster={caster_site:?} observer={observer_site:?}"
        ));
        Ok(())
    }
}

fn in_return_search(at: TilePos, from: TilePos) -> bool {
    let nearest = TilePos {
        x: at.x.clamp(from.x.min(TOWN.x), from.x.max(TOWN.x)),
        y: at.y.clamp(from.y.min(TOWN.y), from.y.max(TOWN.y)),
        floor: at
            .floor
            .clamp(from.floor.min(TOWN.floor), from.floor.max(TOWN.floor)),
    };
    map_journey::in_town(at, nearest)
}

pub(super) async fn place_rat(
    caster: &mut DevClientSession,
) -> TestResult<oteryn_dev_client::EntityRef> {
    if caster.inventory().is_none_or(|inventory| !inventory.equipment.is_empty()) {
        return Err("FIXTURE C17b requires a caster with empty equipment slots".into());
    }
    let defence = read_defence(caster).await?;
    spawn_rat(caster, defence).await
}

struct Defence {
    armour: i64,
    total: Option<i64>,
    equipment: Option<i64>,
}

async fn read_defence(caster: &mut DevClientSession) -> TestResult<Defence> {
    use oteryn_dev_client::client_ui::cyclopedia_character::{
        CyclopediaCharacterPanel, Intent, request,
    };
    use oteryn_protocol_oteryn::cyclopedia_character::{
        CharacterTab,
        combat::{CombatStat, CombatStats},
    };
    let mut panel = CyclopediaCharacterPanel {
        selected: true,
        tab: CharacterTab::Defence,
        ..Default::default()
    };
    let command = request(&mut panel, Intent::Tab).ok_or("C17b defence tab unavailable")?;
    let reply = caster
        .session_mut()
        .gated_command(command.capability, command.kind, &command.payload)
        .await?;
    let receipt = format!(
        "FIXTURE C17b defence tab status={:?} command={} sequence={} payload_bytes={}",
        reply.status, reply.command_id, reply.server_sequence, reply.payload.len()
    );
    evidence(&receipt);
    require_mechanic_acceptance(reply.status, &receipt)?;
    let stats = CombatStats::decode(&reply.payload)
        .map_err(|error| format!("C17b defence tab decode: {error:?}"))?;
    if stats.tab() != CharacterTab::Defence {
        return Err(format!("C17b expected defence tab, received {:?}", stats.tab()).into());
    }
    let armour = stats.get(CombatStat::Armor).ok_or("C17b armour stat absent")?;
    if armour != 0 {
        return Err(format!("FIXTURE C17b unarmoured caster has armour={armour}").into());
    }
    Ok(Defence {
        armour,
        total: stats.get(CombatStat::DefenceTotal),
        equipment: stats.get(CombatStat::DefenceEquipment),
    })
}

async fn spawn_rat(
    caster: &DevClientSession,
    Defence { armour, total, equipment }: Defence,
) -> TestResult<oteryn_dev_client::EntityRef> {
    let position = caster.world_spatial().actor_position;
    let caster_site = tile(position)?;
    let rat_site = TilePos {
        y: caster_site.y.checked_sub(1).ok_or("C17b Rat tile outside the map")?,
        ..caster_site
    };
    let placement = request_fixture_control(
        uuid_text(caster.join_snapshot().game_session_id.as_bytes()),
        "--spawn-at",
        format!("{},{},{}:oteryn:creature.rat", rat_site.x, rat_site.y, position.floor),
    )
    .await
    .map_err(|error| format!("FIXTURE_PLACEMENT C17b Rat failed at {rat_site:?}: {error}"))?;
    let rat = parse_spawned_entity(&placement)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT C17b caster={caster_site:?} rat_site={rat_site:?} rat={rat:?} armour={armour} defence={total:?} equipment_defence={equipment:?}"
    ));
    Ok(rat)
}

pub(super) async fn wait_for_rat_hit(
    caster: &mut DevClientSession,
    rat: oteryn_dev_client::EntityRef,
) -> TestResult<u64> {
    if !caster
        .session_mut()
        .is_selected(oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1)
    {
        return Err("FIXTURE C17b requires analyser hit attribution capability 486".into());
    }
    let caster_tile = tile(caster.world_spatial().actor_position)?;
    require_no_inventory_changes(&caster.take_events())?;
    let visible_health = caster
        .actor_vitals()
        .ok_or("C17b visible caster vitals absent")?
        .health;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    let mut damage = None;
    let mut saw_adjacent = false;
    let wire = oteryn_dev_client::native_session::test_support::WireCapture::default();
    loop {
        wire.observe(caster.service_liveness(Duration::from_millis(100)))
            .await?;
        let rat_tile = caster
            .world_entities()
            .and_then(|view| view.get(&rat))
            .map(|entity| tile(entity.position))
            .transpose()?;
        saw_adjacent |= rat_tile.is_some_and(|at| {
            at.floor == caster_tile.floor
                && at
                    .x
                    .abs_diff(caster_tile.x)
                    .max(at.y.abs_diff(caster_tile.y))
                    == 1
        });
        if let Some(hit) = rat_damage(caster, rat) {
            damage.get_or_insert(hit);
        }
        let health = caster
            .actor_vitals()
            .ok_or("C17b visible caster vitals absent")?
            .health;
        if let Some((sequence, amount)) = damage
            && saw_adjacent && visible_health.checked_sub(health) == Some(amount) {
            evidence(&format!(
                "FIXTURE C17b attributed_rat_damage sequence={sequence} damage={amount} health_before={visible_health} health_after={health}"
            ));
            return Ok(sequence);
        }
        if tokio::time::Instant::now() >= deadline {
            let (received, _) = wire.take();
            if let Some((sequence, bytes)) = received.iter().rev().find_map(|bytes| {
                let frame = oteryn_protocol_oteryn::decode_wire_envelope(bytes).ok()?;
                if frame.message_type() != oteryn_protocol_oteryn::MessageType::StateDelta {
                    return None;
                }
                let delta = oteryn_protocol_oteryn::decode_state_delta(frame.payload()).ok()?;
                (delta.domain_id == 15).then_some((frame.server_sequence(), bytes))
            }) {
                let hex = bytes
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>();
                evidence(&format!(
                    "C17B_RAT_LAST_ANALYSER_FRAME sequence={sequence} frame={hex}"
                ));
            }
            return Err(format!("FIXTURE_PLACEMENT C17b Rat timeout exact_rat={rat:?} last_tile={rat_tile:?} saw_adjacent={saw_adjacent} attributed_hit={damage:?} health_before={visible_health} health_after={health}").into());
        }
    }
}

pub(super) async fn require_rat_stops(
    caster: &mut DevClientSession,
    rat: oteryn_dev_client::EntityRef,
) -> TestResult {
    let hidden_health = caster
        .actor_vitals()
        .ok_or("C17b hidden caster vitals absent")?
        .health;
    let no_damage_until = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < no_damage_until {
        caster.service_liveness(Duration::from_millis(100)).await?;
        if rat_damage(caster, rat).is_some()
            || caster
                .actor_vitals()
                .is_none_or(|vitals| vitals.health < hidden_health)
        {
            return Err("step=monster-drops-invisible observed=attributed-rat-damage-after-cast need=AI-invisibility-filter".into());
        }
    }
    Ok(())
}

// The full-row caster wears no armour or shield. A plain spear replaces
// fist defence with zero without changing the Rat or its damage rolls.
async fn full_caster_loadout(caster: &mut DevClientSession) -> TestResult<Defence> {
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;
    let spear = provisioning::item_reference(&provisioning::item_index()?, SPEAR)?;
    require_no_inventory_changes(&caster.take_events())?;
    let mut expected = caster.inventory().cloned().ok_or("C17b spear baseline absent")?;
    if !expected.equipment.is_empty() {
        return Err("C17b spear equip requires empty equipment slots".into());
    }
    let index = expected.entries.iter().position(|item| item.item_definition_ref == spear)
        .ok_or("C17b seeded spear absent")?;
    let item = expected.entries.remove(index);
    expected.equipment.push(oteryn_protocol_oteryn::item_view::EquippedItem {
        slot: EquipmentSlot::RightHand, item,
    });
    let result = caster.session_mut().equip_item_definition(spear).await?;
    require_equipment_move(caster, result, expected).await?;
    let defence = read_defence(caster).await?;
    if defence.total != Some(0) || defence.equipment != Some(0) {
        return Err(format!("FIXTURE C17b spear defence total={:?} equipment={:?}", defence.total, defence.equipment).into());
    }
    Ok(defence)
}

// Global base Sorcerer, including a Premium character without promotion:
pub(super) struct InvisibleCastAttempt {
    pub(super) outcome: oteryn_dev_client::CastOutcome,
    pub(super) frames: Vec<Vec<u8>>,
}

pub(super) async fn cast_invisible(
    caster: &mut DevClientSession,
    spell: std::num::NonZeroU32,
) -> TestResult<Vec<InvisibleCastAttempt>> {
    use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_wire_envelope};
    const MAX_ATTEMPTS: u32 = 3;
    let baseline = caster.actor_vitals().copied().ok_or("C17b pre-cast vitals absent")?;
    let inventory = caster.inventory().cloned();
    let combat = caster.session_mut().combat_state().cloned();
    let session = uuid_text(caster.join_snapshot().game_session_id.as_bytes()).replace('-', "");
    let mut attempts = Vec::<InvisibleCastAttempt>::new();
    for attempt in 1..=MAX_ATTEMPTS {
        let (outcome, frames) = oteryn_dev_client::native_session::test_support::capture_command_results(
            caster.cast_spell(spell, SpellTarget::None, false),
        ).await;
        let outcome = outcome?;
        if outcome.disposition != SpellCastDisposition::Cast || outcome.status != CommandStatus::Accepted {
            let raw = frames.iter().map(|frame| frame.iter().map(|byte| format!("{byte:02x}")).collect::<String>()).collect::<Vec<_>>();
            evidence(&format!("C17B_CAST_REFUSAL attempt={attempt} command={} sequence={} outcome={:?} frames={raw:?}",
                outcome.command_id, outcome.result_server_sequence, outcome.disposition));
        }
        let [frame] = frames.as_slice() else { return Err("C17b expected exactly one cast result".into()) };
        let envelope = decode_wire_envelope(frame)?;
        let reply = decode_command_result(envelope.payload())?;
        if envelope.server_sequence() != outcome.result_server_sequence
            || reply.command_id != outcome.command_id || reply.status != outcome.status
            || reply.payload.is_empty()
            || attempts.last().is_some_and(|last| last.outcome.command_id >= outcome.command_id)
        {
            return Err("C17b cast receipt or fresh command ID mismatch".into());
        }
        if outcome.status == CommandStatus::Accepted && outcome.disposition == SpellCastDisposition::Cast {
            attempts.push(InvisibleCastAttempt { outcome, frames });
            return Ok(attempts);
        }
        if outcome.status != CommandStatus::Rejected || outcome.disposition != SpellCastDisposition::Rejected {
            return Err(format!("C17b cast returned unexpected refusal {outcome:?}").into());
        }
        let path = required("NODE_BOOT_CAST_EVIDENCE_LOG")?;
        let prefix = format!("SEAM_EVIDENCE c17b_cast_unstarted session={session} command={} server_us=", outcome.command_id);
        let log = std::fs::read_to_string(path)?;
        let mut records = log.lines().filter_map(|line| line.strip_prefix(&prefix));
        let stamp: u64 = records.next().ok_or("C17b Rejected lacks a not-started marker")?.parse()?;
        if stamp == 0 || records.next().is_some() {
            return Err("C17b invalid or duplicate not-started marker".into());
        }
        if outcome.actor_vitals_delta.is_some()
            || caster.actor_vitals() != Some(&baseline)
            || caster.inventory() != inventory.as_ref()
            || caster.session_mut().combat_state() != combat.as_ref()
            || caster.take_events().iter().any(|event| matches!(event,
                SessionEvent::ActorVitals(_) | SessionEvent::ActorCooldowns(_)
                | SessionEvent::ActorCombatState(_) | SessionEvent::Inventory(_)
                | SessionEvent::InventoryCapacity(_) | SessionEvent::ContainerViews(_)
                | SessionEvent::OpenContainer(_) | SessionEvent::GatedSnapshotReplaced(_)))
        {
            return Err("C17b state changed across not-started cast refusal".into());
        }
        evidence(&format!("C17B_CAST_NOT_STARTED attempt={attempt} command={} sequence={} server_us={stamp}",
            outcome.command_id, outcome.result_server_sequence));
        attempts.push(InvisibleCastAttempt { outcome, frames });
        if attempt < MAX_ATTEMPTS {
            evidence(&format!("C17B_CAST_RETRY after_attempt={attempt} server_us={stamp}"));
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    Err("C17b exhausted three cast attempts without a successful Cast".into())
}

// https://tibia.fandom.com/wiki/Sorcerer#Regeneration
// Vitals frames contain full pool values but no tick timestamp. Prove at most
// one credit per pool within a sub-period window, even across buffered frames.
pub(super) fn verify_recast(
    outcome: &oteryn_dev_client::native_session::CastOutcome,
    paid: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    sequence: u64,
    after: Option<oteryn_protocol_oteryn::actor_spell::ActorVitals>,
    events: &[SessionEvent],
    elapsed: Duration,
) -> TestResult {
    require_mechanic_acceptance(outcome.status, "C17b cooldown recast")?;
    if outcome.disposition != SpellCastDisposition::CoolingDown
        || outcome.actor_vitals_delta.is_some() || outcome.result_server_sequence <= sequence {
        return Err(format!("C17b invalid cooldown receipt {outcome:?} after sequence={sequence}").into());
    }
    let mut observed = paid;
    let mut last = sequence;
    for event in events {
        let SessionEvent::ActorVitals(delta) = event else { continue };
        if delta.server_sequence <= sequence { continue; }
        if delta.server_sequence <= last || delta.server_sequence >= outcome.result_server_sequence {
            return Err(format!("C17b out-of-order recast vitals sequence={}", delta.server_sequence).into());
        }
        verify_regen_credit(paid, observed, delta.value, elapsed)?;
        observed = delta.value;
        last = delta.server_sequence;
    }
    if after != Some(observed) {
        return Err(format!("C17b unexplained recast vitals paid={paid:?} observed={observed:?} after={after:?}").into());
    }
    evidence(&format!("C17b cooldown vitals before_sequence={sequence} after_sequence={} elapsed_ms={} mana={}->{} health={}->{}", outcome.result_server_sequence, elapsed.as_millis(), paid.mana, observed.mana, paid.health, observed.health));
    Ok(())
}

fn verify_regen_credit(
    paid: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    previous: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    next: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    elapsed: Duration,
) -> TestResult {
    let credit = |initial: u32, previous: u32, next: u32, cap: u32, amount: u32, seconds| {
        next == previous || (previous == initial && next > previous
            && next == previous.saturating_add(amount).min(cap)
            && elapsed < Duration::from_secs(seconds))
    };
    if !credit(paid.health, previous.health, next.health, paid.max_health, 1, 12)
        || !credit(paid.mana, previous.mana, next.mana, paid.max_mana, 2, 3)
        || (oteryn_protocol_oteryn::actor_spell::ActorVitals {
            health: previous.health,
            mana: previous.mana,
            ..next
        }) != previous {
        return Err(format!("C17b unproved recast regeneration before={previous:?} after={next:?} window_ms={}", elapsed.as_millis()).into());
    }
    Ok(())
}

fn require_continuous_visibility(
    observer: &mut DevClientSession,
    caster: oteryn_dev_client::EntityRef,
) -> TestResult {
    if observer.take_events().into_iter().any(|event| matches!(event,
        SessionEvent::WorldSpatialEntities(delta)
            if delta.value.leave.iter().any(|entity| entity.identity == caster.identity)))
        || !visible(observer, caster)
    {
        return Err("C17b invisible caster left the observer view before logout".into());
    }
    Ok(())
}

fn verify_unchanged_recast(
    caster: &mut DevClientSession,
    outcome: &oteryn_dev_client::native_session::CastOutcome,
    paid: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    sequence: u64,
) -> TestResult {
    let events = caster.take_events();
    require_no_inventory_changes(&events)?;
    // A revision-only vitals refresh can arrive between the two command receipts.
    // Any actual credit is reconciled against the session's fed tick evidence.
    verify_recast(outcome, paid, sequence, caster.actor_vitals().copied(), &events, Duration::ZERO)
}

fn verify_rat_damage(
    caster: &DevClientSession,
    rat: oteryn_dev_client::EntityRef,
    command_id: u64,
    command_sequence: u64,
    amount: u64,
) -> TestResult {
    use harness_support::{DamageKey, DamageValue, ServerDamageEvidence};
    let session = u128::from_be_bytes(*caster.join_snapshot().game_session_id.as_bytes());
    let target = u128::from_be_bytes(rat.identity);
    let generation = rat.generation;
    let prefix = format!("SEAM_EVIDENCE c17b_swing session={session:032x} command={command_id} target={target:032x}/{generation} damage=");
    let key = DamageKey { target: rat, command_id, server_sequence: command_sequence };
    let log = std::fs::read_to_string(required("NODE_BOOT_CAST_EVIDENCE_LOG")?)?;
    let receipts = log.lines().filter_map(|line| line.strip_prefix(&prefix))
        .map(|value| value.parse::<u64>().map(|damage| ServerDamageEvidence {
            key,
            value: DamageValue::Hit(damage),
        }))
        .collect::<Result<Vec<_>, _>>()?;
    harness_support::server_damage_oracle(key, DamageValue::Hit(amount), &receipts)
}

fn live_rat_tile(
    caster: &DevClientSession,
    rat: oteryn_dev_client::EntityRef,
    phase: &str,
) -> TestResult<TilePos> {
    let sequence = caster.last_server_sequence();
    let entity = caster.world_entities().and_then(|view| view.get(&rat))
        .ok_or_else(|| format!("C17b exact Rat absent phase={phase} rat={rat:?} sequence={sequence}"))?;
    let position = tile(entity.position)?;
    evidence(&format!("C17B_RAT_TARGET phase={phase} rat={rat:?} position={position:?} sequence={sequence}"));
    Ok(position)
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
    let fixture = character_prep::dedicated_character(clients, "NODE_BOOT_C17B_ACCOUNT").await?;
    let caster_clients = fixture.clients(clients);
    let book = spell_book()?;
    let spell = book
        .spoken("utana vid")
        .ok_or("step=cast observed=words-unresolved need=Invisibility-catalog")?
        .spell;
    let crate::spell::ManaCost::Fixed(cost) = spell.mana else {
        return Err("step=cast observed=non-fixed-mana need=assertable-cost".into());
    };
    if cost != 440 {
        return Err(format!("C17b served mana cost={cost} expected=440 per Global Tibia").into());
    }
    let mut caster = prepare_caster(&caster_clients, "C17b.full", 0xb1, spell, Some((SPEAR, SPEAR_COUNT)), None)
        .await
        .map_err(|error| format!("step=invisibility-access spell=utana vid: {error}"))?;
    let defence = full_caster_loadout(&mut caster).await?;
    let mut observer = connect_with_capacity(clients, 0xb2, 0).await?;
    let staging = Staging::new(world, &metadata.spawns);
    let capture = oteryn_dev_client::native_session::test_support::WireCapture::default();
    staging.encounter(&mut caster, &mut observer, &capture).await?;
    drop(capture);
    let food = feed_caster(&mut caster).await?;
    let rat = spawn_rat(&caster, defence).await?;
    let caster_ref = own(&caster)?;
    let pre_damage =
        provisioning::with_peer_liveness(&mut observer, wait_for_rat_hit(&mut caster, rat)).await?;
    row.pass("monster-targets-visible", pre_damage)?;
    observer
        .service_liveness(Duration::from_millis(100))
        .await?;
    if !visible(&observer, caster_ref) {
        return Err("C17b observer did not see the caster before casting".into());
    }
    row.pass("player-sees-visible", observer.last_server_sequence())?;
    if invisibility_remaining(&mut caster).await?.is_some() {
        return Err("C17b caster already invisible before the cast".into());
    }
    let before = caster
        .actor_vitals()
        .copied()
        .ok_or("step=cast observed=vitals-absent")?;
    require_no_inventory_changes(&caster.take_events())?;
    require_no_inventory_changes(&observer.take_events())?;
    let invisible = spell_index(&book)?;
    let light = super::client_spell_journey::spell_index(&book, "utevo lux")?;
    if before.mana < 460 {
        return Err("C17b lacks mana for the 20-mana Support cooldown probe".into());
    }
    let attempts = cast_invisible(&mut caster, invisible).await?;
    let accepted = attempts.last().ok_or("C17b missing accepted cast attempt")?;
    let cast = &accepted.outcome;
    require_mechanic_acceptance(cast.status, "C17b.full Invisibility")?;
    let session_text = uuid_text(caster.join_snapshot().game_session_id.as_bytes());
    let before = authoritative_cast_health(&session_text, cast.command_id, before)?;
    super::client_row_c17b::verify_cast_cost(
        before,
        cast.actor_vitals_delta.as_ref()
            .filter(|delta| delta.server_sequence > cast.result_server_sequence)
            .ok_or("C17b Invisibility has no ordered vitals receipt")?.value,
    )?;
    if cast.disposition != SpellCastDisposition::Cast {
        return Err(format!("C17b expected committed Invisibility, got {cast:?}").into());
    }
    row.pass("cast-and-cost", cast.result_server_sequence)?;
    let paid = cast.actor_vitals_delta.as_ref().ok_or("C17b cast vitals absent")?;
    let support = caster.cast_spell(light, SpellTarget::None, false).await?;
    verify_unchanged_recast(&mut caster, &support, paid.value, paid.server_sequence)?;
    row.pass("cooldown-no-cost", support.result_server_sequence)?;
    let (active, _) = require_online_invisibility(&mut caster).await?;
    require_rat_stops(&mut caster, rat).await?;
    row.pass("monster-drops-invisible", cast.result_server_sequence)?;
    observer
        .service_liveness(Duration::from_millis(100))
        .await?;
    require_continuous_visibility(&mut observer, caster_ref)?;
    row.pass("player-sees-invisible", observer.last_server_sequence())?;
    use oteryn_protocol_oteryn::{
        attack::AttackIntentDisposition,
        presentation::{PresentationEventKind, PresentationValueKind},
    };
    let rat_position = caster
        .world_entities()
        .and_then(|view| view.get(&rat))
        .ok_or("C17b exact Rat absent before caster attack")?
        .position;
    let rat_tile = tile(rat_position)?;
    let approach = staging.path(&caster, Some(&observer), |at| {
        at.floor == rat_tile.floor && at.x.abs_diff(rat_tile.x).max(at.y.abs_diff(rat_tile.y)) == 1
    })?;
    full_e2ef5::with_observer_liveness(&mut observer, staging.walk(&mut caster, &approach)).await?;
    if invisibility_remaining(&mut caster).await?.is_none_or(|time| time <= 0) {
        return Err("C17b caster lost Invisible before attacking the Rat".into());
    }
    let current_rat_tile = live_rat_tile(&caster, rat, "attack")?;
    let caster_tile = tile(caster.world_spatial().actor_position)?;
    if current_rat_tile.floor != caster_tile.floor
        || current_rat_tile.x.abs_diff(caster_tile.x).max(current_rat_tile.y.abs_diff(caster_tile.y)) != 1
    {
        return Err(format!("C17b exact Rat moved out of melee reach: caster={caster_tile:?} rat={current_rat_tile:?}").into());
    }
    require_no_inventory_changes(&caster.take_events())?;
    let selected = caster.session_mut().attack_target(Some(&rat)).await?;
    if selected.disposition != AttackIntentDisposition::Ok {
        return Err(format!("C17b Rat target refused: {selected:?}").into());
    }
    let (damage, amount, killed) = full_e2ef5::with_observer_liveness(&mut observer, async {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        let mut hit = None;
        let mut rat_left = false;
        let mut last_target = None;
        loop {
            for event in caster.take_events() {
                match event {
                    SessionEvent::Presentation(delta) if delta.server_sequence > selected.result_server_sequence => {
                        for event in delta.value {
                            if let PresentationEventKind::ValueText {
                                kind: PresentationValueKind::DamageDealt,
                                attacker: Some(attacker), target, primary, ..
                            } = event.kind
                                && attacker == caster_ref && target == rat && primary.value > 0
                            {
                                if hit.replace((delta.server_sequence, primary.value)).is_some() {
                                    return Err("C17b received multiple hits from the first Rat selection".into());
                                }
                            }
                        }
                    }
                    SessionEvent::WorldSpatialEntities(delta) if delta.server_sequence > selected.result_server_sequence => {
                        rat_left |= delta.value.leave.contains(&rat);
                    }
                    SessionEvent::ActorCombatState(delta) if delta.server_sequence > selected.result_server_sequence => {
                        if delta.value.target.is_some_and(|target| target != rat) {
                            return Err("C17b selected a different attack target".into());
                        }
                        last_target = Some(delta.value.target);
                    }
                    _ => {}
                }
            }
            if let Some((sequence, amount)) = hit {
                // Global Rat has 20 HP. A lethal first hit must publish the exact
                // Rat's departure and the server-driven target clear.
                if amount == 20 {
                    if rat_left && last_target == Some(None) {
                        return Ok((sequence, amount, true));
                    }
                } else if amount < 20 && !rat_left && last_target == Some(Some(rat)) {
                    return Ok((sequence, amount, false));
                } else if amount > 20 || rat_left || last_target == Some(None) {
                    return Err(format!("C17b inconsistent Rat damage {amount}, departure={rat_left}, target={last_target:?}").into());
                }
            }
            if tokio::time::Instant::now() >= deadline { return Err("C17b invisible caster did not damage the exact Rat".into()); }
            caster.service_liveness(Duration::from_millis(100)).await?;
        }
    }).await?;
    verify_rat_damage(&caster, rat, selected.command_id, selected.result_server_sequence, amount)?;
    if !killed {
        full_e2ef5::with_observer_liveness(&mut observer, async {
            if caster.session_mut().combat_state().is_none_or(|state| state.target != Some(rat)) {
                return Err("C17b first Rat selection was absent before clear".into());
            }
            let clear = caster.session_mut().attack_target(None).await?;
            require_mechanic_acceptance(clear.status, "C17b Rat target clear")?;
            if clear.disposition != AttackIntentDisposition::Ok {
                return Err(format!("C17b Rat target clear refused: {clear:?}").into());
            }
            // Domain 10 follows the command result on the same connection.
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            loop {
                if caster.take_events().into_iter().any(|event| {
                    matches!(event, SessionEvent::ActorCombatState(delta)
                        if delta.server_sequence > clear.result_server_sequence && delta.value.target.is_none())
                }) && caster
                    .session_mut()
                    .combat_state()
                    .is_some_and(|state| state.target.is_none())
                {
                    return Ok(());
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!("C17b Rat target did not clear after {clear:?}").into());
                }
                caster.service_liveness(Duration::from_millis(50)).await?;
            }
        })
        .await?;
    }
    if invisibility_remaining(&mut caster).await?.is_none_or(|time| time <= 0) {
        return Err("C17b caster lost Invisible by the attributed hit and target clear".into());
    }
    row.pass("caster-damages-rat", damage)?;
    let session = caster.join_snapshot().game_session_id;
    full_e2ef5::with_observer_liveness(&mut observer, wait_rat_combat_end(&mut caster)).await?;
    let (pre_logout, pre_sequence) = full_e2ef5::with_observer_liveness(
        &mut observer, require_online_invisibility(&mut caster)
    ).await?;
    require_continuous_visibility(&mut observer, caster_ref)?;
    let position = caster.world_spatial().actor_position;
    let vitals = caster.actor_vitals().ok_or("C17b pre-logout vitals missing")?;
    let durable_vitals = *vitals;
    let session_text = uuid_text(session.as_bytes());
    let committed_us = server_clock(&session_text, cast.command_id, "c17b_cast_clock", "committed_us")?;
    reconcile_fed_vitals(&session_text, committed_us, None, paid.value, durable_vitals)?;
    require_no_inventory_changes(&caster.take_events())?;
    full_e2ef5::with_observer_liveness(&mut observer, logout_with_capacity(&mut caster, clients.url, Some(food))).await?;
    require_no_inventory_changes(&caster.take_events())?;
    let committed_timer = persisted_invisibility(&caster_clients, position, durable_vitals, false).await?;
    wait_visible(&mut observer, caster_ref, false).await?;
    full_e2ef5::with_observer_liveness(&mut observer, async {
        tokio::time::sleep(Duration::from_secs(20)).await;
        Ok(())
    }).await?;
    caster = full_e2ef5::with_observer_liveness(
        &mut observer,
        connect_with_capacity(&caster_clients, 0xb3, 0),
    )
    .await?;
    if caster.join_snapshot().game_session_id == session {
        return Err("C17b fresh admission reused the original session".into());
    }
    let admitted_position = caster.world_spatial().actor_position;
    let admitted_vitals = caster.actor_vitals().copied();
    evidence(&format!("C17B_FULL_ADMISSION expected_position={position:?} actual_position={admitted_position:?} expected_mana_soul={durable_vitals:?} actual_mana_soul={admitted_vitals:?} sequence={}", caster.last_server_sequence()));
    if admitted_position != position || admitted_vitals != Some(durable_vitals) {
        return Err("C17b fresh admission persisted fields differed; see C17B_FULL_ADMISSION".into());
    }
    let fresh_ref = own(&caster)?;
    if fresh_ref == caster_ref {
        return Err("C17b fresh admission reused entity incarnation".into());
    }
    let (post_login, post_sequence) = full_e2ef5::with_observer_liveness(
        &mut observer, require_invisibility_lifetime(&mut caster, committed_timer)
    ).await?;
    if persisted_invisibility(&caster_clients, position, durable_vitals, false).await? != committed_timer
        || post_login > pre_logout
    {
        return Err("C17b committed Invisible timer disagrees with logout or fresh admission".into());
    }
    evidence(&format!("C17B_FULL_TIMER pre_sequence={pre_sequence} post_sequence={post_sequence} before_ms={pre_logout} after_ms={post_login} committed_us={committed_timer}"));
    if pre_logout >= active {
        return Err("C17b Invisible timer did not decrease during the online encounter".into());
    }
    let enter_sequence = wait_visible(&mut observer, fresh_ref, true).await?;
    row.pass("fresh-admission-condition", enter_sequence)?;
    provisioning::with_peer_liveness(&mut observer, staging.return_to_town(&mut caster)).await?;
    logout_with_capacity(&mut caster, clients.url, None).await?;
    staging.return_to_town(&mut observer).await?;
    logout_with_capacity(&mut observer, clients.url, None).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recast_regeneration_rejects_a_charge_and_unproved_credits() -> TestResult {
        use oteryn_protocol_oteryn::actor_spell::ActorVitals;
        let paid = ActorVitals { mana: 460, max_mana: 900, health: 314, max_health: 320, ..Default::default() };
        let next = ActorVitals { mana: 462, health: 315, ..paid };
        let elapsed = Duration::from_secs(1);
        verify_regen_credit(paid, paid, paid, elapsed)?;
        verify_regen_credit(paid, paid, next, elapsed)?;
        assert!(verify_regen_credit(paid, next, ActorVitals { mana: 22, ..next }, elapsed).is_err());
        assert!(verify_regen_credit(paid, next, ActorVitals { mana: 464, ..next }, elapsed).is_err());
        assert!(verify_regen_credit(paid, paid, next, Duration::from_secs(3)).is_err());
        Ok(())
    }

    #[test]
    fn return_search_includes_landings_outside_the_town_window() {
        let from = TilePos {
            x: 32536,
            y: 32514,
            floor: -7,
        };
        let next = TilePos {
            y: from.y - 1,
            ..from
        };
        assert!(!map_journey::in_town(next, TOWN));
        assert!(in_return_search(next, from));
        assert!(in_return_search(TOWN, from));
        assert!(!in_return_search(
            TilePos {
                y: u16::MAX,
                ..from
            },
            from
        ));
    }

    #[test]
    fn row_requires_every_lifecycle_receipt() -> TestResult {
        let mut row = Row::new();
        for (index, action) in ACTIONS.iter().enumerate() {
            assert!(row.pass(action, u64::try_from(index + 1)?).is_ok());
        }
        assert!(ACTIONS.iter().all(|action| row.passed.contains(action)));
        Ok(())
    }
}
