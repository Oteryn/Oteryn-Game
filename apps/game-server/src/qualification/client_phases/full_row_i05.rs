//! I05 full-row journey: general timed items, equipment charges and transforms.
//!
//! Concrete player scenario, derived from matrix row I05, Global Energy Ring behavior,
//! and `timed_item_clock` (the live server owner):
//! Refusal probes cross a wire barrier before checking all inventory state.
//! Equipment moves assert exclusive custody in both directions. The first
//! move is also replayed through the native client using this run's capture.
use super::client_row_i05::{ring_custody, verify_move_custody};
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
                "PASS"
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
        Duration::from_secs(700),
        verdict::observe(journey(&mut row, clients)),
    )
    .await;
    row.finish(match result {
        Ok(result) => result,
        Err(_) => Err("journey-timeout:no-server-reply-within-700s".into()),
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
    if action == timed::TimedAction::Inspect && target.get() == u64::MAX {
        evidence(&format!("I05_UNKNOWN_HANDLE envelope={reply:?}"));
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
    client.take_events();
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
        )
    });
    if refused != timed::TimedItemResult::refused(timed::TimedDisposition::Stale)
        || !rollback_unchanged(&before, inventory(client)?, inventory_delta)
        || client.session_mut().container_views() != containers.as_ref()
    {
        return Err(format!(
            "i05-refusal-not-rollback-safe:reply={refused:?}:inventory-delta={inventory_delta}"
        )
        .into());
    }
    Ok(barrier)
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
    previous_ms: u64,
) -> bool {
    first.disposition == timed::TimedDisposition::Ok
        && first
            .remaining_ms
            .is_some_and(|ms| (1..=previous_ms).contains(&ms))
        && first == later
}

async fn server_ms(database: &mut sqlx::PgConnection) -> TestResult<u64> {
    let time: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()) * 1000)::bigint")
            .fetch_one(database)
            .await?;
    Ok(u64::try_from(time)?)
}

fn bounded_countdown(previous: u64, observed: u64, min_elapsed: u64, max_elapsed: u64) -> bool {
    observed > 0
        && observed <= previous
        && (min_elapsed.saturating_sub(OWNER_TICK_MS)..=max_elapsed.saturating_add(OWNER_TICK_MS))
            .contains(&(previous - observed))
}

fn budget(result: timed::TimedItemResult) -> TestResult<u64> {
    match result.remaining_ms {
        Some(ms) if result.disposition == timed::TimedDisposition::Ok && !result.retired => Ok(ms),
        _ => Err(format!("i05-timer-budget-missing:reply={result:?}").into()),
    }
}

fn shield_absorbed(
    before: oteryn_protocol_oteryn::actor_spell::ActorVitals,
    after: oteryn_protocol_oteryn::actor_spell::ActorVitals,
) -> bool {
    before.health == after.health
        && after.mana > 0
        && before
            .mana
            .checked_sub(after.mana)
            .is_some_and(|spent| spent > 0 && spent.is_multiple_of(2))
}

async fn walk_once(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    for direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, *direction).ok_or("i05-route-landing-missing")?;
        // Pace the ordinary walking input before sending each step exactly once.
        client.service_liveness(Duration::from_millis(750)).await?;
        let outcome = client.step(*direction).await?;
        if outcome.disposition != StepDisposition::Moved
            || outcome.world_spatial_delta.is_none()
            || tile(client.world_spatial().actor_position)? != expected
        {
            let occupant = client
                .world_entities()
                .and_then(|entities| {
                    entities
                        .iter()
                        .find(|entity| tile(entity.position).ok() == Some(expected))
                })
                .map(|entity| entity.entity);
            return Err(format!("i05-first-step-failed:from={from:?}:expected={expected:?}:occupant={occupant:?}:result={outcome:?}").into());
        }
        verdict::Harness::global().progress("i05-shield-route");
    }
    Ok(())
}

async fn verify_shield(
    client: &mut oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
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
    walk_once(client, world, &path).await?;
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
    walk_once(client, world, &path).await?;
    let combat_tile = tile(client.world_spatial().actor_position)?;
    let before = *client.actor_vitals().ok_or("i05-shield-prestate-missing")?;
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    client.take_events();
    let spawned = request_spawn(session, "oteryn:creature.rat".into()).await?;
    let target = parse_spawned_entity(&spawned)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        client.service_liveness(Duration::from_millis(50)).await?;
        let entities = client
            .world_entities()
            .ok_or("i05-shield-entities-missing")?;
        if entities.iter().any(|entry| {
            entry.kind == oteryn_dev_client::EntityKind::Creature && entry.entity != target
        }) {
            return Err("i05-shield-damage-source-ambiguous".into());
        }
        let after = *client
            .actor_vitals()
            .ok_or("i05-shield-poststate-missing")?;
        if (after.health, after.mana) != (before.health, before.mana) {
            if entities.get(&target).is_none() || !shield_absorbed(before, after) {
                return Err(format!("i05-shield-damage-not-absorbed:target={target:?}:before={before:?}:after={after:?}").into());
            }
            evidence(&format!(
                "I05_SHIELD target={target:?} hp={} mana_before={} mana_after={}",
                after.health, before.mana, after.mana
            ));
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("i05-shield-hit-missing:target={target:?}").into());
        }
        client.take_events();
    }
    let snapshot = world.clone();
    let path = route_work(client, move || {
        route(&snapshot, combat_tile, |at| at == safe)
            .ok_or("i05-no-return-to-protection-zone".into())
    })
    .await?;
    walk_once(client, world, &path).await?;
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
    equipped_before: u64,
    equipped_after: u64,
    remaining: u64,
) -> TestResult {
    let mut next_progress = equipped_after + 10_000;
    while server_ms(database).await? <= equipped_after + remaining + OWNER_TICK_MS {
        client.service_liveness(Duration::from_millis(200)).await?;
        let observed = server_ms(database).await?;
        if observed >= next_progress {
            verdict::Harness::global().progress("i05-expiry-live-observation");
            next_progress = observed + 10_000;
        }
        for event in client.take_events() {
            if let oteryn_dev_client::SessionEvent::Inventory(delta) = event
                && ring_custody(&delta.value, base, active, true).is_err()
            {
                if observed + OWNER_TICK_MS < equipped_before + remaining
                    || observed > equipped_after + remaining + OWNER_TICK_MS
                    || !ring_absent(&delta.value, base, active)
                {
                    return Err(format!("i05-invalid-expiry:observed={observed}:equip={equipped_before}..={equipped_after}:budget={remaining}:delta={delta:?}").into());
                }
                evidence(&format!(
                    "I05_EXPIRY observed_ms={observed} equipped_before_ms={equipped_before} equipped_after_ms={equipped_after} duration_ms={remaining} sequence={}",
                    delta.server_sequence
                ));
                return Ok(());
            }
        }
    }
    Err("i05-no-expiry-inventory-delta".into())
}

fn ring_absent(view: &items::CharacterInventory, base: NonZeroU32, active: NonZeroU32) -> bool {
    !view
        .entries
        .iter()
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
    let mut client = connect_character(clients, 0xb0, 0).await?;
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
        if inventory(&client)?.entries.iter().any(|item| item.item_definition_ref == base || item.item_definition_ref == active) {
            return Err("i05-ring-preexists-fixture".into());
        }
        character_prep::declare_seeded(
            "I05.full",
            "one carried inactive Energy Ring",
            "timed-item lifecycle",
        );
        character_prep::grant_item(&client, ENERGY_RING, 1).await?;
        if client.session_mut().logout().await?.result
            != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        {
            return Err("i05-fixture-logout-refused".into());
        }
        let slot = items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring);
        let (live, frames) = oteryn_dev_client::native_session::test_support::capture_inbound(async {
            let mut joined = connect_character(clients, 0xaf, 0).await?;
            let carried = ring_custody(inventory(&joined)?, base, active, false)?;
            row.passed(2, "fresh-admission+one-inactive-ring+empty-ring-slot");
            let equip_start = server_ms(&mut database).await?;
            let delta = super::client_row_i05::move_ring(joined.session_mut(), carried, slot).await?;
            let equip_end = server_ms(&mut database).await?;
            let handle = verify_move_custody(&delta.value, base, active, true, carried)?;
            Ok::<_, Box<dyn std::error::Error>>((joined, handle, delta.server_sequence, equip_start, equip_end))
        }).await;
        let (joined, handle, sequence, equip_start, equip_end) = live?;
        client = joined;
        let capture_session = client.join_snapshot().game_session_id;
        row.passed(3, "item-move-moved+exclusive-3051-to-3088-equipment-custody");

        let first_start = server_ms(&mut database).await?;
        let inspected = timed_command(&mut client, timed::TimedAction::Inspect, handle, 0).await?;
        let first_end = server_ms(&mut database).await?;
        let remaining = budget(inspected)?;
        if !bounded_countdown(FULL_DURATION_MS, remaining, first_start - equip_end, first_end - equip_start) {
            return Err(format!("i05-first-budget-out-of-bounds:reply={inspected:?}").into());
        }
        client.service_liveness(Duration::from_secs(3)).await?;
        let current_start = server_ms(&mut database).await?;
        let current = refusal_probe(&mut client, STALE_PROBE_ACTION, handle, u64::MAX).await?;
        let current_end = server_ms(&mut database).await?;
        let current_ms = budget(current)?;
        if current_ms >= remaining
            || !bounded_countdown(remaining, current_ms, current_start - first_end, current_end - first_start)
        {
            return Err(format!("i05-live-countdown-invalid:previous={remaining}:observed={current_ms}:elapsed={}..={}", current_start-first_end, current_end-first_start).into());
        }
        evidence(&format!("I05_TIMER initial_ms={remaining} equipped_ms={current_ms} elapsed_min_ms={} elapsed_max_ms={}", current_start-first_end, current_end-first_start));
        row.passed(4, "ten-minute-initial-budget+bounded-live-countdown+stale-use-rollback");
        client.service_liveness(Duration::from_secs(3)).await?;
        let old_session = client.join_snapshot().game_session_id;
        if client.session_mut().logout().await?.result
            != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        {
            return Err("logout-refused-before-persistence-check".into());
        }
        client = connect_character(clients, 0xb1, 0).await?;
        if client.join_snapshot().game_session_id == old_session {
            return Err("fresh-admission-reused-session".into());
        }
        let durable_handle = ring_custody(inventory(&client)?, base, active, true)?;
        let durable_start = server_ms(&mut database).await?;
        let durable = timed_command(
            &mut client,
            timed::TimedAction::Inspect,
            durable_handle,
            current.revision,
        )
        .await?;
        let durable_end = server_ms(&mut database).await?;
        let last_equipped_ms = budget(durable)?;
        if last_equipped_ms >= current_ms
            || !bounded_countdown(current_ms, last_equipped_ms, 3_000, durable_end-current_start)
        {
            return Err(format!("i05-relog-countdown-invalid:previous={current_ms}:reply={durable:?}").into());
        }
        row.passed(5, "fresh-session+exclusive-active-custody+bounded-durable-countdown");
        let moved = super::client_row_i05::move_ring(
            client.session_mut(), durable_handle, items::ItemMoveDestination::MainBackpack,
        ).await?;
        let unequip_end = server_ms(&mut database).await?;
        let paused_handle = verify_move_custody(&moved.value, base, active, false, durable_handle)?;
        let paused =
            timed_command(&mut client, timed::TimedAction::Inspect, paused_handle, 0).await?;
        client.service_liveness(Duration::from_secs(2)).await?;
        let later = timed_command(
            &mut client,
            timed::TimedAction::Inspect,
            paused_handle,
            paused.revision,
        )
        .await?;
        if !has_paused_budget(&paused, &later, last_equipped_ms)
            || !bounded_countdown(last_equipped_ms, budget(paused)?, 0, unequip_end - durable_start)
        {
            return Err(
                format!("step=unequip-pause observed=initial:{paused:?}/later:{later:?}").into(),
            );
        }
        let paused_session = client.join_snapshot().game_session_id;
        if client.session_mut().logout().await?.result
            != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        {
            return Err("i05-paused-logout-refused".into());
        }
        client = connect_character(clients, 0xb6, 0).await?;
        if client.join_snapshot().game_session_id == paused_session {
            return Err("i05-paused-admission-reused-session".into());
        }
        let durable_base = ring_custody(inventory(&client)?, base, active, false)?;
        let durable_pause = timed_command(&mut client, timed::TimedAction::Inspect, durable_base, paused.revision).await?;
        if durable_pause != paused {
            return Err(format!("i05-paused-budget-changed-on-relog:before={paused:?}:after={durable_pause:?}").into());
        }
        super::client_row_i05::replay_equip(
            clients.characters[0], capture_session, sequence, frames, base, active,
        ).await?;
        evidence(&format!("I05_TIMER durable_equipped_ms={last_equipped_ms} durable_paused_ms={}", budget(durable_pause)?));
        row.passed(6, "exclusive-base-custody+paused-duration-exact-after-relog+fresh-replay");
        client.take_events();
        let expiry_start = server_ms(&mut database).await?;
        let reequipped = super::client_row_i05::move_ring(client.session_mut(), durable_base, slot).await?;
        let expiry_end = server_ms(&mut database).await?;
        verify_move_custody(&reequipped.value, base, active, true, durable_base)?;
        verify_shield(&mut client, clients).await?;
        row.passed(7, "incoming-rat-damage-debited-mana-and-preserved-hp");
        wait_for_expiry(&mut client, &mut database, base, active, expiry_start, expiry_end, budget(paused)?).await?;
        if !client.session_mut().combat_state().is_some_and(|state| !state.in_fight) {
            return Err("i05-combat-lock-still-active-at-expiry".into());
        }
        let expired_session = client.join_snapshot().game_session_id;
        if client.session_mut().logout().await?.result
            != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
        {
            return Err("i05-expiry-logout-refused".into());
        }
        client = connect_character(clients, 0xb7, 0).await?;
        if client.join_snapshot().game_session_id == expired_session || !ring_absent(inventory(&client)?, base, active) {
            return Err("i05-expired-ring-present-after-relog".into());
        }
        row.passed(8, "bounded-expiry-delta+empty-ring-slot+expired-item-absent-after-relog");
        Ok(())
    }
    .await;
    result?;
    if client.session_mut().logout().await?.result
        != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    {
        return Err("final-logout-refused".into());
    }
    Ok(())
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
        assert!(has_paused_budget(&paused, &paused, 60));
        assert!(!has_paused_budget(&paused, &countdown, 60));
        assert!(!has_paused_budget(&paused, &paused, 40));
    }

    #[test]
    fn elapsed_budget_rejects_frozen_and_shortened_timers() {
        assert!(bounded_countdown(600_000, 599_500, 0, 500));
        assert!(!bounded_countdown(600_000, 590_000, 0, 500));
        assert!(bounded_countdown(599_500, 596_500, 3_000, 3_200));
        assert!(!bounded_countdown(599_500, 599_500, 3_000, 3_200));
        assert!(!bounded_countdown(599_500, 590_000, 3_000, 3_200));
    }

    #[test]
    fn shield_rejects_a_noop_and_health_damage() {
        use oteryn_protocol_oteryn::actor_spell::ActorVitals;
        let before = ActorVitals {
            health: 100,
            mana: 50,
            ..Default::default()
        };
        let absorbed = ActorVitals { mana: 40, ..before };
        assert!(shield_absorbed(before, absorbed));
        assert!(!shield_absorbed(before, before));
        assert!(!shield_absorbed(
            before,
            ActorVitals {
                health: 95,
                ..before
            }
        ));
        assert!(!shield_absorbed(
            before,
            ActorVitals {
                health: 95,
                ..absorbed
            }
        ));
    }

    #[test]
    fn required_item_ids_are_fixed() {
        assert_eq!((ENERGY_RING, ACTIVE_ENERGY_RING), (3051, 3088));
    }
}
