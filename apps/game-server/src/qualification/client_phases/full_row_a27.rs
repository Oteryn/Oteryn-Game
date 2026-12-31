//! A27: item behaviours no other row checks: look, trade, containers, throw, forge. Select with rows=333:1.
use super::*;
use full_row_a17::Steps;

use character_prep as prep;
use full_row_a17::require;
use oteryn_dev_client::{DevClientSession as Client, native_session::item_movement::MoveRequest};
use oteryn_protocol_oteryn::{
    forge_preview as forge,
    item_forge::Operation,
    item_look::ItemLookTarget,
    item_view::{
        EquipmentSlot as Slot, ItemHandle, ItemMoveDestination as To, ItemMoveIntent,
        ItemMoveOutcome as Outcome, WorldTilePosition,
    },
    player_trade as trade,
    world_map::{MapDefinition, MapOrigin},
};
use seen::{Cue, Seen};
use std::num::NonZeroU32;

const AXE: u32 = 36661;
const SOUL: u32 = 34084;
const BAG: u32 = 2853;
const GEM: u32 = 3032;
const PAUSE: Duration = Duration::from_millis(220);

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A27");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("a27");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters)) = steps
        .check(
            "characters",
            60,
            prep::dedicated_slots(
                clients,
                &[
                    (1, "NODE_BOOT_C08_ACCOUNT"),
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
        "A27.full",
        "documents,bag,gems,jewellery,key 42,tier two axe and Powerful Strike",
        "test instance details without crafting or quest prerequisites",
    );
    let Some(mut c) = steps
        .check(
            "stock",
            120,
            prep::connect_world_with_items(
                scope,
                0xa7,
                &[
                    (2816, 1),
                    (BAG, 1),
                    (2874, 1),
                    (3007, 1),
                    (3008, 2),
                    (GEM, 7),
                    (3052, 1),
                    (3056, 1),
                ],
            ),
        )
        .await
    else {
        return;
    };
    steps
        .check(
            "key",
            60,
            prep::seed_numbered_key(scope, 1, &mut c, 2967, 42),
        )
        .await;
    drop(c);
    let Some(()) = steps
        .check("axes-and-letter", 120, async {
            let mut seed = connect_world(scope, 0xa7).await?;
            let grant = prep::grant_items(&seed, &[(3505, 1), (SOUL, 1), (AXE, 1)]).await;
            harness_support::seed_logout(&mut seed).await?;
            grant?;
            wait_character_released(scope, 1).await?;
            Ok(())
        })
        .await
    else {
        return;
    };
    steps
        .check("tier", 45, prep::seed_released_tier(scope, 1, &[AXE], 2))
        .await;
    steps
        .check("strike", 45, prep::seed_released_strike(scope, 1, AXE))
        .await;
    let Some(mut c) = steps.check("admit", 60, connect_world(scope, 0xa7)).await else {
        return;
    };
    // Crystal item.cpp getDescription, parseImbuementDescription and getTierEffectDescription.
    for (name, id, line) in [
        ("key-number", 2967, "You see a magical key (Key:0042)."),
        ("empty-vial", 2874, "You see a vial. It is empty."),
        ("bag-volume", BAG, "You see a bag (Vol:8)."),
        ("gem-count", GEM, "You see 7 small emeralds."),
        ("gem-weight", GEM, "They weigh 0.70 oz."),
        ("ring-article", 3007, "You see a crystal ring."),
        ("empty-slots", SOUL, "Imbuements: (Empty Slot, Empty Slot)."),
        (
            "strike-time",
            AXE,
            "Imbuements: (Powerful Strike 20:00h, Empty Slot).",
        ),
        ("tier-zero", SOUL, "Classification: 4 Tier: 0"),
        (
            "tier-two",
            AXE,
            "Classification: 4 Tier: 2 (1.05% Onslaught)",
        ),
    ] {
        steps.check(name, 20, look(&mut c, id, line)).await;
    }
    steps
        .check("charges", 20, async {
            let text = read(&mut c, 3056).await?;
            require(
                text.lines()
                    .next()
                    .is_some_and(|s| s.ends_with(" that has 200 charges left.")),
                (3056, "expected 200 charges left", text),
            )
        })
        .await;
    steps.check("transfer-quote", 20, quote(&mut c)).await;
    for (name, id, text, after) in [
        ("letter-first", 3505, "A", 3505),
        ("letter-second", 3505, "B", 3505),
        ("letter-third", 3505, "C", 3505),
        ("book-transform", 2816, "Chapter one", 2837),
    ] {
        steps
            .check(name, 20, async {
                let handle = held(&c, id)?;
                let mut seen = Seen::start(&mut c);
                full_row_e09::write(&mut c, handle.get(), text.to_owned()).await?;
                seen.watch(&mut c, PAUSE).await?;
                require(
                    held(&c, after).is_ok() && (after == id || held(&c, id).is_err()),
                    (id, "expected after writing", after, c.inventory(), seen),
                )
            })
            .await;
    }
    steps
        .check("letter-signature", 20, inscription(&mut c, 3505, "C", 1999))
        .await;
    steps
        .check(
            "book-readback",
            20,
            inscription(&mut c, 2837, "Chapter one", 1023),
        )
        .await;
    steps
        .check("letter-byte-limit", 20, byte_limit(&mut c))
        .await;
    steps
        .check("letter-unchanged", 20, inscription(&mut c, 3505, "C", 1999))
        .await;
    for (name, id, slot, worn, left) in [
        ("ring-on", 3007, Slot::Ring, Some(3007), 0),
        ("ring-off", 3007, Slot::Ring, None, 1),
        ("necklace-on", 3008, Slot::Necklace, Some(3008), 1),
        // Owner decision D1 (hotkey_equip.rs): a worn match comes off even with a spare carried.
        ("necklace-spare", 3008, Slot::Necklace, None, 2),
    ] {
        steps
            .check(name, 22, hotkey(&mut c, id, slot, worn, left))
            .await;
    }
    let mut started = tokio::time::Instant::now();
    let mut equipped = started;
    steps
        .check("life-ring-transform", 22, async {
            let k = key(3052)?;
            let active = key(3089)?;
            c.service_liveness(Duration::from_millis(650)).await?;
            let mut seen = Seen::start(&mut c);
            started = tokio::time::Instant::now();
            let (reply, _, _) = prep::equip_unless_busy(&mut c, k).await?;
            equipped = tokio::time::Instant::now();
            seen.watch(&mut c, PAUSE).await?;
            require(
                warning.is_ok()
                    && reply.outcome == Outcome::Moved
                    && c.inventory().is_some_and(|v| {
                        v.equipment
                            .iter()
                            .any(|e| e.slot == Slot::Ring && e.item.item_definition_ref == active)
                    }),
                (
                    "expected 3052 to 3089 and speed warning",
                    reply.outcome,
                    c.inventory(),
                    seen,
                ),
            )
        })
        .await;
    steps
        .check("running-life-ring", 20, running(&mut c, started, equipped))
        .await;
    steps
        .check("open-bag", 20, async {
            let bag = held(&c, BAG)?;
            let mut seen = Seen::start(&mut c);
            let view = full_e2ef3::e2ei_a::open_container(&mut c, bag).await?;
            seen.watch(&mut c, PAUSE).await?;
            require(
                view.capacity == 8 && view.entries.is_empty(),
                ("expected empty 8-slot bag", view, seen),
            )
        })
        .await;
    for (name, count, inside, outside) in [("split", Some(2), 2, 5), ("merge", None, 7, 0)] {
        steps
            .check(name, 20, stack(&mut c, count, inside, outside))
            .await;
    }
    steps
        .check(
            "contents-weight",
            20,
            look(&mut c, BAG, "It weighs 8.70 oz."),
        )
        .await;
    for (name, offset) in [("first-page", 0), ("past-end", 8)] {
        steps.check(name, 20, page(&mut c, offset)).await;
    }
    steps
        .check("throw-two", 25, async {
            let world = terrain(scope)?;
            let here = tile(c.world_spatial().actor_position)?;
            let (dx, dy) = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .into_iter()
                .find(|&(dx, dy)| {
                    [1, 2].into_iter().all(|n| {
                        world.enterable(TilePos {
                            x: here.x.saturating_add_signed(n * dx),
                            y: here.y.saturating_add_signed(n * dy),
                            floor: here.floor,
                        })
                    })
                })
                .ok_or("expected two clear tiles, none around player")?;
            drop_item(&mut c, 2967, i32::from(dx) * 2, i32::from(dy) * 2).await
        })
        .await;
    let ground = steps
        .check("drop-vial", 22, drop_item(&mut c, 2874, 0, 0))
        .await;
    if let Some(mut peer) = steps
        .check(
            "trade-partner",
            60,
            full_e2ef4::keep_alive(&mut c, connect_character(scope, 0xa8, 0)),
        )
        .await
    {
        steps
            .check("trade-range", 40, async {
                let goal = tile(c.world_spatial().actor_position)?;
                if !full_row_a17::within(tile(peer.world_spatial().actor_position)?, goal, 1) {
                    full_e2ef4::keep_alive(
                        &mut c,
                        full_row_a17::walk_beside(&mut peer, terrain(scope)?, goal),
                    )
                    .await?;
                }
                let at = tile(peer.world_spatial().actor_position)?;
                require(
                    full_row_a17::within(at, goal, 1),
                    ("expected adjacent trade partner", goal, at),
                )
            })
            .await;
        for name in [
            "trade-nested",
            "trade-worn",
            "trade-ground",
            "trade-backpack",
        ] {
            let result = steps
                .check(name, 25, async {
                    let partner = full_row_a07::own_actor(&peer)?;
                    let v = c.inventory().ok_or("expected trade inventory, none")?;
                    let handle = match name {
                        "trade-worn" => v
                            .equipment
                            .iter()
                            .find(|e| e.slot == Slot::Necklace)
                            .map(|e| e.item.handle),
                        "trade-ground" => ground,
                        "trade-backpack" => v.main_backpack.map(|e| e.handle),
                        _ => {
                            let k = key(GEM)?;
                            nested(&mut c)?
                                .into_iter()
                                .find(|e| e.item_definition_ref == k)
                                .map(|e| e.handle)
                        }
                    }
                    .ok_or_else(|| format!("{name} expected item, seen {:?}", c.inventory()))?;
                    full_e2ef4::keep_alive(
                        &mut peer,
                        trade_command(
                            &mut c,
                            trade::Intent::Offer {
                                partner,
                                item: handle.get(),
                            },
                            trade::ResultCode::Offered,
                        ),
                    )
                    .await
                })
                .await;
            if result.is_some() {
                steps
                    .check(
                        "cancel-offer",
                        20,
                        full_e2ef4::keep_alive(
                            &mut peer,
                            trade_command(
                                &mut c,
                                trade::Intent::Cancel,
                                trade::ResultCode::Cancelled,
                            ),
                        ),
                    )
                    .await;
            }
        }
        steps
            .check(
                "partner-logout",
                35,
                full_e2ef4::keep_alive(&mut c, harness_support::seed_logout(&mut peer)),
            )
            .await;
    }
    steps.check("use-open-bag", 20, toggle(&mut c)).await;
    steps.check("wall", 45, wall(&mut c, scope)).await;
    steps
        .check("logout", 40, harness_support::seed_logout(&mut c))
        .await;
    decay(steps, scope).await;
}

fn key(id: u32) -> TestResult<NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}
fn held(c: &Client, id: u32) -> TestResult<ItemHandle> {
    let k = key(id)?;
    c.inventory()
        .and_then(|v| v.entries.iter().find(|e| e.item_definition_ref == k))
        .map(|e| e.handle)
        .ok_or_else(|| format!("expected carried {id}, seen {:?}", c.inventory()).into())
}
async fn read(c: &mut Client, id: u32) -> TestResult<String> {
    let h = held(c, id)?;
    let mut seen = Seen::start(c);
    let text = look_sweep::text(c, ItemLookTarget::Item(h)).await?;
    seen.answered(&text);
    seen.watch(c, PAUSE).await?;
    Ok(text)
}
async fn look(c: &mut Client, id: u32, line: &str) -> TestResult {
    let text = read(c, id).await?;
    require(
        text.lines().any(|s| s == line),
        (id, "expected line", line, text),
    )
}

// player.cpp 10845 indexes item_tiers.lua by the resulting tier, starting at one.
async fn quote(c: &mut Client) -> TestResult {
    let request = forge::Request {
        nonce: 1,
        selection: forge::Selection::Pair {
            operation: Operation::Transfer,
            first: held(c, AXE)?,
            second: held(c, SOUL)?,
            boost: false,
            protect: false,
        },
    };
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        forge::CAPABILITY_FORGE_PREVIEW_V1,
        forge::COMMAND_TYPE_FORGE_PREVIEW,
        &request.encode().ok_or("invalid axe pair")?,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let result = forge::Reply::decode(&reply.payload);
    let expected = forge::Cost {
        gold: 8_000_000,
        dust: 100,
        cores: 1,
    };
    require(
        reply.status == CommandStatus::Accepted
            && matches!(&result,Some(forge::Reply{nonce:1,payload:forge::Payload::Quote(q)}) if q.selection==request.selection && q.target_tier==1 && q.cost==expected),
        (
            "expected transfer tier 2 to 1, 8000000 gold 100 dust 1 core",
            reply.status,
            result,
            seen,
        ),
    )
}

async fn hotkey(c: &mut Client, id: u32, slot: Slot, worn: Option<u32>, left: u32) -> TestResult {
    c.service_liveness(Duration::from_millis(650)).await?;
    let k = key(id)?;
    let expected = worn.map(key).transpose()?;
    let mut seen = Seen::start(c);
    let (reply, _, _) = prep::equip_unless_busy(c, k).await?;
    seen.watch(c, PAUSE).await?;
    let v = c
        .inventory()
        .ok_or("expected hotkey inventory, seen none")?;
    let actual = v
        .equipment
        .iter()
        .find(|e| e.slot == slot)
        .map(|e| e.item.item_definition_ref);
    let count: u32 = v
        .entries
        .iter()
        .filter(|e| e.item_definition_ref == k)
        .map(|e| e.count.get())
        .sum();
    let warning = seen
        .require(
            c,
            Duration::from_millis(500),
            &[Cue::Text("You cannot use objects that fast.".into())],
        )
        .await;
    require(
        reply.outcome == Outcome::Moved && (actual, count) == (expected, left),
        (
            id,
            slot,
            "expected moved, worn, carried",
            worn,
            left,
            reply.outcome,
            actual,
            count,
            seen,
        ),
    )
}

fn nested(c: &mut Client) -> TestResult<Vec<oteryn_protocol_oteryn::item_view::ItemEntry>> {
    let bag = held(c, BAG)?;
    c.session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|x| x.container_handle == bag))
        .map(|v| v.entries.clone())
        .ok_or_else(|| "expected open bag, seen none".into())
}
async fn stack(c: &mut Client, count: Option<u32>, inside: u32, outside: u32) -> TestResult {
    let source = held(c, GEM)?;
    let destination = To::Container(held(c, BAG)?, None);
    let k = key(GEM)?;
    let mut seen = Seen::start(c);
    let reply = c
        .session_mut()
        .move_item_counted(MoveRequest {
            source,
            destination,
            count,
        })
        .await?;
    seen.watch(c, PAUSE).await?;
    let bag = nested(c)?;
    let remaining: Vec<_> = c
        .inventory()
        .ok_or("missing gem inventory")?
        .entries
        .iter()
        .filter(|e| e.item_definition_ref == k)
        .map(|e| e.count.get())
        .collect();
    let expected: Vec<_> = (outside > 0).then_some(outside).into_iter().collect();
    require(
        reply.outcome == Outcome::Moved
            && matches!(bag.as_slice(),[e] if e.item_definition_ref==k && e.count.get()==inside)
            && remaining == expected,
        (
            "expected moved gems inside/outside",
            inside,
            outside,
            reply.outcome,
            bag,
            remaining,
            seen,
        ),
    )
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

async fn drop_item(c: &mut Client, id: u32, dx: i32, dy: i32) -> TestResult<ItemHandle> {
    let here = c.world_spatial().actor_position;
    let at = WorldTilePosition {
        x: here.x + dx,
        y: here.y + dy,
        floor: here.floor,
    };
    let k = key(id)?;
    let source = held(c, id)?;
    let mut seen = Seen::start(c);
    let (reply, _, _) = prep::move_item_unless_busy(
        c,
        &ItemMoveIntent {
            source,
            destination: To::Ground(at),
        },
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let found = c
        .session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|m| m.tiles)
        .filter(|t| (t.position.x, t.position.y, t.position.floor) == (at.x, at.y, at.floor))
        .flat_map(|t| t.items)
        .find_map(|i| match i.origin {
            MapOrigin::Handle(h) if i.definition == MapDefinition::Item(k) && i.count == 1 => {
                Some(h)
            }
            _ => None,
        });
    require(
        reply.outcome == Outcome::Moved
            && c.world_spatial().actor_position == here
            && c.inventory()
                .is_some_and(|v| v.entries.iter().all(|e| e.item_definition_ref != k)),
        (
            id,
            "expected moved from pack without walking",
            here,
            at,
            reply.outcome,
            c.world_spatial().actor_position,
            c.inventory(),
            &seen,
        ),
    )?;
    found.ok_or_else(|| format!("expected one {id} at {at:?}, seen none {seen:?}").into())
}

async fn trade_command(
    c: &mut Client,
    intent: trade::Intent,
    expected: trade::ResultCode,
) -> TestResult {
    let bytes = trade::encode_intent(intent).map_err(|e| format!("trade encoding {e:?}"))?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        trade::CAPABILITY_PLAYER_TRADE_V1,
        trade::COMMAND_TYPE_PLAYER_TRADE_INTENT,
        &bytes,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let actual = trade::decode_result(&reply.payload);
    require(
        reply.status == CommandStatus::Accepted && matches!(actual,Ok(code) if code==expected),
        ("trade expected", expected, reply.status, actual, seen),
    )
}

// Crystal truncates milliseconds after subtracting the current time. Bound both
// server actions by their send and receive times, including the second boundary.
async fn running(
    c: &mut Client,
    start: tokio::time::Instant,
    equipped: tokio::time::Instant,
) -> TestResult {
    let k = key(3089)?;
    let h = c
        .inventory()
        .and_then(|v| v.equipment.iter().find(|e| e.item.item_definition_ref == k))
        .ok_or("expected worn 3089, seen none")?
        .item
        .handle;
    let mut seen = Seen::start(c);
    seen.watch(c, Duration::from_millis(1200)).await?;
    let latest = 1_200_000u128.saturating_sub(equipped.elapsed().as_millis()) / 1000;
    let text = look_sweep::text(c, ItemLookTarget::Item(h)).await?;
    let earliest = 1_200_000u128.saturating_sub(start.elapsed().as_millis()) / 1000;
    seen.answered(text.clone());
    seen.watch(c, PAUSE).await?;
    let valid = (earliest..=latest).any(|t| {
        let seconds = match t % 60 {
            0 => String::new(),
            1 => " and 1 second".into(),
            n => format!(" and {n} seconds"),
        };
        text.lines().next().is_some_and(|s| {
            s.ends_with(&format!(
                " that will expire in {} minutes{seconds}.",
                t / 60
            ))
        })
    });
    require(
        valid,
        (
            "life ring expected remaining seconds",
            earliest,
            latest,
            seen,
        ),
    )
}

async fn toggle(c: &mut Client) -> TestResult {
    let bag = held(c, BAG)?;
    nested(c)?;
    let mut seen = Seen::start(c);
    let (reply, result, _) = prep::use_item_unless_busy(c, bag, Duration::from_secs(15)).await?;
    seen.watch(c, PAUSE).await?;
    let views = c.session_mut().container_views().cloned();
    require(
        reply.status == CommandStatus::Accepted
            && result == oteryn_protocol_oteryn::world_object::UseDisposition::Committed
            && views
                .as_ref()
                .is_some_and(|v| v.views.iter().all(|x| x.container_handle != bag)),
        (
            "expected bag closed by use",
            reply.status,
            result,
            views,
            seen,
        ),
    )
}

// Separate pack for the two one-minute timers. Observe both during the same
// minute so a bad transformation cannot prevent checking removal.
async fn decay(steps: &mut Steps, scope: &SeamClients<'_>) {
    prep::declare_seeded(
        "A27.full",
        "used candlestick, unlit torch and enchanted staff",
        "compare removal, paused decay and replacement on the same clock",
    );
    let Some(mut c) = steps
        .check("decay-stock", 100, async {
            wait_character_released(scope, 0).await?;
            let mut seed = connect_character(scope, 0xa9, 0).await?;
            let grant = prep::grant_items(&seed, &[(2919, 1), (2920, 1), (3321, 1)]).await;
            harness_support::seed_logout(&mut seed).await?;
            grant?;
            wait_character_released(scope, 0).await?;
            connect_character(scope, 0xa9, 0).await
        })
        .await
    else {
        return;
    };
    let mut seen = Seen::start(&mut c);
    let initial = c.inventory().cloned();
    steps
        .check(
            "one-minute",
            70,
            seen.watch(&mut c, Duration::from_secs(61)),
        )
        .await;
    for (name, id, to) in [
        ("decay-remove", 2919, None),
        ("decay-replace", 3321, Some(3289)),
        ("torch-paused", 2920, Some(2920)),
    ] {
        steps
            .check(name, 5, async {
                let from = key(id)?;
                let target = to.map(key).transpose()?;
                let before = initial
                    .as_ref()
                    .ok_or("expected initial decay inventory, seen none")?;
                let after = c
                    .inventory()
                    .ok_or("expected final decay inventory, seen none")?;
                let count = |v: &oteryn_protocol_oteryn::item_view::CharacterInventory, k| {
                    v.entries
                        .iter()
                        .filter(|e| e.item_definition_ref == k)
                        .map(|e| e.count.get())
                        .sum::<u32>()
                };
                require(
                    count(before, from) == 1
                        && count(after, from) == u32::from(to == Some(id))
                        && target
                            .is_none_or(|k| k == from || count(after, k) == count(before, k) + 1),
                    ("expected decay", id, to, before, after, &seen),
                )
            })
            .await;
    }
    steps
        .check("decay-logout", 35, harness_support::seed_logout(&mut c))
        .await;
}

async fn inscription(c: &mut Client, id: u32, text: &str, limit: u32) -> TestResult {
    use oteryn_protocol_oteryn::item_inscription as wire;
    let author = full_row_a07::own_name(c)?;
    let payload = wire::Request {
        item_handle: held(c, id)?.get(),
    }
    .encode()
    .ok_or("invalid document handle")?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        wire::CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1,
        wire::COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION,
        &payload,
    )
    .await?;
    let result = wire::Reply::decode(&reply.payload);
    if let Some(value) = &result {
        seen.answered(&value.text);
    }
    seen.watch(c, PAUSE).await?;
    require(
        reply.status == CommandStatus::Accepted
            && result.as_ref().is_some_and(|r| {
                r.text == text
                    && r.max_length == limit
                    && r.writable
                    && r.writer_name.as_ref() == Some(&author)
                    && r.written_at_unix_ms.is_some_and(|ms| ms > 0)
            }),
        (
            id,
            "expected writable signed and dated",
            author,
            text,
            limit,
            reply.status,
            result,
            seen,
        ),
    )
}

// game.cpp 4967 compares std::string::length with the letter's 1999 bytes.
async fn byte_limit(c: &mut Client) -> TestResult {
    use oteryn_protocol_oteryn::mail;
    let payload = mail::encode_intent(&mail::MailIntent::WriteText {
        item_handle: held(c, 3505)?.get(),
        text: "é".repeat(1000),
    })
    .map_err(|e| format!("letter encode {e:?}"))?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        mail::CAPABILITY_MAIL_V1.into(),
        mail::COMMAND_TYPE_MAIL.into(),
        &payload,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    require(
        reply.status == CommandStatus::Accepted
            && reply.payload == [mail::MailOutcome::TooLong as u8],
        (
            "2000-byte letter expected TooLong",
            reply.status,
            reply.payload,
            seen,
        ),
    )
}

async fn page(c: &mut Client, offset: u16) -> TestResult {
    use oteryn_protocol_oteryn::container_tree as wire;
    let bag = held(c, BAG)?;
    let view = c
        .session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|x| x.container_handle == bag))
        .ok_or("expected bag page, no view")?
        .clone();
    let request = wire::ContainerSeek {
        view_id: view.view_id,
        offset,
        page_size: 8,
    }
    .encode()
    .ok_or("expected aligned seek")?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        wire::CAPABILITY_CONTAINER_PAGES_V1,
        wire::COMMAND_TYPE_CONTAINER_VIEW_SEEK,
        &request,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let after = c
        .session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|x| x.container_handle == bag));
    let expected = (offset == 0).then_some(wire::ContainerPage {
        offset: 0,
        total: 1,
        page_size: 8,
    });
    let valid = match expected {
        Some(page) => {
            reply.status == CommandStatus::Accepted
                && wire::ContainerPage::decode(&reply.payload) == Some(page)
        }
        None => reply.status == CommandStatus::Rejected && reply.payload.is_empty(),
    };
    require(
        valid && after == Some(&view),
        (
            "bag seek expected page or refusal and unchanged contents",
            offset,
            expected,
            &view,
            reply.status,
            reply.payload,
            after,
            seen,
        ),
    )
}

// Every id in these contiguous runs has AppearanceFlags.unsight set in
// Crystal data/items/appearances.dat. Stand on one side and aim at open ground
// on the other, so the destination itself cannot explain the refusal.
async fn wall(c: &mut Client, scope: &SeamClients<'_>) -> TestResult {
    let world = terrain(scope)?;
    let here = tile(c.world_spatial().actor_position)?;
    let mut choices = Vec::new();
    for t in c
        .session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|m| m.tiles)
    {
        if !t.items.iter().any(|i|matches!(i.appearance_id,1270..=1316|1340..=1364|1373..=1402|1409..=1481|1486..=1522|1542..=1556|1597..=1610|1612..=1623)){continue;}
        let mid = tile(t.position)?;
        if mid.floor != here.floor {
            continue;
        }
        for (dx, dy) in [(1i16, 0i16), (-1, 0), (0, 1), (0, -1)] {
            let side = |n: i16| TilePos {
                x: mid.x.saturating_add_signed(n * dx),
                y: mid.y.saturating_add_signed(n * dy),
                floor: mid.floor,
            };
            let from = side(-1);
            let to = side(1);
            if [from, to].into_iter().all(|p| {
                world.enterable(p)
                    && world
                        .base()
                        .tile(p.x, p.y, p.floor)
                        .is_some_and(|t| t.walkable())
            }) {
                choices.push((from, to));
            }
        }
    }
    let path = route(world, here, |p| choices.iter().any(|(from, _)| *from == p))
        .ok_or_else(|| format!("expected reachable wall near {here:?}, seen {choices:?}"))?;
    let mut approach = Seen::start(c);
    walk(c, world, &path).await?;
    approach.watch(c, PAUSE).await?;
    let from = tile(c.world_spatial().actor_position)?;
    let (_, to) = choices
        .iter()
        .find(|(p, _)| *p == from)
        .ok_or_else(|| format!("expected wall approach {choices:?}, seen {from:?} {approach:?}"))?;
    let source = held(c, 3056)?;
    let destination = To::Ground(WorldTilePosition {
        x: to.x.into(),
        y: to.y.into(),
        floor: -i16::from(to.floor),
    });
    let mut seen = Seen::start(c);
    let (reply, _, _) = prep::move_item_unless_busy(
        c,
        &ItemMoveIntent {
            source,
            destination,
        },
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let cue = seen
        .require(
            c,
            Duration::from_millis(500),
            &[Cue::Text("You cannot throw there.".into())],
        )
        .await;
    require(
        reply.outcome == Outcome::Blocked && held(c, 3056)? == source && cue.is_ok(),
        (
            "expected blocked bronze amulet and throw refusal",
            from,
            to,
            reply.outcome,
            cue,
            seen,
        ),
    )
    steps.check("transfer-quote", 20, quote(&mut c)).await;
    for (name, id, text, after) in [
        ("letter-first", 3505, "A", 3505),
        ("letter-second", 3505, "B", 3505),
        ("letter-third", 3505, "C", 3505),
        ("book-transform", 2816, "Chapter one", 2837),
    ] {
        steps
            .check(name, 20, async {
                let handle = held(&c, id)?;
                let mut seen = Seen::start(&mut c);
                full_row_e09::write(&mut c, handle.get(), text.to_owned()).await?;
                seen.watch(&mut c, PAUSE).await?;
                require(
                    held(&c, after).is_ok() && (after == id || held(&c, id).is_err()),
                    (id, "expected after writing", after, c.inventory(), seen),
                )
            })
            .await;
    }
    steps
        .check("letter-signature", 20, inscription(&mut c, 3505, "C", 1999))
        .await;
    steps
        .check(
            "book-readback",
            20,
            inscription(&mut c, 2837, "Chapter one", 1023),
        )
        .await;
    steps
        .check("letter-byte-limit", 20, byte_limit(&mut c))
        .await;
    steps
        .check("letter-unchanged", 20, inscription(&mut c, 3505, "C", 1999))
        .await;
    for (name, id, slot, worn, left) in [
        ("ring-on", 3007, Slot::Ring, Some(3007), 0),
        ("ring-off", 3007, Slot::Ring, None, 1),
        ("necklace-on", 3008, Slot::Necklace, Some(3008), 1),
        ("necklace-spare", 3008, Slot::Necklace, Some(3008), 1),
    ] {
        steps
            .check(name, 22, hotkey(&mut c, id, slot, worn, left))
            .await;
    }
    let mut started = tokio::time::Instant::now();
    let mut equipped = started;
    steps
        .check("life-ring-transform", 22, async {
            let k = key(3052)?;
            let active = key(3089)?;
            c.service_liveness(Duration::from_millis(650)).await?;
            let mut seen = Seen::start(&mut c);
            started = tokio::time::Instant::now();
            let (reply, _, _) = prep::equip_unless_busy(&mut c, k).await?;
            equipped = tokio::time::Instant::now();
            seen.watch(&mut c, PAUSE).await?;
            let warning = seen
                .require(
                    &mut c,
                    Duration::from_millis(500),
                    &[Cue::Text("You cannot use objects that fast.".into())],
                )
                .await;
            require(
                warning.is_ok()
                    && reply.outcome == Outcome::Moved
                    && c.inventory().is_some_and(|v| {
                        v.equipment
                            .iter()
                            .any(|e| e.slot == Slot::Ring && e.item.item_definition_ref == active)
                    }),
                (
                    "expected 3052 to 3089 and speed warning",
                    reply.outcome,
                    c.inventory(),
                    seen,
                ),
            )
        })
        .await;
    steps
        .check("running-life-ring", 20, running(&mut c, started, equipped))
        .await;
    steps
        .check("open-bag", 20, async {
            let bag = held(&c, BAG)?;
            let mut seen = Seen::start(&mut c);
            let view = full_e2ef3::e2ei_a::open_container(&mut c, bag).await?;
            seen.watch(&mut c, PAUSE).await?;
            require(
                view.capacity == 8 && view.entries.is_empty(),
                ("expected empty 8-slot bag", view, seen),
            )
        })
        .await;
    for (name, count, inside, outside) in [("split", Some(2), 2, 5), ("merge", None, 7, 0)] {
        steps
            .check(name, 20, stack(&mut c, count, inside, outside))
            .await;
    }
    steps
        .check(
            "contents-weight",
            20,
            look(&mut c, BAG, "It weighs 8.70 oz."),
        )
        .await;
    for (name, offset) in [("first-page", 0), ("past-end", 8)] {
        steps.check(name, 20, page(&mut c, offset)).await;
    }
    steps
        .check("throw-two", 25, async {
            let world = terrain(scope)?;
            let here = tile(c.world_spatial().actor_position)?;
            let (dx, dy) = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .into_iter()
                .find(|&(dx, dy)| {
                    [1, 2].into_iter().all(|n| {
                        world.enterable(TilePos {
                            x: here.x.saturating_add_signed(n * dx),
                            y: here.y.saturating_add_signed(n * dy),
                            floor: here.floor,
                        })
                    })
                })
                .ok_or("expected two clear tiles, none around player")?;
            drop_item(&mut c, 2967, i32::from(dx) * 2, i32::from(dy) * 2).await
        })
        .await;
    let ground = steps
        .check("drop-vial", 22, drop_item(&mut c, 2874, 0, 0))
        .await;
    if let Some(mut peer) = steps
        .check(
            "trade-partner",
            60,
            full_e2ef4::keep_alive(&mut c, connect_character(scope, 0xa8, 0)),
        )
        .await
    {
        steps
            .check("trade-range", 40, async {
                let goal = tile(c.world_spatial().actor_position)?;
                if !full_row_a17::within(tile(peer.world_spatial().actor_position)?, goal, 1) {
                    full_e2ef4::keep_alive(
                        &mut c,
                        full_row_a17::walk_beside(&mut peer, terrain(scope)?, goal),
                    )
                    .await?;
                }
                let at = tile(peer.world_spatial().actor_position)?;
                require(
                    full_row_a17::within(at, goal, 1),
                    ("expected adjacent trade partner", goal, at),
                )
            })
            .await;
        for name in [
            "trade-nested",
            "trade-worn",
            "trade-ground",
            "trade-backpack",
        ] {
            let result = steps
                .check(name, 25, async {
                    let partner = full_row_a07::own_actor(&peer)?;
                    let v = c.inventory().ok_or("expected trade inventory, none")?;
                    let handle = match name {
                        "trade-worn" => v
                            .equipment
                            .iter()
                            .find(|e| e.slot == Slot::Necklace)
                            .map(|e| e.item.handle),
                        "trade-ground" => ground,
                        "trade-backpack" => v.main_backpack.map(|e| e.handle),
                        _ => {
                            let k = key(GEM)?;
                            nested(&mut c)?
                                .into_iter()
                                .find(|e| e.item_definition_ref == k)
                                .map(|e| e.handle)
                        }
                    }
                    .ok_or_else(|| format!("{name} expected item, seen {:?}", c.inventory()))?;
                    full_e2ef4::keep_alive(
                        &mut peer,
                        trade_command(
                            &mut c,
                            trade::Intent::Offer {
                                partner,
                                item: handle.get(),
                            },
                            trade::ResultCode::Offered,
                        ),
                    )
                    .await
                })
                .await;
            if result.is_some() {
                steps
                    .check(
                        "cancel-offer",
                        20,
                        full_e2ef4::keep_alive(
                            &mut peer,
                            trade_command(
                                &mut c,
                                trade::Intent::Cancel,
                                trade::ResultCode::Cancelled,
                            ),
                        ),
                    )
                    .await;
            }
        }
        steps
            .check(
                "partner-logout",
                35,
                full_e2ef4::keep_alive(&mut c, harness_support::seed_logout(&mut peer)),
            )
            .await;
    }
    steps.check("use-open-bag", 20, toggle(&mut c)).await;
    steps.check("wall", 45, wall(&mut c, scope)).await;
    steps
        .check("logout", 40, harness_support::seed_logout(&mut c))
        .await;
    decay(steps, scope).await;
}

fn key(id: u32) -> TestResult<NonZeroU32> {
    provisioning::item_reference(&provisioning::item_index()?, id)
}
fn held(c: &Client, id: u32) -> TestResult<ItemHandle> {
    let k = key(id)?;
    c.inventory()
        .and_then(|v| v.entries.iter().find(|e| e.item_definition_ref == k))
        .map(|e| e.handle)
        .ok_or_else(|| format!("expected carried {id}, seen {:?}", c.inventory()).into())
}
async fn read(c: &mut Client, id: u32) -> TestResult<String> {
    let h = held(c, id)?;
    let mut seen = Seen::start(c);
    let text = look_sweep::text(c, ItemLookTarget::Item(h)).await?;
    seen.answered(&text);
    seen.watch(c, PAUSE).await?;
    Ok(text)
}
async fn look(c: &mut Client, id: u32, line: &str) -> TestResult {
    let text = read(c, id).await?;
    require(
        text.lines().any(|s| s == line),
        (id, "expected line", line, text),
    )
}

// player.cpp 10845 indexes item_tiers.lua by the resulting tier, starting at one.
async fn quote(c: &mut Client) -> TestResult {
    let request = forge::Request {
        nonce: 1,
        selection: forge::Selection::Pair {
            operation: Operation::Transfer,
            first: held(c, AXE)?,
            second: held(c, SOUL)?,
            boost: false,
            protect: false,
        },
    };
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        forge::CAPABILITY_FORGE_PREVIEW_V1,
        forge::COMMAND_TYPE_FORGE_PREVIEW,
        &request.encode().ok_or("invalid axe pair")?,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let result = forge::Reply::decode(&reply.payload);
    let expected = forge::Cost {
        gold: 8_000_000,
        dust: 100,
        cores: 1,
    };
    require(
        reply.status == CommandStatus::Accepted
            && matches!(&result,Some(forge::Reply{nonce:1,payload:forge::Payload::Quote(q)}) if q.selection==request.selection && q.target_tier==1 && q.cost==expected),
        (
            "expected transfer tier 2 to 1, 8000000 gold 100 dust 1 core",
            reply.status,
            result,
            seen,
        ),
    )
}

async fn hotkey(c: &mut Client, id: u32, slot: Slot, worn: Option<u32>, left: u32) -> TestResult {
    c.service_liveness(Duration::from_millis(650)).await?;
    let k = key(id)?;
    let expected = worn.map(key).transpose()?;
    let mut seen = Seen::start(c);
    let (reply, _, _) = prep::equip_unless_busy(c, k).await?;
    seen.watch(c, PAUSE).await?;
    let v = c
        .inventory()
        .ok_or("expected hotkey inventory, seen none")?;
    let actual = v
        .equipment
        .iter()
        .find(|e| e.slot == slot)
        .map(|e| e.item.item_definition_ref);
    let count: u32 = v
        .entries
        .iter()
        .filter(|e| e.item_definition_ref == k)
        .map(|e| e.count.get())
        .sum();
    let warning = seen
        .require(
            c,
            Duration::from_millis(500),
            &[Cue::Text("You cannot use objects that fast.".into())],
        )
        .await;
    require(
        reply.outcome == Outcome::Moved && (actual, count) == (expected, left) && warning.is_ok(),
        (
            id,
            slot,
            "expected moved, worn, carried and speed warning",
            worn,
            left,
            reply.outcome,
            actual,
            count,
            warning,
            seen,
        ),
    )
}

fn nested(c: &mut Client) -> TestResult<Vec<oteryn_protocol_oteryn::item_view::ItemEntry>> {
    let bag = held(c, BAG)?;
    c.session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|x| x.container_handle == bag))
        .map(|v| v.entries.clone())
        .ok_or_else(|| "expected open bag, seen none".into())
}
async fn stack(c: &mut Client, count: Option<u32>, inside: u32, outside: u32) -> TestResult {
    let source = held(c, GEM)?;
    let destination = To::Container(held(c, BAG)?, None);
    let k = key(GEM)?;
    let mut seen = Seen::start(c);
    let reply = c
        .session_mut()
        .move_item_counted(MoveRequest {
            source,
            destination,
            count,
        })
        .await?;
    seen.watch(c, PAUSE).await?;
    let bag = nested(c)?;
    let remaining: Vec<_> = c
        .inventory()
        .ok_or("missing gem inventory")?
        .entries
        .iter()
        .filter(|e| e.item_definition_ref == k)
        .map(|e| e.count.get())
        .collect();
    let expected: Vec<_> = (outside > 0).then_some(outside).into_iter().collect();
    require(
        reply.outcome == Outcome::Moved
            && matches!(bag.as_slice(),[e] if e.item_definition_ref==k && e.count.get()==inside)
            && remaining == expected,
        (
            "expected moved gems inside/outside",
            inside,
            outside,
            reply.outcome,
            bag,
            remaining,
            seen,
        ),
    )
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

async fn drop_item(c: &mut Client, id: u32, dx: i32, dy: i32) -> TestResult<ItemHandle> {
    let here = c.world_spatial().actor_position;
    let at = WorldTilePosition {
        x: here.x + dx,
        y: here.y + dy,
        floor: here.floor,
    };
    let k = key(id)?;
    let source = held(c, id)?;
    let mut seen = Seen::start(c);
    let (reply, _, _) = prep::move_item_unless_busy(
        c,
        &ItemMoveIntent {
            source,
            destination: To::Ground(at),
        },
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let found = c
        .session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|m| m.tiles)
        .filter(|t| (t.position.x, t.position.y, t.position.floor) == (at.x, at.y, at.floor))
        .flat_map(|t| t.items)
        .find_map(|i| match i.origin {
            MapOrigin::Handle(h) if i.definition == MapDefinition::Item(k) && i.count == 1 => {
                Some(h)
            }
            _ => None,
        });
    require(
        reply.outcome == Outcome::Moved
            && c.world_spatial().actor_position == here
            && c.inventory()
                .is_some_and(|v| v.entries.iter().all(|e| e.item_definition_ref != k)),
        (
            id,
            "expected moved from pack without walking",
            here,
            at,
            reply.outcome,
            c.world_spatial().actor_position,
            c.inventory(),
            &seen,
        ),
    )?;
    found.ok_or_else(|| format!("expected one {id} at {at:?}, seen none {seen:?}").into())
}

async fn trade_command(
    c: &mut Client,
    intent: trade::Intent,
    expected: trade::ResultCode,
) -> TestResult {
    let bytes = trade::encode_intent(intent).map_err(|e| format!("trade encoding {e:?}"))?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        trade::CAPABILITY_PLAYER_TRADE_V1,
        trade::COMMAND_TYPE_PLAYER_TRADE_INTENT,
        &bytes,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let actual = trade::decode_result(&reply.payload);
    require(
        reply.status == CommandStatus::Accepted && matches!(actual,Ok(code) if code==expected),
        ("trade expected", expected, reply.status, actual, seen),
    )
}

// Crystal truncates milliseconds after subtracting the current time. Bound both
// server actions by their send and receive times, including the second boundary.
async fn running(
    c: &mut Client,
    start: tokio::time::Instant,
    equipped: tokio::time::Instant,
) -> TestResult {
    let k = key(3089)?;
    let h = c
        .inventory()
        .and_then(|v| v.equipment.iter().find(|e| e.item.item_definition_ref == k))
        .ok_or("expected worn 3089, seen none")?
        .item
        .handle;
    let mut seen = Seen::start(c);
    seen.watch(c, Duration::from_millis(1200)).await?;
    let latest = 1_200_000u128.saturating_sub(equipped.elapsed().as_millis()) / 1000;
    let text = look_sweep::text(c, ItemLookTarget::Item(h)).await?;
    let earliest = 1_200_000u128.saturating_sub(start.elapsed().as_millis()) / 1000;
    seen.answered(text.clone());
    seen.watch(c, PAUSE).await?;
    let valid = (earliest..=latest).any(|t| {
        let seconds = match t % 60 {
            0 => String::new(),
            1 => " and 1 second".into(),
            n => format!(" and {n} seconds"),
        };
        text.lines().next().is_some_and(|s| {
            s.ends_with(&format!(
                " that will expire in {} minutes{seconds}.",
                t / 60
            ))
        })
    });
    require(
        valid,
        (
            "life ring expected remaining seconds",
            earliest,
            latest,
            seen,
        ),
    )
}

async fn toggle(c: &mut Client) -> TestResult {
    let bag = held(c, BAG)?;
    nested(c)?;
    let mut seen = Seen::start(c);
    let (reply, result, _) = prep::use_item_unless_busy(c, bag, Duration::from_secs(15)).await?;
    seen.watch(c, PAUSE).await?;
    let views = c.session_mut().container_views().cloned();
    require(
        reply.status == CommandStatus::Accepted
            && result == oteryn_protocol_oteryn::world_object::UseDisposition::Committed
            && views
                .as_ref()
                .is_some_and(|v| v.views.iter().all(|x| x.container_handle != bag)),
        (
            "expected bag closed by use",
            reply.status,
            result,
            views,
            seen,
        ),
    )
}

// Separate pack for the two one-minute timers. Observe both during the same
// minute so a bad transformation cannot prevent checking removal.
async fn decay(steps: &mut Steps, scope: &SeamClients<'_>) {
    prep::declare_seeded(
        "A27.full",
        "used candlestick, unlit torch and enchanted staff",
        "compare removal, paused decay and replacement on the same clock",
    );
    let Some(mut c) = steps
        .check("decay-stock", 100, async {
            wait_character_released(scope, 0).await?;
            let mut seed = connect_character(scope, 0xa9, 0).await?;
            let grant = prep::grant_items(&seed, &[(2919, 1), (2920, 1), (3321, 1)]).await;
            harness_support::seed_logout(&mut seed).await?;
            grant?;
            wait_character_released(scope, 0).await?;
            connect_character(scope, 0xa9, 0).await
        })
        .await
    else {
        return;
    };
    let mut seen = Seen::start(&mut c);
    let initial = c.inventory().cloned();
    steps
        .check(
            "one-minute",
            70,
            seen.watch(&mut c, Duration::from_secs(61)),
        )
        .await;
    for (name, id, to) in [
        ("decay-remove", 2919, None),
        ("decay-replace", 3321, Some(3289)),
        ("torch-paused", 2920, Some(2920)),
    ] {
        steps
            .check(name, 5, async {
                let from = key(id)?;
                let target = to.map(key).transpose()?;
                let before = initial
                    .as_ref()
                    .ok_or("expected initial decay inventory, seen none")?;
                let after = c
                    .inventory()
                    .ok_or("expected final decay inventory, seen none")?;
                let count = |v: &oteryn_protocol_oteryn::item_view::CharacterInventory, k| {
                    v.entries
                        .iter()
                        .filter(|e| e.item_definition_ref == k)
                        .map(|e| e.count.get())
                        .sum::<u32>()
                };
                require(
                    count(before, from) == 1
                        && count(after, from) == u32::from(to == Some(id))
                        && target
                            .is_none_or(|k| k == from || count(after, k) == count(before, k) + 1),
                    ("expected decay", id, to, before, after, &seen),
                )
            })
            .await;
    }
    steps
        .check("decay-logout", 35, harness_support::seed_logout(&mut c))
        .await;
}

async fn inscription(c: &mut Client, id: u32, text: &str, limit: u32) -> TestResult {
    use oteryn_protocol_oteryn::item_inscription as wire;
    let author = full_row_a07::own_name(c)?;
    let payload = wire::Request {
        item_handle: held(c, id)?.get(),
    }
    .encode()
    .ok_or("invalid document handle")?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        wire::CAPABILITY_ITEM_INSCRIPTION_ATTRIBUTION_V1,
        wire::COMMAND_TYPE_ITEM_INSCRIPTION_ATTRIBUTION,
        &payload,
    )
    .await?;
    let result = wire::Reply::decode(&reply.payload);
    if let Some(value) = &result {
        seen.answered(&value.text);
    }
    seen.watch(c, PAUSE).await?;
    require(
        reply.status == CommandStatus::Accepted
            && result.as_ref().is_some_and(|r| {
                r.text == text
                    && r.max_length == limit
                    && r.writable
                    && r.writer_name.as_ref() == Some(&author)
                    && r.written_at_unix_ms.is_some_and(|ms| ms > 0)
            }),
        (
            id,
            "expected writable signed and dated",
            author,
            text,
            limit,
            reply.status,
            result,
            seen,
        ),
    )
}

// game.cpp 4967 compares std::string::length with the letter's 1999 bytes.
async fn byte_limit(c: &mut Client) -> TestResult {
    use oteryn_protocol_oteryn::mail;
    let payload = mail::encode_intent(&mail::MailIntent::WriteText {
        item_handle: held(c, 3505)?.get(),
        text: "é".repeat(1000),
    })
    .map_err(|e| format!("letter encode {e:?}"))?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        mail::CAPABILITY_MAIL_V1.into(),
        mail::COMMAND_TYPE_MAIL.into(),
        &payload,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    require(
        reply.status == CommandStatus::Accepted
            && reply.payload == [mail::MailOutcome::TooLong as u8],
        (
            "2000-byte letter expected TooLong",
            reply.status,
            reply.payload,
            seen,
        ),
    )
}

async fn page(c: &mut Client, offset: u16) -> TestResult {
    use oteryn_protocol_oteryn::container_tree as wire;
    let bag = held(c, BAG)?;
    let view = c
        .session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|x| x.container_handle == bag))
        .ok_or("expected bag page, no view")?
        .clone();
    let request = wire::ContainerSeek {
        view_id: view.view_id,
        offset,
        page_size: 8,
    }
    .encode()
    .ok_or("expected aligned seek")?;
    let mut seen = Seen::start(c);
    let reply = prep::command_unless_busy(
        c,
        wire::CAPABILITY_CONTAINER_PAGES_V1,
        wire::COMMAND_TYPE_CONTAINER_VIEW_SEEK,
        &request,
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let after = c
        .session_mut()
        .container_views()
        .and_then(|v| v.views.iter().find(|x| x.container_handle == bag));
    let expected = (offset == 0).then_some(wire::ContainerPage {
        offset: 0,
        total: 1,
        page_size: 8,
    });
    let valid = match expected {
        Some(page) => {
            reply.status == CommandStatus::Accepted
                && wire::ContainerPage::decode(&reply.payload) == Some(page)
        }
        None => reply.status == CommandStatus::Rejected && reply.payload.is_empty(),
    };
    require(
        valid && after == Some(&view),
        (
            "bag seek expected page or refusal and unchanged contents",
            offset,
            expected,
            &view,
            reply.status,
            reply.payload,
            after,
            seen,
        ),
    )
}

// Every id in these contiguous runs has AppearanceFlags.unsight set in
// Crystal data/items/appearances.dat. Stand on one side and aim at open ground
// on the other, so the destination itself cannot explain the refusal.
async fn wall(c: &mut Client, scope: &SeamClients<'_>) -> TestResult {
    let world = terrain(scope)?;
    let here = tile(c.world_spatial().actor_position)?;
    let mut choices = Vec::new();
    for t in c
        .session_mut()
        .world_map_snapshot()
        .into_iter()
        .flat_map(|m| m.tiles)
    {
        if !t.items.iter().any(|i|matches!(i.appearance_id,1270..=1316|1340..=1364|1373..=1402|1409..=1481|1486..=1522|1542..=1556|1597..=1610|1612..=1623)){continue;}
        let mid = tile(t.position)?;
        if mid.floor != here.floor {
            continue;
        }
        for (dx, dy) in [(1i16, 0i16), (-1, 0), (0, 1), (0, -1)] {
            let side = |n: i16| TilePos {
                x: mid.x.saturating_add_signed(n * dx),
                y: mid.y.saturating_add_signed(n * dy),
                floor: mid.floor,
            };
            let from = side(-1);
            let to = side(1);
            if [from, to].into_iter().all(|p| {
                world.enterable(p)
                    && world
                        .base()
                        .tile(p.x, p.y, p.floor)
                        .is_some_and(|t| t.walkable())
            }) {
                choices.push((from, to));
            }
        }
    }
    let path = route(world, here, |p| choices.iter().any(|(from, _)| *from == p))
        .ok_or_else(|| format!("expected reachable wall near {here:?}, seen {choices:?}"))?;
    let mut approach = Seen::start(c);
    walk(c, world, &path).await?;
    approach.watch(c, PAUSE).await?;
    let from = tile(c.world_spatial().actor_position)?;
    let (_, to) = choices
        .iter()
        .find(|(p, _)| *p == from)
        .ok_or_else(|| format!("expected wall approach {choices:?}, seen {from:?} {approach:?}"))?;
    let source = held(c, 3056)?;
    let destination = To::Ground(WorldTilePosition {
        x: to.x.into(),
        y: to.y.into(),
        floor: -i16::from(to.floor),
    });
    let mut seen = Seen::start(c);
    let (reply, _, _) = prep::move_item_unless_busy(
        c,
        &ItemMoveIntent {
            source,
            destination,
        },
    )
    .await?;
    seen.watch(c, PAUSE).await?;
    let cue = seen
        .require(
            c,
            Duration::from_millis(500),
            &[Cue::Text("You cannot throw there.".into())],
        )
        .await;
    require(
        reply.outcome == Outcome::Blocked && held(c, 3056)? == source && cue.is_ok(),
        (
            "expected blocked bronze amulet and throw refusal",
            from,
            to,
            reply.outcome,
            cue,
            seen,
        ),
    )
}
