//! A22: creatures and NPCs turn, appear, wander, flee and die as in Crystal. Select with rows=328:1.
use super::*;
use EntityKind::{Creature, Npc};
use StepDirection::{East, North, South, West};
use full_row_a17::{Steps, require};
use oteryn_dev_client::{
    DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent, WorldSpatialEntity,
};
use oteryn_protocol_oteryn::npc_service as npc;
use oteryn_protocol_oteryn::presentation::{
    PresentationColor as Color, PresentationEventKind, PresentationValueKind,
};
use seen::Seen;

const ROW: &str = "A22.full";
const TICK: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug)]
struct Site(&'static str, EntityKind, TilePos, StepDirection);

const fn site(
    name: &'static str,
    kind: EntityKind,
    x: u16,
    y: u16,
    floor: i8,
    dir: StepDirection,
) -> Site {
    Site(
        name,
        kind,
        TilePos {
            x,
            y,
            floor: -floor,
        },
        dir,
    )
}

const GUIDE: Site = site("Guide Alexena", Npc, 32381, 31812, 7, North);
const SHEEP: Site = site("Sheep", Creature, 33765, 31489, 7, North);
const SHOP: Site = site("Habdel", Npc, 33225, 32434, 7, North);
// content/world/{npc-placements,spawns}. Crystal spawn_{npc,monster}.cpp
// sets the XML direction (default north). West examples are local placements.
const SITES: &[Site] = &[
    SHOP,
    site("Halif", Npc, 33217, 32423, 7, North),
    site("Anna", Npc, 32552, 32497, 7, South),
    site("Avriel", Npc, 32554, 32505, 7, South),
    site("Smaralda", Npc, 32235, 32289, 7, West),
    site("Zella Fenwick", Npc, 32559, 32489, 7, West),
    SHEEP,
    site("Rabbit", Creature, 32896, 31037, 7, North),
    site("Chicken", Creature, 32918, 31331, 7, North),
    site("Rat upper quarry", Creature, 32532, 31026, 10, West),
    site("Rat lower quarry", Creature, 32533, 31032, 10, West),
];

fn range(a: TilePos, b: TilePos) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}
fn heading(from: TilePos, to: TilePos) -> StepDirection {
    if from.x.abs_diff(to.x) > from.y.abs_diff(to.y) {
        if to.x > from.x { East } else { West }
    } else if to.y > from.y {
        South
    } else {
        North
    }
}
fn facing(actor: WorldSpatialEntity) -> TestResult<StepDirection> {
    match actor.detail {
        EntityDetail::Actor { direction, .. } | EntityDetail::ActorWithIcons { direction, .. } => {
            Ok(direction)
        }
        other => Err(format!("expected actor {:?}, saw {other:?}", actor.entity).into()),
    }
}
fn actor(client: &DevClientSession, id: EntityRef) -> TestResult<WorldSpatialEntity> {
    client
        .world_entities()
        .and_then(|v| v.get(&id))
        .copied()
        .ok_or_else(|| format!("expected visible {id:?}, absent").into())
}
fn find(client: &DevClientSession, s: Site) -> TestResult<WorldSpatialEntity> {
    let name = if s.0.starts_with("Rat ") { "Rat" } else { s.0 };
    let view = client
        .world_entities()
        .ok_or("expected entity snapshot, absent")?;
    let candidates: Vec<_> = view
        .iter()
        .filter(|e| {
            e.kind == s.1
                && e.display_name
                    .is_some_and(|n| n.as_str().is_ok_and(|t| t.eq_ignore_ascii_case(name)))
        })
        .copied()
        .collect();
    candidates
        .iter()
        .filter(|e| tile(e.position).is_ok_and(|p| p.floor == s.2.floor && range(p, s.2) <= 2))
        .min_by_key(|e| tile(e.position).map_or(u16::MAX, |p| range(p, s.2)))
        .copied()
        .ok_or_else(|| format!("expected {s:?}, saw {candidates:?}").into())
}
async fn arrive(c: &SeamClients<'_>, index: usize, at: TilePos) -> TestResult<DevClientSession> {
    character_prep::place_released_character(c, index, ROW, at, "observe authored actor").await?;
    connect_character(c, 0xa2, index).await
}
async fn visit(c: &SeamClients<'_>, world: &BundleWorld, s: Site) -> TestResult<DevClientSession> {
    let at = character_prep::nearby_start(world, s.2, |p| {
        range(p, s.2) == 3 && (s.1 == Npc || p.x == s.2.x || p.y == s.2.y)
    })
    .or_else(|| character_prep::nearby_start(world, s.2, |p| range(p, s.2) == 3))
    .ok_or_else(|| format!("expected viewpoint for {s:?}, none"))?;
    arrive(c, 1, at).await
}

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A22");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("a22");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters, world)) = steps
        .check("spectators", 20, async {
            let (a, b) = character_prep::dedicated_slots(
                clients,
                &[
                    (0, "NODE_BOOT_M11A_CLIENT_ACCOUNT"),
                    (1, "NODE_BOOT_C08_ACCOUNT"),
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
        "two spectators at authored placements",
        "observe actors before they walk and greet from different sides",
    );
    for &s in SITES {
        steps
            .check(s.0, 12, async {
                let mut client = visit(c, world, s).await?;
                let result = appearance(&client, s);
                let logout = harness_support::seed_logout(&mut client).await;
                result.and(logout)
            })
            .await;
    }
    if let Some(mut client) = steps
        .check("stationary-shop", 10, async {
            let at = character_prep::nearby_start(world, SHOP.2, |p| {
                range(p, SHOP.2) <= 3 && heading(SHOP.2, p) != North
            })
            .ok_or("Habdel expected approach away from initial north heading, none")?;
            arrive(c, 1, at).await
        })
        .await
    {
        steps
            .check("zero-walk-interval", 7, async {
                let shop = find(&client, SHOP)?;
                stationary(&mut client, shop.entity, SHOP.2).await
            })
            .await;
        steps
            .check("stationary-greeting-turn", 8, async {
                let shop = find(&client, SHOP)?;
                let expected = heading(SHOP.2, tile(client.world_spatial().actor_position)?);
                greet(&mut client, shop.entity).await?;
                check_turn(&mut client, shop.entity, SHOP.2, expected).await
            })
            .await;
        steps
            .check("shop-leave", 5, harness_support::seed_logout(&mut client))
            .await;
    }
    customers(steps, c, world).await;
    for (label, s) in [("npc-walk", GUIDE), ("monster-walk", SHEEP)] {
        steps
            .check(label, 80, async {
                let mut client = visit(c, world, s).await?;
                let result = walks(&mut client, s).await;
                let logout = harness_support::seed_logout(&mut client).await;
                result.and(logout)
            })
            .await;
    }
    steps
        .check("guide-speech", 135, async {
            let mut client = visit(c, world, GUIDE).await?;
            let result = voice(&mut client).await;
            let logout = harness_support::seed_logout(&mut client).await;
            result.and(logout)
        })
        .await;
    combat(steps, c, world).await;
    residues(steps, c, world).await;
}

fn appearance(client: &DevClientSession, s: Site) -> TestResult {
    let e = find(client, s)?;
    require(
        tile(e.position)? == s.2 && facing(e)? == s.3,
        ("expected placement and facing", s, e),
    )
}

// Map::moveCreature applies the x change last even on a diagonal.
// Inspect every delta in sequence, including multiple moves in a single read.
async fn walks(client: &mut DevClientSession, s: Site) -> TestResult {
    let e = find(client, s)?;
    let mut prev = tile(e.position)?;
    let mut seen = Seen::start(client);
    let mut count = 0;
    let mut errors = Vec::new();
    let end = tokio::time::Instant::now() + Duration::from_secs(65);
    while count < 20 && tokio::time::Instant::now() < end {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            let SessionEvent::WorldSpatialEntities(delta) = event else {
                continue;
            };
            for next in delta.value.update.iter().filter(|n| n.entity == e.entity) {
                let p = tile(next.position)?;
                if prev == p {
                    continue;
                }
                let expected = if p.x > prev.x {
                    East
                } else if p.x < prev.x {
                    West
                } else {
                    heading(prev, p)
                };
                count += 1;
                if p.floor != prev.floor
                    || range(p, prev) != 1
                    || facing(*next)? != expected
                    || (s.1 == Npc && (range(p, s.2) > 2 || (p.x != prev.x && p.y != prev.y)))
                {
                    errors.push((count, prev, p, expected, next.detail));
                }
                prev = p;
            }
        }
    }
    require(
        count >= 20 && errors.is_empty(),
        (
            s,
            "expected 20 adjacent steps facing travel; guide cardinal within radius two",
            count,
            errors,
            seen,
        ),
    )
}

async fn voice(client: &mut DevClientSession) -> TestResult {
    let _guide = find(client, GUIDE)?;
    let lines = [
        "Free escort to the depot for newcomers!",
        "Hello, is this your first visit to Carlin? I can show you around a little.",
        "I can tell you all about the status this world is in.",
        "Talk to me if you need directions.",
        "Need some help finding your way through Carlin?",
    ];
    let mut seen = Seen::start(client);
    let end = tokio::time::Instant::now() + Duration::from_secs(120);
    while tokio::time::Instant::now() < end {
        seen.watch(client, Duration::from_secs(1)).await?;
        if seen
            .texts
            .iter()
            .any(|(mode, t)| mode == "local:Say" && lines.contains(&t.as_str()))
        {
            return Ok(());
        }
    }
    Err(format!("Guide Alexena expected Say {lines:?}, saw {seen:?}").into())
}

// npc.cpp setPlayerInteraction, handlePlayerMove and removePlayerInteraction.
// The first customer observes every turn, including the second customer's exit.
async fn customers(steps: &mut Steps, c: &SeamClients<'_>, world: &BundleWorld) {
    let Some((mut first, id, home)) = steps
        .check("customers-arrive", 20, async {
            let at = character_prep::nearby_start(world, GUIDE.2, |p| {
                range(p, GUIDE.2) == 2 && heading(GUIDE.2, p) == West
            })
            .ok_or("Guide Alexena expected west approach, none")?;
            let mut a = arrive(c, 1, at).await?;
            let guide = find(&a, GUIDE)?;
            let home = tile(guide.position)?;
            move_side(&mut a, world, home, West, None).await?;
            Ok((a, guide.entity, home))
        })
        .await
    else {
        return;
    };
    if let Some(seen) = steps
        .check("first-greeting", 8, greet(&mut first, id))
        .await
    {
        steps
            .check("guide-words", 2, async {
                let name = full_row_a07::own_name(&first)?;
                let words = seen::Cue::Text(format!(
                    "Welcome to Carlin, {name} Would you like some information and a map guide?"
                ));
                require(
                    seen.missing(std::slice::from_ref(&words)).is_empty(),
                    ("Guide Alexena expected greeting", words, seen),
                )
            })
            .await;
    }
    steps
        .check("first-customer", 3, check_turn(&mut first, id, home, West))
        .await;
    let Some(mut last) = steps
        .check(
            "second-arrives",
            15,
            full_e2ef4::keep_alive(&mut first, async {
                let b_at = character_prep::nearby_start(world, home, |p| {
                    heading(home, p) == East && range(p, home) == 2
                })
                .ok_or("Guide Alexena expected east approach, none")?;
                arrive(c, 0, b_at).await
            }),
        )
        .await
    else {
        steps
            .check("first-leaves", 8, harness_support::seed_logout(&mut first))
            .await;
        return;
    };
    steps
        .check("newest-customer", 10, async {
            greet(&mut last, id).await?;
            check_turn(&mut first, id, home, East).await
        })
        .await;
    let occupied = tile(first.world_spatial().actor_position).ok();
    for (label, dir) in [
        ("circle-north", North),
        ("circle-west", West),
        ("circle-south", South),
        ("circle-east", East),
    ] {
        steps
            .check(label, 9, async {
                first.service_liveness(TICK).await?;
                move_side(&mut last, world, home, dir, occupied).await?;
                check_turn(&mut first, id, home, dir).await
            })
            .await;
    }
    steps
        .check("previous-customer", 9, async {
            let name = full_row_a07::own_name(&last)?;
            let lines = npc_lookup::say_goodbye(&mut last, id).await?;
            let expected = format!("Good bye and enjoy your stay in Carlin, {name}");
            require(
                lines.contains(&expected),
                ("Guide Alexena farewell", expected, lines),
            )
        })
        .await;
    steps
        .check("turn-back", 3, check_turn(&mut first, id, home, West))
        .await;
    steps
        .check("engaged-stays-put", 8, stationary(&mut first, id, home))
        .await;
    steps
        .check("last-leaves", 8, harness_support::seed_logout(&mut last))
        .await;
    steps
        .check("first-leaves", 8, harness_support::seed_logout(&mut first))
        .await;
}

async fn greet(client: &mut DevClientSession, id: EntityRef) -> TestResult<Seen> {
    let mut seen = Seen::start(client);
    let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor: id,
        text: "hi".into(),
    })
    .map_err(|e| format!("NPC greeting encoding {e:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        npc::CAPABILITY_NPC_SERVICE_V1,
        npc::COMMAND_TYPE_NPC_TALK_INTENT,
        &payload,
    )
    .await?;
    let result = npc::decode_npc_intent_result(&reply.payload);
    require(
        result == Ok(npc::NpcIntentDisposition::Ok),
        ("NPC expected hi accepted", result),
    )?;
    let conversation = full_row_a05::conversation_after(client, reply.server_sequence).await?;
    for line in conversation.lines {
        seen.answered(line);
    }
    require(
        conversation.open == Some((id, npc::NpcConversationState::Open)),
        ("NPC expected open", id, conversation.open, &seen),
    )?;
    Ok(seen)
}

async fn move_side(
    client: &mut DevClientSession,
    world: &BundleWorld,
    home: TilePos,
    dir: StepDirection,
    occupied: Option<TilePos>,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = route_avoiding(
        world,
        from,
        |p| heading(home, p) == dir && range(home, p) <= 2 && p != home,
        |p| p.floor == home.floor && range(p, home) <= 4 && p != home && Some(p) != occupied,
    )
    .ok_or_else(|| {
        format!("Guide Alexena expected route {dir:?} of {home:?} from {from:?}, none")
    })?;
    full_row_c12::walk_exact_route(client, world, &path).await?;
    let p = tile(client.world_spatial().actor_position)?;
    require(
        p != home && heading(home, p) == dir && range(home, p) <= 2,
        ("Guide Alexena expected approach", home, dir, p),
    )
}

async fn check_turn(
    client: &mut DevClientSession,
    id: EntityRef,
    home: TilePos,
    dir: StepDirection,
) -> TestResult {
    let mut seen = Seen::start(client);
    seen.watch(client, Duration::from_millis(600)).await?;
    let current = actor(client, id)?;
    require(
        tile(current.position)? == home && facing(current)? == dir,
        ("NPC expected", home, dir, current, seen),
    )
}

async fn stationary(client: &mut DevClientSession, id: EntityRef, home: TilePos) -> TestResult {
    let mut seen = Seen::start(client);
    for _ in 0..50 {
        seen.watch(client, TICK).await?;
        let current = actor(client, id)?;
        require(
            tile(current.position)? == home,
            ("expected stationary NPC", home, current, &seen),
        )?;
    }
    Ok(())
}

const SPEAR: Site = site("Orc Spearman", Creature, 32738, 31248, 7, North);
const NECRO: Site = site("Necromancer", Creature, 32907, 31104, 3, North);

async fn combat(steps: &mut Steps, c: &SeamClients<'_>, world: &BundleWorld) {
    for (label, account, s) in [
        ("sheep-hunt", "NODE_BOOT_C10_ACCOUNT", SHEEP),
        ("spearman", "NODE_BOOT_P02_ACCOUNT", SPEAR),
        ("summoner", "NODE_BOOT_C17B_ACCOUNT", NECRO),
    ] {
        let Some(mut player) = steps
            .check(label, 30, async {
                let identity = character_prep::dedicated_character(c, account).await?;
                let (accounts, characters) = identity.replace_slot(c, 1)?;
                let scope = SeamClients {
                    accounts: &accounts,
                    characters: &characters,
                    ..*c
                };
                character_prep::declare_seeded(
                    ROW,
                    "level 100 knight",
                    "survive observing wild attacks",
                );
                character_prep::prepare_build(&scope, 1, 100, "knight").await?;
                visit(&scope, world, s).await
            })
            .await
        else {
            continue;
        };
        if s.0 == SHEEP.0 {
            if let Some((dead, colors)) = steps
                .check("sheep-death", 30, kill_sheep(&mut player, world))
                .await
            {
                steps
                    .check("blood-hit", 2, async {
                        physical_colors(dead, &colors, Color::Red)
                    })
                    .await;
                steps
                    .check("blood-full-splash", 7, splash(&mut player, dead, 5))
                    .await;
                if let Some((times, e, seen)) = steps
                    .check("sheep-replacement", 90, respawn(&mut player, dead.entity))
                    .await
                {
                    steps
                        .check("respawn-flashes", 2, async {
                            // Account for network sampling on both ends of each interval.
                            require(
                                times.len() == 4
                                    && times
                                        .windows(2)
                                        .all(|w| (w[1] - w[0]).abs_diff(1400) <= 200),
                                (
                                    "Sheep expected 3 effects 11 then spawn every 1400 ms",
                                    times,
                                    e,
                                    seen,
                                ),
                            )
                        })
                        .await;
                    steps
                        .check("respawn-north", 2, async {
                            require(facing(e)? == North, ("Sheep replacement expected North", e))
                        })
                        .await;
                }
            }
        } else if s.0 == SPEAR.0 {
            steps
                .check("keep-four-tiles", 17, ranged(&mut player, false))
                .await;
            steps
                .check("face-victim", 24, ranged(&mut player, true))
                .await;
            steps
                .check("living-health-ceiling", 26, health(&mut player))
                .await;
        } else if let Some((caster, child, seen)) =
            steps.check("summon-arrival", 50, summon(&mut player)).await
        {
            for (step, at, id) in [
                ("summoner-blue", caster.position, 13),
                ("child-teleport", child.position, 11),
            ] {
                steps
                    .check(step, 2, async {
                        let cue = seen::Cue::EffectAt(at, id);
                        require(
                            seen.missing(std::slice::from_ref(&cue)).is_empty(),
                            (caster, child, &cue, &seen),
                        )
                    })
                    .await;
            }
            steps
                .check("summon-sound", 2, async {
                    require(
                        seen.sounds.contains(&(child.position, 2060)),
                        ("expected summon sound 2060 at child", child, &seen),
                    )
                })
                .await;
        }
        steps
            .check(
                "leave-encounter",
                if s.0 == SHEEP.0 { 10 } else { 100 },
                async {
                    if s.0 != SHEEP.0 {
                        full_row_s15b::retreat_to_protection_zone(&mut player, world).await?;
                        for _ in 0..61 {
                            player.service_liveness(Duration::from_secs(1)).await?;
                        }
                    }
                    harness_support::seed_logout(&mut player).await
                },
            )
            .await;
    }
}

async fn kill_sheep(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<(WorldSpatialEntity, Vec<Color>)> {
    let prey = find(client, SHEEP)?;
    kill(client, world, prey).await
}
async fn kill(
    client: &mut DevClientSession,
    world: &BundleWorld,
    prey: WorldSpatialEntity,
) -> TestResult<(WorldSpatialEntity, Vec<Color>)> {
    full_row_a17::walk_beside(client, world, tile(prey.position)?).await?;
    let mut colors = Vec::new();
    let mut last = actor(client, prey.entity)?;
    let mut seen = Seen::start(client);
    let attack = client
        .session_mut()
        .attack_target(Some(&prey.entity))
        .await?;
    require(
        attack.disposition == oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok,
        ("expected accepted attack", prey, attack),
    )?;

    for _ in 0..200 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in &events {
            if let SessionEvent::Presentation(delta) = event {
                for shown in &delta.value {
                    if let PresentationEventKind::ValueText {
                        target,
                        kind: PresentationValueKind::DamageDealt,
                        primary,
                        ..
                    } = shown.kind
                        && target == prey.entity
                    {
                        colors.push(primary.color);
                    }
                }
            }
        }
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                if let Some(e) = delta.value.update.iter().find(|e| e.entity == prey.entity) {
                    last = *e;
                }
                if delta
                    .value
                    .enter
                    .iter()
                    .any(|e| e.kind == EntityKind::Corpse && e.position == last.position)
                    && actor(client, prey.entity).is_err()
                {
                    return Ok((last, colors));
                }
            }
        }
    }
    Err(format!(
        "expected corpse for {prey:?} at {:?}, saw {last:?} {seen:?}",
        last.position
    )
    .into())
}

// Crystal src/game/game.cpp:7411-7440, physical hits use the target race.
fn physical_colors(dead: WorldSpatialEntity, colors: &[Color], expected: Color) -> TestResult {
    require(
        !colors.is_empty() && colors.iter().all(|&c| c == expected),
        ("physical damage expected color", dead, expected, colors),
    )
}

async fn splash(client: &mut DevClientSession, dead: WorldSpatialEntity, fluid: u32) -> TestResult {
    let p = dead.position;
    let entries = look_sweep::browse(
        client,
        oteryn_protocol_oteryn::item_view::WorldTilePosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        },
    )
    .await?;
    let splash = provisioning::item_reference(&provisioning::item_index()?, 2886)?;
    require(
        entries
            .iter()
            .any(|item| item.item_definition_ref == splash && item.sub_type == fluid),
        (
            "expected full splash 2886 with fluid",
            fluid,
            dead,
            splash,
            entries,
        ),
    )
}

// spawn_monster.cpp scheduleSpawn: 3 teleports, then placement, each 1400ms apart.
async fn respawn(
    client: &mut DevClientSession,
    old: EntityRef,
) -> TestResult<(Vec<u128>, WorldSpatialEntity, Seen)> {
    let mut seen = Seen::default();
    let start = tokio::time::Instant::now();
    let mut times = Vec::new();
    while start.elapsed() < Duration::from_secs(87) {
        client.service_liveness(Duration::from_millis(50)).await?;
        let events = client.take_events();
        let before = seen.effects.len();
        seen.note(&events);
        for &(at, id) in seen.effects.iter().skip(before) {
            if id == 11 && tile(at)? == SHEEP.2 {
                times.push(start.elapsed().as_millis());
            }
        }
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                for e in &delta.value.enter {
                    if e.entity != old
                        && creature_sweep::creature_named(e, "Sheep")
                        && tile(e.position)? == SHEEP.2
                    {
                        times.push(start.elapsed().as_millis());
                        return Ok((times, *e, seen));
                    }
                }
            }
        }
    }
    Err(format!(
        "Sheep expected three flashes then replacement at {:?}, saw {times:?} {seen:?}",
        SHEEP.2
    )
    .into())
}

async fn ranged(client: &mut DevClientSession, turn: bool) -> TestResult {
    let shooter = find(client, SPEAR)?;
    let mut seen = Seen::start(client);
    let mut last = shooter;
    let mut stable = 0;
    let samples = if turn { 210 } else { 140 };
    for _ in 0..samples {
        let before = seen.missiles.len();
        seen.watch(client, TICK).await?;
        let current = actor(client, shooter.entity)?;
        let from = tile(current.position)?;
        let target = tile(client.world_spatial().actor_position)?;
        let distance = range(from, target);
        if current.position == last.position {
            stable += 1;
        } else {
            stable = 0;
        }
        last = current;
        if !turn && distance == 4 && stable >= 5 {
            return Ok(());
        }
        if turn
            && stable >= 3
            && from.x.abs_diff(target.x) != from.y.abs_diff(target.y)
            && seen.missiles.iter().skip(before).any(|&(a, b, id)| {
                id == 1 && a == current.position && b == client.world_spatial().actor_position
            })
        {
            let dir = heading(from, target);
            return require(
                facing(current)? == dir,
                (
                    "Orc Spearman expected facing victim",
                    dir,
                    target,
                    current,
                    seen,
                ),
            );
        }
    }
    Err(format!(
        "Orc Spearman expected {} at {:?}, saw {last:?} {seen:?}",
        if turn {
            "stationary shot toward victim"
        } else {
            "preferred distance four"
        },
        client.world_spatial().actor_position
    )
    .into())
}

async fn health(client: &mut DevClientSession) -> TestResult {
    let mut seen = Seen::start(client);
    for _ in 0..230 {
        seen.watch(client, TICK).await?;
        let v = client
            .actor_vitals()
            .ok_or("expected knight vitals, absent")?;
        let scaled = 100 * u64::from(v.health);
        let max = u64::from(v.max_health).max(1);
        if scaled.is_multiple_of(max) {
            continue;
        }
        let expected = scaled.div_ceil(max).min(100);
        let view = client
            .world_entities()
            .ok_or("expected player view, absent")?;
        let e = view
            .iter()
            .find(|e| e.entity.identity == *view.own_identity())
            .ok_or("expected player entity, absent")?;
        let actual = match e.detail {
            EntityDetail::Actor { health_percent, .. }
            | EntityDetail::ActorWithIcons { health_percent, .. } => health_percent,
            other => return Err(format!("expected player health, saw {other:?}").into()),
        };
        return require(
            u64::from(actual) == expected,
            (
                "knight health ceiling",
                v.health,
                max,
                expected,
                actual,
                seen,
            ),
        );
    }
    Err(format!(
        "expected fractional health after spearman damage, saw {:?} {seen:?}",
        client.actor_vitals()
    )
    .into())
}

async fn summon(
    client: &mut DevClientSession,
) -> TestResult<(WorldSpatialEntity, WorldSpatialEntity, Seen)> {
    let source = find(client, NECRO)?;
    let mut seen = Seen::start(client);
    for _ in 0..460 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                let caster = actor(client, source.entity)?;
                for e in &delta.value.enter {
                    if ["Ghoul", "Ghost", "Mummy"]
                        .iter()
                        .any(|name| creature_sweep::creature_named(e, name))
                        && range(tile(caster.position)?, tile(e.position)?) == 1
                    {
                        seen.watch(client, Duration::from_millis(300)).await?;
                        return Ok((caster, *e, seen));
                    }
                }
            }
        }
    }
    Err(format!("Necromancer expected adjacent Ghoul, Ghost or Mummy, saw {seen:?}").into())
}

// Creature::dropCorpse and utils_definitions.hpp. The browse result must
// contain the fluid on the ground separately from the monster's corpse.
async fn residues(steps: &mut Steps, c: &SeamClients<'_>, world: &BundleWorld) {
    let Some(mut client) = steps
        .check("splash-hunter", 40, async {
            character_prep::declare_seeded(
                ROW,
                "corridor knight, Mystic Blade, adjacent wild monsters",
                "observe each race's death on open ground",
            );
            let (accounts, characters) =
                character_prep::dedicated_slots(c, &[(1, "NODE_BOOT_G17_ACCOUNT")]).await?;
            let scope = SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*c
            };
            character_prep::prepare_build(&scope, 1, 1000, "p11-corridor-knight").await?;
            let sword = full_row_p11::WEAPON_ID;
            let mut hunter =
                character_prep::connect_world_with_items(&scope, 0xa3, &[(sword, 1)]).await?;
            use oteryn_protocol_oteryn::item_view::EquipmentSlot::RightHand;
            full_e2ef5::unequip(&mut hunter, &[RightHand]).await?;
            full_row_c02::equip(
                &mut hunter,
                provisioning::item_reference(&provisioning::item_index()?, sword)?,
                RightHand,
            )
            .await?;
            Ok(hunter)
        })
        .await
    else {
        return;
    };
    for (label, hit, residue, key, fluid, color) in [
        (
            "cockroach-death",
            "venom-hit",
            "venom-slime",
            "oteryn:creature.cockroach",
            6,
            Color::LightGreen,
        ),
        (
            "book-death",
            "ink-hit",
            "book-ink",
            "oteryn:creature.flying_book",
            18,
            Color::LightGrey,
        ),
        (
            "horror-death",
            "chocolate-hit",
            "horror-chocolate",
            "oteryn:creature.candy_horror",
            20,
            Color::LightGrey,
        ),
        (
            "nibblemaw-death",
            "candy-hit",
            "nibblemaw-candy",
            "oteryn:creature.nibblemaw",
            19,
            Color::DarkRed,
        ),
    ] {
        if let Some((dead, colors)) = steps
            .check(label, 30, async {
                let target = full_row_p05::spawn_beside(&mut client, world, key, ROW).await?;
                kill(&mut client, world, target).await
            })
            .await
        {
            steps
                .check(hit, 2, async { physical_colors(dead, &colors, color) })
                .await;
            steps
                .check(residue, 7, splash(&mut client, dead, fluid))
                .await;
        }
    }
    steps
        .check("flee-at-one-hp", 20, flee(&mut client, world))
        .await;
    steps
        .check("hunter-leaves", 75, async {
            for _ in 0..61 {
                client.service_liveness(Duration::from_secs(1)).await?;
            }
            harness_support::seed_logout(&mut client).await
        })
        .await;
}

// The Cockroach has one hit point and runHealth = 1. At equality it
// already flees. An unobstructed outward step increases Chebyshev range.
async fn flee(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let target =
        full_row_p05::spawn_beside(client, world, "oteryn:creature.cockroach", ROW).await?;
    let here = tile(client.world_spatial().actor_position)?;
    let start = tile(target.position)?;
    let blocked = visible_blocking_tiles(client);
    let outward: Vec<_> = [North, East, South, West]
        .into_iter()
        .filter_map(|dir| destination(world, start, dir))
        .filter(|p| {
            p.floor == start.floor
                && range(*p, here) > range(start, here)
                && !blocked.contains(p)
                && world
                    .base()
                    .tile(p.x, p.y, p.floor)
                    .is_some_and(|t| !t.protection_zone())
        })
        .collect();
    require(
        !outward.is_empty(),
        ("Cockroach expected free escape tile", here, start, &blocked),
    )?;
    let mut seen = Seen::start(client);
    for _ in 0..100 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                for e in delta
                    .value
                    .update
                    .iter()
                    .filter(|e| e.entity == target.entity)
                {
                    let p = tile(e.position)?;
                    if p != start {
                        return require(
                            outward.contains(&p),
                            (
                                "Cockroach expected first step away",
                                start,
                                here,
                                outward,
                                p,
                                seen,
                            ),
                        );
                    }
                }
            }
        }
    }
    Err(
        format!("Cockroach at {start:?} expected escape to {outward:?}, saw no movement {seen:?}")
            .into(),
    )
    let occupied = tile(first.world_spatial().actor_position).ok();
    for (label, dir) in [
        ("circle-north", North),
        ("circle-west", West),
        ("circle-south", South),
        ("circle-east", East),
    ] {
        steps
            .check(label, 9, async {
                first.service_liveness(TICK).await?;
                move_side(&mut last, world, home, dir, occupied).await?;
                check_turn(&mut first, id, home, dir).await
            })
            .await;
    }
    steps
        .check("previous-customer", 9, async {
            let name = full_row_a07::own_name(&last)?;
            let lines = npc_lookup::say_goodbye(&mut last, id).await?;
            let expected = format!("Good bye and enjoy your stay in Carlin, {name}");
            require(
                lines.contains(&expected),
                ("Guide Alexena farewell", expected, lines),
            )
        })
        .await;
    steps
        .check("turn-back", 3, check_turn(&mut first, id, home, West))
        .await;
    steps
        .check("engaged-stays-put", 8, stationary(&mut first, id, home))
        .await;
    steps
        .check("last-leaves", 8, harness_support::seed_logout(&mut last))
        .await;
    steps
        .check("first-leaves", 8, harness_support::seed_logout(&mut first))
        .await;
}

async fn greet(client: &mut DevClientSession, id: EntityRef) -> TestResult<Seen> {
    let mut seen = Seen::start(client);
    let payload = npc::encode_npc_talk_intent(&npc::NpcTalkIntent {
        npc_actor: id,
        text: "hi".into(),
    })
    .map_err(|e| format!("NPC greeting encoding {e:?}"))?;
    let reply = character_prep::command_unless_busy(
        client,
        npc::CAPABILITY_NPC_SERVICE_V1,
        npc::COMMAND_TYPE_NPC_TALK_INTENT,
        &payload,
    )
    .await?;
    let result = npc::decode_npc_intent_result(&reply.payload);
    require(
        result == Ok(npc::NpcIntentDisposition::Ok),
        ("NPC expected hi accepted", result),
    )?;
    let conversation = full_row_a05::conversation_after(client, reply.server_sequence).await?;
    for line in conversation.lines {
        seen.answered(line);
    }
    require(
        conversation.open == Some((id, npc::NpcConversationState::Open)),
        ("NPC expected open", id, conversation.open, &seen),
    )?;
    Ok(seen)
}

async fn move_side(
    client: &mut DevClientSession,
    world: &BundleWorld,
    home: TilePos,
    dir: StepDirection,
    occupied: Option<TilePos>,
) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let path = route_avoiding(
        world,
        from,
        |p| heading(home, p) == dir && range(home, p) <= 2 && p != home,
        |p| p.floor == home.floor && range(p, home) <= 4 && p != home && Some(p) != occupied,
    )
    .ok_or_else(|| {
        format!("Guide Alexena expected route {dir:?} of {home:?} from {from:?}, none")
    })?;
    full_row_c12::walk_exact_route(client, world, &path).await?;
    let p = tile(client.world_spatial().actor_position)?;
    require(
        p != home && heading(home, p) == dir && range(home, p) <= 2,
        ("Guide Alexena expected approach", home, dir, p),
    )
}

async fn check_turn(
    client: &mut DevClientSession,
    id: EntityRef,
    home: TilePos,
    dir: StepDirection,
) -> TestResult {
    let mut seen = Seen::start(client);
    seen.watch(client, Duration::from_millis(600)).await?;
    let current = actor(client, id)?;
    require(
        tile(current.position)? == home && facing(current)? == dir,
        ("NPC expected", home, dir, current, seen),
    )
}

async fn stationary(client: &mut DevClientSession, id: EntityRef, home: TilePos) -> TestResult {
    let mut seen = Seen::start(client);
    for _ in 0..50 {
        seen.watch(client, TICK).await?;
        let current = actor(client, id)?;
        require(
            tile(current.position)? == home,
            ("expected stationary NPC", home, current, &seen),
        )?;
    }
    Ok(())
}

const SPEAR: Site = site("Orc Spearman", Creature, 32738, 31248, 7, North);
const NECRO: Site = site("Necromancer", Creature, 32907, 31104, 3, North);

async fn combat(steps: &mut Steps, c: &SeamClients<'_>, world: &BundleWorld) {
    for (label, account, s) in [
        ("sheep-hunt", "NODE_BOOT_C10_ACCOUNT", SHEEP),
        ("spearman", "NODE_BOOT_P02_ACCOUNT", SPEAR),
        ("summoner", "NODE_BOOT_C17B_ACCOUNT", NECRO),
    ] {
        let Some(mut player) = steps
            .check(label, 30, async {
                let identity = character_prep::dedicated_character(c, account).await?;
                let (accounts, characters) = identity.replace_slot(c, 1)?;
                let scope = SeamClients {
                    accounts: &accounts,
                    characters: &characters,
                    ..*c
                };
                character_prep::declare_seeded(
                    ROW,
                    "level 100 knight",
                    "survive observing wild attacks",
                );
                character_prep::prepare_build(&scope, 1, 100, "knight").await?;
                visit(&scope, world, s).await
            })
            .await
        else {
            continue;
        };
        if s.0 == SHEEP.0 {
            if let Some((dead, colors)) = steps
                .check("sheep-death", 30, kill_sheep(&mut player, world))
                .await
            {
                steps
                    .check("blood-hit", 2, async {
                        physical_colors(dead, &colors, Color::Red)
                    })
                    .await;
                steps
                    .check("blood-full-splash", 7, splash(&mut player, dead, 5))
                    .await;
                if let Some((times, e, seen)) = steps
                    .check("sheep-replacement", 90, respawn(&mut player, dead.entity))
                    .await
                {
                    steps
                        .check("respawn-flashes", 2, async {
                            // Account for network sampling on both ends of each interval.
                            require(
                                times.len() == 4
                                    && times
                                        .windows(2)
                                        .all(|w| (w[1] - w[0]).abs_diff(1400) <= 200),
                                (
                                    "Sheep expected 3 effects 11 then spawn every 1400 ms",
                                    times,
                                    e,
                                    seen,
                                ),
                            )
                        })
                        .await;
                    steps
                        .check("respawn-north", 2, async {
                            require(facing(e)? == North, ("Sheep replacement expected North", e))
                        })
                        .await;
                }
            }
        } else if s.0 == SPEAR.0 {
            steps
                .check("keep-four-tiles", 17, ranged(&mut player, false))
                .await;
            steps
                .check("face-victim", 24, ranged(&mut player, true))
                .await;
            steps
                .check("living-health-ceiling", 26, health(&mut player))
                .await;
        } else if let Some((caster, child, seen)) =
            steps.check("summon-arrival", 50, summon(&mut player)).await
        {
            for (step, at, id) in [
                ("summoner-blue", caster.position, 13),
                ("child-teleport", child.position, 11),
            ] {
                steps
                    .check(step, 2, async {
                        let cue = seen::Cue::EffectAt(at, id);
                        require(
                            seen.missing(std::slice::from_ref(&cue)).is_empty(),
                            (caster, child, &cue, &seen),
                        )
                    })
                    .await;
            }
            steps
                .check("summon-sound", 2, async {
                    require(
                        seen.sounds.contains(&(child.position, 2060)),
                        ("expected summon sound 2060 at child", child, &seen),
                    )
                })
                .await;
        }
        steps
            .check(
                "leave-encounter",
                if s.0 == SHEEP.0 { 10 } else { 100 },
                async {
                    if s.0 != SHEEP.0 {
                        full_row_s15b::retreat_to_protection_zone(&mut player, world).await?;
                        for _ in 0..61 {
                            player.service_liveness(Duration::from_secs(1)).await?;
                        }
                    }
                    harness_support::seed_logout(&mut player).await
                },
            )
            .await;
    }
}

async fn kill_sheep(
    client: &mut DevClientSession,
    world: &BundleWorld,
) -> TestResult<(WorldSpatialEntity, Vec<Color>)> {
    let prey = find(client, SHEEP)?;
    kill(client, world, prey).await
}
async fn kill(
    client: &mut DevClientSession,
    world: &BundleWorld,
    prey: WorldSpatialEntity,
) -> TestResult<(WorldSpatialEntity, Vec<Color>)> {
    full_row_a17::walk_beside(client, world, tile(prey.position)?).await?;
    let mut colors = Vec::new();
    let mut last = actor(client, prey.entity)?;
    let mut seen = Seen::start(client);
    let attack = client
        .session_mut()
        .attack_target(Some(&prey.entity))
        .await?;
    require(
        attack.disposition == oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok,
        ("expected accepted attack", prey, attack),
    )?;

    for _ in 0..200 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in &events {
            if let SessionEvent::Presentation(delta) = event {
                for shown in &delta.value {
                    if let PresentationEventKind::ValueText {
                        target,
                        kind: PresentationValueKind::DamageDealt,
                        primary,
                        ..
                    } = shown.kind
                        && target == prey.entity
                    {
                        colors.push(primary.color);
                    }
                }
            }
        }
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                if let Some(e) = delta.value.update.iter().find(|e| e.entity == prey.entity) {
                    last = *e;
                }
                if delta
                    .value
                    .enter
                    .iter()
                    .any(|e| e.kind == EntityKind::Corpse && e.position == last.position)
                    && actor(client, prey.entity).is_err()
                {
                    return Ok((last, colors));
                }
            }
        }
    }
    Err(format!(
        "expected corpse for {prey:?} at {:?}, saw {last:?} {seen:?}",
        last.position
    )
    .into())
}

// Crystal src/game/game.cpp:7411-7440, physical hits use the target race.
fn physical_colors(dead: WorldSpatialEntity, colors: &[Color], expected: Color) -> TestResult {
    require(
        !colors.is_empty() && colors.iter().all(|&c| c == expected),
        ("physical damage expected color", dead, expected, colors),
    )
}

async fn splash(client: &mut DevClientSession, dead: WorldSpatialEntity, fluid: u32) -> TestResult {
    let p = dead.position;
    let entries = look_sweep::browse(
        client,
        oteryn_protocol_oteryn::item_view::WorldTilePosition {
            x: p.x,
            y: p.y,
            floor: p.floor,
        },
    )
    .await?;
    let splash = full_e2ef1::item_reference(&full_e2ef1::item_index()?, 2886)?;
    require(
        entries
            .iter()
            .any(|item| item.item_definition_ref == splash && item.sub_type == fluid),
        (
            "expected full splash 2886 with fluid",
            fluid,
            dead,
            splash,
            entries,
        ),
    )
}

// spawn_monster.cpp scheduleSpawn: 3 teleports, then placement, each 1400ms apart.
async fn respawn(
    client: &mut DevClientSession,
    old: EntityRef,
) -> TestResult<(Vec<u128>, WorldSpatialEntity, Seen)> {
    let mut seen = Seen::default();
    let start = tokio::time::Instant::now();
    let mut times = Vec::new();
    while start.elapsed() < Duration::from_secs(87) {
        client.service_liveness(Duration::from_millis(50)).await?;
        let events = client.take_events();
        let before = seen.effects.len();
        seen.note(&events);
        for &(at, id) in seen.effects.iter().skip(before) {
            if id == 11 && tile(at)? == SHEEP.2 {
                times.push(start.elapsed().as_millis());
            }
        }
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                for e in &delta.value.enter {
                    if e.entity != old
                        && creature_sweep::creature_named(e, "Sheep")
                        && tile(e.position)? == SHEEP.2
                    {
                        times.push(start.elapsed().as_millis());
                        return Ok((times, *e, seen));
                    }
                }
            }
        }
    }
    Err(format!(
        "Sheep expected three flashes then replacement at {:?}, saw {times:?} {seen:?}",
        SHEEP.2
    )
    .into())
}

async fn ranged(client: &mut DevClientSession, turn: bool) -> TestResult {
    let shooter = find(client, SPEAR)?;
    let mut seen = Seen::start(client);
    let mut last = shooter;
    let mut stable = 0;
    let samples = if turn { 210 } else { 140 };
    for _ in 0..samples {
        let before = seen.missiles.len();
        seen.watch(client, TICK).await?;
        let current = actor(client, shooter.entity)?;
        let from = tile(current.position)?;
        let target = tile(client.world_spatial().actor_position)?;
        let distance = range(from, target);
        if current.position == last.position {
            stable += 1;
        } else {
            stable = 0;
        }
        last = current;
        if !turn && distance == 4 && stable >= 5 {
            return Ok(());
        }
        if turn
            && stable >= 3
            && from.x.abs_diff(target.x) != from.y.abs_diff(target.y)
            && seen.missiles.iter().skip(before).any(|&(a, b, id)| {
                id == 1 && a == current.position && b == client.world_spatial().actor_position
            })
        {
            let dir = heading(from, target);
            return require(
                facing(current)? == dir,
                (
                    "Orc Spearman expected facing victim",
                    dir,
                    target,
                    current,
                    seen,
                ),
            );
        }
    }
    Err(format!(
        "Orc Spearman expected {} at {:?}, saw {last:?} {seen:?}",
        if turn {
            "stationary shot toward victim"
        } else {
            "preferred distance four"
        },
        client.world_spatial().actor_position
    )
    .into())
}

async fn health(client: &mut DevClientSession) -> TestResult {
    let mut seen = Seen::start(client);
    for _ in 0..230 {
        seen.watch(client, TICK).await?;
        let v = client
            .actor_vitals()
            .ok_or("expected knight vitals, absent")?;
        let scaled = 100 * u64::from(v.health);
        let max = u64::from(v.max_health).max(1);
        if scaled.is_multiple_of(max) {
            continue;
        }
        let expected = scaled.div_ceil(max).min(100);
        let view = client
            .world_entities()
            .ok_or("expected player view, absent")?;
        let e = view
            .iter()
            .find(|e| e.entity.identity == *view.own_identity())
            .ok_or("expected player entity, absent")?;
        let actual = match e.detail {
            EntityDetail::Actor { health_percent, .. }
            | EntityDetail::ActorWithIcons { health_percent, .. } => health_percent,
            other => return Err(format!("expected player health, saw {other:?}").into()),
        };
        return require(
            u64::from(actual) == expected,
            (
                "knight health ceiling",
                v.health,
                max,
                expected,
                actual,
                seen,
            ),
        );
    }
    Err(format!(
        "expected fractional health after spearman damage, saw {:?} {seen:?}",
        client.actor_vitals()
    )
    .into())
}

async fn summon(
    client: &mut DevClientSession,
) -> TestResult<(WorldSpatialEntity, WorldSpatialEntity, Seen)> {
    let source = find(client, NECRO)?;
    let mut seen = Seen::start(client);
    for _ in 0..460 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                let caster = actor(client, source.entity)?;
                for e in &delta.value.enter {
                    if ["Ghoul", "Ghost", "Mummy"]
                        .iter()
                        .any(|name| creature_sweep::creature_named(e, name))
                        && range(tile(caster.position)?, tile(e.position)?) == 1
                    {
                        seen.watch(client, Duration::from_millis(300)).await?;
                        return Ok((caster, *e, seen));
                    }
                }
            }
        }
    }
    Err(format!("Necromancer expected adjacent Ghoul, Ghost or Mummy, saw {seen:?}").into())
}

// Creature::dropCorpse and utils_definitions.hpp. The browse result must
// contain the fluid on the ground separately from the monster's corpse.
async fn residues(steps: &mut Steps, c: &SeamClients<'_>, world: &BundleWorld) {
    let Some(mut client) = steps
        .check("splash-hunter", 40, async {
            character_prep::declare_seeded(
                ROW,
                "corridor knight, Mystic Blade, adjacent wild monsters",
                "observe each race's death on open ground",
            );
            let (accounts, characters) =
                character_prep::dedicated_slots(c, &[(1, "NODE_BOOT_G17_ACCOUNT")]).await?;
            let scope = SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*c
            };
            character_prep::prepare_build(&scope, 1, 1000, "p11-corridor-knight").await?;
            let sword = full_row_p11::WEAPON_ID;
            let mut hunter =
                character_prep::connect_world_with_items(&scope, 0xa3, &[(sword, 1)]).await?;
            use oteryn_protocol_oteryn::item_view::EquipmentSlot::RightHand;
            full_e2ef5::unequip(&mut hunter, &[RightHand]).await?;
            full_row_c02::equip(
                &mut hunter,
                full_e2ef1::item_reference(&full_e2ef1::item_index()?, sword)?,
                RightHand,
            )
            .await?;
            Ok(hunter)
        })
        .await
    else {
        return;
    };
    for (label, hit, residue, key, fluid, color) in [
        (
            "cockroach-death",
            "venom-hit",
            "venom-slime",
            "oteryn:creature.cockroach",
            6,
            Color::LightGreen,
        ),
        (
            "book-death",
            "ink-hit",
            "book-ink",
            "oteryn:creature.flying_book",
            18,
            Color::LightGrey,
        ),
        (
            "horror-death",
            "chocolate-hit",
            "horror-chocolate",
            "oteryn:creature.candy_horror",
            20,
            Color::LightGrey,
        ),
        (
            "nibblemaw-death",
            "candy-hit",
            "nibblemaw-candy",
            "oteryn:creature.nibblemaw",
            19,
            Color::DarkRed,
        ),
    ] {
        if let Some((dead, colors)) = steps
            .check(label, 30, async {
                let target = full_row_p05::spawn_beside(&mut client, world, key, ROW).await?;
                kill(&mut client, world, target).await
            })
            .await
        {
            steps
                .check(hit, 2, async { physical_colors(dead, &colors, color) })
                .await;
            steps
                .check(residue, 7, splash(&mut client, dead, fluid))
                .await;
        }
    }
    steps
        .check("flee-at-one-hp", 20, flee(&mut client, world))
        .await;
    steps
        .check("hunter-leaves", 75, async {
            for _ in 0..61 {
                client.service_liveness(Duration::from_secs(1)).await?;
            }
            harness_support::seed_logout(&mut client).await
        })
        .await;
}

// The Cockroach has one hit point and runHealth = 1. At equality it
// already flees. An unobstructed outward step increases Chebyshev range.
async fn flee(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let target =
        full_row_p05::spawn_beside(client, world, "oteryn:creature.cockroach", ROW).await?;
    let here = tile(client.world_spatial().actor_position)?;
    let start = tile(target.position)?;
    let blocked = visible_blocking_tiles(client);
    let outward: Vec<_> = [North, East, South, West]
        .into_iter()
        .filter_map(|dir| destination(world, start, dir))
        .filter(|p| {
            p.floor == start.floor
                && range(*p, here) > range(start, here)
                && !blocked.contains(p)
                && world
                    .base()
                    .tile(p.x, p.y, p.floor)
                    .is_some_and(|t| !t.protection_zone())
        })
        .collect();
    require(
        !outward.is_empty(),
        ("Cockroach expected free escape tile", here, start, &blocked),
    )?;
    let mut seen = Seen::start(client);
    for _ in 0..100 {
        client.service_liveness(TICK).await?;
        let events = client.take_events();
        seen.note(&events);
        for event in events {
            if let SessionEvent::WorldSpatialEntities(delta) = event {
                for e in delta
                    .value
                    .update
                    .iter()
                    .filter(|e| e.entity == target.entity)
                {
                    let p = tile(e.position)?;
                    if p != start {
                        return require(
                            outward.contains(&p),
                            (
                                "Cockroach expected first step away",
                                start,
                                here,
                                outward,
                                p,
                                seen,
                            ),
                        );
                    }
                }
            }
        }
    }
    Err(
        format!("Cockroach at {start:?} expected escape to {outward:?}, saw no movement {seen:?}")
            .into(),
    )
}
