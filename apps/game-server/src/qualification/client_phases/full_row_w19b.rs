//! W19b planting/seeds, derived from the item-use owner `crates/gameplay/dispatch/src/gameplay_transport/item_craft/planting.rs`.
//!
//! 1. Without ice flower seeds, USE of the seeds is refused and nothing carried changes.
//! 2. With declared seeds and an empty pot (the only natural source is a 25 percent roll on a
//!    thawing-day harvest), USE of the seeds on the pot takes one seed and turns the pot into the
//!    planted ice flower pot.
//! 3. USE of a second seed on the planted pot changes nothing.
//! 4. Log out and in again: the planted pot, its plant and the other seeds are still carried.
//!
//! The plant grows for 20 hours, so its decay is a PostgreSQL case. The helpers here serve the
//! W19d and W19e rows too.
use super::*;
use oteryn_dev_client::client_runtime::{item_use, world_interaction::Target};
use oteryn_dev_client::{DevClientSession, ItemHandle};
use oteryn_protocol_oteryn::world_object::{self, UseDisposition, UseIntent, UseTarget};
use std::collections::BTreeMap;
use std::num::NonZeroU32;

const ICE_FLOWER_SEEDS: u32 = 13844;
const EMPTY_POT: u32 = 306;
const PLANTED_POT: u32 = 14031;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    report_items(
        "W19b.full",
        "seeds-planted-and-kept",
        Duration::from_secs(120),
        journey(clients),
    )
    .await;
}

pub(super) async fn report_items(
    row: &str,
    done: &str,
    limit: Duration,
    journey: impl Future<Output = TestResult>,
) {
    let started = std::time::Instant::now();
    let result = verdict::indexed_timeout(limit, verdict::observe(journey)).await;
    let (status, detail) = match result {
        Ok(Ok(())) => ("PASS", done.to_owned()),
        Ok(Err(error)) => ("FAIL", compact(&error.to_string())),
        Err(_) => ("FAIL", "step=journey-observed=timeout".to_owned()),
    };
    evidence(&format!(
        "e2e_all scenario={row} status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

fn compact(value: &str) -> String {
    let token: String = value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
        .chars()
        .take(400)
        .collect();
    if token.is_empty() {
        "unknown".to_owned()
    } else {
        token
    }
}

/// The pinned item index, decoded once.
fn item_index() -> TestResult<&'static crate::content::item_ref::ItemDefinitionIndex> {
    static INDEX: std::sync::OnceLock<crate::content::item_ref::ItemDefinitionIndex> =
        std::sync::OnceLock::new();
    if INDEX.get().is_none() {
        // A second decode of the same pinned bytes gives the same index.
        let _ = INDEX.set(provisioning::item_index()?);
    }
    INDEX
        .get()
        .ok_or_else(|| "pinned item index missing".into())
}

/// How many units the character carries or wears, per numeric item id.
pub(super) fn carried(client: &DevClientSession) -> TestResult<BTreeMap<u32, u64>> {
    let index = item_index()?;
    let inventory = client
        .inventory()
        .ok_or("step=admit observed=no-inventory")?;
    let mut result = BTreeMap::new();
    for item in inventory
        .entries
        .iter()
        .chain(inventory.equipment.iter().map(|slot| &slot.item))
    {
        let (key, _) = index
            .definition_at(item.item_definition_ref)
            .ok_or("step=inventory observed=unknown-item-definition")?;
        *result.entry(character_prep::item_id(key)?).or_default() += u64::from(item.count.get());
    }
    Ok(result)
}

/// `before` with the given changes; an item whose count reaches zero is absent.
pub(super) fn changed(
    before: &BTreeMap<u32, u64>,
    changes: &[(u32, i64)],
) -> TestResult<BTreeMap<u32, u64>> {
    let mut after = before.clone();
    for &(id, change) in changes {
        let count = after
            .get(&id)
            .copied()
            .unwrap_or(0)
            .checked_add_signed(change)
            .ok_or_else(|| format!("item {id} cannot change by {change}"))?;
        if count == 0 {
            after.remove(&id);
        } else {
            after.insert(id, count);
        }
    }
    Ok(after)
}

/// Wait until the carried items are exactly `expected`.
pub(super) async fn await_carried(
    client: &mut DevClientSession,
    step: &str,
    expected: &BTreeMap<u32, u64>,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let now = carried(client)?;
        if now == *expected {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            let differs = |id: &&u32| now.get(id) != expected.get(id);
            let ids: std::collections::BTreeSet<_> =
                now.keys().chain(expected.keys()).filter(differs).collect();
            let list: Vec<_> = ids
                .into_iter()
                .map(|id| {
                    format!(
                        "{id}:{}/{}",
                        now.get(id).copied().unwrap_or(0),
                        expected.get(id).copied().unwrap_or(0)
                    )
                })
                .collect();
            return Err(format!("step={step} carried/needed={}", list.join(",")).into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
        client.take_events();
    }
}

/// The handle of the first carried stack of one numeric item id.
pub(super) fn handle(client: &DevClientSession, id: u32) -> TestResult<ItemHandle> {
    let definition = provisioning::item_reference(item_index()?, id)?;
    Ok(full_row_e09::item(client, definition)?.handle)
}

/// Send one USE payload; a busy answer changed nothing, so the same USE is sent again.
pub(super) async fn use_settled(
    client: &mut DevClientSession,
    payload: &[u8],
) -> TestResult<(CommandStatus, UseDisposition)> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    loop {
        let reply = client.session_mut().world_context_use(payload).await?;
        if character_prep::is_busy_refusal(reply.status, &reply.payload) {
            if tokio::time::Instant::now() >= deadline {
                return Err("step=use observed=busy-for-15s".into());
            }
            client.service_liveness(Duration::from_millis(250)).await?;
            continue;
        }
        if reply.status != CommandStatus::Accepted {
            evidence(&format!("ITEM_USE refused payload={:?}", reply.payload));
        }
        return Ok((
            reply.status,
            crate::qualification::decode_use_reply(&reply.payload)?,
        ));
    }
}

fn by_definition(definition: NonZeroU32) -> TestResult<Vec<u8>> {
    world_object::encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|error| format!("step=use observed=encode-{error:?}").into())
}

/// USE of an item the character does not carry must answer without an effect.
pub(super) async fn refused_without(client: &mut DevClientSession, id: u32) -> TestResult {
    let before = carried(client)?;
    if before.contains_key(&id) {
        return Err(format!("step=without-{id} observed=already-carried").into());
    }
    let definition = provisioning::item_reference(item_index()?, id)?;
    let (status, disposition) = use_settled(client, &by_definition(definition)?).await?;
    evidence(&format!(
        "ITEM_USE without={id} status={status:?} disposition={disposition:?}"
    ));
    if disposition == UseDisposition::Committed {
        return Err(format!("step=without-{id} observed=committed").into());
    }
    client.service_liveness(Duration::from_millis(300)).await?;
    await_carried(client, "refused-use", &before).await
}

/// USE one carried item, alone or on another carried item, and require the exact answer.
pub(super) async fn use_item(
    client: &mut DevClientSession,
    id: u32,
    target: Option<ItemHandle>,
    expected: UseDisposition,
) -> TestResult {
    let source = handle(client, id)?;
    let payload = match target {
        Some(target) => item_use::use_with_payload(source, &Target::Item(target))?,
        None => world_object::encode_use_item_intent(source),
    };
    let (status, disposition) = use_settled(client, &payload).await?;
    evidence(&format!(
        "ITEM_USE item={id} with_target={} status={status:?} disposition={disposition:?}",
        target.is_some()
    ));
    if disposition != expected {
        return Err(
            format!("step=use-{id} observed={status:?}/{disposition:?} need={expected:?}").into(),
        );
    }
    Ok(())
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let mut client = connect_world(clients, 0xd3).await?;
    refused_without(&mut client, ICE_FLOWER_SEEDS).await?;
    harness_support::seed_logout(&mut client).await?;
    drop(client);

    character_prep::declare_seeded(
        "W19b.full",
        "3 ice flower seeds 13844 and one empty pot 306",
        "Seeds come only from a 25 percent roll on a thawing-day harvest",
    );
    let mut client = character_prep::connect_world_with_items(
        clients,
        0xd3,
        &[(EMPTY_POT, 1), (ICE_FLOWER_SEEDS, 3)],
    )
    .await?;
    let before = carried(&client)?;
    let pot = handle(&client, EMPTY_POT)?;
    use_item(
        &mut client,
        ICE_FLOWER_SEEDS,
        Some(pot),
        UseDisposition::Committed,
    )
    .await?;
    let planted = changed(
        &before,
        &[(EMPTY_POT, -1), (ICE_FLOWER_SEEDS, -1), (PLANTED_POT, 1)],
    )?;
    await_carried(&mut client, "plant", &planted).await?;

    let seeds = handle(&client, ICE_FLOWER_SEEDS)?;
    let plant = handle(&client, PLANTED_POT)?;
    let payload = item_use::use_with_payload(seeds, &Target::Item(plant))?;
    let (_, disposition) = use_settled(&mut client, &payload).await?;
    if disposition == UseDisposition::Committed {
        return Err("step=plant-twice observed=committed".into());
    }
    client.service_liveness(Duration::from_millis(300)).await?;
    await_carried(&mut client, "plant-twice", &planted).await?;

    harness_support::seed_logout(&mut client).await?;
    drop(client);
    let mut fresh = connect_world(clients, 0xd3).await?;
    await_carried(&mut fresh, "relog", &planted).await?;
    harness_support::seed_logout(&mut fresh).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_add_remove_and_refuse_a_negative_count() -> TestResult {
        let before = BTreeMap::from([(1, 2), (2, 1)]);
        assert_eq!(
            changed(&before, &[(1, -1), (2, -1), (3, 4)])?,
            BTreeMap::from([(1, 1), (3, 4)])
        );
        assert!(changed(&before, &[(3, -1)]).is_err());
        Ok(())
    }

    #[test]
    fn compact_bounds_and_joins() {
        assert_eq!(compact("a  b\nc"), "a-b-c");
        assert_eq!(compact(" "), "unknown");
        assert_eq!(compact(&"x".repeat(900)).len(), 400);
    }
}
