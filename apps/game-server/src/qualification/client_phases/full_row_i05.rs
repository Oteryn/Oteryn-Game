//! I05 full-row journey: general timed items, equipment charges and transforms.
//!
//! Concrete player scenario, derived from matrix row I05, Global Energy Ring behavior,
//! and `timed_item_clock` (the live server owner):
//! Refusal probes cross a wire barrier before checking all inventory state.
//! Equipment moves assert exclusive custody in both directions. The first
//! move is also replayed through the native client using this run's capture.
use super::client_row_i05::{
    check_durable_move, committed_capacity, durable_inventory, durable_ring, ring_custody,
    verify_move_custody, without_handle,
};
use super::*;
use oteryn_protocol_oteryn::{item_view as items, timed_item as timed};
use std::num::NonZeroU32;

const ENERGY_RING: u32 = 3051;
const ACTIVE_ENERGY_RING: u32 = 3088;
const FULL_DURATION_MS: u64 = 600_000;
const OWNER_TICK_MS: u64 = 1_000;

struct Journey {
    step: usize,
    started: std::time::Instant,
}

impl Journey {
    fn new() -> Self {
        Self {
            step: 0,
            started: std::time::Instant::now(),
        }
    }
    fn passed(&mut self, step: usize, observation: &str) {
        self.step = step;
        evidence(&format!(
            "I05_CHECK step={step} PASS observed={observation}"
        ));
    }
    fn finish(self, result: TestResult) {
        if let Err(error) = &result {
            evidence(&format!("I05_GAP step={} observed={error}", self.step + 1));
        }
        evidence(&format!(
            "e2e_all scenario=I05.full status={} seconds={:.3}",
            if result.is_ok() && self.step == 8 {
                "CAPTURED"
            } else {
                "FAIL"
            },
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Journey::new();
    let result = verdict::indexed_timeout(
        Duration::from_secs(900),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
    row.finish(match result {
        Ok(result) => result,
        Err(_) => Err("journey-timeout:no-server-reply-within-900s".into()),
    });
}

async fn timed_command(
    client: &mut oteryn_dev_client::DevClientSession,
    action: timed::TimedAction,
    target: items::ItemHandle,
    expected_revision: u64,
) -> TestResult<timed::TimedItemResult> {
    let payload = timed::encode_timed_item_intent(timed::TimedItemIntent {
        action,
        target,
        expected_revision,
        npc: None,
    })
    .map_err(|error| format!("timed-intent-encode:{error:?}"))?;
    let reply = client
        .session_mut()
        .gated_command(
            timed::CAPABILITY_TIMED_ITEM_V1,
            timed::COMMAND_TYPE_TIMED_ITEM_INTENT,
            &payload,
        )
        .await?;
    let result = timed::decode_timed_item_result(&reply.payload)
        .map_err(|error| format!("timed-result-decode:{error:?}:envelope={reply:?}"))?;
    let typed_inspection = action == timed::TimedAction::Inspect
        && result.disposition == timed::TimedDisposition::Stale;
    let expected = if result.disposition == timed::TimedDisposition::Ok || typed_inspection {
        CommandStatus::Accepted
    } else {
        CommandStatus::Rejected
    };
    if reply.status != expected {
        return Err(format!(
            "timed-command-status-mismatch:expected={expected:?}:envelope={reply:?}"
        )
        .into());
    }
    if result.disposition != timed::TimedDisposition::Ok {
        evidence(&format!(
            "I05_REFUSAL target={target} action={action:?} envelope={reply:?}"
        ));
    }
    Ok(result)
}

fn reference(id: u32) -> TestResult<NonZeroU32> {
    let index = provisioning::item_index()?;
    provisioning::item_reference(&index, id)
}

fn inventory(
    client: &oteryn_dev_client::DevClientSession,
) -> TestResult<&items::CharacterInventory> {
    client.inventory().ok_or("i05-inventory-missing".into())
}

async fn refusal_probe(
    client: &mut oteryn_dev_client::DevClientSession,
    action: timed::TimedAction,
    target: items::ItemHandle,
    revision: u64,
) -> TestResult<timed::TimedItemResult> {
    let before = inventory(client)?.clone();
    let containers = client.session_mut().container_views().cloned();
    let open_container = client.session_mut().open_container().cloned();
    reject_item_events(client)?;
    let refused = timed_command(client, action, target, revision).await?;
    // The server writes command effects before it can answer this next command.
    let barrier_target = if action == timed::TimedAction::Inspect {
        items::ItemHandle::new(u64::MAX - 1).ok_or("i05-invalid-barrier-handle")?
    } else {
        target
    };
    let barrier = timed_command(client, timed::TimedAction::Inspect, barrier_target, 0).await?;
    let inventory_delta = client.take_events().iter().any(|event| {
        matches!(
            event,
            oteryn_dev_client::SessionEvent::Inventory(_)
                | oteryn_dev_client::SessionEvent::ContainerViews(_)
                | oteryn_dev_client::SessionEvent::OpenContainer(_)
        )
    });
    if refused != timed::TimedItemResult::refused(timed::TimedDisposition::Stale)
        || !rollback_unchanged(&before, inventory(client)?, inventory_delta)
        || client.session_mut().container_views() != containers.as_ref()
        || client.session_mut().open_container() != open_container.as_ref()
    {
        return Err(format!(
            "i05-refusal-not-rollback-safe:reply={refused:?}:inventory-delta={inventory_delta}"
        )
        .into());
    }
    if action == timed::TimedAction::Inspect && barrier != refused {
        return Err(format!("i05-unknown-barrier-mismatch: {barrier:?}").into());
    }
    Ok(barrier)
}

fn reject_item_events(client: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    super::client_row_i05::check_item_events(client.take_events(), None)
}

fn rollback_unchanged(
    before: &items::CharacterInventory,
    after: &items::CharacterInventory,
    inventory_delta: bool,
) -> bool {
    !inventory_delta && before == after
}

const STALE_PROBE_ACTION: timed::TimedAction = timed::TimedAction::Use;

fn has_paused_budget(
    first: &timed::TimedItemResult,
    later: &timed::TimedItemResult,
    expected_ms: u64,
) -> bool {
    first.disposition == timed::TimedDisposition::Ok
        && expected_ms > 0
        && first.remaining_ms == Some(expected_ms)
        && first == later
}

async fn server_ms(database: &mut sqlx::PgConnection) -> TestResult<u64> {
    let time: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(database)
            .await?;
    Ok(u64::try_from(time)?)
}

fn owner_clock(
    session: oteryn_protocol_oteryn::GameSessionId,
    instance: &str,
    retired: bool,
) -> TestResult<(u64, u64)> {
    let log = std::fs::read_to_string(required("NODE_BOOT_ASSERTED_LOGOUT_LOG")?)?;
    let prefix = format!(
        "I05_OWNER_CLOCK session={} item={instance} ",
        uuid_text(session.as_bytes())
    );
    let mut start = None;
    let mut checkpoint = None;
    for line in log.lines().filter_map(|line| line.strip_prefix(&prefix)) {
        if let Some(time) = line.strip_prefix("start_ms=") {
            if start.replace(time.parse()?).is_some() {
                return Err("i05-owner-clock-restarted-in-session".into());
            }
        } else if let Some((time, outcome)) = line
            .strip_prefix("checkpoint_ms=")
            .and_then(|line| line.split_once(" retired="))
            && outcome == retired.to_string()
        {
            if checkpoint.replace(time.parse()?).is_some() && !retired {
                return Err("i05-unexpected-extra-logout-checkpoint".into());
            }
        }
    }
    Ok((
        start.ok_or("i05-owner-clock-start-missing")?,
        checkpoint.ok_or("i05-owner-checkpoint-missing")?,
    ))
}

fn budget(result: timed::TimedItemResult) -> TestResult<u64> {
    match result.remaining_ms {
        Some(ms) if result.disposition == timed::TimedDisposition::Ok && !result.retired => Ok(ms),
        _ => Err(format!("i05-timer-budget-missing:reply={result:?}").into()),
    }
}

fn verify_timer_readback(
    item: &super::client_row_i05::DurableItem,
    wire: timed::TimedItemResult,
) -> TestResult {
    let remaining = i64::try_from(budget(wire)?)?;
    if item.remaining_ms != Some(remaining)
        || item.timer_revision.as_deref() != Some(wire.revision.to_string().as_str())
        || wire.charges.is_some()
        || wire.fee_gold != 0
    {
        return Err(format!("i05-timer-readback-disagrees:durable={item:?}:wire={wire:?}").into());
    }
    Ok(())
}

async fn asserted_logout(
    client: &mut oteryn_dev_client::DevClientSession,
    url: &str,
) -> TestResult {
    reject_item_events(client)?;
    harness_support::asserted_logout(client, url).await?;
    reject_item_events(client)
}

fn check_shield_hit(
    session: oteryn_protocol_oteryn::GameSessionId,
    attacker: oteryn_dev_client::EntityRef,
    before: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    hit: &oteryn_dev_client::AppliedDelta<oteryn_protocol_oteryn::actor_spell::ActorVitals>,
) -> TestResult {
    use harness_support::{DamageKey, DamageValue, ServerDamageEvidence, server_damage_oracle};

    let log = std::fs::read_to_string(required("NODE_BOOT_ASSERTED_LOGOUT_LOG")?)?;
    let prefix = format!(
        "I05_OWNER_HIT session={} source={} ",
        uuid_text(session.as_bytes()),
        uuid_text(&attacker.identity)
    );
    let mut evidence_rows = Vec::new();
    for fields in log.lines().filter_map(|line| line.strip_prefix(&prefix)) {
        let mut fields = fields.split_ascii_whitespace();
        let swing: u64 = fields
            .next()
            .and_then(|field| field.strip_prefix("swing="))
            .ok_or("i05-swing-missing")?
            .parse()?;
        let revision: u64 = fields
            .next()
            .and_then(|field| field.strip_prefix("vitals_revision="))
            .ok_or("i05-hit-revision-missing")?
            .parse()?;
        let damage: u64 = fields
            .next()
            .and_then(|field| field.strip_prefix("damage="))
            .ok_or("i05-damage-missing")?
            .parse()?;
        if revision == hit.new_revision {
            evidence_rows.push(ServerDamageEvidence {
                key: DamageKey {
                    target: attacker,
                    command_id: swing,
                    server_sequence: hit.server_sequence,
                },
                value: DamageValue::Hit(damage),
            });
        }
    }
    let [record] = evidence_rows.as_slice() else {
        return Err(format!(
            "i05-hit-identity-mismatch:attacker={attacker:?}:revision={}:records={evidence_rows:?}",
            hit.new_revision
        )
        .into());
    };
    let after = hit.value;
    let mana = before
        .mana
        .checked_sub(after.mana)
        .filter(|cost| *cost > 0 && cost.is_multiple_of(2))
        .ok_or("i05-invalid-shield-mana-debit")?;
    if before.health != after.health || after.mana == 0 {
        return Err(format!("i05-hit-leaked-to-health:before={before:?}:after={after:?}").into());
    }
    server_damage_oracle(
        record.key,
        DamageValue::Hit(u64::from(mana / 2)),
        &evidence_rows,
    )
}

pub(super) async fn walk_once(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    database: &mut sqlx::PgConnection,
) -> TestResult {
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, *direction).ok_or("i05-route-landing-missing")?;
        // Pace the ordinary walking input before sending each step exactly once.
        client.service_liveness(Duration::from_millis(750)).await?;
        let outcome = client.step(*direction).await?;
        let occupants = client.world_entities().into_iter().flat_map(|entities| {
            entities
                .iter()
                .filter(|entity| tile(entity.position).ok() == Some(expected))
                .map(|entity| entity.entity)
        });
        let observed_at = server_ms(database).await?;
        harness_support::route_step(
            &outcome,
            from,
            expected,
            tile(client.world_spatial().actor_position)?,
            occupants,
            observed_at,
        )?;
        reject_item_events(client)?;
        verdict::Harness::global().progress("i05-shield-route");
    }
    Ok(())
}

async fn verify_shield(
    client: &mut oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    database: &mut sqlx::PgConnection,
) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let start = tile(client.world_spatial().actor_position)?;
    let snapshot = world.clone();
    let path = route_work(client, move || {
        route(&snapshot, start, |at| is_logout_rest_tile(&snapshot, at))
            .ok_or("i05-no-protected-expiry-observation-tile".into())
    })
    .await?;
    walk_once(client, world, &path, database).await?;
    let safe = tile(client.world_spatial().actor_position)?;
    if !is_logout_rest_tile(world, safe) {
        return Err("i05-expiry-observation-tile-not-protected".into());
    }
    let snapshot = world.clone();
    let path = route_work(client, move || {
        let open = |at: TilePos| {
            snapshot
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
        };
        route(&snapshot, safe, |at| {
            open(at)
                && [
                    StepDirection::North,
                    StepDirection::East,
                    StepDirection::South,
                    StepDirection::West,
                ]
                .into_iter()
                .filter(|direction| destination(&snapshot, at, *direction).is_some_and(open))
                .count()
                    >= 3
        })
        .ok_or("i05-no-shield-test-ground".into())
    })
    .await?;
    walk_once(client, world, &path, database).await?;
    let combat_tile = tile(client.world_spatial().actor_position)?;
    let before = *client.actor_vitals().ok_or("i05-shield-prestate-missing")?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    reject_item_events(client)?;
    let spawned = request_spawn(session.clone(), "oteryn:creature.rat".into()).await?;
    let target = parse_spawned_entity(&spawned)?;
    evidence(&format!(
        "FIXTURE_PLACEMENT row=I05.full creature=rat entity={target:?} session={session}"
    ));
    let session = client.join_snapshot().game_session_id;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        client
            .session_mut()
            .service_one_frame(Duration::from_millis(50))
            .await?;
        let entities = client
            .world_entities()
            .ok_or("i05-shield-entities-missing")?;
        if entities.iter().any(|entry| {
            entry.kind == oteryn_dev_client::EntityKind::Creature && entry.entity != target
        }) {
            return Err("i05-shield-damage-source-ambiguous".into());
        }
        let events = client.take_events();
        let hit = events
            .iter()
            .find_map(|event| match event {
                oteryn_dev_client::SessionEvent::ActorVitals(delta) => Some(delta),
                _ => None,
            })
            .cloned();
        super::client_row_i05::check_item_events(events, None)?;
        if let Some(hit) = hit {
            harness_support::exact_visible_actor(
                client
                    .world_entities()
                    .ok_or("i05-hit-entities-missing")?
                    .iter(),
                target,
                "Rat",
            )?;
            check_shield_hit(session, target, before, &hit)?;
            evidence(&format!(
                "I05_SHIELD source={target:?} sequence={} hp={} mana_before={} mana_after={}",
                hit.server_sequence, hit.value.health, before.mana, hit.value.mana
            ));
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("i05-shield-hit-missing:target={target:?}").into());
        }
    }
    let snapshot = world.clone();
    let path = route_work(client, move || {
        route(&snapshot, combat_tile, |at| at == safe)
            .ok_or("i05-no-return-to-protection-zone".into())
    })
    .await?;
    walk_once(client, world, &path, database).await?;
    if tile(client.world_spatial().actor_position)? != safe {
        return Err("i05-protection-zone-return-mismatch".into());
    }
    Ok(())
}

async fn wait_for_expiry(
    client: &mut oteryn_dev_client::DevClientSession,
    database: &mut sqlx::PgConnection,
    base: NonZeroU32,
    active: NonZeroU32,
    equipped_after: u64,
    instance: &str,
    remaining: u64,
) -> TestResult {
    let original = inventory(client)?.clone();
    let expired_handle = ring_custody(&original, base, active, true)?;
    let expected = without_handle(&original, expired_handle);
    let mut next_progress = equipped_after + 10_000;
    while server_ms(database).await? <= equipped_after + remaining + OWNER_TICK_MS {
        client.service_liveness(Duration::from_millis(200)).await?;
        let observed = server_ms(database).await?;
        if observed >= next_progress {
            verdict::Harness::global().progress("i05-expiry-live-observation");
            next_progress = observed + 10_000;
        }
        let events = client.take_events();
        let publications = events
            .iter()
            .filter_map(|event| match event {
                oteryn_dev_client::SessionEvent::Inventory(delta) => Some(delta),
                _ => None,
            })
            .collect::<Vec<_>>();
        match publications.as_slice() {
            [] => super::client_row_i05::check_item_events(events, None)?,
            [delta] => {
                let (start, expired) =
                    owner_clock(client.join_snapshot().game_session_id, instance, true)?;
                let due_at = start
                    .checked_add(remaining)
                    .ok_or("i05-expiry-deadline-overflow")?;
                if !(due_at..due_at + OWNER_TICK_MS).contains(&expired)
                    || delta.value != expected
                    || inventory(client)? != &expected
                {
                    return Err(format!("i05-invalid-expiry:observed={observed}:start={start}:expired={expired}:due={due_at}:budget={remaining}:delta={delta:?}").into());
                }
                evidence(&format!(
                    "I05_EXPIRY observed_ms={observed} start_ms={start} retired_ms={expired} due_ms={due_at} duration_ms={remaining} sequence={}",
                    delta.server_sequence
                ));
                let sequence = delta.server_sequence;
                super::client_row_i05::check_item_events(events, Some(sequence))?;
                return Ok(());
            }
            _ => return Err("i05-duplicate-expiry-publications".into()),
        }
    }
    Err("i05-no-expiry-inventory-delta".into())
}

fn ring_absent(view: &items::CharacterInventory, base: NonZeroU32, active: NonZeroU32) -> bool {
    !view
        .main_backpack
        .iter()
        .chain(&view.entries)
        .chain(view.equipment.iter().map(|slot| &slot.item))
        .any(|item| item.item_definition_ref == base || item.item_definition_ref == active)
        && !view
            .equipment
            .iter()
            .any(|slot| slot.slot == items::EquipmentSlot::Ring)
}

async fn journey(row: &mut Journey, clients: &SeamClients<'_>) -> TestResult {
    let identity = character_prep::dedicated_character(clients, "NODE_BOOT_Q_I05_ACCOUNT").await?;
    let clients = &identity.clients(clients);
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let mut client = super::client_row_i05::prepare_loot_character(clients, 0xc2).await?;
    let result: TestResult = async {
        if !client
            .selected_capabilities()
            .contains(&timed::CAPABILITY_TIMED_ITEM_V1)
        {
            return Err("timed-item-capability-not-offered".into());
        }
        let unknown = items::ItemHandle::new(u64::MAX).ok_or("invalid-test-handle")?;
        let refused = refusal_probe(&mut client, timed::TimedAction::Inspect, unknown, 0).await?;
        if refused != timed::TimedItemResult::refused(timed::TimedDisposition::Stale) {
            return Err(format!("unknown-handle-barrier-mismatch:reply={refused:?}").into());
        }
        row.passed(1, "accepted-envelope+typed-stale+inventory-unchanged-after-wire-barrier");

        let base = reference(ENERGY_RING)?;
        let active = reference(ACTIVE_ENERGY_RING)?;
        super::client_row_i05::acquire_ring(&mut client, clients, base, active).await?;
        asserted_logout(&mut client, clients.url).await?;
        let carried_inventory = durable_inventory(&mut database, clients.characters[0]).await?;
        let instance = durable_ring(&carried_inventory, ENERGY_RING, false)?.id.clone();
        let slot = items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring);
        let (live, frames, commands) = oteryn_dev_client::native_session::test_support::capture_exchange(async {
            let mut joined = super::client_row_i05::connect_equip_capture(clients, 0xaf).await?;
            let first_capacity_sequence = joined.last_server_sequence() + 1;
            let carried = ring_custody(inventory(&joined)?, base, active, false)?;
            row.passed(2, "fresh-admission+one-inactive-ring+empty-ring-slot");
            let delta = super::client_row_i05::move_ring(joined.session_mut(), carried, slot).await?;
            let handle = verify_move_custody(&delta.value, base, active, true, carried)?;
            Ok::<_, Box<dyn std::error::Error>>((joined, handle, first_capacity_sequence))
        }).await;
        let (joined, handle, first_capacity_sequence) = live?;
        client = joined;
        let (capacity, carried) = committed_capacity(&mut database, clients.characters[0], &carried_inventory).await?;
        harness_support::capacity_baseline(&frames, client.selected_capabilities(), capacity, carried, first_capacity_sequence)?;
        let capture_session = client.join_snapshot().game_session_id;
        row.passed(3, "item-move-moved+exclusive-3051-to-3088-equipment-custody");

        let first = timed_command(&mut client, timed::TimedAction::Inspect, handle, 0).await?;
        if budget(first)? != FULL_DURATION_MS || first.revision != 0 || first.charges.is_some() || first.fee_gold != 0 {
            return Err(format!("i05-initial-timer:{first:?}").into());
        }
        let equipped = durable_inventory(&mut database, clients.characters[0]).await?;
        check_durable_move(&carried_inventory, &equipped, &instance, ENERGY_RING, true)?;
        let barrier = refusal_probe(&mut client, STALE_PROBE_ACTION, handle, u64::MAX).await?;
        if barrier != first || durable_inventory(&mut database, clients.characters[0]).await? != equipped {
            return Err("i05-stale-use-changed-durable-inventory-or-timer".into());
        }
        row.passed(4, "exact-ten-minute-initial-budget+typed-stale-use-no-write");
        client.service_liveness(Duration::from_secs(3)).await?;
        let old_session = client.join_snapshot().game_session_id;
        asserted_logout(&mut client, clients.url).await?;
        let stopped = durable_inventory(&mut database, clients.characters[0]).await?;
        check_durable_move(&equipped, &stopped, &instance, ENERGY_RING, true)?;
        let stopped_ring = durable_ring(&stopped, ENERGY_RING, true)?;
        let last_equipped_ms = u64::try_from(stopped_ring.remaining_ms.ok_or("i05-logout-checkpoint-missing")?)?;
        let (started_at, stopped_at) = owner_clock(old_session, &instance, false)?;
        let elapsed = stopped_at.checked_sub(started_at).ok_or("i05-clock-moved-backward")?;
        if elapsed < 3_000 || FULL_DURATION_MS.checked_sub(elapsed) != Some(last_equipped_ms) {
            return Err(format!("i05-logout-checkpoint:elapsed={elapsed}:remaining={last_equipped_ms}").into());
        }
        client = super::client_row_i05::relog_with_capacity(clients, 0xb1, &mut database, &stopped).await?;
        if client.join_snapshot().game_session_id == old_session {
            return Err("fresh-admission-reused-session".into());
        }
        let durable_handle = ring_custody(inventory(&client)?, base, active, true)?;
        let durable = timed_command(&mut client, timed::TimedAction::Inspect, durable_handle, 0).await?;
        verify_timer_readback(stopped_ring, durable)?;
        if durable_inventory(&mut database, clients.characters[0]).await? != stopped {
            return Err("i05-equipped-durable-inventory-changed-on-relog".into());
        }
        row.passed(5, "fresh-session+same-durable-uuid+exact-committed-budget");
        let pause_session = client.join_snapshot().game_session_id;
        let moved = super::client_row_i05::move_ring(
            client.session_mut(), durable_handle, items::ItemMoveDestination::MainBackpack,
        ).await?;
        let (resumed_at, paused_at) = owner_clock(pause_session, &instance, false)?;
        let pause_elapsed = paused_at.checked_sub(resumed_at).ok_or("i05-pause-clock-moved-backward")?;
        let expected_pause = last_equipped_ms.checked_sub(pause_elapsed).ok_or("i05-pause-budget-underflow")?;
        let paused_handle = verify_move_custody(&moved.value, base, active, false, durable_handle)?;
        let paused = timed_command(&mut client, timed::TimedAction::Inspect, paused_handle, 0).await?;
        let stored_pause = durable_inventory(&mut database, clients.characters[0]).await?;
        check_durable_move(&stopped, &stored_pause, &instance, ENERGY_RING, false)?;
        verify_timer_readback(durable_ring(&stored_pause, ENERGY_RING, false)?, paused)?;
        client.service_liveness(Duration::from_secs(2)).await?;
        let later = timed_command(&mut client, timed::TimedAction::Inspect, paused_handle, paused.revision).await?;
        if !has_paused_budget(&paused, &later, expected_pause) {
            return Err(format!("i05-paused-budget-changed:before={paused:?}:after={later:?}").into());
        }
        let paused_session = client.join_snapshot().game_session_id;
        asserted_logout(&mut client, clients.url).await?;
        client = super::client_row_i05::relog_with_capacity(clients, 0xb6, &mut database, &stored_pause).await?;
        if client.join_snapshot().game_session_id == paused_session {
            return Err("i05-paused-admission-reused-session".into());
        }
        let durable_base = ring_custody(inventory(&client)?, base, active, false)?;
        let durable_pause = timed_command(&mut client, timed::TimedAction::Inspect, durable_base, paused.revision).await?;
        if durable_pause != paused || durable_inventory(&mut database, clients.characters[0]).await? != stored_pause {
            return Err(format!("i05-paused-state-changed-on-relog:before={paused:?}:after={durable_pause:?}").into());
        }
        super::client_row_i05::replay_equip(
            "full", clients.characters[0], capture_session, frames, commands, base, active,
        ).await?;
        evidence(&format!("I05_TIMER durable_equipped_ms={last_equipped_ms} durable_paused_ms={}", budget(durable_pause)?));
        row.passed(6, "exclusive-base-custody+paused-duration-exact-after-relog+fresh-replay");
        reject_item_events(&mut client)?;
        let reequipped = super::client_row_i05::move_ring(client.session_mut(), durable_base, slot).await?;
        let expiry_end = server_ms(&mut database).await?;
        verify_move_custody(&reequipped.value, base, active, true, durable_base)?;
        verify_shield(&mut client, clients, &mut database).await?;
        row.passed(7, "incoming-rat-damage-debited-mana-and-preserved-hp");
        wait_for_expiry(&mut client, &mut database, base, active, expiry_end, &instance, budget(paused)?).await?;
        if !client.session_mut().combat_state().is_some_and(|state| !state.in_fight) {
            return Err("i05-combat-lock-still-active-at-expiry".into());
        }
        let expired_session = client.join_snapshot().game_session_id;
        asserted_logout(&mut client, clients.url).await?;
        let expired = durable_inventory(&mut database, clients.characters[0]).await?;
        client = super::client_row_i05::relog_with_capacity(clients, 0xb7, &mut database, &expired).await?;
        if client.join_snapshot().game_session_id == expired_session || !ring_absent(inventory(&client)?, base, active) {
            return Err("i05-expired-ring-present-after-relog".into());
        }
        if durable_inventory(&mut database, clients.characters[0]).await? != expired {
            return Err("i05-expired-inventory-changed-after-admission".into());
        }
        let retired: Option<(i16, Option<i64>)> = sqlx::query_as(
            "SELECT i.lifecycle, t.remaining_ms FROM game_item_instances i
             LEFT JOIN game_item_timed_states t USING(item_instance_id)
             WHERE i.item_instance_id=$1::text::uuid",
        ).bind(&instance).fetch_optional(&mut database).await?;
        if retired != Some((2, None)) || !stored_pause.iter().filter(|item| item.id != instance).eq(expired.iter()) {
            return Err(format!("i05-durable-expiry-mismatch:instance={instance}:retired={retired:?}:inventory={expired:?}").into());
        }
        row.passed(8, "bounded-expiry-delta+empty-ring-slot+expired-item-absent-after-relog");
        Ok(())
    }
    .await;
    result?;
    asserted_logout(&mut client, clients.url).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_detects_backpack_mutation_and_transient_delta() -> TestResult {
        let original = items::CharacterInventory::default();
        let mut changed = original.clone();
        changed.entries.push(entry(1, ENERGY_RING)?);
        assert!(rollback_unchanged(&original, &original, false));
        assert!(!rollback_unchanged(&original, &changed, false));
        assert!(!rollback_unchanged(&original, &original, true));
        Ok(())
    }

    fn entry(handle: u64, definition: u32) -> TestResult<items::ItemEntry> {
        Ok(items::ItemEntry {
            appearance_id: 0,
            handle: items::ItemHandle::new(handle).ok_or("test handle")?,
            item_definition_ref: NonZeroU32::new(definition).ok_or("test item definition")?,
            count: NonZeroU32::MIN,
            sub_type: 0,
        })
    }

    #[test]
    fn custody_rejects_duplicated_source_and_wrong_slot_occupant() -> TestResult {
        let base = entry(1, ENERGY_RING)?;
        let active = entry(2, ACTIVE_ENERGY_RING)?;
        let mut view = items::CharacterInventory {
            equipment: vec![items::EquippedItem {
                slot: items::EquipmentSlot::Ring,
                item: active,
            }],
            ..Default::default()
        };
        let check = |view: &items::CharacterInventory, equipped| {
            ring_custody(
                view,
                base.item_definition_ref,
                active.item_definition_ref,
                equipped,
            )
        };
        assert_eq!(check(&view, true)?, active.handle);
        view.entries.push(base);
        assert!(check(&view, true).is_err());
        view.equipment[0].item = entry(3, 3000)?;
        assert!(check(&view, false).is_err());
        view.equipment.clear();
        assert_eq!(check(&view, false)?, base.handle);
        Ok(())
    }

    #[test]
    fn review_repair_stale_probe_uses_revision_checked_operation() {
        assert_eq!(STALE_PROBE_ACTION, timed::TimedAction::Use);
    }

    #[test]
    fn paused_ring_rejects_countdown_and_reset() {
        let paused = timed::TimedItemResult {
            remaining_ms: Some(50),
            ..timed::TimedItemResult::refused(timed::TimedDisposition::Ok)
        };
        let countdown = timed::TimedItemResult {
            remaining_ms: Some(49),
            ..paused
        };
        assert!(has_paused_budget(&paused, &paused, 50));
        assert!(!has_paused_budget(&paused, &paused, 60));
        assert!(!has_paused_budget(&paused, &countdown, 60));
        assert!(!has_paused_budget(&paused, &paused, 40));
    }

    #[test]
    fn required_item_ids_are_fixed() {
        assert_eq!((ENERGY_RING, ACTIVE_ENERGY_RING), (3051, 3088));
    }
}
