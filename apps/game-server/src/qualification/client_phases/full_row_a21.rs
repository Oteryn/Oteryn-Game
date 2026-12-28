//! A21: every equipment slot, and a steady walk.
//! 1. For each of the nine slots: the worn item shows in its slot, comes off into the backpack,
//!    is refused by another slot without any change, and goes back into its own slot.
//! 2. After a new login every slot still holds the same item.
//! 3. A walk of many steps, each sent as soon as the last one is over: every step lands on the
//!    next tile, none is refused, and the server answers without a stall.
use super::{full_row_a17::Steps, *};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::item_view::{
    CharacterInventory, EquipmentSlot, ItemHandle, ItemMoveDestination, ItemMoveIntent,
    ItemMoveOutcome,
};
use std::num::NonZeroU32;

const PLAYER: usize = 1;
/// What the Knight's first kit leaves empty: a wolf tooth chain, a crystal ring and a torch.
const EXTRA: [(u32, EquipmentSlot); 3] = [
    (3012, EquipmentSlot::Necklace),
    (3007, EquipmentSlot::Ring),
    (2920, EquipmentSlot::Ammo),
];
const WALK: usize = 24;
/// The usual answer to a step, and the longest one: above them the walk is seen to stop.
const USUAL_ANSWER: Duration = Duration::from_millis(200);
const LONGEST_ANSWER: Duration = Duration::from_millis(1_000);

/// The step name of a slot, and another slot that never takes its item.
const fn slot_step(slot: EquipmentSlot) -> (&'static str, EquipmentSlot) {
    match slot {
        EquipmentSlot::Head => ("slot-head", EquipmentSlot::Legs),
        EquipmentSlot::Necklace => ("slot-necklace", EquipmentSlot::Ring),
        EquipmentSlot::Armor => ("slot-armor", EquipmentSlot::Head),
        EquipmentSlot::RightHand => ("slot-right-hand", EquipmentSlot::Feet),
        EquipmentSlot::LeftHand => ("slot-left-hand", EquipmentSlot::Head),
        EquipmentSlot::Legs => ("slot-legs", EquipmentSlot::Armor),
        EquipmentSlot::Feet => ("slot-feet", EquipmentSlot::Legs),
        EquipmentSlot::Ring => ("slot-ring", EquipmentSlot::Necklace),
        EquipmentSlot::Ammo => ("slot-ammo", EquipmentSlot::Feet),
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A21");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("nine-slots-off-refused-on-relog-steady-walk");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let own = character_prep::dedicated_slots(clients, &[(PLAYER, "NODE_BOOT_P02_ACCOUNT")]);
    let Some((accounts, characters)) = steps.check("own-character", 30, own).await else {
        return;
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(mut client) = steps
        .check("dressed-player-online", 180, async {
            character_prep::declare_seeded(
                "A21.full",
                "necklace-ring-torch",
                "the first kit leaves these three slots empty",
            );
            let items = EXTRA.map(|(id, _)| (id, 1));
            let mut client =
                character_prep::connect_world_with_items(clients, 0xa1, &items).await?;
            dress(&mut client).await?;
            Ok(client)
        })
        .await
    else {
        return;
    };
    for slot in EquipmentSlot::ALL {
        let (name, other) = slot_step(slot);
        steps.check(name, 60, swap(&mut client, slot, other)).await;
    }
    steps
        .check("steady-walk", 90, steady_walk(&mut client, clients))
        .await;
    steps
        .check("worn-after-relog", 120, async {
            let before = worn(client.inventory().ok_or("no inventory")?);
            harness_support::seed_logout(&mut client).await?;
            wait_character_released(clients, PLAYER).await?;
            client = connect_world(clients, 0xa1).await?;
            let after = worn(client.inventory().ok_or("no inventory after the relog")?);
            full_row_a17::require(
                before.len() == EquipmentSlot::ALL.len() && before == after,
                (&before, &after),
            )
        })
        .await;
    steps
        .check("logout", 60, harness_support::seed_logout(&mut client))
        .await;
}

fn worn(view: &CharacterInventory) -> Vec<(EquipmentSlot, NonZeroU32, u32)> {
    let mut worn: Vec<_> = view
        .equipment
        .iter()
        .map(|entry| {
            (
                entry.slot,
                entry.item.item_definition_ref,
                entry.item.count.get(),
            )
        })
        .collect();
    worn.sort_unstable();
    worn
}

fn carried(view: &CharacterInventory, key: NonZeroU32) -> Option<ItemHandle> {
    view.entries
        .iter()
        .find(|entry| entry.item_definition_ref == key)
        .map(|entry| entry.handle)
}

/// Every carried stack; order and handles may change with a move.
fn bag(view: &CharacterInventory) -> Vec<(NonZeroU32, u32)> {
    let mut bag: Vec<_> = view
        .entries
        .iter()
        .map(|entry| (entry.item_definition_ref, entry.count.get()))
        .collect();
    bag.sort_unstable();
    bag
}

async fn put(
    client: &mut DevClientSession,
    source: ItemHandle,
    destination: ItemMoveDestination,
) -> TestResult<ItemMoveOutcome> {
    let intent = ItemMoveIntent {
        source,
        destination,
    };
    let (reply, _, _) = character_prep::move_item_unless_busy(client, &intent).await?;
    Ok(reply.outcome)
}

/// Fill the slots that the kit leaves empty, unless an earlier run already did.
async fn dress(client: &mut DevClientSession) -> TestResult {
    let index = provisioning::item_index()?;
    for (id, slot) in EXTRA {
        let key = provisioning::item_reference(&index, id)?;
        let view = client.inventory().ok_or("no inventory")?;
        if view.equipment.iter().any(|entry| entry.slot == slot) {
            continue;
        }
        let source = carried(view, key).ok_or_else(|| format!("item {id} is not carried"))?;
        let outcome = put(client, source, ItemMoveDestination::Equipment(slot)).await?;
        full_row_a17::require(outcome == ItemMoveOutcome::Moved, (id, slot, outcome))?;
        character_prep::await_state(client, "item in its slot", |client, _| {
            worn(client.inventory()?)
                .iter()
                .any(|entry| (entry.0, entry.1) == (slot, key))
                .then_some(())
        })
        .await?;
    }
    Ok(())
}

async fn swap(
    client: &mut DevClientSession,
    slot: EquipmentSlot,
    other: EquipmentSlot,
) -> TestResult {
    let view = client.inventory().ok_or("no inventory")?;
    let (dressed, packed) = (worn(view), bag(view));
    let item = view
        .equipment
        .iter()
        .find(|entry| entry.slot == slot)
        .ok_or("the slot is empty")?
        .item;
    let key = item.item_definition_ref;

    let outcome = put(client, item.handle, ItemMoveDestination::MainBackpack).await?;
    full_row_a17::require(outcome == ItemMoveOutcome::Moved, ("take off", outcome))?;
    let undressed: Vec<_> = dressed
        .iter()
        .copied()
        .filter(|entry| entry.0 != slot)
        .collect();
    let source = character_prep::await_state(client, "item taken off", |client, _| {
        let view = client.inventory()?;
        (worn(view) == undressed && bag(view) != packed)
            .then(|| carried(view, key))
            .flatten()
    })
    .await?;

    let loose = bag(client.inventory().ok_or("no inventory")?);
    let outcome = put(client, source, ItemMoveDestination::Equipment(other)).await?;
    full_row_a17::require(
        outcome == ItemMoveOutcome::SlotMismatch,
        ("wrong slot", other, outcome),
    )?;
    // A wrong change would arrive as an inventory frame after the refusal.
    client.service_liveness(Duration::from_millis(300)).await?;
    let view = client.inventory().ok_or("no inventory")?;
    full_row_a17::require(
        worn(view) == undressed && bag(view) == loose,
        ("changed by a refusal", worn(view), bag(view)),
    )?;

    let source = carried(view, key).ok_or("the item left the backpack")?;
    let outcome = put(client, source, ItemMoveDestination::Equipment(slot)).await?;
    full_row_a17::require(outcome == ItemMoveOutcome::Moved, ("put on", outcome))?;
    character_prep::await_state(client, "item back in its slot", |client, _| {
        let view = client.inventory()?;
        (worn(view) == dressed && bag(view) == packed).then_some(())
    })
    .await
}

/// Walk up and down a street without a pause between the steps.
async fn steady_walk(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let (mut answers, mut blocked) = (Vec::new(), 0);
    let mut path = std::collections::VecDeque::new();
    while answers.len() < WALK {
        let from = tile(client.world_spatial().actor_position)?;
        if path.is_empty() {
            let standing = visible_blocking_tiles(client);
            path = route_avoiding(
                world,
                from,
                |at| {
                    at.floor == from.floor && at.x.abs_diff(from.x).max(at.y.abs_diff(from.y)) == 6
                },
                |at| !standing.contains(&at),
            )
            .ok_or_else(|| format!("no room to walk from {from:?}"))?
            .into();
        }
        let direction = path.pop_front().ok_or("empty walk")?;
        let expected = destination(world, from, direction).ok_or("walk leaves the map")?;
        let sent = tokio::time::Instant::now();
        let outcome = client.step(direction).await?;
        let answer = sent.elapsed();
        if outcome.disposition == StepDisposition::Blocked && blocked < 6 {
            // Someone walked in the way: look for another one.
            blocked += 1;
            path.clear();
            client.service_liveness(Duration::from_millis(500)).await?;
            continue;
        }
        let at = tile(client.world_spatial().actor_position)?;
        full_row_a17::require(
            outcome.disposition == StepDisposition::Moved && at == expected,
            (answers.len(), from, direction, &outcome.disposition, at),
        )?;
        answers.push(answer);
        let pause = Duration::from_millis(u64::from(outcome.step_wait_ms));
        client.service_liveness(pause).await?;
    }
    answers.sort_unstable();
    let (usual, longest) = (
        answers.get(WALK / 2).copied().unwrap_or_default(),
        answers.last().copied().unwrap_or_default(),
    );
    evidence(&format!(
        "A21_WALK steps={WALK} blocked={blocked} answer_median_ms={} answer_max_ms={}",
        usual.as_millis(),
        longest.as_millis()
    ));
    full_row_a17::require(
        usual <= USUAL_ANSWER && longest <= LONGEST_ANSWER,
        ("the walk stalls", usual, longest),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_slot_has_its_own_step_and_another_slot() {
        let names: std::collections::BTreeSet<_> = EquipmentSlot::ALL
            .into_iter()
            .map(|slot| slot_step(slot).0)
            .collect();
        assert_eq!(names.len(), EquipmentSlot::ALL.len());
        assert!(
            EquipmentSlot::ALL
                .into_iter()
                .all(|slot| slot_step(slot).1 != slot)
        );
    }
}
