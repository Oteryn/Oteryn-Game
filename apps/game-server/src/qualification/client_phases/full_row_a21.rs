//! A21: every equipment slot, and a steady walk.
//! 1. For each of the nine slots: the worn item shows in its slot, comes off into the backpack,
//!    is refused by another slot without any change, and goes back into its own slot.
//! 2. After a new login every slot still holds the same item.
//! 3. A walk of many steps, each sent as soon as the last one is over: every step lands on the
//!    next tile, none is refused, and the server answers without a stall.
//! 4. A long walk across the map with the held key, timed as the Client times it: the next step
//!    leaves when the last one was drawn, so an answer after that moment is a visible stop.
//! 5. The same long way by map clicks: each server step has to follow when the last one ends.
use super::{full_row_a17::Steps, *};
use oteryn_dev_client::DevClientSession;
use oteryn_protocol_oteryn::item_view::{
    CharacterInventory, EquipmentSlot, ItemHandle, ItemMoveDestination, ItemMoveIntent,
    ItemMoveOutcome,
};
use std::num::NonZeroU32;

const PLAYER: usize = 1;
/// What the Knight's first kit leaves empty: a platinum amulet, a crystal ring and a torch.
const EXTRA: [(u32, EquipmentSlot); 3] = [
    (3055, EquipmentSlot::Necklace),
    (3007, EquipmentSlot::Ring),
    (2920, EquipmentSlot::Ammo),
];
const WALK: usize = 24;
/// The usual answer to a step, and the longest one: above them the walk is seen to stop.
const USUAL_ANSWER: Duration = Duration::from_millis(200);
const LONGEST_ANSWER: Duration = Duration::from_millis(1_000);
/// The long walks: far enough that new map parts load all the time.
const LONG_WALK: usize = 120;
const FAR: u16 = 40;
/// A stop longer than this is seen, and this many of them on one long walk are too many.
const SEEN_STOP: Duration = Duration::from_millis(100);
const TOO_MANY_STOPS: usize = 3;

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
    steps.finish("nine-slots-off-refused-on-relog-steady-long-and-clicked-walk");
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
        .check("long-walk", 180, long_walk(&mut client, clients, false))
        .await;
    steps
        .check(
            "long-clicked-walk",
            180,
            long_walk(&mut client, clients, true),
        )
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

fn street(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

/// What a player sees on one long walk: the stops between two steps, and where.
#[derive(Default)]
struct Walked {
    steps: usize,
    stops: Vec<(u128, TilePos)>,
}

impl Walked {
    /// `late` is how long the character stood on `at` before the next step showed.
    fn step(&mut self, late: Duration, at: TilePos) {
        self.steps += 1;
        if late > SEEN_STOP {
            self.stops.push((late.as_millis(), at));
        }
    }

    fn result(&self, how: &str, blocked: usize) -> TestResult {
        evidence(&format!(
            "A21_LONG_WALK how={how} steps={} blocked={blocked} seen_stops={} stops_ms_at={:?}",
            self.steps,
            self.stops.len(),
            self.stops
        ));
        full_row_a17::require(
            self.stops.len() < TOO_MANY_STOPS,
            ("the walk stops between steps", how, &self.stops),
        )
    }
}

/// Walk far away and back, with the held key or by clicking the map ahead.
async fn long_walk(
    client: &mut DevClientSession,
    clients: &SeamClients<'_>,
    clicked: bool,
) -> TestResult {
    let world = street(clients)?;
    let home = tile(client.world_spatial().actor_position)?;
    let (mut walked, mut blocked, mut away) = (Walked::default(), 0, true);
    while walked.steps < LONG_WALK {
        let from = tile(client.world_spatial().actor_position)?;
        let standing = visible_blocking_tiles(client);
        let path = route_avoiding(
            world,
            from,
            |at| {
                let distance = at.x.abs_diff(home.x).max(at.y.abs_diff(home.y));
                at.floor == home.floor && if away { distance >= FAR } else { distance <= 1 }
            },
            |at| at.floor == home.floor && !standing.contains(&at),
        )
        .ok_or_else(|| format!("no long way from {from:?} away={away}"))?;
        let arrived = if clicked {
            clicked_leg(client, world, &path, &mut walked).await?
        } else {
            held_leg(client, world, &path, &mut walked).await?
        };
        if arrived {
            away = !away;
        } else {
            // Someone walked in the way: go round.
            blocked += 1;
            full_row_a17::require(blocked < 12, ("the way stays blocked", from))?;
            client.service_liveness(Duration::from_millis(500)).await?;
        }
    }
    walked.result(if clicked { "clicked" } else { "held" }, blocked)
}

/// The Client sends the next step when it has drawn the last one, counted from the key press.
async fn held_leg(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    walked: &mut Walked,
) -> TestResult<bool> {
    for &direction in path {
        let from = tile(client.world_spatial().actor_position)?;
        let expected = destination(world, from, direction).ok_or("walk leaves the map")?;
        let sent = tokio::time::Instant::now();
        let outcome = client.step(direction).await?;
        let answer = sent.elapsed();
        if outcome.disposition == StepDisposition::Blocked {
            return Ok(false);
        }
        let at = tile(client.world_spatial().actor_position)?;
        full_row_a17::require(
            outcome.disposition == StepDisposition::Moved && at == expected,
            (walked.steps, from, direction, &outcome.disposition, at),
        )?;
        let drawn = Duration::from_millis(u64::from(outcome.step_wait_ms));
        walked.step(answer.saturating_sub(drawn), at);
        client
            .service_liveness(drawn.saturating_sub(answer))
            .await?;
        client.take_events();
    }
    Ok(true)
}

/// Click a tile some steps ahead, watch the server walk there, and click on.
async fn clicked_leg(
    client: &mut DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
    walked: &mut Walked,
) -> TestResult<bool> {
    use oteryn_dev_client::SessionEvent;
    const CLICK: usize = 7;
    let basis = spatial_basis::current(client)?;
    let own = *client
        .world_entities()
        .ok_or("entities absent")?
        .own_identity();
    for part in path.chunks(CLICK) {
        let from = tile(client.world_spatial().actor_position)?;
        let goal = part
            .iter()
            .try_fold(from, |at, &direction| destination(world, at, direction))
            .ok_or("walk leaves the map")?;
        client.take_events();
        let result = client
            .session_mut()
            .target_walk(ActorPosition {
                x: i32::from(goal.x),
                y: i32::from(goal.y),
                floor: basis.floor(goal.floor),
            })
            .await?;
        if result.status != CommandStatus::Accepted {
            return Ok(false);
        }
        // The first step of a click has none before it to stop after.
        let (mut at, mut shown) = (from, None::<(tokio::time::Instant, Duration)>);
        let mut waited = tokio::time::Instant::now();
        while at != goal {
            for event in client.take_events() {
                let SessionEvent::WorldSpatialEntities(delta) = event else {
                    continue;
                };
                let next = tile(delta.value.actor_position)?;
                if next == at {
                    continue;
                }
                let step = delta
                    .value
                    .update
                    .iter()
                    .chain(&delta.value.enter)
                    .find(|entry| entry.entity.identity == own)
                    .and_then(|entry| entry.motion)
                    .map(|motion| Duration::from_millis(u64::from(motion.step_duration_ms)))
                    .ok_or("a server step without its duration")?;
                let now = tokio::time::Instant::now();
                let late = shown.map_or(Duration::ZERO, |(start, lasts)| {
                    now.saturating_duration_since(start + lasts)
                });
                walked.step(late, next);
                (at, shown, waited) = (next, Some((now, step)), now);
            }
            if at != goal && waited.elapsed() > Duration::from_secs(4) {
                evidence(&format!(
                    "A21_LONG_WALK click-walk ended at={at:?} goal={goal:?}"
                ));
                return Ok(false);
            }
            client.service_liveness(Duration::from_millis(5)).await?;
        }
        if let Some((start, lasts)) = shown {
            client
                .service_liveness(lasts.saturating_sub(start.elapsed()))
                .await?;
        }
    }
    Ok(true)
}

/// Walk up and down a street without a pause between the steps.
async fn steady_walk(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let world = street(clients)?;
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
    fn a_long_walk_fails_only_on_stops_a_player_sees() {
        let at = TilePos {
            x: 1,
            y: 1,
            floor: -7,
        };
        let mut walked = Walked::default();
        for _ in 0..LONG_WALK {
            walked.step(SEEN_STOP, at);
        }
        assert!(walked.result("test", 0).is_ok());
        for _ in 0..TOO_MANY_STOPS {
            walked.step(SEEN_STOP + Duration::from_millis(1), at);
        }
        assert!(walked.result("test", 0).is_err());
    }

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
