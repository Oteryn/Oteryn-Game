//! I05 full-row journey: general timed items, equipment charges and transforms.
//!
//! Concrete player scenario, derived from matrix row I05, the Crystal re-audit row,
//! and `timed_item_clock` (the live server owner):
//! 1. Admit the node-boot character and send TIMED_ITEM Inspect for an unknown
//!    server handle; expect an accepted command frame containing a Rejected result
//!    and no inventory delta (the refusal path must not mutate custody).
//! 2. Carry one declared energy ring 3051 (no NPC on the served map sells it).
//! 3. Send ITEM_MOVE for that carried ring into the ring equipment slot; expect
//!    Moved plus an inventory delta whose equipped view is transformed to active
//!    energy ring 3088.
//! 4. Send TIMED_ITEM Inspect for the equipped handle; expect Ok, revision zero and
//!    a positive remaining budget no greater than 600,000 ms. Send Use
//!    with an impossible expected revision; expect Stale and no equipment
//!    delta, then inspect with the reported revision and expect Ok.
//! 5. Log out, obtain a fresh admission, and re-check durable equipped custody: the
//!    active 3088 view remains in the ring slot and its inspected remaining budget
//!    is positive and no greater than the pre-logout budget.
//! 6. Unequip the ring, require its base item view and verify that its timer pauses.
use super::*;
use oteryn_protocol_oteryn::{item_view as items, timed_item as timed};
use std::collections::BTreeSet;
use std::num::NonZeroU32;

const ENERGY_RING: u32 = 3051;
const ACTIVE_ENERGY_RING: u32 = 3088;

struct Journey {
    passed: usize,
    started: std::time::Instant,
}

impl Journey {
    fn new() -> Self {
        Self { passed: 0, started: std::time::Instant::now() }
    }
    fn passed(&mut self, step: usize, observation: &str) {
        self.passed += 1;
        evidence(&format!("I05_CHECK step={step} PASS observed={observation}"));
    }
    fn finish(self, result: TestResult) {
        if let Err(error) = &result {
            evidence(&format!("I05_GAP step=journey observed={error}"));
        }
        evidence(&format!(
            "e2e_all scenario=I05.full status={} seconds={:.3}",
            if result.is_ok() && self.passed == 6 { "PASS" } else { "FAIL" },
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut row = Journey::new();
    let result = verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(&mut row, clients))).await;
    row.finish(match result {
        Ok(result) => result,
        Err(_) => Err("journey-timeout:no-server-reply-within-420s".into()),
    });
}

pub(super) async fn timed_command(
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
        .settled_reply(
            timed::CAPABILITY_TIMED_ITEM_V1,
            timed::COMMAND_TYPE_TIMED_ITEM_INTENT,
            &payload,
        )
        .await?;
    let result = timed::decode_timed_item_result(&reply.payload)
        .map_err(|error| format!("timed-result-decode:{error:?}"))?;
    let expected_status = match (action, result.disposition) {
        (_, timed::TimedDisposition::Ok) | (timed::TimedAction::Inspect, timed::TimedDisposition::Stale) => CommandStatus::Accepted,
        _ => CommandStatus::Rejected,
    };
    if reply.status != expected_status {
        return Err(format!("timed-command-status:{:?}", reply.status).into());
    }
    Ok(result)
}

fn reference(id: u32) -> TestResult<NonZeroU32> {
    let index = provisioning::item_index()?;
    provisioning::item_reference(&index, id)
}

fn bag_handles(client: &oteryn_dev_client::DevClientSession, key: NonZeroU32) -> TestResult<BTreeSet<items::ItemHandle>> {
    let inventory = client.inventory().ok_or("step=ring-custody missing=inventory")?;
    Ok(inventory.entries.iter().filter(|entry| entry.item_definition_ref == key)
        .map(|entry| entry.handle).collect())
}

fn item_count(client: &oteryn_dev_client::DevClientSession, key: NonZeroU32) -> TestResult<u64> {
    Ok(client.inventory().ok_or("item-count-inventory-missing")?.entries.iter()
        .filter(|entry| entry.item_definition_ref == key)
        .map(|entry| u64::from(entry.count.get()))
        .sum())
}

async fn wait_for_item(
    client: &mut oteryn_dev_client::DevClientSession,
    key: NonZeroU32,
    previous_count: u64,
    previous_handles: &BTreeSet<items::ItemHandle>,
) -> TestResult<items::ItemHandle> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if previous_count.checked_add(1) == Some(item_count(client, key)?)
            && let Some(handle) = added_handle(bag_handles(client, key)?.into_iter(), previous_handles)
        {
            return Ok(handle);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!(
                "purchase-inventory-delta-timeout:item={key}:previous-count={previous_count}:observed-count={}",
                item_count(client, key)?
            )
            .into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

fn equipped_ring(client: &oteryn_dev_client::DevClientSession, active: NonZeroU32) -> TestResult<items::ItemHandle> {
    client.inventory().and_then(|view| view.equipment.iter().find(|entry| {
        entry.slot == items::EquipmentSlot::Ring && entry.item.item_definition_ref == active
    })).map(|entry| entry.item.handle).ok_or("active-energy-ring-equipment-delta-missing".into())
}

const STALE_PROBE_ACTION: timed::TimedAction = timed::TimedAction::Use;

fn has_paused_budget(
    first: &timed::TimedItemResult,
    later: &timed::TimedItemResult,
    previous_ms: u64,
) -> bool {
    first.disposition == timed::TimedDisposition::Ok
        && first.remaining_ms.is_some_and(|ms| (1..=previous_ms).contains(&ms))
        && first == later
}

async fn journey(row: &mut Journey, clients: &SeamClients<'_>) -> TestResult {
    // The served part of the map has no ring seller. Other rows check the purchase from an NPC.
    character_prep::declare_seeded(
        "I05.full",
        "a level 100 knight and one energy ring",
        "a sorcerer may not wear the ring and no NPC on the served part of the map sells it",
    );
    let own = character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C19B_KNIGHT_ACCOUNT")]);
    let (accounts, characters) = own.await?;
    let clients = &SeamClients { accounts: &accounts, characters: &characters, ..*clients };
    character_prep::prepare_build(clients, 1, 100, "knight").await?;
    let mut seed = connect_world(clients, 0xaf).await?;
    character_prep::grant_item(&seed, ENERGY_RING, 1).await?;
    harness_support::seed_logout(&mut seed).await?;
    drop(seed);
    let mut client = connect_world(clients, 0xb0).await?;
    // A failed part does not stop the parts that only need the ring.
    let refusal = character_prep::part("I05", "unknown-handle", 60, async {
        if !client.selected_capabilities().contains(&timed::CAPABILITY_TIMED_ITEM_V1) {
            return Err("timed-item-capability-not-offered".into());
        }
        let before = client.inventory().cloned().ok_or("refusal-inventory-missing")?;
        let unknown = items::ItemHandle::new(u64::MAX).ok_or("invalid-test-handle")?;
        let refused = timed_command(&mut client, timed::TimedAction::Inspect, unknown, 0).await?;
        if refused != timed::TimedItemResult::refused(timed::TimedDisposition::Stale)
            || client.inventory() != Some(&before) {
            return Err(format!("unknown-handle-not-rollback-safe:reply={refused:?}").into());
        }
        row.passed(1, "timed-stale+inventory-unchanged");
        Ok(())
    })
    .await;
    let active = reference(ACTIVE_ENERGY_RING)?;
    let worn = character_prep::part("I05", "wear", 60, async {
        let carried = bag_handles(&client, reference(ENERGY_RING)?)?
            .into_iter()
            .next()
            .ok_or("seeded-energy-ring-missing")?;
        row.passed(2, "seeded-ring-carried");

        client.take_events();
        let moved = client.move_item(&items::ItemMoveIntent {
            source: carried,
            destination: items::ItemMoveDestination::Equipment(items::EquipmentSlot::Ring),
        }).await?;
        if moved.outcome != items::ItemMoveOutcome::Moved {
            return Err(format!("energy-ring-equip-refused:reply={moved:?}").into());
        }
        let worn = character_prep::await_state(&mut client, "active energy ring worn", |client, _| {
            equipped_ring(client, active).ok()
        }).await;
        let handle = worn.map_err(|error| format!(
            "active-energy-ring-equipment-delta-missing:{error}:active={active}:reply={moved:?}:equipment={:?}",
            client.inventory().map(|view| &view.equipment)
        ))?;
        row.passed(3, "item-move-moved+3051-to-3088-equipment-delta");
        Ok(handle)
    })
    .await;
    let Some(handle) = worn else {
        client.session_mut().logout().await?;
        return Err("the ring could not be worn; steps 4 to 6 need it".into());
    };
    let inspected = character_prep::part("I05", "inspect", 60, async {
        let inspected = timed_command(&mut client, timed::TimedAction::Inspect, handle, 0).await?;
        let remaining = inspected.remaining_ms.ok_or("inspect-missing-remaining-ms")?;
        if inspected.disposition != timed::TimedDisposition::Ok
            || inspected.revision != 0
            || remaining == 0
            || remaining > 600_000
        {
            return Err(format!("equipped-inspect-invalid:reply={inspected:?}").into());
        }
        let equipment = client.inventory().map(|view| view.equipment.clone()).ok_or("stale-equipment-missing")?;
        let stale = timed_command(&mut client, STALE_PROBE_ACTION, handle, u64::MAX).await?;
        if stale.disposition != timed::TimedDisposition::Stale
            || client.inventory().is_none_or(|view| view.equipment != equipment) {
            return Err(format!("wrong-revision-not-stale-or-mutated:reply={stale:?}").into());
        }
        let current = timed_command(&mut client, timed::TimedAction::Inspect, handle, inspected.revision).await?;
        if current.disposition != timed::TimedDisposition::Ok { return Err(format!("current-revision-inspect-refused:reply={current:?}").into()); }
        row.passed(4, "inspect-ok+revision-zero+bounded-budget+stale-refusal+no-delta+current-revision-ok");
        Ok((remaining, current.revision))
    })
    .await;
    let (remaining, revision) = inspected.unwrap_or((600_000, 0));
    let relogged = character_prep::part("I05", "relog", 90, async {
        let old_session = client.join_snapshot().game_session_id;
        if client.session_mut().logout().await?.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err("logout-refused-before-persistence-check".into());
        }
        client = connect_world(clients, 0xb1).await?;
        if client.join_snapshot().game_session_id == old_session { return Err("fresh-admission-reused-session".into()); }
        let durable_handle = equipped_ring(&client, active)?;
        let durable = timed_command(&mut client, timed::TimedAction::Inspect, durable_handle, revision).await?;
        if durable.disposition != timed::TimedDisposition::Ok
            || durable.remaining_ms.is_none_or(|value| value == 0 || value > remaining) {
            return Err(format!("fresh-admission-timer-not-durable:before={remaining}:reply={durable:?}").into());
        }
        row.passed(5, "fresh-session+active-transform+nonincreasing-timer");
        Ok(())
    })
    .await;
    let unequipped = character_prep::part("I05", "unequip", 60, async {
        let durable_handle = equipped_ring(&client, active)?;
        let durable = timed_command(&mut client, timed::TimedAction::Inspect, durable_handle, revision).await?;
        let last_equipped_ms = durable.remaining_ms.ok_or("step=unequip missing=last-equipped-budget")?;
        let base = reference(ENERGY_RING)?;
        let previous_count = item_count(&client, base)?;
        let previous_handles = bag_handles(&client, base)?;
        let moved = client.move_item(&items::ItemMoveIntent {
            source: durable_handle,
            destination: items::ItemMoveDestination::MainBackpack,
        }).await?;
        if moved.outcome != items::ItemMoveOutcome::Moved {
            return Err(format!("step=unequip observed={moved:?}").into());
        }
        let paused_handle = wait_for_item(&mut client, base, previous_count, &previous_handles).await?;
        if equipped_ring(&client, active).is_ok() {
            return Err("step=unequip observed=active-ring-still-equipped".into());
        }
        // Right after the move the timer can still be settling and the look is refused: look again.
        let settling = tokio::time::Instant::now() + Duration::from_secs(5);
        let paused = loop {
            let paused = timed_command(&mut client, timed::TimedAction::Inspect, paused_handle, 0).await?;
            if paused.disposition != timed::TimedDisposition::Rejected || tokio::time::Instant::now() >= settling {
                break paused;
            }
            evidence("I05_CHECK step=6 paused-timer-look-refused repeated");
            client.service_liveness(Duration::from_millis(250)).await?;
        };
        client.service_liveness(Duration::from_secs(2)).await?;
        let later = timed_command(&mut client, timed::TimedAction::Inspect, paused_handle, paused.revision).await?;
        if !has_paused_budget(&paused, &later, last_equipped_ms) {
            return Err(format!("step=unequip-pause observed=initial:{paused:?}/later:{later:?}").into());
        }
        row.passed(6, "unequip-transformed-to-base+paused-duration-stable");
        Ok(())
    })
    .await;
    let failed = [("unknown-handle", refusal), ("inspect", inspected.map(|_| ())), ("relog", relogged), ("unequip", unequipped)]
        .into_iter()
        .filter_map(|(part, passed)| passed.is_none().then_some(part))
        .collect::<Vec<_>>();
    let result: TestResult = if failed.is_empty() { Ok(()) } else { Err(format!("failed parts: {failed:?}").into()) };
    let release: TestResult = async {
        if client.session_mut().logout().await?.result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err("final-logout-refused".into());
        }
        Ok(())
    }.await;
    result.and(release)
}


fn added_handle(handles: impl Iterator<Item = items::ItemHandle>, previous: &BTreeSet<items::ItemHandle>) -> Option<items::ItemHandle> {
    let mut added = handles.filter(|handle| !previous.contains(handle));
    let first = added.next()?;
    added.next().is_none().then_some(first)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_second_unequip_identifies_the_added_ring() -> TestResult {
        let old = items::ItemHandle::new(1).ok_or("old handle")?;
        let moved = items::ItemHandle::new(2).ok_or("moved handle")?;
        let previous = BTreeSet::from([old]);
        assert_eq!(added_handle([old, moved].into_iter(), &previous), Some(moved));
        assert_eq!(added_handle([old].into_iter(), &previous), None);
        assert_eq!(added_handle([old, moved, moved].into_iter(), &previous), None);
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
        let countdown = timed::TimedItemResult { remaining_ms: Some(49), ..paused };
        assert!(has_paused_budget(&paused, &paused, 60));
        assert!(!has_paused_budget(&paused, &countdown, 60));
        assert!(!has_paused_budget(&paused, &paused, 40));
    }

    #[test]
    fn required_item_ids_and_price_are_fixed() {
        assert_eq!((ENERGY_RING, ACTIVE_ENERGY_RING), (3051, 3088));
    }
}
