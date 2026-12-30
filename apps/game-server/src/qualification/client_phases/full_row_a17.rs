//! A17: loot of a party kill, Task Board shop purchases and one item from a boss reward chest.

use super::*;
use oteryn_dev_client::client_runtime::{boss_encounter, boss_rewards};
use oteryn_dev_client::{
    DevClientSession, EntityKind, EntityRef, ItemEntry, ItemMoveDestination, ItemMoveIntent,
    SessionEvent, WorldSpatialEntity,
};
use oteryn_protocol_oteryn::{
    attack::AttackIntentDisposition,
    boss_rewards::{BossRewardStatus, BrowseReply, BrowseRequest, TakeRequest},
    item_view::ItemMoveOutcome,
    party::{PartyDisposition, PartyIntent},
    task_board::{self as wire, full},
    zones_nologout::ServerMessage,
};
use std::collections::BTreeSet;

const ROW: &str = "A17.full";
// Always drops gold, so the corpse is never empty.
const PREY: &str = "oteryn:creature.mountain_troll";
const PREY_NAME: &str = "mountain troll";
const HUNTER: usize = 1;
const MEMBER: usize = 0;
/// The corpse belongs to the top damage dealer for this long, by the database clock.
const OWNER_WINDOW: Duration = Duration::from_millis(
    oteryn_gameplay_items::item_transfer::CORPSE_EXCLUSIVE_WINDOW_MS.unsigned_abs(),
);
const PARTY_STEPS: &[&str] = &[
    "party-formed",
    "party-kill",
    "party-loot-notice",
    "party-corpse-owner-only",
    "party-corpse-open-later",
];
const SHOP_STEPS: &[&str] = &[
    "shop-refused-without-points",
    "shop-item-paid-once",
    "shop-mount-paid",
    "shop-mount-already-bought",
    "shop-state-after-relog",
    "shop-item-in-inbox",
];
const BOSS_STEPS: &[&str] = &[
    "boss-reward-take-one",
    "boss-reward-take-repeat",
    "boss-reward-rest-after-relog",
];

/// Per-step verdicts of one row: every step runs, and the row fails if any of them did.
pub(super) struct Steps {
    prefix: &'static str,
    started: std::time::Instant,
    failed: Vec<&'static str>,
}

impl Steps {
    pub(super) fn new(prefix: &'static str) -> Self {
        Self {
            prefix,
            started: std::time::Instant::now(),
            failed: Vec::new(),
        }
    }

    pub(super) async fn check<T>(
        &mut self,
        name: &'static str,
        budget: u64,
        action: impl Future<Output = TestResult<T>>,
    ) -> Option<T> {
        let error =
            match verdict::indexed_timeout(Duration::from_secs(budget), verdict::observe(action))
                .await
            {
                Ok(Ok(value)) => {
                    evidence(&format!("{}_CHECK step={name} status=PASS", self.prefix));
                    return Some(value);
                }
                Ok(Err(error)) => error.to_string(),
                Err(_) => format!("deadline exceeded ({budget}s)"),
            };
        self.failed.push(name);
        evidence(&format!(
            "{}_CHECK step={name} status=FAIL observed={error:?}",
            self.prefix
        ));
        None
    }

    pub(super) fn blocked(&mut self, names: &[&'static str], prerequisite: &str) {
        for &name in names {
            self.failed.push(name);
            evidence(&format!(
                "{}_CHECK step={name} status=BLOCKED prerequisite={prerequisite}",
                self.prefix
            ));
        }
    }

    pub(super) fn finish(self, passed: &str) {
        let (status, detail) = if self.failed.is_empty() {
            ("PASS", passed.to_owned())
        } else {
            ("FAIL", self.failed.join(","))
        };
        evidence(&format!(
            "e2e_all scenario={}.full status={status} seconds={:.3} evidence={detail}",
            self.prefix,
            self.started.elapsed().as_secs_f64()
        ));
    }
}

pub(super) fn require(valid: bool, observed: impl std::fmt::Debug) -> TestResult {
    if valid {
        Ok(())
    } else {
        Err(format!("observed {observed:?}").into())
    }
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A17");
    Box::pin(party_loot(&mut steps, clients)).await;
    Box::pin(shop(&mut steps, clients)).await;
    Box::pin(boss_reward(&mut steps, clients)).await;
    steps.finish("party-loot-task-shop-boss-reward");
}

async fn party_loot(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((mut hunter, mut member)) = steps
        .check("party-members-online", 90, party_members(clients))
        .await
    else {
        steps.blocked(PARTY_STEPS, "party-members-online");
        return;
    };
    let formed = steps
        .check("party-formed", 20, form_party(&mut hunter, &mut member))
        .await;
    if formed.is_none() {
        steps.blocked(&PARTY_STEPS[1..], "party-formed");
    } else if let Some(kill) = steps
        .check(
            "party-kill",
            110,
            party_kill(clients, &mut hunter, &mut member),
        )
        .await
    {
        steps
            .check("party-loot-notice", 5, async { loot_notice(&kill) })
            .await;
        let item = steps
            .check(
                "party-corpse-owner-only",
                15,
                refused_loot(&mut hunter, &mut member, &kill),
            )
            .await;
        if let Some(item) = item {
            steps
                .check(
                    "party-corpse-open-later",
                    25,
                    allowed_loot(&mut hunter, &mut member, &kill, item),
                )
                .await;
        } else {
            steps.blocked(&["party-corpse-open-later"], "party-corpse-owner-only");
        }
    } else {
        steps.blocked(&PARTY_STEPS[2..], "party-kill");
    }
    steps
        .check("party-logout", 150, async {
            let world = full_e2ef7::qualification_world(clients)?;
            full_e2ef4::keep_alive(&mut member, leave_hunt(&mut hunter, world)).await?;
            leave_hunt(&mut member, world).await
        })
        .await;
}

pub(super) async fn leave_hunt(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    full_row_s15b::retreat_to_protection_zone(client, world).await?;
    full_row_p05::logout_after_combat(client).await
}

async fn party_members(
    clients: &SeamClients<'_>,
) -> TestResult<(DevClientSession, DevClientSession)> {
    let (accounts, characters) = character_prep::dedicated_slots(
        clients,
        &[
            (HUNTER, "NODE_BOOT_C08_ACCOUNT"),
            (MEMBER, "NODE_BOOT_M11A_CLIENT_ACCOUNT"),
        ],
    )
    .await?;
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        ROW,
        "level 100 knight and one mountain troll beside him",
        "the hunter must take the kill at once, so the loot window is the only thing measured",
    );
    character_prep::prepare_build(clients, HUNTER, 100, "knight").await?;
    let mut hunter = connect_character(clients, 0xb1, HUNTER).await?;
    let member =
        full_e2ef4::keep_alive(&mut hunter, connect_character(clients, 0xb2, MEMBER)).await?;
    Ok((hunter, member))
}

async fn form_party(hunter: &mut DevClientSession, member: &mut DevClientSession) -> TestResult {
    let leader = full_row_a07::own_name(hunter)?;
    full_row_a07::party_command(
        hunter,
        Some(PartyIntent::Invite(full_row_a07::own_actor(member)?)),
        PartyDisposition::Ok,
    )
    .await?;
    let invitation = full_row_a07::party_command(member, None, PartyDisposition::Ok)
        .await?
        .invitations
        .into_iter()
        .find(|entry| entry.name == leader)
        .ok_or("invitation of the hunter missing")?;
    full_row_a07::party_command(
        member,
        Some(PartyIntent::Accept(invitation.handle)),
        PartyDisposition::Ok,
    )
    .await?;
    let party = full_row_a07::party_command(member, None, PartyDisposition::Ok).await?;
    require(party.members.len() == 2, &party)
}

struct PartyKill {
    corpse: WorldSpatialEntity,
    seen: tokio::time::Instant,
    notice: String,
}

fn corpses(client: &DevClientSession) -> impl Iterator<Item = &WorldSpatialEntity> {
    client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.iter())
        .filter(|entity| entity.kind == EntityKind::Corpse)
}

pub(super) fn within(at: TilePos, other: TilePos, range: u16) -> bool {
    at.floor == other.floor && at.x.abs_diff(other.x).max(at.y.abs_diff(other.y)) <= range
}

/// Walk to a free tile within one step of `goal`.
pub(super) async fn walk_beside(
    client: &mut DevClientSession,
    world: &BundleWorld,
    goal: TilePos,
) -> TestResult {
    let blocked = visible_blocking_tiles(client);
    let path = route_avoiding(
        world,
        tile(client.world_spatial().actor_position)?,
        |at| at != goal && within(at, goal, 1),
        |at| at != goal && !blocked.contains(&at),
    )
    .ok_or("no free tile beside the goal")?;
    walk(client, world, &path).await
}

async fn party_kill(
    clients: &SeamClients<'_>,
    hunter: &mut DevClientSession,
    member: &mut DevClientSession,
) -> TestResult<PartyKill> {
    let world = full_e2ef7::qualification_world(clients)?;
    let target =
        full_e2ef4::keep_alive(member, full_row_p05::spawn_beside(hunter, world, PREY, ROW))
            .await?;
    // The member stands ready before the kill, because the owner's window starts with it.
    let beside = tile(hunter.world_spatial().actor_position)?;
    full_e2ef4::keep_alive(hunter, walk_beside(member, world, beside)).await?;
    let old: BTreeSet<EntityRef> = corpses(hunter).map(|corpse| corpse.entity).collect();
    let mut last = hunter
        .world_entities()
        .and_then(|entities| entities.get(&target.entity))
        .ok_or("the mountain troll left before the attack")?
        .position;
    hunter.take_events();
    member.take_events();
    let attack = hunter
        .session_mut()
        .attack_target(Some(&target.entity))
        .await?;
    require(attack.disposition == AttackIntentDisposition::Ok, attack)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(45);
    let mut notice = String::new();
    let mut found: Option<(WorldSpatialEntity, tokio::time::Instant)> = None;
    loop {
        hunter.service_liveness(Duration::from_millis(50)).await?;
        for event in hunter.take_events() {
            if let SessionEvent::WorldSpatialEntities(delta) = event
                && let Some(moved) = delta
                    .value
                    .update
                    .iter()
                    .find(|entry| entry.entity == target.entity)
            {
                last = moved.position;
            }
        }
        member.service_liveness(Duration::from_millis(50)).await?;
        for event in member.take_events() {
            if let SessionEvent::ServerMessage(delta) = event {
                match delta.value {
                    ServerMessage::PartyLoot(loot) => notice.push_str(&loot.text),
                    ServerMessage::StatusText(text) if text.starts_with("Loot of ") => {
                        notice.push_str(&text);
                    }
                    _ => {}
                }
            }
        }
        let gone = hunter
            .world_entities()
            .is_some_and(|entities| entities.get(&target.entity).is_none());
        if found.is_none() && gone {
            found = corpses(hunter)
                .find(|corpse| corpse.position == last && !old.contains(&corpse.entity))
                .map(|corpse| (*corpse, tokio::time::Instant::now()));
        }
        // The notice gets two seconds; the rest of the window is for the refused loot.
        if let Some((corpse, seen)) = found
            && (!notice.is_empty() || seen.elapsed() >= Duration::from_secs(2))
        {
            return Ok(PartyKill {
                corpse,
                seen,
                notice,
            });
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("no corpse at {last:?}; target gone={gone}").into());
        }
    }
}

fn loot_notice(kill: &PartyKill) -> TestResult {
    let text = kill.notice.to_ascii_lowercase();
    let loot = text
        .strip_prefix("loot of ")
        .and_then(|rest| rest.split_once(": "))
        .filter(|(creature, items)| creature.ends_with(PREY_NAME) && items.contains("gold coin"));
    require(loot.is_some(), &kill.notice)
}

fn carried(client: &DevClientSession, item: &ItemEntry) -> TestResult<u32> {
    Ok(client
        .inventory()
        .ok_or("inventory missing")?
        .entries
        .iter()
        .filter(|entry| entry.item_definition_ref == item.item_definition_ref)
        .map(|entry| entry.count.get())
        .sum())
}

async fn take(
    member: &mut DevClientSession,
    item: &ItemEntry,
) -> TestResult<oteryn_dev_client::ItemMoveOutcomeResult> {
    let (reply, _, _) = character_prep::move_item_unless_busy(
        member,
        &ItemMoveIntent {
            source: item.handle,
            destination: ItemMoveDestination::MainBackpack,
        },
    )
    .await?;
    Ok(reply)
}

/// The party shares its corpses, so the member leaves it first. Then it may look into the
/// fresh corpse, but may take nothing from it yet.
async fn refused_loot(
    hunter: &mut DevClientSession,
    member: &mut DevClientSession,
    kill: &PartyKill,
) -> TestResult<ItemEntry> {
    let corpse = kill.corpse.entity;
    full_row_a07::party_command(member, Some(PartyIntent::Leave), PartyDisposition::Ok).await?;
    full_e2ef4::keep_alive(hunter, async {
        let handle =
            character_prep::await_state(member, "the corpse for the member", |client, _| {
                client
                    .world_entities()?
                    .get(&corpse)
                    .and_then(|entry| full_row_p05::corpse_handle(entry.detail))
            })
            .await?;
        let used = member.use_item(handle).await?;
        require(used.status == CommandStatus::Accepted, &used)?;
        let item = character_prep::await_state(member, "the open corpse", |client, _| {
            client
                .open_container()
                .filter(|view| view.container_handle == Some(handle))
                .and_then(|view| view.entries.first().copied())
        })
        .await?;
        let before = carried(member, &item)?;
        let reply = take(member, &item).await?;
        if kill.seen.elapsed() >= OWNER_WINDOW {
            return Err(format!("the owner's window ended before the request: {reply:?}").into());
        }
        require(reply.outcome == ItemMoveOutcome::NotOwner, &reply)?;
        require(carried(member, &item)? == before, "loot changed hands")?;
        Ok(item)
    })
    .await
}

/// After the window the same request of the same member succeeds.
async fn allowed_loot(
    hunter: &mut DevClientSession,
    member: &mut DevClientSession,
    kill: &PartyKill,
    item: ItemEntry,
) -> TestResult {
    full_e2ef4::keep_alive(hunter, async {
        let before = carried(member, &item)?;
        let deadline = kill.seen + OWNER_WINDOW + Duration::from_secs(5);
        loop {
            let reply = take(member, &item).await?;
            if reply.outcome == ItemMoveOutcome::Moved {
                break;
            }
            require(
                reply.outcome == ItemMoveOutcome::NotOwner
                    && tokio::time::Instant::now() < deadline,
                &reply,
            )?;
            member.service_liveness(Duration::from_millis(500)).await?;
        }
        character_prep::await_state(member, "the looted gold", |client, _| {
            (carried(client, &item).ok()? == before + item.count.get()).then_some(())
        })
        .await
    })
    .await
}

async fn board(
    client: &mut DevClientSession,
    action: u8,
    selection: u16,
) -> TestResult<full::Reply> {
    let payload = full::encode_request(&full::Request {
        action,
        selection,
        race: String::new(),
    })
    .map_err(|error| format!("Task Board request: {error:?}"))?;
    let reply = client
        .session_mut()
        .settled_reply(
            wire::CAPABILITY_TASK_BOARD_V1,
            wire::COMMAND_TYPE_TASK_BOARD,
            &payload,
        )
        .await?;
    oteryn_dev_client::client_runtime::task_board::decode_full_reply(
        &reply.payload,
        client.selected_capabilities(),
    )
    .map_err(|error| format!("Task Board reply {:?}: {error:?}", reply.status).into())
}

const BOARD_QUERY: u8 = 4;
const BOARD_BUY: u8 = 16;
const REFUSED_POINTS: u8 = 4;
const REFUSED_BOUGHT: u8 = 7;
const SHOP_ITEM: u8 = 0;
const SHOP_MOUNT: u8 = 1;

/// Offers delivered as a decoration kit. The cheapest plain offer goes first.
fn decoration_kit(offer: &full::ShopOffer) -> bool {
    oteryn_gameplay_quests::quest::task_board::full::SHOP_OFFERS
        .iter()
        .any(|sold| u64::from(sold.id) == u64::from(offer.index) && sold.requires_decoration_kit())
}

fn cheapest(board: &full::Reply, kind: u8) -> TestResult<full::ShopOffer> {
    board
        .shop
        .iter()
        .filter(|offer| offer.kind == kind && !offer.bought)
        .min_by_key(|offer| (decoration_kit(offer), offer.price, offer.index))
        .cloned()
        .ok_or_else(|| format!("no Task Board offer of kind {kind}").into())
}

/// Buy one offer and check that the board charged its price exactly once.
async fn buy(
    client: &mut DevClientSession,
    offer: &full::ShopOffer,
    points: u64,
) -> TestResult<u64> {
    let left = points
        .checked_sub(u64::from(offer.price))
        .ok_or("offer price above the prepared points")?;
    let bought = board(client, BOARD_BUY, offer.index).await?;
    require(
        bought.refusal == 0 && bought.points == left,
        (offer, bought.refusal, bought.points),
    )?;
    let again = board(client, BOARD_QUERY, 0).await?;
    require(again.points == left, (left, again.points))?;
    Ok(left)
}

struct Shop {
    item: full::ShopOffer,
    mount: full::ShopOffer,
    points: u64,
}

async fn shop(steps: &mut Steps, clients: &SeamClients<'_>) {
    let slots = character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_C10_ACCOUNT")]).await;
    let (accounts, characters) = match slots {
        Ok(slots) => slots,
        Err(error) => return steps.blocked(SHOP_STEPS, &error.to_string()),
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(plan) = steps
        .check(SHOP_STEPS[0], 45, shop_without_points(clients))
        .await
    else {
        steps.blocked(&SHOP_STEPS[1..], SHOP_STEPS[0]);
        return;
    };
    let Some((mut client, mounts)) = steps
        .check("shop-points-ready", 45, shop_with_points(clients, &plan))
        .await
    else {
        steps.blocked(&SHOP_STEPS[1..], "shop-points-ready");
        return;
    };
    let after_item = steps
        .check(SHOP_STEPS[1], 15, buy(&mut client, &plan.item, plan.points))
        .await;
    // A refused item leaves every point for the mount.
    let points = after_item.unwrap_or(plan.points);
    let after_mount = steps
        .check(SHOP_STEPS[2], 15, buy(&mut client, &plan.mount, points))
        .await;
    if let Some(points) = after_mount {
        steps
            .check(SHOP_STEPS[3], 15, async {
                let again = board(&mut client, BOARD_BUY, plan.mount.index).await?;
                require(
                    again.refusal == REFUSED_BOUGHT && again.points == points,
                    (again.refusal, again.points),
                )
            })
            .await;
    } else {
        steps.blocked(&[SHOP_STEPS[3]], SHOP_STEPS[2]);
    }
    let relogged = steps
        .check("shop-relog", 40, async {
            harness_support::seed_logout(&mut client).await?;
            wait_character_released(clients, 1).await?;
            connect_world(clients, 0xb5).await
        })
        .await;
    let Some(mut client) = relogged else {
        steps.blocked(&SHOP_STEPS[4..], "shop-relog");
        return;
    };
    if let Some(points) = after_mount {
        steps
            .check(
                SHOP_STEPS[4],
                15,
                shop_after_relog(&mut client, &plan, points, &mounts),
            )
            .await;
    } else {
        steps.blocked(&[SHOP_STEPS[4]], SHOP_STEPS[2]);
    }
    if after_item.is_none() {
        steps.blocked(&[SHOP_STEPS[5]], SHOP_STEPS[1]);
    } else {
        steps
            .check(SHOP_STEPS[5], 50, async {
                let world = full_e2ef7::qualification_world(clients)?;
                full_row_a12::at_locker(&mut client, world, None).await?;
                let found = full_row_a12::search(&mut client, plan.item.primary).await?;
                require(full_row_a12::inbox(&found, plan.item.primary) == 1, &found)
            })
            .await;
    }
    steps
        .check("shop-logout", 15, harness_support::seed_logout(&mut client))
        .await;
}

/// A character without points gets nothing and stays at zero.
async fn shop_without_points(clients: &SeamClients<'_>) -> TestResult<Shop> {
    let mut client = connect_world(clients, 0xb3).await?;
    let start = board(&mut client, BOARD_QUERY, 0).await?;
    require(start.points == 0, start.points)?;
    let (item, mount) = (cheapest(&start, SHOP_ITEM)?, cheapest(&start, SHOP_MOUNT)?);
    let refused = board(&mut client, BOARD_BUY, mount.index).await?;
    require(
        refused.refusal == REFUSED_POINTS && refused.points == 0,
        (refused.refusal, refused.points),
    )?;
    let after = board(&mut client, BOARD_QUERY, 0).await?;
    require(
        after.points == 0 && after.shop == start.shop,
        (after.points, &after.shop),
    )?;
    harness_support::seed_logout(&mut client).await?;
    // A second mount stays affordable, so only the one-time rule can refuse it.
    let points = u64::from(item.price) + 2 * u64::from(mount.price);
    Ok(Shop {
        item,
        mount,
        points,
    })
}

async fn shop_with_points(
    clients: &SeamClients<'_>,
    plan: &Shop,
) -> TestResult<(DevClientSession, Vec<String>)> {
    use oteryn_gameplay_quests::quest::task_board::{POINTS, QUEST};
    character_prep::declare_seeded(
        ROW,
        "Hunting Task points on the buyer",
        "earning them takes weeks of tasks; the purchases are played",
    );
    character_prep::seed_quest_track(clients, 1, QUEST, POINTS, i64::try_from(plan.points)?)
        .await?;
    let mut client = connect_world(clients, 0xb4).await?;
    let ready = board(&mut client, BOARD_QUERY, 0).await?;
    require(ready.points == plan.points, ready.points)?;
    let mounts = full_row_s06::snapshot(&mut client)?.catalogue.mounts;
    Ok((client, mounts))
}

async fn shop_after_relog(
    client: &mut DevClientSession,
    plan: &Shop,
    points: u64,
    mounts: &[String],
) -> TestResult {
    let now = board(client, BOARD_QUERY, 0).await?;
    require(now.points == points, (points, now.points))?;
    let bought: Vec<_> = now
        .shop
        .iter()
        .filter(|offer| offer.bought)
        .map(|offer| offer.index)
        .collect();
    require(bought == [plan.mount.index], &bought)?;
    let earned: Vec<_> = full_row_s06::snapshot(client)?
        .catalogue
        .mounts
        .into_iter()
        .filter(|mount| !mounts.contains(mount))
        .collect();
    require(earned.len() == 1, &earned)
}

struct EarnedReward {
    client: DevClientSession,
    page: BrowseReply,
}

async fn boss_reward(steps: &mut Steps, clients: &SeamClients<'_>) {
    let slots =
        character_prep::dedicated_slots(clients, &[(1, "NODE_BOOT_W11_CLIENT_ACCOUNT")]).await;
    let (accounts, characters) = match slots {
        Ok(slots) => slots,
        Err(error) => return steps.blocked(BOSS_STEPS, &error.to_string()),
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some(EarnedReward { mut client, page }) = steps
        .check("boss-reward-earned", 1_300, earn_reward(clients))
        .await
    else {
        steps.blocked(BOSS_STEPS, "boss-reward-earned");
        return;
    };
    let Some(first) = page.rows.first().copied() else {
        steps.blocked(BOSS_STEPS, "boss-reward-has-rows");
        return;
    };
    let room = steps
        .check("boss-reward-room", 15, free_one_slot(&mut client))
        .await;
    if room.is_none() {
        steps.blocked(BOSS_STEPS, "boss-reward-room");
        return;
    }
    let one = TakeRequest {
        death: page.death,
        ordinal: first.ordinal,
    };
    let taken = steps
        .check(BOSS_STEPS[0], 15, async {
            let before = full_row_w03::inventory_quantities(&client)?;
            let reply = take_reward(&mut client, one).await?;
            require(
                reply.status == BossRewardStatus::Ok && reply.moved > 0,
                reply,
            )?;
            character_prep::await_state(&mut client, "the taken reward", |client, _| {
                let after = full_row_w03::inventory_quantities(client).ok()?;
                let count = |held: &std::collections::BTreeMap<u32, u64>| {
                    held.get(&first.definition_reference).copied().unwrap_or(0)
                };
                (count(&after) == count(&before) + u64::from(first.quantity)).then_some(())
            })
            .await
        })
        .await;
    if taken.is_none() {
        steps.blocked(&BOSS_STEPS[1..], BOSS_STEPS[0]);
    } else {
        steps
            .check(BOSS_STEPS[1], 15, async {
                let before = full_row_w03::inventory_quantities(&client)?;
                let reply = take_reward(&mut client, one).await?;
                require(
                    reply.status == BossRewardStatus::Empty
                        && reply.moved == 0
                        && full_row_w03::inventory_quantities(&client)? == before,
                    reply,
                )
            })
            .await;
    }
    let relogged = steps
        .check("boss-reward-relog", 140, async {
            let world = full_row_w02::lever_world(clients)?;
            let chest = full_row_w03::logout_outside_zone(&mut client, world).await?;
            wait_character_released(clients, 1).await?;
            let mut client = connect_world(clients, 0xb7).await?;
            full_row_w03::return_to_chest(&mut client, world, chest).await?;
            Ok(client)
        })
        .await;
    let Some(mut client) = relogged else {
        if taken.is_some() {
            steps.blocked(&BOSS_STEPS[2..], "boss-reward-relog");
        }
        return;
    };
    if taken.is_some() {
        steps
            .check(BOSS_STEPS[2], 15, rest_of_reward(&mut client, &page, one))
            .await;
    }
    steps
        .check("boss-reward-logout", 120, leave_chest(&mut client, clients))
        .await;
}

async fn earn_reward(clients: &SeamClients<'_>) -> TestResult<EarnedReward> {
    character_prep::declare_seeded(
        ROW,
        "level-1000-knight,royal-axe,health-potions,faceless-bane-placement,reward-chest-placement",
        "earn one boss reward and stand at an authored chest within the step budget",
    );
    let mut fixture = character_prep::PositionFixture::new(ROW, 1);
    let mut client = full_row_w02::supplied_knight(clients).await?;
    let world = full_row_w02::lever_world(clients)?;
    let prior = full_row_w03::open(&mut client).await?;
    full_row_w02::defeat_faceless_bane(clients, &mut fixture, &mut client, world).await?;
    let opened = full_row_w03::open(&mut client).await?;
    let death = full_row_w03::earned_group(&prior, &opened)
        .ok_or("the defeat gave no reward group")?
        .death;
    full_row_w03::approach_chest(clients, &mut fixture, &mut client, world).await?;
    let page = browse(&mut client, death).await?;
    require(
        page.status == BossRewardStatus::Ok && !page.rows.is_empty(),
        &page,
    )?;
    Ok(EarnedReward { client, page })
}

async fn leave_chest(client: &mut DevClientSession, clients: &SeamClients<'_>) -> TestResult {
    let world = full_row_w02::lever_world(clients)?;
    full_row_w03::logout_outside_zone(client, world).await?;
    Ok(())
}

/// The potions of the fight fill the backpack: put one stack down, as a player does before
/// taking a reward.
async fn free_one_slot(client: &mut DevClientSession) -> TestResult {
    let held = client.inventory().ok_or("backpack missing")?.entries.len();
    let stack = client
        .inventory()
        .and_then(|bag| bag.entries.last())
        .map(|entry| entry.handle)
        .ok_or("backpack is empty")?;
    let at = client.world_spatial().actor_position;
    let intent = oteryn_dev_client::ItemMoveIntent {
        source: stack,
        destination: oteryn_dev_client::ItemMoveDestination::Ground(
            oteryn_protocol_oteryn::item_view::WorldTilePosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            },
        ),
    };
    let moved = client.move_item(&intent).await?;
    require(
        moved.outcome == oteryn_dev_client::ItemMoveOutcome::Moved,
        &moved,
    )?;
    character_prep::await_state(client, "the dropped potions", |client, _| {
        (client.inventory()?.entries.len() < held).then_some(())
    })
    .await
}

async fn browse(client: &mut DevClientSession, death: [u8; 16]) -> TestResult<BrowseReply> {
    let reply = boss_rewards::send(
        client.session_mut(),
        &boss_rewards::BossRewardsCommand::Browse(BrowseRequest {
            death,
            after_ordinal: 0,
        }),
    )
    .await?;
    match reply.reply {
        Some(boss_rewards::BossRewardsReply::Browse(page)) => Ok(page),
        other => Err(format!("reward browse {:?}: {other:?}", reply.status).into()),
    }
}

async fn take_reward(
    client: &mut DevClientSession,
    one: TakeRequest,
) -> TestResult<oteryn_protocol_oteryn::boss_rewards::CollectReply> {
    let reply = boss_rewards::send(
        client.session_mut(),
        &boss_rewards::BossRewardsCommand::Take(one),
    )
    .await?;
    match reply.reply {
        Some(boss_rewards::BossRewardsReply::Collect(taken)) => Ok(taken),
        other => Err(format!("reward take {:?}: {other:?}", reply.status).into()),
    }
}

/// The items not taken wait in the chest with their old expiry, the taken one is gone.
async fn rest_of_reward(
    client: &mut DevClientSession,
    page: &BrowseReply,
    one: TakeRequest,
) -> TestResult {
    let chest: boss_encounter::RewardChest = full_row_w03::open(client).await?;
    let group = chest.entries.iter().find(|group| group.death == page.death);
    if page.rows.len() == 1 && !page.more {
        return require(group.is_none(), group);
    }
    require(
        group.is_some_and(|group| group.expires_at_unix_ms == page.expires_at_unix_ms),
        group,
    )?;
    let after = browse(client, page.death).await?;
    let rest = page.rows.iter().filter(|row| row.ordinal != one.ordinal);
    // An item freed a place on the page, so a longer reward can show one row more.
    require(
        after.status == BossRewardStatus::Ok
            && rest.eq(after.rows.iter().take(page.rows.len() - 1)),
        &after,
    )
}
