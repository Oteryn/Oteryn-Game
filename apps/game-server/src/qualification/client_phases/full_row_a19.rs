//! A19: refused pushes, a ladder in its cooldown, tools on holes, floor changes and a new walk.

use super::full_row_a17::{Steps, require, walk_beside, within};
use super::full_row_a18::{in_view, place, position_of, protected, reachable, slay, walk_to};
use super::town_actions::{CARDINAL_STEPS, TownAction, offset};
use super::*;
use crate::map::view::MapFacts;
use oteryn_dev_client::client_runtime::target_move::{self, WalkDisposition};
use oteryn_dev_client::{DevClientSession, EntityKind, EntityRef};
use oteryn_protocol_oteryn::{
    creature_push::{
        CAPABILITY_CREATURE_PUSH_V1, COMMAND_TYPE_CREATURE_PUSH_INTENT, CreaturePushIntent,
        encode_creature_push_intent,
    },
    world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
};
use std::{collections::BTreeMap, num::NonZeroU32};

const ROW: &str = "A19.full";
const MOVER: usize = 1;
const WATCHER: usize = 0;
const ROPE: u32 = 3003;
const SHOVEL: u32 = 3457;
const PILE: u16 = 593;
const TOWN_FLOOR: i8 = -7;
/// An opened pile closes again after 70 seconds.
const PILE_CLOSED: Duration = Duration::from_secs(90);
const PUSHABLE: &str = "oteryn:creature.rat";
const IMMOVABLE: &str = "oteryn:creature.carrion_worm";
// Push answers of the wire result.
pub(super) const MOVED: u8 = 1;
const NOT_MOVABLE: u8 = 2;
const PUSH_BUSY: u8 = 3;
const NOT_POSSIBLE: u8 = 4;
pub(super) const NOT_ENOUGH_ROOM: u8 = 5;
const OUT_OF_REACH: u8 = 6;
const EXHAUSTED: u8 = 7;
const CREATURE_STEPS: &[&str] = &[
    "push-creature-into-wall",
    "push-creature-too-far",
    "push-immovable-creature",
];
const FLOOR_STEPS: &[&str] = &[
    "floor-change-seen-above",
    "ladder-stale-placement",
    "ladder-landing-seen-above",
    "ladder-in-cooldown",
    "floor-change-seen-below",
    "rope-empty-hole",
];
const OTHER_STEPS: &[&str] = &[
    "push-self",
    "push-npc",
    "push-player-into-wall",
    "push-in-cooldown",
    "push-out-of-protection",
    "stairs-landing-seen",
    "autowalk-new-order",
    "shovel-hole-landing",
];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A19");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("refused-pushes-floor-changes-new-walk");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let ready = steps
        .check("walkers-online", 240, async {
            let (mover, watcher) = walkers(clients).await?;
            Ok((mover, watcher, full_e2ef7::qualification_world(clients)?))
        })
        .await;
    let Some((mut mover, mut watcher, world)) = ready else {
        steps.blocked(OTHER_STEPS, "walkers-online");
        steps.blocked(CREATURE_STEPS, "walkers-online");
        steps.blocked(FLOOR_STEPS, "walkers-online");
        return;
    };
    let (mover, watcher) = (&mut mover, &mut watcher);
    steps
        .check(
            "autowalk-new-order",
            60,
            full_e2ef4::keep_alive(watcher, new_order(mover, world)),
        )
        .await;
    steps
        .check(
            "push-self",
            30,
            full_e2ef4::keep_alive(watcher, push_self(mover, world)),
        )
        .await;
    player_pushes(steps, world, mover, watcher).await;
    floors(steps, world, mover, watcher).await;
    steps
        .check("stairs-landing-seen", 120, stairs(world, mover, watcher))
        .await;
    creatures(steps, world, mover, watcher).await;
    steps
        .check(
            "push-npc",
            120,
            full_e2ef4::keep_alive(watcher, push_npc(mover, world)),
        )
        .await;
    // Last, because the way back out of the hole is not part of the row.
    steps
        .check(
            "shovel-hole-landing",
            280,
            full_e2ef4::keep_alive(watcher, dig(mover, world)),
        )
        .await;
    steps
        .check("walkers-logout", 300, async {
            full_e2ef4::keep_alive(watcher, leave(mover, world)).await?;
            leave(watcher, world).await
        })
        .await;
}

async fn walkers(clients: &SeamClients<'_>) -> TestResult<(DevClientSession, DevClientSession)> {
    let (accounts, characters) = character_prep::dedicated_slots(
        clients,
        &[
            (MOVER, "NODE_BOOT_M01_WALKER_ACCOUNT"),
            (WATCHER, "NODE_BOOT_C03_CLIENT_ACCOUNT"),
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
        "two level 100 knights, one with a rope and a shovel, and two placed monsters",
        "the refusals need exact neighbours and tools, not the way to them",
    );
    character_prep::prepare_build(clients, MOVER, 100, "knight").await?;
    character_prep::prepare_build(clients, WATCHER, 100, "knight").await?;
    let mut supplied = connect_character(clients, 0xbb, MOVER).await?;
    character_prep::grant_items(&supplied, &[(ROPE, 1), (SHOVEL, 1)]).await?;
    harness_support::seed_logout(&mut supplied).await?;
    drop(supplied);
    wait_character_released(clients, MOVER).await?;
    let mut mover = connect_character(clients, 0xbc, MOVER).await?;
    let watcher =
        full_e2ef4::keep_alive(&mut mover, connect_character(clients, 0xbd, WATCHER)).await?;
    Ok((mover, watcher))
}

/// Walk home where a way is known, so that no creature holds the logout back.
async fn leave(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let here = here(client)?;
    if let Some(home) =
        town_actions::town_action_route(world, here, |at| protected(world, at), true)
    {
        town_actions::walk_town_actions(client, world, &home).await?;
    }
    full_row_p05::logout_after_combat(client).await
}

fn here(client: &DevClientSession) -> TestResult<TilePos> {
    tile(client.world_spatial().actor_position)
}

fn wire(at: TilePos) -> ActorPosition {
    ActorPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

pub(super) fn around(at: TilePos) -> impl Iterator<Item = TilePos> {
    (-1..=1)
        .flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)))
        .filter(|side| *side != (0, 0))
        .filter_map(move |(dx, dy)| offset(at, dx, dy))
}

/// A tile of the map that no character can enter: no door, stair or teleport.
fn wall(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| !tile.walkable())
        && !world.enterable(at)
        && !world.facts().house_tile(at)
        && !world.floors().contains(at)
        && world.floors().teleport(at).is_none()
        && world.qualification_door_to_open(at).is_none()
}

pub(super) fn plain(world: &BundleWorld, at: TilePos) -> bool {
    world.enterable(at) && !world.floors().contains(at) && world.floors().teleport(at).is_none()
}

/// Push `target` and return the server's answer. A busy owner is asked again.
pub(super) async fn push(
    client: &mut DevClientSession,
    target: EntityRef,
    to: TilePos,
) -> TestResult<u8> {
    let payload = encode_creature_push_intent(&CreaturePushIntent {
        target,
        destination: wire(to),
    })
    .map_err(|error| format!("push encoding: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let reply = client
            .session_mut()
            .settled_reply(
                CAPABILITY_CREATURE_PUSH_V1,
                COMMAND_TYPE_CREATURE_PUSH_INTENT,
                &payload,
            )
            .await?;
        match reply.payload.as_slice() {
            &[8, answer]
                if reply.status == CommandStatus::Accepted
                    && (answer != PUSH_BUSY || tokio::time::Instant::now() >= deadline) =>
            {
                return Ok(answer);
            }
            [8, PUSH_BUSY] if reply.status == CommandStatus::Accepted => {}
            _ => return Err(format!("push answer {reply:?}").into()),
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

/// The actor stays on `at` for a second, longer than a delayed push needs.
async fn stays(client: &mut DevClientSession, at: TilePos) -> TestResult {
    let until = tokio::time::Instant::now() + Duration::from_millis(1200);
    while tokio::time::Instant::now() < until {
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
        require(here(client)? == at, here(client)?)?;
    }
    Ok(())
}

async fn arrives(client: &mut DevClientSession, at: TilePos) -> TestResult {
    character_prep::await_state(client, "own floor or tile", |client, _| {
        (here(client).ok() == Some(at)).then_some(())
    })
    .await
}

/// `client` is shown `entity` on `at`.
async fn sees(client: &mut DevClientSession, entity: EntityRef, at: TilePos) -> TestResult {
    character_prep::await_state(client, "watched actor's tile", |client, _| {
        (position_of(client, entity) == Some(at)).then_some(())
    })
    .await
}

/// `client` is no longer shown `entity` on `floor`.
async fn sees_leave(client: &mut DevClientSession, entity: EntityRef, floor: i8) -> TestResult {
    character_prep::await_state(client, "watched actor's departure", |client, _| {
        position_of(client, entity)
            .is_none_or(|at| at.floor != floor)
            .then_some(())
    })
    .await
}

async fn order(client: &mut DevClientSession, to: TilePos) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let answer = target_move::send(client.session_mut(), wire(to)).await?;
        if answer.disposition == Some(WalkDisposition::Accepted) {
            return Ok(());
        }
        // A busy server leaves the order out or rejects it, and changes nothing.
        require(
            answer.disposition != Some(WalkDisposition::NoPath)
                && tokio::time::Instant::now() < deadline,
            answer,
        )?;
        client.service_liveness(Duration::from_millis(100)).await?;
    }
}

/// A second order replaces the walk that is under way: the actor turns back to where it began.
async fn new_order(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let start = here(client)?;
    let blocked = visible_blocking_tiles(client);
    let far = reachable(world, start)
        .into_iter()
        .filter(|at| within(*at, start, 7) && plain(world, *at) && !blocked.contains(at))
        .find(|&goal| {
            route(world, start, |at| at == goal).is_some_and(|path| (7..=10).contains(&path.len()))
        })
        .ok_or("no tile seven steps away")?;
    order(client, far).await?;
    character_prep::await_state(client, "first step of the walk", |client, _| {
        (here(client).ok() != Some(start)).then_some(())
    })
    .await?;
    require(here(client)? != far, "the first walk ended too early")?;
    order(client, start).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while here(client)? != start {
        require(
            here(client)? != far && tokio::time::Instant::now() < deadline,
            here(client)?,
        )?;
        client.service_liveness(Duration::from_millis(25)).await?;
        client.take_events();
    }
    // The first order must not go on after the second one ended.
    stays(client, start).await
}

async fn push_self(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let at = here(client)?;
    let to = around(at)
        .find(|&to| plain(world, to))
        .ok_or("no free neighbour")?;
    let own = full_row_a07::own_actor(client)?;
    let answer = push(client, own, to).await?;
    require(answer == NOT_POSSIBLE, answer)?;
    stays(client, at).await
}

struct Lane {
    stand: TilePos,
    target: TilePos,
    to: TilePos,
}

/// The nearest target tile with a wanted neighbour and a stand beside it.
fn lane(
    world: &BundleWorld,
    from: TilePos,
    target: impl Fn(TilePos) -> bool,
    to: impl Fn(TilePos, TilePos) -> bool,
) -> TestResult<Lane> {
    let order = reachable(world, from);
    let near_town: std::collections::BTreeSet<_> = order.iter().copied().collect();
    order
        .iter()
        .copied()
        // The mover still stands on `from` when the target tile is taken.
        .filter(|&at| at != from && plain(world, at) && target(at))
        .find_map(|at| {
            let to = around(at).find(|&next| to(at, next))?;
            let stand = around(at).find(|&next| {
                next != to
                    && within(next, to, 2)
                    && plain(world, next)
                    && near_town.contains(&next)
                    && protected(world, next) == protected(world, at)
            })?;
            Some(Lane {
                stand,
                target: at,
                to,
            })
        })
        .ok_or_else(|| "no push lane near the town".into())
}

/// Both walk to the lane, and the mover sees the watcher on the target tile.
async fn take_places(
    world: &BundleWorld,
    mover: &mut DevClientSession,
    watcher: &mut DevClientSession,
    lane: &Lane,
) -> TestResult<EntityRef> {
    full_e2ef4::keep_alive(mover, walk_to(watcher, world, lane.target)).await?;
    full_e2ef4::keep_alive(watcher, walk_to(mover, world, lane.stand)).await?;
    let target = full_row_a07::own_actor(watcher)?;
    sees(mover, target, lane.target).await?;
    Ok(target)
}

async fn player_pushes(
    steps: &mut Steps,
    world: &BundleWorld,
    mover: &mut DevClientSession,
    watcher: &mut DevClientSession,
) {
    steps
        .check("push-player-into-wall", 90, async {
            let lane = lane(
                world,
                here(mover)?,
                // A wall has no zone of its own, and out of a zone nobody is pushed.
                |at| !protected(world, at),
                |_, to| wall(world, to),
            )?;
            let target = take_places(world, mover, watcher, &lane).await?;
            let answer = full_e2ef4::keep_alive(watcher, push(mover, target, lane.to)).await?;
            require(answer == NOT_ENOUGH_ROOM, answer)?;
            stays(watcher, lane.target).await
        })
        .await;
    steps
        .check("push-in-cooldown", 90, async {
            let lane = lane(
                world,
                here(mover)?,
                |at| protected(world, at),
                |_, to| plain(world, to) && protected(world, to),
            )?;
            let target = take_places(world, mover, watcher, &lane).await?;
            let (first, second) = full_e2ef4::keep_alive(watcher, async {
                let first = push(mover, target, lane.to).await?;
                Ok((first, push(mover, target, lane.target).await?))
            })
            .await?;
            require((first, second) == (MOVED, EXHAUSTED), (first, second))?;
            arrives(watcher, lane.to).await?;
            stays(watcher, lane.to).await
        })
        .await;
    steps
        .check("push-out-of-protection", 90, async {
            let lane = lane(
                world,
                here(mover)?,
                |at| protected(world, at),
                |_, to| plain(world, to) && !protected(world, to),
            )?;
            let target = take_places(world, mover, watcher, &lane).await?;
            let answer = full_e2ef4::keep_alive(watcher, push(mover, target, lane.to)).await?;
            require(answer == NOT_POSSIBLE, answer)?;
            stays(watcher, lane.target).await
        })
        .await;
}

async fn push_npc(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let homes: std::collections::BTreeSet<_> = metadata
        .npcs
        .npcs
        .iter()
        .flat_map(|npc| &npc.placements)
        .map(|home| (home.x, home.y, home.floor))
        .collect();
    let blocked = visible_blocking_tiles(client);
    let path = route_avoiding(
        world,
        here(client)?,
        |at| around(at).any(|side| homes.contains(&(side.x, side.y, side.floor))),
        |at| !blocked.contains(&at),
    )
    .ok_or("no NPC within a town walk")?;
    walk(client, world, &path).await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    loop {
        let stand = here(client)?;
        let occupied = visible_blocking_tiles(client);
        let mut npcs: Vec<_> = client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.iter())
            .filter(|entry| entry.kind == EntityKind::Npc)
            .filter_map(|entry| Some((entry.entity, tile(entry.position).ok()?)))
            .filter(|(_, at)| in_view(stand, *at))
            .collect();
        npcs.sort_by_key(|(_, at)| at.x.abs_diff(stand.x).max(at.y.abs_diff(stand.y)));
        let beside = npcs.iter().find_map(|&(npc, at)| {
            let to = around(at)
                .find(|to| *to != stand && plain(world, *to) && !occupied.contains(to))?;
            within(at, stand, 1).then_some((npc, to))
        });
        if let Some((npc, to)) = beside {
            let answer = push(client, npc, to).await?;
            require(answer == NOT_ENOUGH_ROOM, answer)?;
            return require(position_of(client, npc) != Some(to), "the NPC moved");
        }
        require(tokio::time::Instant::now() < deadline, &npcs)?;
        // An NPC wanders: follow the nearest one.
        if let Some(&(_, at)) = npcs.first()
            && !within(at, stand, 1)
        {
            let followed = walk_beside(client, world, at).await;
            evidence(&format!("A19 npc followed={followed:?}"));
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    }
}

async fn creatures(
    steps: &mut Steps,
    world: &BundleWorld,
    mover: &mut DevClientSession,
    watcher: &mut DevClientSession,
) {
    let placed = steps
        .check(
            "pushed-creature-placed",
            60,
            full_e2ef4::keep_alive(watcher, async {
                let lane = lane(
                    world,
                    here(mover)?,
                    |at| !protected(world, at),
                    |at, to| wall(world, to) && protected(world, to) == protected(world, at),
                )?;
                walk_to(mover, world, lane.stand).await?;
                place(mover, PUSHABLE, lane.target).await
            }),
        )
        .await;
    let Some(rat) = placed else {
        steps.blocked(CREATURE_STEPS, "pushed-creature-placed");
        return;
    };
    steps
        .check(
            "push-creature-too-far",
            30,
            full_e2ef4::keep_alive(watcher, async {
                let at = position_of(mover, rat).ok_or("the rat is gone")?;
                // Four tiles off is no neighbour, wherever the rat walks meanwhile.
                let to = offset(at, 4, 0).ok_or("map edge")?;
                let answer = push(mover, rat, to).await?;
                require(answer == OUT_OF_REACH, answer)
            }),
        )
        .await;
    steps
        .check(
            "push-creature-into-wall",
            60,
            full_e2ef4::keep_alive(watcher, into_wall(mover, world, rat)),
        )
        .await;
    steps
        .check(
            "push-immovable-creature",
            60,
            full_e2ef4::keep_alive(watcher, async {
                let stand = here(mover)?;
                let occupied = visible_blocking_tiles(mover);
                let at = around(stand)
                    .find(|at| {
                        plain(world, *at) && !protected(world, *at) && !occupied.contains(at)
                    })
                    .ok_or("no free tile beside the mover")?;
                let worm = place(mover, IMMOVABLE, at).await?;
                let from = position_of(mover, worm).ok_or("the worm is gone")?;
                let to = around(from)
                    .find(|to| *to != stand && plain(world, *to))
                    .ok_or("no free tile beside the worm")?;
                let answer = push(mover, worm, to).await?;
                require(answer == NOT_MOVABLE, answer)?;
                slay(mover, world, worm).await
            }),
        )
        .await;
    // Nobody checks this kill; it keeps the rat away from the later steps.
    let cleared = full_e2ef4::keep_alive(watcher, slay(mover, world, rat)).await;
    evidence(&format!("A19 rat cleared={cleared:?}"));
}

/// The rat walks on by itself, also during the push delay. Push it whenever it stands between the
/// character and a wall, until one push is decided by that wall.
async fn into_wall(
    client: &mut DevClientSession,
    world: &BundleWorld,
    rat: EntityRef,
) -> TestResult {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(50);
    let mut answers = Vec::new();
    loop {
        let stand = here(client)?;
        let at = position_of(client, rat).ok_or("the rat is gone")?;
        let solid =
            around(at).find(|&to| wall(world, to) && protected(world, to) == protected(world, at));
        if within(at, stand, 1)
            && let Some(to) = solid
        {
            let answer = push(client, rat, to).await?;
            require(
                position_of(client, rat) != Some(to),
                "the rat is in the wall",
            )?;
            if answer == NOT_ENOUGH_ROOM {
                return Ok(());
            }
            // Only a rat that left its tile meanwhile is answered differently.
            require(matches!(answer, NOT_POSSIBLE | OUT_OF_REACH), answer)?;
            answers.push(answer);
        } else if !within(at, stand, 1) {
            let followed = walk_beside(client, world, at).await;
            evidence(&format!("A19 rat followed={followed:?}"));
        }
        require(tokio::time::Instant::now() < deadline, &answers)?;
        client.service_liveness(Duration::from_millis(200)).await?;
    }
}

/// A sewer grate of the town with the ladder under it.
struct Shaft {
    stand: TilePos,
    grate: TilePos,
    below: TilePos,
    above: TilePos,
    down: TownAction,
    up: TownAction,
}

fn shaft(world: &BundleWorld, from: TilePos) -> TestResult<Shaft> {
    reachable(world, from)
        .into_iter()
        .filter(|&at| plain(world, at))
        .find_map(|stand| {
            let grate =
                around(stand).find(|&at| town_actions::sewer_descent(world, at).is_some())?;
            let (below, down) = town_actions::sewer_descent(world, grate)?;
            let (above, up) = town_actions::ladder_ascent(world, below)?;
            (above != stand).then_some(Shaft {
                stand,
                grate,
                below,
                above,
                down,
                up,
            })
        })
        .ok_or_else(|| "no sewer grate with a ladder near the town".into())
}

fn placement(world: &BundleWorld, action: TownAction) -> TestResult<(Vec<u8>, TilePos, u8)> {
    let TownAction::ChangeFloor { key, .. } = action else {
        return Err("not a floor change".into());
    };
    let (at, ordinal) = crate::map::view::placement_of(key).ok_or("placement of a floor change")?;
    let mut bytes = world.base().digest().to_vec();
    bytes.extend_from_slice(&key.to_be_bytes());
    Ok((bytes, at, ordinal))
}

/// Walk to a free tile near `at` that no step of the shaft uses.
async fn stand_aside(
    client: &mut DevClientSession,
    world: &BundleWorld,
    shaft: &Shaft,
    at: TilePos,
) -> TestResult {
    let blocked = visible_blocking_tiles(client);
    let used = [shaft.stand, shaft.grate, shaft.below, shaft.above];
    let path = route_avoiding(
        world,
        here(client)?,
        |to| {
            within(to, at, 4)
                && !used.contains(&to)
                && plain(world, to)
                // One step more, so the ladder's side landings stay free too.
                && !within(to, shaft.above, 1)
                && !within(to, shaft.below, 1)
        },
        |to| to.floor == at.floor && !blocked.contains(&to),
    )
    .ok_or("no tile aside of the ladder")?;
    walk(client, world, &path).await
}

async fn floors(
    steps: &mut Steps,
    world: &BundleWorld,
    mover: &mut DevClientSession,
    watcher: &mut DevClientSession,
) {
    let ready = steps
        .check("watcher-beside-grate", 120, async {
            let shaft = shaft(world, here(mover)?)?;
            full_e2ef4::keep_alive(mover, stand_aside(watcher, world, &shaft, shaft.grate)).await?;
            full_e2ef4::keep_alive(watcher, walk_to(mover, world, shaft.stand)).await?;
            let actor = full_row_a07::own_actor(mover)?;
            sees(watcher, actor, shaft.stand).await?;
            Ok((shaft, actor))
        })
        .await;
    let Some((shaft, actor)) = ready else {
        steps.blocked(FLOOR_STEPS, "watcher-beside-grate");
        return;
    };
    steps
        .check(
            "rope-empty-hole",
            40,
            full_e2ef4::keep_alive(watcher, rope(mover, world, &shaft)),
        )
        .await;
    steps
        .check("floor-change-seen-above", 60, async {
            full_e2ef4::keep_alive(
                watcher,
                town_actions::use_town_action(mover, world, shaft.down),
            )
            .await?;
            require(here(mover)? == shaft.below, here(mover)?)?;
            sees_leave(watcher, actor, shaft.stand.floor).await
        })
        .await;
    steps
        .check(
            "ladder-stale-placement",
            30,
            full_e2ef4::keep_alive(watcher, async {
                let (ladder, at, ordinal) = placement(world, shaft.up)?;
                let (_, revision) = town_actions::observed_object(mover, world, at, ordinal)?;
                let answer = mover.use_object(&ladder, revision + 1).await?.disposition;
                require(answer == UseDisposition::StaleState, answer)?;
                stays(mover, shaft.below).await
            }),
        )
        .await;
    steps
        .check("ladder-landing-seen-above", 60, async {
            full_e2ef4::keep_alive(
                watcher,
                town_actions::use_town_action(mover, world, shaft.up),
            )
            .await?;
            require(here(mover)? == shaft.above, here(mover)?)?;
            sees(watcher, actor, shaft.above).await
        })
        .await;
    steps
        .check(
            "ladder-in-cooldown",
            120,
            full_e2ef4::keep_alive(watcher, ladder_cooldown(mover, world, &shaft)),
        )
        .await;
    steps
        .check("floor-change-seen-below", 180, async {
            // The watcher goes down first and waits aside of the ladder.
            full_e2ef4::keep_alive(mover, async {
                walk_to(watcher, world, shaft.stand).await?;
                town_actions::use_town_action(watcher, world, shaft.down).await?;
                stand_aside(watcher, world, &shaft, shaft.below).await
            })
            .await?;
            full_e2ef4::keep_alive(watcher, async {
                walk_to(mover, world, shaft.stand).await?;
                town_actions::use_town_action(mover, world, shaft.down).await
            })
            .await?;
            sees(watcher, actor, shaft.below).await?;
            full_e2ef4::keep_alive(
                watcher,
                town_actions::use_town_action(mover, world, shaft.up),
            )
            .await?;
            sees_leave(watcher, actor, shaft.below.floor).await?;
            // Out of the ladder's exit, so that the watcher can follow.
            full_e2ef4::keep_alive(watcher, stand_aside(mover, world, &shaft, shaft.grate)).await?;
            full_e2ef4::keep_alive(mover, async {
                walk_to(watcher, world, shaft.below).await?;
                town_actions::use_town_action(watcher, world, shaft.up).await?;
                Ok(())
            })
            .await
        })
        .await;
}

async fn rope(client: &mut DevClientSession, world: &BundleWorld, shaft: &Shaft) -> TestResult {
    let reference = provisioning::item_reference(&provisioning::item_index()?, ROPE)?;
    let (bytes, at, ordinal) = placement(world, shaft.down)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
    loop {
        let (_, revision) = town_actions::observed_object(client, world, at, ordinal)?;
        let answer = use_on_map(client, reference, bytes.clone(), revision).await?;
        // A creature or an item that lies under the grate just now is pulled up instead, and the
        // pause between two tool uses is no answer about the hole.
        if answer == UseDisposition::NotPossible {
            break;
        }
        require(
            matches!(
                answer,
                UseDisposition::Committed | UseDisposition::Exhausted | UseDisposition::Rejected
            ) && tokio::time::Instant::now() < deadline,
            answer,
        )?;
        client.service_liveness(Duration::from_millis(1100)).await?;
    }
    stays(client, shaft.stand).await?;
    require(
        full_row_m08::inventory_item(client, reference).is_some(),
        "the rope is gone",
    )
}

async fn use_on_map(
    client: &mut DevClientSession,
    tool: NonZeroU32,
    placement: Vec<u8>,
    revision: u64,
) -> TestResult<UseDisposition> {
    let tool = full_row_m08::inventory_item(client, tool).ok_or("tool missing")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(tool.handle),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(
            oteryn_protocol_oteryn::world_object::WorldObjectTarget {
                placement,
                expected_revision: revision,
            },
        )),
        use_with_position: None,
    })
    .map_err(|error| format!("tool intent: {error:?}"))?;
    Ok(full_e2ef3::use_unless_busy(client, &payload).await?.1)
}

/// Any use of a world object starts the 200 ms pause between two of them, a stale one too. It
/// writes nothing, so the ladder is used again well within the pause. A slow reply can still
/// outlast it; the ladder then works, and it starts over.
async fn ladder_cooldown(
    client: &mut DevClientSession,
    world: &BundleWorld,
    shaft: &Shaft,
) -> TestResult {
    let (grate, grate_at, grate_ordinal) = placement(world, shaft.down)?;
    let (ladder, at, ordinal) = placement(world, shaft.up)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(100);
    let mut answers = Vec::new();
    loop {
        require(tokio::time::Instant::now() < deadline, &answers)?;
        walk_to(client, world, shaft.stand).await?;
        let (_, open) = town_actions::observed_object(client, world, grate_at, grate_ordinal)?;
        town_actions::use_town_action(client, world, shaft.down).await?;
        client.service_liveness(Duration::from_millis(500)).await?;
        let (_, revision) = town_actions::observed_object(client, world, at, ordinal)?;
        // Up, down again through the grate and at once up: only a ladder starts the pause.
        let sent = tokio::time::Instant::now();
        let up = client.use_object(&ladder, revision).await?.disposition;
        let down = client.use_object(&grate, open).await?.disposition;
        let quick = client.use_object(&ladder, revision).await?.disposition;
        answers.push((up, down, quick, sent.elapsed().as_millis()));
        // A busy server or a creature on a landing breaks the chain; it starts again.
        if (up, down) == (UseDisposition::Committed, UseDisposition::Committed)
            && quick == UseDisposition::Exhausted
        {
            stays(client, shaft.below).await?;
            // The same ladder works once the pause is over.
            return town_actions::use_town_action(client, world, shaft.up)
                .await
                .map(|_| ());
        }
        client.service_liveness(Duration::from_millis(500)).await?;
    }
}

/// Bring one player back to the floor of the town after a step that ended elsewhere.
async fn to_town_floor(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let at = here(client)?;
    if at.floor == TOWN_FLOOR {
        return Ok(());
    }
    let path = town_actions::town_action_route(
        world,
        at,
        |to| to.floor == TOWN_FLOOR && plain(world, to),
        true,
    )
    .ok_or_else(|| format!("no way from {at:?} to the town"))?;
    town_actions::walk_town_actions(client, world, &path).await
}

/// Climb the nearest stairs up while the watcher stands at their foot, and come back.
async fn stairs(
    world: &BundleWorld,
    mover: &mut DevClientSession,
    watcher: &mut DevClientSession,
) -> TestResult {
    full_e2ef4::keep_alive(watcher, to_town_floor(mover, world)).await?;
    full_e2ef4::keep_alive(mover, to_town_floor(watcher, world)).await?;
    let from = here(mover)?;
    let mut path =
        route(world, from, |at| at.floor == from.floor + 1).ok_or("no stairs up near the town")?;
    let last = path.pop().ok_or("stairs without a step")?;
    let foot = path
        .iter()
        .try_fold(from, |at, &direction| destination(world, at, direction))
        .ok_or("the way to the stairs")?;
    let landing = destination(world, foot, last).ok_or("the landing of the stairs")?;
    full_e2ef4::keep_alive(watcher, walk(mover, world, &path)).await?;
    full_e2ef4::keep_alive(mover, async {
        let blocked = visible_blocking_tiles(watcher);
        let near = route_avoiding(
            world,
            here(watcher)?,
            |at| at != foot && within(at, foot, 3) && plain(world, at),
            |at| at != foot && !blocked.contains(&at),
        )
        .ok_or("no tile beside the stairs")?;
        walk(watcher, world, &near).await
    })
    .await?;
    let actor = full_row_a07::own_actor(mover)?;
    sees(watcher, actor, foot).await?;
    full_e2ef4::keep_alive(watcher, walk(mover, world, &[last])).await?;
    require(here(mover)? == landing, (here(mover)?, landing))?;
    // Above the ground a watcher is shown the floors over him too.
    sees(watcher, actor, landing).await?;
    let blocked = visible_blocking_tiles(mover);
    let back = route_avoiding(
        world,
        landing,
        |at| at.floor == from.floor,
        |at| !blocked.contains(&at),
    )
    .ok_or("no way down again")?;
    full_e2ef4::keep_alive(watcher, walk(mover, world, &back)).await?;
    let down = here(mover)?;
    require(down.floor == from.floor, down)?;
    sees(watcher, actor, down).await
}

/// Open a stone pile with the shovel and step into the hole.
async fn dig(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let bundle = required("NODE_BOOT_WORLD_BUNDLE")?;
    // The whole map takes longer to read than the server waits for a silent client.
    let piles = off_session_task(client, move || {
        let bytes = std::fs::read(bundle).map_err(|error| error.to_string())?;
        let mut piles = full_row_m08::objects(&bytes).map_err(|error| error.to_string())?;
        piles.retain(|object| object.appearance == PILE);
        Ok::<_, String>(piles)
    })
    .await??;
    let piles: BTreeMap<_, _> = piles
        .into_iter()
        .filter(|object| {
            let at = object.at;
            world
                .base()
                .tile(at.x, at.y, at.floor - 1)
                .is_some_and(|tile| tile.walkable())
        })
        .map(|object| (object.at, object))
        .collect();
    // A pile is entered over its edge, so the stand is no diagonal neighbour.
    let beside = |at: TilePos| {
        CARDINAL_STEPS.into_iter().find_map(|direction| {
            let (dx, dy) = direction.delta();
            let pile = piles.get(&offset(at, dx as i16, dy as i16)?)?;
            Some((*pile, direction))
        })
    };
    let path = route(world, here(client)?, |at| beside(at).is_some())
        .ok_or("no stone pile within a town walk")?;
    walk(client, world, &path).await?;
    let (pile, direction) = beside(here(client)?).ok_or("the walk missed the pile")?;
    let deadline = tokio::time::Instant::now() + PILE_CLOSED;
    let revision = loop {
        let (appearance, revision) =
            town_actions::observed_object(client, world, pile.at, pile.ordinal)?;
        if appearance == PILE {
            break revision;
        }
        // Another row opened it a moment ago.
        require(tokio::time::Instant::now() < deadline, appearance)?;
        client.service_liveness(Duration::from_millis(500)).await?;
        client.take_events();
    };
    let shovel = provisioning::item_reference(&provisioning::item_index()?, SHOVEL)?;
    let placement = full_row_m08::target(world, pile, revision)?.placement;
    let answer = use_on_map(client, shovel, placement, revision).await?;
    require(answer == UseDisposition::Committed, answer)?;
    character_prep::await_state(client, "opened pile", |client, _| {
        town_actions::observed_object(client, world, pile.at, pile.ordinal)
            .is_ok_and(|(appearance, _)| appearance != PILE)
            .then_some(())
    })
    .await?;
    let step = client.step_retrying(direction).await?.disposition;
    require(step == StepDisposition::Moved, step)?;
    let below = TilePos {
        floor: pile.at.floor - 1,
        ..pile.at
    };
    character_prep::await_state(client, "floor under the hole", |client, _| {
        here(client)
            .is_ok_and(|at| within(at, below, 1))
            .then_some(())
    })
    .await
}
