//! A22, OTERYN_E2E_ROW_PART=1. Independent observers for range, AI and corpse checks.
use super::*;
use crate::map::view::{RoofFacts, compose_tile};
use full_row_a18::{place, protected, reachable};
use oteryn_dev_client::{ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode};
use tokio::time::Instant;

const SECOND: Duration = Duration::from_secs(1);
const WOLF: &str = "oteryn:creature.wolf";

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters, world)) = steps
        .check("observers", 20, async {
            let (a, b) = character_prep::dedicated_slots(
                clients,
                &[
                    (0, "NODE_BOOT_E05_SELLER_ACCOUNT"),
                    (1, "NODE_BOOT_E05_BUYER_ACCOUNT"),
                ],
            )
            .await?;
            Ok((a, b, full_e2ef7::qualification_world(clients)?))
        })
        .await
    else {
        return;
    };
    let c = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        ROW,
        "observer positions, level 100 speaker and level 1000 knight with Mystic Blade, wild creatures",
        "measure exact distances and survive a full summon cycle",
    );
    for (label, s) in [
        (
            "npc-zero-radius",
            site("Gelidrazah'S Thirst", Npc, 32275, 31366, 4, North),
        ),
        ("guide-step-clock", GUIDE),
        ("guide-voice-clock", GUIDE),
    ] {
        steps
            .check(
                label,
                if label == "guide-step-clock" { 35 } else { 125 },
                async {
                    let mut client = if label == "guide-step-clock" {
                        let at = character_prep::nearby_start(world, s.2, |p| {
                            range(p, s.2) == 1 && (p.x == s.2.x || p.y == s.2.y)
                        })
                        .ok_or("Guide Alexena expected cardinal neighbour, absent")?;
                        arrive(c, 1, at).await?
                    } else if label == "npc-zero-radius" {
                        let at = character_prep::nearby_start(world, s.2, |p| {
                            full_row_a19::plain(world, p) && world.facts().house_id(p).is_none()
                        })
                        .ok_or("no public viewpoint for stationary NPC")?;
                        arrive(c, 1, at).await?
                    } else {
                        visit(c, world, s).await?
                    };
                    let result = npc_clock(&mut client, s, label == "guide-voice-clock").await;
                    let logout = harness_support::seed_logout(&mut client).await;
                    result.and(logout)
                },
            )
            .await;
    }
    steps
        .check("shop-four-to-five", 35, shop_boundary(c, world))
        .await;
    speech(steps, c, world).await;
    field(steps, c, world).await;
    steps
        .check("ranged-clear-shot", 126, covered(clients, world))
        .await;
}

// npc.cpp:785,802,910. Measure successive changes, not elapsed time since login:
// a spectator may arrive halfway through the first interval.
async fn npc_clock(client: &mut DevClientSession, s: Site, voice: bool) -> TestResult {
    let subject = find(client, s)?;
    let mut last = subject.position;
    let mut seen = Seen::start(client);
    let started = Instant::now();
    let mut stamps = Vec::new();
    let fixed = s.0 != GUIDE.0;
    let seconds = if fixed || voice { 108 } else { 22 };
    while started.elapsed() < Duration::from_secs(seconds) {
        client.service_liveness(Duration::from_millis(50)).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            match event {
                SessionEvent::WorldSpatialEntities(delta) if !voice => {
                    for entry in delta
                        .value
                        .update
                        .iter()
                        .filter(|e| e.entity == subject.entity)
                    {
                        if entry.position != last {
                            require(!fixed, (s, "expected zero radius", last, entry))?;
                            let occupied = client.world_spatial().actor_position;
                            require(
                                entry.position != occupied,
                                (s, "expected unoccupied step", occupied, entry),
                            )?;
                            last = entry.position;
                            stamps.push(started.elapsed());
                        }
                    }
                }
                SessionEvent::ChatLine(delta) if voice => {
                    if let ChatLine::Local {
                        speaker_name,
                        mode: ChatSpeechMode::Say,
                        ..
                    } = &delta.value
                        && speaker_name == s.0
                    {
                        stamps.push(started.elapsed());
                    }
                }
                _ => {}
            }
        }
        actor(client, subject.entity)?;
        if stamps.len() >= 2 {
            let interval = Duration::from_secs(if voice { 15 } else { 2 });
            // One polling interval can straddle a boundary.
            return require(
                stamps
                    .windows(2)
                    .all(|w| w[1] - w[0] + Duration::from_millis(50) >= interval),
                (s, "minimum interval", interval, stamps, seen),
            );
        }
    }
    require(
        fixed && tile(last)? == s.2,
        (
            s,
            "expected stationary through 100s or two timed observations",
            last,
            stamps,
            seen,
        ),
    )
}

async fn shop_boundary(c: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let mut client = visit(c, world, SHOP).await?;
    let result = async {
        let shop = find(&client, SHOP)?;
        full_row_a05::open_shop(&mut client, shop.entity).await?;
        for distance in [4, 5] {
            let from = tile(client.world_spatial().actor_position)?;
            let path = route_avoiding(
                world,
                from,
                |p| range(p, SHOP.2) == distance,
                |p| p.floor == SHOP.2.floor && p != SHOP.2 && range(p, SHOP.2) <= distance,
            )
            .ok_or_else(|| {
                format!("Habdel expected reachable radius {distance} from {from:?}, none")
            })?;
            let mut seen = Seen::start(&mut client);
            let mut closed = false;
            let mut observe = |event: &SessionEvent| {
                seen.note(std::slice::from_ref(event));
                closed |= matches!(event,SessionEvent::NpcTradeWindow(d) if d.value.open.is_none());
            };
            walk_with_landing_budget(
                &mut client,
                &path,
                |p, d| destination(world, p, d),
                None,
                None,
                None,
                &mut observe,
            )
            .await?;
            client.service_liveness(SECOND).await?;
            for event in client.take_events() {
                observe(&event);
            }
            let at = tile(client.world_spatial().actor_position)?;
            let goodbye = seen
                .texts
                .iter()
                .any(|(_, text)| text == "Good bye. Come back soon.");
            require(
                range(at, SHOP.2) == distance
                    && closed == (distance == 5)
                    && goodbye == (distance == 5),
                (
                    "Habdel expected shop and farewell transition only at five",
                    distance,
                    at,
                    closed,
                    seen,
                ),
            )?;
        }
        Ok(())
    }
    .await;
    let logout = harness_support::seed_logout(&mut client).await;
    result.and(logout)
}

// game.cpp:6958 and map_const.hpp. Same-floor corners and one tile past each axis.
async fn speech(steps: &mut Steps, c: &SeamClients<'_>, world: &BundleWorld) {
    let Some(origin) = steps
        .check("speaker-build", 35, async {
            character_prep::prepare_build(c, 0, 100, "knight").await?;
            let mut speaker = connect_character(c, 0xb0, 0).await?;
            let at = tile(speaker.world_spatial().actor_position)?;
            harness_support::seed_logout(&mut speaker).await?;
            Ok(at)
        })
        .await
    else {
        return;
    };
    for (label, x, y, yell, audible) in [
        ("say-corner", 8, 6, false, true),
        ("say-east", 9, 0, false, false),
        ("say-south", 0, 7, false, false),
        ("yell-corner", 18, 14, true, true),
        ("yell-east", 19, 0, true, false),
        ("yell-south", 0, 15, true, false),
    ] {
        steps
            .check(
                label,
                if yell && label != "yell-south" {
                    50
                } else {
                    20
                },
                async {
                    let (a, b) = reachable(world, origin)
                        .into_iter()
                        .find_map(|a| {
                            let b = town_actions::offset(a, x, y)?;
                            (full_row_a19::plain(world, a)
                                && full_row_a19::plain(world, b)
                                && [a, b].into_iter().all(|p| {
                                    world.facts().house_id(p).is_none()
                                        && world
                                            .base()
                                            .tile(p.x, p.y, p.floor)
                                            .is_some_and(|t| !t.no_logout())
                                })
                                && protected(world, a)
                                && protected(world, b))
                            .then_some((a, b))
                        })
                        .ok_or_else(|| {
                            format!("{label} expected safe pair at offset {x},{y}, none")
                        })?;
                    let mut sender = arrive(c, 0, a).await?;
                    let mut receiver = full_e2ef4::keep_alive(&mut sender, arrive(c, 1, b)).await?;
                    let result = async {
                        let positions = (
                            tile(sender.world_spatial().actor_position)?,
                            tile(receiver.world_spatial().actor_position)?,
                        );
                        require(
                            positions == (a, b),
                            (label, "expected positions", a, b, positions),
                        )?;
                        let mode = if yell {
                            ChatSpeechMode::Yell
                        } else {
                            ChatSpeechMode::Say
                        };
                        let text = label.to_ascii_uppercase();
                        let mut seen = Seen::start(&mut receiver);
                        let answer = sender
                            .chat(&ChatIntent::Say {
                                mode,
                                text: text.clone(),
                            })
                            .await?;
                        require(
                            answer.disposition == ChatDisposition::Ok,
                            (label, "expected accepted speech", answer),
                        )?;
                        seen.watch(&mut receiver, SECOND).await?;
                        let cue = seen::Cue::TextAs(format!("local:{mode:?}"), text);
                        require(
                            seen.missing(std::slice::from_ref(&cue)).is_empty() == audible,
                            (label, "expected audible", audible, cue, seen),
                        )
                    }
                    .await;
                    let receiver_out = harness_support::seed_logout(&mut receiver).await;
                    // Crystal playerYell imposes a 30-second cooldown.
                    if yell && label != "yell-south" {
                        for _ in 0..30 {
                            sender.service_liveness(SECOND).await?;
                        }
                    }
                    let sender_out = harness_support::seed_logout(&mut sender).await;
                    result.and(receiver_out).and(sender_out)
                },
            )
            .await;
    }
}

fn here(client: &DevClientSession) -> TestResult<TilePos> {
    tile(client.world_spatial().actor_position)
}
fn offset(p: TilePos, x: i16, y: i16) -> TestResult<TilePos> {
    town_actions::offset(p, x, y)
        .ok_or_else(|| format!("expected offset {x},{y} from {p:?}, outside map").into())
}

async fn hunter(c: &SeamClients<'_>, world: &BundleWorld) -> TestResult<DevClientSession> {
    character_prep::prepare_build(c, 1, 1000, "p11-corridor-knight").await?;
    let mut seed = connect_character(c, 0xb1, 1).await?;
    let origin = here(&seed)?;
    let sword = full_row_p11::WEAPON_ID;
    character_prep::grant_items(&seed, &[(sword, 1)]).await?;
    harness_support::seed_logout(&mut seed).await?;
    let mut surveyed = Vec::new();
    let mut selected = None;
    for center in reachable(world, origin).into_iter().filter(|&p| {
        (-4..=4).all(|x| {
            (-4..=4).all(|y| {
                town_actions::offset(p, x, y)
                    .is_some_and(|at| full_row_a19::plain(world, at) && !protected(world, at))
            })
        })
    }) {
        if surveyed.iter().any(|&p| range(center, p) <= 8) {
            continue;
        }
        let mut candidate = arrive(c, 1, center).await?;
        candidate.service_liveness(SECOND).await?;
        if here(&candidate)? == center
            && candidate
                .world_entities()
                .is_some_and(|view| !view.iter().any(|e| e.kind == Creature))
        {
            selected = Some(candidate);
            break;
        }
        full_row_p05::logout_after_combat(&mut candidate).await?;
        surveyed.push(center);
    }
    let mut player = selected
        .ok_or_else(|| format!("expected isolated field near {origin:?}, surveyed {surveyed:?}"))?;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot::RightHand;
    full_e2ef5::unequip(&mut player, &[RightHand]).await?;
    full_row_c02::equip(
        &mut player,
        provisioning::item_reference(&provisioning::item_index()?, sword)?,
        RightHand,
    )
    .await?;
    Ok(player)
}

async fn field(steps: &mut Steps, c: &SeamClients<'_>, world: &BundleWorld) {
    let Some(mut player) = steps.check("open-field", 55, hunter(c, world)).await else {
        return;
    };
    let client = &mut player;
    let Some(center) = steps
        .check("field-position", 2, async { here(client) })
        .await
    else {
        return;
    };
    steps
        .check("field-clear", 4, async {
            let mut seen = Seen::start(client);
            seen.watch(client, SECOND).await?;
            let creatures: Vec<_> = client
                .world_entities()
                .ok_or("expected field view, absent")?
                .iter()
                .filter(|e| e.kind == Creature)
                .copied()
                .collect();
            require(
                creatures.is_empty(),
                ("expected isolated field", center, creatures, seen),
            )
        })
        .await;
    steps
        .check("melee-nearest", 42, nearest(client, c, world, center))
        .await;
    if let Some(dog) = steps
        .check("passive-dog", 15, async {
            place(client, "oteryn:creature.dog", offset(center, 4, 0)?).await
        })
        .await
    {
        steps
            .check("passive-follow", 15, approach(client, dog, true))
            .await;
        if let Some((corpse, seen)) = steps.check("dog-corpse", 20, death(client, dog)).await {
            steps
                .check("empty-loot-notice", 2, async {
                    let cue = seen::Cue::Text("Loot of a dog: nothing.".into());
                    require(
                        seen.missing(std::slice::from_ref(&cue)).is_empty(),
                        ("Dog expected loot notice", cue, seen),
                    )
                })
                .await;
            steps.check("dog-decay", 16, decay(client, corpse)).await;
        }
    }
    if let Some(id) = steps
        .check("wolf-pursuer", 15, async {
            place(client, WOLF, offset(center, 4, 4)?).await
        })
        .await
    {
        steps
            .check("wolf-chase", 15, approach(client, id, false))
            .await;
        steps
            .check("wolf-clear", 15, full_row_a18::slay(client, world, id))
            .await;
    }
    steps
        .check("spearman-dance", 55, dance(client, world, center))
        .await;
    for (label, x, y, dir) in [
        ("dummy-diagonal-tie", -1, -1, East),
        ("dummy-compatible", -1, 1, North),
    ] {
        steps
            .check(label, 20, async {
                full_row_a18::walk_to(client, world, center).await?;
                let at = offset(center, x, y)?;
                let id = place(client, "oteryn:creature.target_dummy", at).await?;
                let result = turn(client, id, at, dir).await;
                let cleanup = dismiss(client, id).await;
                result.and(cleanup)
            })
            .await;
    }
    steps
        .check("monster-words", 160, words(client, center))
        .await;
    summons(steps, client, world, center).await;
    steps
        .check(
            "escape-diagonal",
            40,
            diagonal_escape(client, world, center),
        )
        .await;
    steps
        .check("field-exit", 100, async {
            full_row_s15b::retreat_to_protection_zone(client, world).await?;
            for _ in 0..61 {
                client.service_liveness(SECOND).await?;
            }
            harness_support::seed_logout(client).await
        })
        .await;
}

// Monster::selectTarget follows even for a passive Dog. A Wolf instead
// selects the player for melee. Both start four squares away.
async fn approach(client: &mut DevClientSession, id: EntityRef, passive: bool) -> TestResult {
    let target = here(client)?;
    let mut seen = Seen::start(client);
    let mut route = vec![tile(actor(client, id)?.position)?];
    let mut adjacent: Option<Instant> = None;
    let mut hits = Vec::new();
    for _ in 0..120 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::Presentation(delta) = event {
                for shown in &delta.value {
                    if let PresentationEventKind::ValueText {
                        attacker: Some(source),
                        kind: PresentationValueKind::DamageReceived,
                        primary,
                        ..
                    } = shown.kind
                        && source == id
                    {
                        hits.push(primary.value);
                    }
                }
            }
        }
        let p = tile(actor(client, id)?.position)?;
        if route.last() != Some(&p) {
            route.push(p);
        }
        if range(p, target) != 1 {
            adjacent = None;
        } else if adjacent.get_or_insert_with(Instant::now).elapsed() >= Duration::from_secs(4) {
            break;
        }
    }
    require(
        route.len() >= 4
            && route.windows(2).all(|w| range(w[0], w[1]) == 1)
            && route.last().is_some_and(|&p| range(p, target) == 1)
            && adjacent.is_some_and(|t| t.elapsed() >= Duration::from_secs(4))
            && hits.is_empty() == passive,
        (
            "expected adjacent pursuit and hits only for hostile Wolf",
            id,
            passive,
            target,
            route,
            hits,
            seen,
        ),
    )
}

// Dog has an empty loot table. Its corpse 5971 decays to 4281 after ten
// seconds (items.xml). Compare the actual item on the tile, not just removal.
async fn death(
    client: &mut DevClientSession,
    id: EntityRef,
) -> TestResult<(WorldSpatialEntity, Seen)> {
    let mut last = actor(client, id)?.position;
    let mut seen = Seen::start(client);
    let answer = client.session_mut().attack_target(Some(&id)).await?;
    require(
        answer.disposition == oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok,
        ("Dog expected accepted attack", answer),
    )?;
    for _ in 0..150 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                if let Some(e) = delta.value.update.iter().find(|e| e.entity == id) {
                    last = e.position;
                }
                if let Some(e) = delta
                    .value
                    .enter
                    .iter()
                    .find(|e| e.kind == EntityKind::Corpse && e.position == last)
                {
                    seen.watch(client, Duration::from_millis(300)).await?;
                    return Ok((*e, seen));
                }
            }
        }
    }
    Err(format!("Dog expected new corpse at {last:?}, saw {seen:?}").into())
}

fn definition(e: WorldSpatialEntity) -> Option<u32> {
    match e.detail {
        EntityDetail::Object {
            item_definition_ref,
            ..
        }
        | EntityDetail::ObjectWithAppearance {
            item_definition_ref,
            ..
        } => Some(item_definition_ref),
        _ => None,
    }
}
async fn decay(client: &mut DevClientSession, corpse: WorldSpatialEntity) -> TestResult {
    let index = provisioning::item_index()?;
    let initial = provisioning::item_reference(&index, 5971)?.get();
    let next = provisioning::item_reference(&index, 4281)?.get();
    require(
        definition(corpse) == Some(initial),
        ("Dog expected 5971", initial, corpse),
    )?;
    let mut seen = Seen::start(client);
    let start = Instant::now();
    let mut items = Vec::new();
    while start.elapsed() < Duration::from_secs(13) {
        seen.watch(client, TICK).await?;
        items = client
            .world_entities()
            .ok_or("expected decay view, absent")?
            .iter()
            .filter(|e| e.position == corpse.position)
            .copied()
            .collect();
        if items.iter().any(|&e| definition(e) == Some(next)) {
            return require(
                start.elapsed() >= Duration::from_secs(9)
                    && !items.iter().any(|&e| definition(e) == Some(initial)),
                (
                    "Dog expected 5971 to 4281 after ten seconds",
                    start.elapsed(),
                    items,
                    seen,
                ),
            );
        }
    }
    Err(format!("Dog expected decay to 4281 ({next}), saw {items:?} {seen:?}").into())
}

// Monster::updateLookDirection: with initial north and victim southeast,
// turn east. With victim northeast retain the compatible north heading.
async fn turn(
    client: &mut DevClientSession,
    id: EntityRef,
    at: TilePos,
    expected: StepDirection,
) -> TestResult {
    let start = actor(client, id)?;
    require(
        facing(start)? == North,
        ("Target Dummy expected initial north", start),
    )?;
    let mut seen = Seen::start(client);
    seen.watch(client, Duration::from_millis(2600)).await?;
    let end = actor(client, id)?;
    require(
        tile(end.position)? == at && facing(end)? == expected,
        (
            "Target Dummy expected stationary diagonal facing",
            at,
            expected,
            end,
            seen,
        ),
    )
}

// Monster::getDistanceStep, monster.cpp:1810. Two immobile Hive Pores
// close both cardinals. There is exactly one outward diagonal left.
// Use a healthy ranged monster: creature.cpp:1021 discards the local
// direction for fleeing monsters and uses a path search instead.
async fn diagonal_escape(
    client: &mut DevClientSession,
    world: &BundleWorld,
    center: TilePos,
) -> TestResult {
    full_row_a18::walk_to(client, world, center).await?;

    for (x, y) in [(2, 1), (1, 2)] {
        place(client, "oteryn:creature.hive_pore", offset(center, x, y)?).await?;
    }
    let start = offset(center, 1, 1)?;
    let expected = offset(center, 2, 2)?;
    let id = place(client, "oteryn:creature.orc_spearman", start).await?;
    let mut seen = Seen::start(client);
    let mut first = None;
    for _ in 0..80 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                for e in &delta.value.update {
                    if e.entity == id && tile(e.position)? != start {
                        first.get_or_insert((tile(e.position)?, facing(*e)?));
                    }
                }
            }
        }
        if first.is_some() {
            break;
        }
    }
    full_row_a18::walk_to(client, world, center).await?;
    require(
        first == Some((expected, East)),
        (
            "Orc Spearman expected SE escape facing east",
            expected,
            first,
            seen,
        ),
    )
}

// At targetDistance the Orc Spearman may dance, but a dance step must
// preserve range and line of fire (monster.cpp:1702).
async fn dance(client: &mut DevClientSession, world: &BundleWorld, center: TilePos) -> TestResult {
    full_row_a18::walk_to(client, world, center).await?;
    let id = place(
        client,
        "oteryn:creature.orc_spearman",
        offset(center, 4, 0)?,
    )
    .await?;
    let mut seen = Seen::start(client);
    let mut moves = Vec::new();
    let mut prev = tile(actor(client, id)?.position)?;
    for _ in 0..320 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                for e in delta.value.update.iter().filter(|e| e.entity == id) {
                    let p = tile(e.position)?;
                    if p != prev {
                        moves.push((prev, p));
                        prev = p;
                    }
                }
            }
        }
        if !moves.is_empty() {
            break;
        }
    }
    full_row_a18::slay(client, world, id).await?;
    full_row_a18::walk_to(client, world, center).await?;
    require(
        !moves.is_empty()
            && moves.iter().all(|&(a, b)| {
                range(b, center) == 4 && range(a, b) == 1 && (a.x == b.x || a.y == b.y)
            }),
        (
            "Orc Spearman expected cardinal dance at four",
            center,
            moves,
            seen,
        ),
    )
}

fn named(client: &DevClientSession, name: &str) -> TestResult<Vec<WorldSpatialEntity>> {
    Ok(client
        .world_entities()
        .ok_or("expected creature view, absent")?
        .iter()
        .filter(|e| creature_sweep::creature_named(e, name))
        .copied()
        .collect())
}

async fn summons(
    steps: &mut Steps,
    client: &mut DevClientSession,
    world: &BundleWorld,
    center: TilePos,
) {
    // Hemming: 100% every two seconds, two War Wolves maximum.
    if let Some(master) = steps
        .check("hemming", 20, async {
            full_row_a18::walk_to(client, world, center).await?;
            place(client, "oteryn:creature.hemming", offset(center, -1, 0)?).await
        })
        .await
    {
        if let Some(pack) = steps
            .check("war-wolf-cycle", 15, pack(client, master))
            .await
        {
            steps.check("war-wolf-cap", 9, cap(client, &pack)).await;
            if let Some((bodies, seen)) = steps
                .check("kill-hemming", 40, master_death(client, master, &pack))
                .await
            {
                steps
                    .check("summoner-death-removes-children", 2, async {
                        let remaining = named(client, "War Wolf")?;
                        require(
                            remaining.is_empty(),
                            ("Hemming expected both wolves gone", pack, remaining),
                        )
                    })
                    .await;
                steps
                    .check("no-loot-puffs", 2, async {
                        for p in &bodies {
                            require(
                                seen.effects.contains(&(*p, 3)),
                                ("War Wolf expected puff 3", p, &seen),
                            )?;
                        }
                        let corpses: Vec<_> = client
                            .world_entities()
                            .ok_or("expected post-death view, absent")?
                            .iter()
                            .filter(|e| {
                                e.kind == EntityKind::Corpse && bodies.contains(&e.position)
                            })
                            .copied()
                            .collect();
                        require(
                            corpses.is_empty(),
                            ("War Wolf expected no corpse", bodies, corpses),
                        )
                    })
                    .await;
            }
        } else {
            steps
                .check(
                    "hemming-clear",
                    35,
                    full_row_a18::slay(client, world, master),
                )
                .await;
        }
    }
    // Demon Summoner is hidden, silent and calls exactly one Demon. A
    // summoned Demon must never create its own Fire Elemental.
    if let Some(master) = steps
        .check("demon-summoner", 20, async {
            full_row_a18::walk_to(client, world, center).await?;
            place(
                client,
                "oteryn:creature.demon_summoner",
                offset(center, 1, 0)?,
            )
            .await
        })
        .await
    {
        // Both client projections use capability 803 (0803-creature-health-hidden/protocol.rs).
        steps
            .check("hidden-overhead", 2, async {
                let e = actor(client, master)?;
                let hidden = match e.detail {
                    EntityDetail::ActorWithIcons { icons, .. } => icons.health_hidden(),
                    _ => false,
                };
                require(
                    hidden,
                    ("Demon Summoner expected hidden name and health", e),
                )
            })
            .await;
        if let Some((children, grandchildren, lines, attackers, seen)) = steps
            .check("demon-observation", 38, demon_watch(client, master))
            .await
        {
            steps
                .check("demon-master-order", 2, async {
                    require(
                        children.iter().any(|id| attackers.contains(id)),
                        (
                            "expected a summoned Demon to attack its master's target",
                            &children,
                            attackers,
                            &seen,
                        ),
                    )
                })
                .await;
            steps
                .check("demon-limit", 2, async {
                    require(
                        children.len() == 1,
                        ("Demon Summoner expected one Demon", &children, &seen),
                    )
                })
                .await;
            steps
                .check("no-child-summoning", 2, async {
                    require(
                        !children.is_empty() && grandchildren.is_empty(),
                        (
                            "summoned Demon expected no Fire Elemental",
                            &children,
                            grandchildren,
                            &seen,
                        ),
                    )
                })
                .await;
            steps
                .check("empty-voice-list", 2, async {
                    require(
                        lines.is_empty(),
                        ("Demon Summoner expected silence", lines, &seen),
                    )
                })
                .await;
        }
        // Demon Summoner is physically immune. Leave via the protection zone.
    }
}

async fn pack(
    client: &mut DevClientSession,
    master: EntityRef,
) -> TestResult<Vec<WorldSpatialEntity>> {
    let mut seen = Seen::start(client);
    let start = Instant::now();
    let mut births = Vec::new();
    let mut previous = 0;
    while start.elapsed() < Duration::from_secs(12) {
        seen.watch(client, TICK).await?;
        actor(client, master)?;
        let children = named(client, "War Wolf")?;
        if children.len() != previous {
            births.push((children.len(), start.elapsed()));
            previous = children.len();
        }
        if previous >= 2 {
            require(
                matches!(births.as_slice(),[(1,a),(2,b)] if *b-*a+TICK>=Duration::from_secs(2)),
                (
                    "Hemming expected single births two seconds apart",
                    births,
                    &children,
                    seen,
                ),
            )?;
            return Ok(children);
        }
    }
    Err(format!("Hemming expected two War Wolves, saw {births:?} {seen:?}").into())
}

async fn cap(client: &mut DevClientSession, pack: &[WorldSpatialEntity]) -> TestResult {
    let mut seen = Seen::start(client);
    for _ in 0..60 {
        seen.watch(client, TICK).await?;
        let now = named(client, "War Wolf")?;
        require(
            now.len() == 2
                && pack
                    .iter()
                    .all(|old| now.iter().any(|e| e.entity == old.entity)),
            (
                "Hemming expected same pair through three more intervals",
                pack,
                now,
                &seen,
            ),
        )?;
    }
    Ok(())
}

async fn master_death(
    client: &mut DevClientSession,
    master: EntityRef,
    pack: &[WorldSpatialEntity],
) -> TestResult<(
    Vec<oteryn_protocol_oteryn::world_spatial::ActorPosition>,
    Seen,
)> {
    let mut last: Vec<_> = pack.iter().map(|e| e.position).collect();
    let mut seen = Seen::start(client);
    let reply = client.session_mut().attack_target(Some(&master)).await?;
    require(
        reply.disposition == oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok,
        ("Hemming expected accepted attack", reply),
    )?;
    let mut at = actor(client, master)?.position;
    for _ in 0..350 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                for e in &delta.value.update {
                    if e.entity == master {
                        at = e.position;
                    }
                    for (child, p) in pack.iter().zip(&mut last) {
                        if e.entity == child.entity {
                            *p = e.position;
                        }
                    }
                }
                if delta
                    .value
                    .enter
                    .iter()
                    .any(|e| e.kind == EntityKind::Corpse && e.position == at)
                {
                    seen.watch(client, SECOND).await?;
                    require(
                        actor(client, master).is_err(),
                        ("Hemming expected dead at corpse", at, master),
                    )?;
                    return Ok((last, seen));
                }
            }
        }
    }
    Err(format!("Hemming expected corpse at {at:?}, saw {seen:?}").into())
}

type Watch = (
    std::collections::BTreeSet<EntityRef>,
    std::collections::BTreeSet<EntityRef>,
    Vec<String>,
    std::collections::BTreeSet<EntityRef>,
    Seen,
);
async fn demon_watch(client: &mut DevClientSession, master: EntityRef) -> TestResult<Watch> {
    let mut seen = Seen::start(client);
    let mut children = std::collections::BTreeSet::new();
    let mut grandchildren = std::collections::BTreeSet::new();
    let mut lines = Vec::new();
    let mut attackers = std::collections::BTreeSet::new();
    let victim = full_row_a07::own_actor(client)?;
    for _ in 0..300 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        actor(client, master)?;
        for event in &events {
            if let SessionEvent::Presentation(delta) = event {
                for shown in &delta.value {
                    if let PresentationEventKind::ValueText {
                        attacker: Some(source),
                        target,
                        ..
                    } = shown.kind
                        && target == victim
                    {
                        attackers.insert(source);
                    }
                }
            }
        }
        children.extend(named(client, "Demon")?.iter().map(|e| e.entity));
        grandchildren.extend(named(client, "Fire Elemental")?.iter().map(|e| e.entity));
        for event in events {
            if let SessionEvent::ChatLine(d) = event
                && let ChatLine::Local {
                    speaker_name, text, ..
                } = &d.value
                && speaker_name.eq_ignore_ascii_case("Demon Summoner")
            {
                lines.push(text.clone());
            }
        }
    }
    Ok((children, grandchildren, lines, attackers, seen))
}

async fn words(client: &mut DevClientSession, center: TilePos) -> TestResult {
    let mut speakers = Vec::new();
    let result = observe_words(client, center, &mut speakers).await;
    let mut cleanup = Ok(());
    for id in speakers {
        cleanup = cleanup.and(dismiss(client, id).await);
    }
    result.and(cleanup)
}

async fn observe_words(
    client: &mut DevClientSession,
    center: TilePos,
    speakers: &mut Vec<EntityRef>,
) -> TestResult {
    // data-global/monster/trainers/target_dummy.lua. Observe four stationary
    // speakers so that a chance miss by one isn't taken for silence by all.
    let lines = [
        "I hope you are enjoying your sparring Sir or Ma'am!",
        "Threat level rising!",
        "Engaging in hostile interaction!",
        "Rrrtttarrrttarrrtta",
        "Please feel free to hit me Sir or Ma'am!",
        "klonk klonk klonk",
        "Self-diagnosis running.",
        "Battle simulation proceeding.",
        "Repairs initiated!",
    ];
    let mut positions = Vec::new();
    for (x, y) in [(3, 0), (-3, 0), (0, 3), (0, -3)] {
        let id = place(
            client,
            "oteryn:creature.target_dummy",
            offset(center, x, y)?,
        )
        .await?;
        speakers.push(id);
        positions.push(actor(client, id)?.position);
    }
    let mut seen = Seen::start(client);
    for _ in 0..1100 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::ChatLine(d) = event
                && let ChatLine::Local {
                    speaker_name,
                    text,
                    position,
                    mode,
                    ..
                } = &d.value
                && positions.contains(position)
                && speaker_name.eq_ignore_ascii_case("Target Dummy")
            {
                return require(
                    *mode == ChatSpeechMode::MonsterSay && lines.contains(&text.as_str()),
                    ("Target Dummy expected MonsterSay", lines, seen),
                );
            }
        }
    }
    Err(format!("Target Dummy expected authored speech {lines:?}, saw {seen:?}").into())
}

// Monster::searchTarget(TARGETSEARCH_NEAREST). Observe who actually takes
// the first hit. A second player was already present when the wolf appeared.
async fn nearest(
    client: &mut DevClientSession,
    c: &SeamClients<'_>,
    world: &BundleWorld,
    center: TilePos,
) -> TestResult {
    let mut far = full_e2ef4::keep_alive(client, arrive(c, 0, offset(center, 4, 0)?)).await?;
    let result = full_e2ef4::keep_alive(&mut far, async {
        let expected = full_row_a07::own_actor(client)?;
        let wolf = place(client, WOLF, offset(center, 1, 0)?).await?;
        let hit = first_hit(client, wolf, expected, 12).await;
        let cleanup = full_row_a18::slay(client, world, wolf).await;
        hit.and(cleanup)
    })
    .await;
    let out = harness_support::seed_logout(&mut far).await;
    result.and(out)
}

async fn first_hit(
    client: &mut DevClientSession,
    source: EntityRef,
    expected: EntityRef,
    seconds: u64,
) -> TestResult {
    let start = Instant::now();
    let mut seen = Seen::start(client);
    while start.elapsed() < Duration::from_secs(seconds) {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::Presentation(delta) = event {
                for shown in &delta.value {
                    if let PresentationEventKind::ValueText {
                        attacker: Some(a),
                        target,
                        kind,
                        ..
                    } = shown.kind
                        && a == source
                        && matches!(
                            kind,
                            PresentationValueKind::DamageReceived
                                | PresentationValueKind::DamageOthers
                        )
                    {
                        return require(
                            target == expected,
                            ("first hit expected target", source, expected, target, seen),
                        );
                    }
                }
            }
        }
    }
    Err(format!("{source:?} expected hit on {expected:?}, saw {seen:?}").into())
}

// A closer player behind a wall must not take the first target slot.
// monster.cpp:798,1249. Use the same tile visibility facts as A18.
fn sight_line(world: &BundleWorld, origin: TilePos) -> TestResult<(TilePos, TilePos, TilePos)> {
    let clear = |p| {
        compose_tile(world.overlay(), world.facts(), p)
            .is_ok_and(|tile| RoofFacts::of(tile.as_ref()).look_through)
    };
    let usable = |p| full_row_a19::plain(world, p) && !protected(world, p) && clear(p);
    for source in reachable(world, origin).into_iter().filter(|&p| usable(p)) {
        let mut wall = None;
        let mut open = None;
        for (x, y) in [(1_i16, 0_i16), (-1, 0), (0, 1), (0, -1)] {
            let p = |n: i16| offset(source, x * n, y * n);
            if !clear(p(1)?) && usable(p(2)?) {
                wall = Some(p(2)?);
            }
            if (1..=4).all(|n| p(n).is_ok_and(usable)) {
                open = Some(p(4)?);
            }
        }
        if let (Some(hidden), Some(visible)) = (wall, open) {
            return Ok((source, hidden, visible));
        }
    }
    Err(
        format!("expected a covered player at two and open player at four near {origin:?}, none")
            .into(),
    )
}

async fn dismiss(client: &DevClientSession, creature: EntityRef) -> TestResult {
    let session = uuid_text(client.join_snapshot().game_session_id.as_bytes());
    let identity: String = creature
        .identity
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let target = format!("{identity} {}", creature.generation);
    let reply = request_fixture_control(session, "--dismiss", target).await?;
    require(reply.trim() == "dismissed", ("dismiss", creature, reply))
}

async fn covered(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let (accounts, characters) = character_prep::dedicated_slots(
        clients,
        &[
            (0, "NODE_BOOT_M01_PEER_ACCOUNT"),
            (1, "NODE_BOOT_S04C_CLIENT_ACCOUNT"),
        ],
    )
    .await?;
    let c = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    character_prep::declare_seeded(
        ROW,
        "two knights at range two and four, Orc Spearman",
        "nearer player is behind cover",
    );
    for i in 0..2 {
        character_prep::prepare_build(c, i, 100, "knight").await?;
    }
    let mut seed = connect_character(c, 0xb2, 1).await?;
    let origin = here(&seed)?;
    harness_support::seed_logout(&mut seed).await?;
    let (at, wall, open) = sight_line(world, origin)?;
    let mut hidden = arrive(c, 0, wall).await?;
    let mut exposed = full_e2ef4::keep_alive(&mut hidden, arrive(c, 1, open)).await?;
    let result = async {
        let actual = (here(&hidden)?, here(&exposed)?);
        require(
            actual == (wall, open),
            ("expected covered and open stands", wall, open, actual),
        )?;
        let victim = full_row_a07::own_actor(&exposed)?;
        full_e2ef4::keep_alive(&mut hidden, async {
            let shooter = place(&mut exposed, "oteryn:creature.orc_spearman", at).await?;
            let hit = first_hit(&mut exposed, shooter, victim, 30).await;
            let cleanup = dismiss(&exposed, shooter).await;
            hit.and(cleanup)
        })
        .await
    }
    .await;
    let (hidden_out, exposed_out) = tokio::join!(
        full_row_p05::logout_after_combat(&mut hidden),
        full_row_p05::logout_after_combat(&mut exposed),
    );
    result.and(hidden_out).and(exposed_out)
}
