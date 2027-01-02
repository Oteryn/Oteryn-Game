//! A29: client windows and commands no other row sends. Part 0 is solo, part 1 needs two players.
//! Select with rows=335:1.
use super::*;
use character_prep as prep;
use full_row_a07::own_name;
use full_row_a17::{Steps, require};
use oteryn_dev_client::DevClientSession as Client;
use oteryn_protocol_oteryn::{
    CommandStatus::{self, Accepted, Rejected},
    item_view::{
        ItemHandle, ItemMoveDestination as To, ItemMoveIntent, ItemMoveOutcome as Outcome,
    },
};
use std::num::{NonZeroU32, NonZeroU64};

const BAG: u32 = 2853;
const SECOND_BAG: u32 = 2854;
/// Three different stackable items, put into the bag in an order no sort key gives.
const STACKS: [(u32, u32); 3] = [(3032, 7), (3029, 9), (3030, 3)];
const POTION: u32 = 268;
const CONCOCTION: u32 = 36724;
const SWORD: u32 = 3271;
const PAUSE: Duration = Duration::from_millis(220);

#[path = "full_row_a29_more.rs"]
mod more;
#[path = "full_row_a29_windows.rs"]
mod windows;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A29");
    match std::env::var("OTERYN_E2E_ROW_PART").as_deref() {
        Ok("0") | Err(std::env::VarError::NotPresent) => {
            Box::pin(journey(&mut steps, clients)).await
        }
        Ok("1") => Box::pin(more::run(&mut steps, clients)).await,
        other => {
            steps
                .check("part", 1, async {
                    Err::<(), _>(
                        format!("expected OTERYN_E2E_ROW_PART=0 or 1, seen {other:?}").into(),
                    )
                })
                .await;
        }
    }
    steps.finish("a29");
}

/// One command and its settled reply.
async fn ask(
    c: &mut Client,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<(CommandStatus, Vec<u8>)> {
    let reply = prep::command_unless_busy(c, capability, command, payload).await?;
    Ok((reply.status, reply.payload))
}

async fn accepted(
    c: &mut Client,
    capability: u32,
    command: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, reply) = ask(c, capability, command, payload).await?;
    require(
        status == Accepted,
        ("expected accepted", capability, command, status, &reply),
    )?;
    Ok(reply)
}

async fn refused(
    c: &mut Client,
    capability: u32,
    command: u32,
    payload: &[u8],
    expected: &[u8],
) -> TestResult {
    let (status, reply) = ask(c, capability, command, payload).await?;
    require(
        status == Rejected && reply == expected,
        (
            "expected refusal",
            capability,
            command,
            expected,
            status,
            &reply,
        ),
    )
}

fn key(id: u32) -> TestResult<NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}

fn held(c: &Client, id: u32) -> TestResult<ItemHandle> {
    let wanted = key(id)?;
    c.inventory()
        .and_then(|view| {
            view.entries
                .iter()
                .find(|entry| entry.item_definition_ref == wanted)
        })
        .map(|entry| entry.handle)
        .ok_or_else(|| format!("expected carried {id}, seen {:?}", c.inventory()).into())
}

/// Counts in one open container, in display order.
fn counts(c: &mut Client, container: ItemHandle) -> Vec<u32> {
    c.session_mut()
        .container_views()
        .views
        .iter()
        .find(|view| view.container_handle == container)
        .map(|view| view.entries.iter().map(|entry| entry.count.get()).collect())
        .unwrap_or_default()
}

async fn await_counts(c: &mut Client, container: ItemHandle, expected: &[u32]) -> TestResult {
    let until = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let seen = counts(c, container);
        if seen == expected {
            return Ok(());
        }
        if tokio::time::Instant::now() >= until {
            return Err(format!("expected container order {expected:?}, seen {seen:?}").into());
        }
        c.service_liveness(Duration::from_millis(50)).await?;
        c.take_events();
    }
}

fn terrain(clients: &SeamClients<'_>) -> TestResult<&'static BundleWorld> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters)) = steps
        .check(
            "characters",
            60,
            prep::dedicated_slots(
                clients,
                &[
                    (1, "NODE_BOOT_C19B_DRUID_ACCOUNT"),
                    (0, "NODE_BOOT_M11A_CLIENT_ACCOUNT"),
                ],
            ),
        )
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    prep::declare_seeded(
        "A29.full",
        "level 100 druid, Premium, two bags, three gem stacks, potions, a concoction and a sword",
        "open every remaining client window without earning its items first",
    );
    steps
        .check(
            "build",
            90,
            prep::prepare_build(scope, 1, 100, "sweep-druid"),
        )
        .await;
    let Some(mut c) = steps
        .check("stock", 120, async {
            let mut seed = connect_world(scope, 0xb9).await?;
            let granted = async {
                prep::grant_premium(&seed).await?;
                let mut items = vec![(BAG, 1), (SECOND_BAG, 1), (POTION, 2)];
                items.extend([(CONCOCTION, 1), (SWORD, 1)]);
                items.extend(STACKS);
                prep::grant_items(&seed, &items).await
            }
            .await;
            harness_support::seed_logout(&mut seed).await?;
            granted?;
            wait_character_released(scope, 1).await?;
            connect_world(scope, 0xb9).await
        })
        .await
    else {
        return;
    };
    containers(steps, &mut c).await;
    consumables(steps, &mut c).await;
    Box::pin(windows::run(steps, &mut c, scope)).await;
    stash(steps, &mut c, scope).await;
    steps
        .check("logout", 40, harness_support::seed_logout(&mut c))
        .await;
}

async fn containers(steps: &mut Steps, c: &mut Client) {
    use oteryn_protocol_oteryn::{
        container_batch::{self as batch, Request as Batch},
        container_sort::{self as sort, Request, SortKey},
        quick_loot::{self as loot, QuickLootAction as Action, QuickLootRecipient as Recipient},
    };
    let sort_bytes = |view, key, descending| {
        Request {
            view,
            key,
            descending,
            recursive: false,
        }
        .encode()
        .ok_or("sort request does not encode")
    };
    steps
        .check("sort-closed-view", 10, async {
            refused(
                c,
                sort::CAPABILITY_CONTAINER_SORT_V1,
                sort::COMMAND_TYPE_CONTAINER_SORT,
                &sort_bytes(15, SortKey::Name, false)?,
                &[],
            )
            .await
        })
        .await;
    let Some((bag, view)) = steps
        .check("fill-bag", 40, async {
            let bag = held(c, BAG)?;
            full_e2ef3::e2ei_a::open_container(c, bag).await?;
            for (id, _) in STACKS {
                let (reply, _, _) = prep::move_item_unless_busy(
                    c,
                    &ItemMoveIntent {
                        source: held(c, id)?,
                        destination: To::Container(bag, None),
                    },
                )
                .await?;
                require(
                    reply.outcome == Outcome::Moved,
                    ("expected gem stack in the bag", id, reply.outcome),
                )?;
                tokio::time::sleep(PAUSE).await;
            }
            let view = c
                .session_mut()
                .container_views()
                .views
                .iter()
                .find(|view| view.container_handle == bag)
                .map(|view| view.view_id)
                .ok_or("open bag view missing")?;
            Ok((bag, view))
        })
        .await
    else {
        return;
    };
    for (name, descending, order) in [
        ("sort-count-up", false, [3, 7, 9]),
        ("sort-count-down", true, [9, 7, 3]),
    ] {
        steps
            .check(name, 15, async {
                let reply = accepted(
                    c,
                    sort::CAPABILITY_CONTAINER_SORT_V1,
                    sort::COMMAND_TYPE_CONTAINER_SORT,
                    &sort_bytes(view, SortKey::StackSize, descending)?,
                )
                .await?;
                require(reply == [1], ("expected a changed order", &reply))?;
                await_counts(c, bag, &order).await
            })
            .await;
    }
    let request = |action, recipient| loot::QuickLootRequest {
        action,
        corpse: None,
        category: None,
        recipient,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    };
    steps
        .check("loot-destination", 20, async {
            let second = held(c, SECOND_BAG)?;
            let assign = request(Action::AssignAllLoot, Some(Recipient::Container));
            accepted(
                c,
                loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
                assign.action.command_type(),
                &loot::encode_quick_loot_view_request(&assign, second)
                    .map_err(|e| format!("assign encode: {e:?}"))?,
            )
            .await?;
            let review = request(Action::ReviewDestinations, None);
            let reply = accepted(
                c,
                loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
                review.action.command_type(),
                &loot::encode_quick_loot_request(&review)
                    .map_err(|e| format!("review encode: {e:?}"))?,
            )
            .await?;
            let saved = loot::decode_quick_loot_destinations(&reply)
                .map_err(|e| format!("destinations: {e:?}"))?;
            require(
                saved
                    .loot
                    .iter()
                    .any(|row| row.recipient == Recipient::Container && row.recipient_id.is_some()),
                ("expected the second bag as loot destination", saved),
            )
        })
        .await;
    let unknown = NonZeroU64::new(u64::MAX >> 1);
    steps
        .check("managed-unknown-preview", 10, async {
            let preview = unknown.ok_or("preview id")?;
            refused(
                c,
                batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
                batch::COMMAND_TYPE_MANAGED_CONTAINER_MOVE,
                &Batch::Confirm { preview }.encode(),
                &[],
            )
            .await
        })
        .await;
    steps
        .check("managed-move", 25, async {
            let second = held(c, SECOND_BAG)?;
            full_e2ef3::e2ei_a::open_container(c, second).await?;
            confirm_batch(
                c,
                batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1,
                batch::COMMAND_TYPE_MANAGED_CONTAINER_MOVE,
                bag,
                3,
            )
            .await?;
            let until = tokio::time::Instant::now() + Duration::from_secs(5);
            loop {
                let (left, mut moved) = (counts(c, bag), counts(c, second));
                moved.sort_unstable();
                if left.is_empty() && moved == [3, 7, 9] {
                    return Ok(());
                }
                if tokio::time::Instant::now() >= until {
                    return Err(format!(
                        "expected all stacks in the second bag, seen {left:?} and {moved:?}"
                    )
                    .into());
                }
                c.service_liveness(Duration::from_millis(50)).await?;
                c.take_events();
            }
        })
        .await;
    steps
        .check("distribute-to-main", 25, async {
            let assign = request(Action::AssignAllObtain, Some(Recipient::MainContainer));
            accepted(
                c,
                loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
                assign.action.command_type(),
                &loot::encode_quick_loot_request(&assign)
                    .map_err(|e| format!("assign encode: {e:?}"))?,
            )
            .await?;
            let second = held(c, SECOND_BAG)?;
            let spread = request(Action::Distribute, None);
            let reply = accepted(
                c,
                loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1,
                spread.action.command_type(),
                &loot::encode_quick_loot_view_request(&spread, second)
                    .map_err(|e| format!("distribute encode: {e:?}"))?,
            )
            .await?;
            let result = loot::decode_quick_loot_result(&reply)
                .map_err(|e| format!("distribute result: {e:?}"))?;
            tokio::time::sleep(PAUSE).await;
            c.service_liveness(Duration::from_millis(50)).await?;
            require(
                result.items.len() == 3
                    && result.items.iter().all(|row| row.accepted)
                    && STACKS.iter().all(|(id, _)| held(c, *id).is_ok()),
                (
                    "expected three stacks in the main backpack",
                    result,
                    c.inventory(),
                ),
            )
        })
        .await;
}

/// Preview, then confirm by the preview's command id. Both replies must name `units`.
async fn confirm_batch(
    c: &mut Client,
    capability: u32,
    command: u32,
    source: ItemHandle,
    units: u32,
) -> TestResult {
    use oteryn_protocol_oteryn::container_batch::{Reply, Request};
    let preview = Request::Preview {
        source,
        recursive: true,
    };
    let first = prep::command_unless_busy(c, capability, command, &preview.encode()).await?;
    require(
        first.status == Accepted && Reply::decode(&first.payload) == Some(Reply::Preview(units)),
        ("expected a preview of units", units, &first),
    )?;
    let confirm = Request::Confirm {
        preview: NonZeroU64::new(first.command_id).ok_or("preview without command id")?,
    };
    let second = prep::command_unless_busy(c, capability, command, &confirm.encode()).await?;
    require(
        second.status == Accepted
            && Reply::decode(&second.payload) == Some(Reply::Committed(units)),
        ("expected the previewed units committed", units, &second),
    )
}

async fn consumables(steps: &mut Steps, c: &mut Client) {
    use oteryn_protocol_oteryn::{
        action_bar_cooldowns as cooldowns, actor_spell, potion_durations as potions,
    };
    async fn remaining(c: &mut Client, id: u32) -> TestResult<u64> {
        let wanted = key(id)?.get();
        let reply = accepted(
            c,
            cooldowns::CAPABILITY_ACTION_BAR_COOLDOWNS_V1,
            cooldowns::COMMAND_TYPE_ACTION_BAR_COOLDOWNS_QUERY,
            &cooldowns::encode_query(&[wanted]).ok_or("cooldown query")?,
        )
        .await?;
        match cooldowns::decode_reply(&reply).as_deref() {
            Some([row]) if row.definition == wanted => Ok(row.remaining_ms),
            other => Err(format!("expected one cooldown for {wanted}, seen {other:?}").into()),
        }
    }
    steps
        .check("potion-cooldown", 20, async {
            let idle = remaining(c, POTION).await?;
            let handle = held(c, POTION)?;
            let (reply, disposition, _) =
                prep::use_item_unless_busy(c, handle, Duration::from_secs(5)).await?;
            let used = remaining(c, POTION).await?;
            tokio::time::sleep(Duration::from_millis(used.min(5_000) + 100)).await;
            let later = remaining(c, POTION).await?;
            require(
                idle == 0 && (1..=2_000).contains(&used) && later == 0,
                (
                    "expected cooldown 0, then running, then 0",
                    idle,
                    used,
                    later,
                    reply,
                    disposition,
                ),
            )
        })
        .await;
    steps
        .check("cooldown-malformed", 10, async {
            refused(
                c,
                cooldowns::CAPABILITY_ACTION_BAR_COOLDOWNS_V1,
                cooldowns::COMMAND_TYPE_ACTION_BAR_COOLDOWNS_QUERY,
                &[1],
                &[],
            )
            .await
        })
        .await;
    async fn active(c: &mut Client) -> TestResult<Vec<potions::PotionDuration>> {
        let reply = accepted(
            c,
            potions::CAPABILITY_POTION_DURATIONS_V1,
            potions::COMMAND_TYPE_POTION_DURATIONS_QUERY,
            &[],
        )
        .await?;
        Ok(potions::PotionDurations::decode(&reply)
            .ok_or("potion durations do not decode")?
            .active)
    }
    steps
        .check("concoction-duration", 20, async {
            let before = active(c).await?;
            let handle = held(c, CONCOCTION)?;
            let (reply, disposition, _) =
                prep::use_item_unless_busy(c, handle, Duration::from_secs(5)).await?;
            let after = active(c).await?;
            require(
                before.is_empty() && after.len() == 1 && after.iter().all(|p| p.remaining_ms > 0),
                (
                    "expected one running concoction",
                    before,
                    after,
                    reply,
                    disposition,
                ),
            )
        })
        .await;
    async fn shield(c: &mut Client) -> TestResult<u32> {
        let reply = accepted(
            c,
            actor_spell::CAPABILITY_ACTOR_LIVE_STATE_V1,
            actor_spell::COMMAND_TYPE_MANA_SHIELD_REMAINING,
            &[],
        )
        .await?;
        actor_spell::decode_mana_shield_remaining(&reply)
            .ok_or_else(|| "mana shield reply does not decode".into())
    }
    steps
        .check("mana-shield-remaining", 20, async {
            let before = shield(c).await?;
            let index = client_spell_journey::spell_index(native_spell_book()?, "utamo vita")?;
            let cast = c
                .cast_spell(index, actor_spell::SpellTarget::None, false)
                .await?;
            let after = shield(c).await?;
            require(
                before == 0 && after > 0,
                ("expected shield 0, then active", before, after, cast),
            )
        })
        .await;
}

async fn stash(steps: &mut Steps, c: &mut Client, clients: &SeamClients<'_>) {
    use oteryn_protocol_oteryn::{container_batch as batch, stash as wire};
    let units: u32 = STACKS.iter().map(|(_, count)| count).sum();
    let arrived = steps
        .check("locker", 80, async {
            let world = terrain(clients)?;
            let start = tile(c.world_spatial().actor_position)?;
            let path = route(world, start, |at| near_locker(world, at))
                .ok_or("expected a reachable locker")?;
            walk(c, world, &path).await
        })
        .await;
    if arrived.is_none() {
        return;
    }
    steps
        .check("stash-container", 40, async {
            let bag = held(c, BAG)?;
            for (id, _) in STACKS {
                let (reply, _, _) = prep::move_item_unless_busy(
                    c,
                    &ItemMoveIntent {
                        source: held(c, id)?,
                        destination: To::Container(bag, None),
                    },
                )
                .await?;
                require(
                    reply.outcome == Outcome::Moved,
                    ("expected gem stack in the bag", id, reply.outcome),
                )?;
                tokio::time::sleep(PAUSE).await;
            }
            confirm_batch(
                c,
                batch::CAPABILITY_STASH_CONTAINER_V1,
                batch::COMMAND_TYPE_STASH_CONTAINER,
                bag,
                units,
            )
            .await
        })
        .await;
    let rows = steps
        .check("stash-rows", 20, async {
            let browse = wire::StashIntent {
                page: 0,
                action: wire::StashAction::Browse,
            };
            let reply = accepted(
                c,
                wire::CAPABILITY_STASH_V1,
                wire::COMMAND_TYPE_STASH_INTENT,
                &wire::encode_stash_intent(browse).map_err(|e| format!("browse: {e:?}"))?,
            )
            .await?;
            let rows = c.session_mut().decode_stash_reply(&reply)?.rows;
            for (id, count) in STACKS {
                let name = format!("oteryn:item.tibia.i{id}");
                require(
                    rows.iter()
                        .any(|row| row.definition_key == name && row.quantity == count),
                    ("expected the stowed stack", &name, count, &rows),
                )?;
            }
            Ok(rows)
        })
        .await;
    let Some(rows) = rows else { return };
    for (name, action) in [
        ("stash-row-inspect", wire::StashRowAction::Inspect),
        ("stash-row-market", wire::StashRowAction::Market),
        ("stash-row-loot-add", wire::StashRowAction::LootAdd),
        ("stash-row-loot-remove", wire::StashRowAction::LootRemove),
    ] {
        steps
            .check(name, 15, async {
                let (id, _) = STACKS[0];
                let name = format!("oteryn:item.tibia.i{id}");
                let row = rows
                    .iter()
                    .find(|row| row.definition_key == name)
                    .ok_or("stowed row missing")?
                    .handle;
                let reply = accepted(
                    c,
                    wire::CAPABILITY_STASH_ACTIONS_V1,
                    wire::COMMAND_TYPE_STASH_ROW_ACTION,
                    &wire::encode_stash_row_intent(wire::StashRowIntent { row, action })
                        .map_err(|e| format!("row action: {e:?}"))?,
                )
                .await?;
                let item =
                    wire::decode_stash_row_result(&reply).map_err(|e| format!("row: {e:?}"))?;
                require(
                    item == key(id)?,
                    ("expected the row's own item", id, item.get()),
                )
            })
            .await;
    }
}
