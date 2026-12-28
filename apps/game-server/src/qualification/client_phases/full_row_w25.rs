//! W25: NPCs and monsters move by themselves and look where they go.
//! 1. Walk to a group of town NPCs and only watch: they must step, and the entity update that
//!    carries a step must carry the facing of that step.
//! 2. Walk to an authored peaceful animal and do not attack it: it must step by itself, with the
//!    same facing rule. It keeps to a player it sees, so the player walks a few tiles now and then.
//!
//! A diagonal step faces east or west (Crystal `map.cpp` `moveCreature`: horizontal wins).
use super::*;
use oteryn_dev_client::{
    DevClientSession, EntityDetail, EntityKind, EntityRef, SessionEvent, WorldSpatialEntity,
};
use std::collections::{BTreeMap, BTreeSet};

/// Peaceful walkers with authored spawns beside Thais: none of them attacks or chases.
const ANIMALS: [&str; 4] = [
    "oteryn:creature.dog",
    "oteryn:creature.pig",
    "oteryn:creature.chicken",
    "oteryn:creature.sheep",
];
const WATCH: Duration = Duration::from_secs(90);
/// Steps in at least this many facings: one constant facing cannot match them all.
const FACINGS: usize = 2;
const STEPS: usize = 6;
/// Time an animal gets to come closer or wander before the player walks on.
const STROLL_EVERY: Duration = Duration::from_secs(5);
/// Straight neighbours an animal needs so that its random steps show more than one facing.
const ROOM: usize = 3;
/// Tiles around the town start in which the NPC group is looked for.
const NPC_RANGE: u16 = 60;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let started = std::time::Instant::now();
    let result =
        verdict::indexed_timeout(Duration::from_secs(420), verdict::observe(journey(clients)))
            .await
            .unwrap_or_else(|_| Err("step=journey observed=timeout".into()));
    let (status, detail) = match result {
        Ok(()) => (
            "PASS",
            "npcs-and-animals-step-and-face-their-step".to_owned(),
        ),
        Err(error) => (
            "FAIL",
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join("-"),
        ),
    };
    evidence(&format!(
        "e2e_all scenario=W25.full status={status} seconds={:.3} evidence={detail}",
        started.elapsed().as_secs_f64()
    ));
}

/// The facing after one step, or `None` when the positions are not one step apart.
fn step_facing(from: ActorPosition, to: ActorPosition) -> Option<StepDirection> {
    if from.floor != to.floor {
        return None;
    }
    match (to.x - from.x, to.y - from.y) {
        (1, -1..=1) => Some(StepDirection::East),
        (-1, -1..=1) => Some(StepDirection::West),
        (0, 1) => Some(StepDirection::South),
        (0, -1) => Some(StepDirection::North),
        _ => None,
    }
}

const fn facing(detail: EntityDetail) -> Option<StepDirection> {
    match detail {
        EntityDetail::Actor { direction, .. } | EntityDetail::ActorWithIcons { direction, .. } => {
            Some(direction)
        }
        _ => None,
    }
}

#[derive(Default)]
struct Watch {
    seen: BTreeMap<EntityRef, ActorPosition>,
    steps: usize,
    facings: BTreeSet<u8>,
    wrong: Vec<String>,
}

impl Watch {
    fn observe(&mut self, entry: &WorldSpatialEntity) {
        let Some(before) = self.seen.insert(entry.entity, entry.position) else {
            return;
        };
        let Some(expected) = step_facing(before, entry.position) else {
            return;
        };
        self.steps += 1;
        self.facings.insert(expected as u8);
        let observed = facing(entry.detail);
        if observed != Some(expected) {
            self.wrong.push(format!(
                "{}:{before:?}->{:?}:expected={expected:?}:observed={observed:?}",
                entry
                    .display_name
                    .and_then(|name| name.as_str().ok().map(str::to_owned))
                    .unwrap_or_default(),
                entry.position
            ));
        }
    }

    fn event(&mut self, event: &SessionEvent, selected: impl Fn(&WorldSpatialEntity) -> bool) {
        if let SessionEvent::WorldSpatialEntities(delta) = event {
            for entry in delta.value.enter.iter().chain(&delta.value.update) {
                if selected(entry) {
                    self.observe(entry);
                }
            }
        }
    }

    fn enough(&self) -> bool {
        self.steps >= STEPS && self.facings.len() >= FACINGS
    }
}

/// Watch every actor that `selected` accepts: standing still, or with `stroll` walking a few tiles
/// between the looks, because a peaceful animal beside a standing player has nowhere to go.
async fn watch(
    client: &mut DevClientSession,
    step: &str,
    stroll: Option<&BundleWorld>,
    selected: impl Fn(&WorldSpatialEntity) -> bool,
) -> TestResult {
    client.take_events();
    let mut watch = Watch::default();
    for entry in client
        .world_entities()
        .into_iter()
        .flat_map(|entities| entities.others())
        .filter(|entry| selected(entry))
    {
        watch.observe(entry);
    }
    let deadline = tokio::time::Instant::now() + WATCH;
    let mut last_walk = tokio::time::Instant::now();
    verdict::Harness::global().bounded_wait(deadline, "watched-movement");
    while !watch.enough() && tokio::time::Instant::now() < deadline {
        client.service_liveness(Duration::from_millis(250)).await?;
        for event in client.take_events() {
            watch.event(&event, &selected);
        }
        if let Some(world) = stroll
            && last_walk.elapsed() >= STROLL_EVERY
        {
            let from = tile(client.world_spatial().actor_position)?;
            let standing = visible_blocking_tiles(client);
            let path = route_avoiding(
                world,
                from,
                |at| {
                    at.floor == from.floor && at.x.abs_diff(from.x).max(at.y.abs_diff(from.y)) == 4
                },
                |at| !standing.contains(&at),
            )
            .ok_or_else(|| format!("step={step} observed=no-room-to-walk-from-{from:?}"))?;
            walk_with_landing_budget(
                client,
                &path,
                |at, direction| destination(world, at, direction),
                None,
                None,
                None,
                |event| watch.event(event, &selected),
            )
            .await?;
            last_walk = tokio::time::Instant::now();
        }
    }
    let Watch {
        seen,
        steps,
        facings,
        wrong,
    } = &watch;
    evidence(&format!(
        "W25_CHECK step={step} actors={} steps={steps} facings={} wrong={}",
        seen.len(),
        facings.len(),
        wrong.len()
    ));
    if let Some(first) = wrong.first() {
        return Err(format!(
            "step={step} observed=wrong-facing-in-{}-of-{steps}-steps first={first}",
            wrong.len()
        )
        .into());
    }
    if !watch.enough() {
        return Err(format!(
            "step={step} observed=actors-{}-steps-{steps}-facings-{} need=steps-{STEPS}-facings-{FACINGS}",
            seen.len(),
            facings.len()
        )
        .into());
    }
    Ok(())
}

/// The nearest NPC placement of the town that shares its view with the most other placements.
fn npc_group(world: &BundleWorld, npcs: &oteryn_world_bundle::npc::Table) -> TestResult<TilePos> {
    let near: Vec<_> = npcs
        .npcs
        .iter()
        .flat_map(|npc| &npc.placements)
        .map(|place| TilePos {
            x: place.x,
            y: place.y,
            floor: place.floor,
        })
        .filter(|at| {
            at.floor == TOWN.floor && at.x.abs_diff(TOWN.x).max(at.y.abs_diff(TOWN.y)) <= NPC_RANGE
        })
        .collect();
    near.iter()
        .filter(|at| route(world, TOWN, |tile| beside(tile, **at)).is_some())
        .max_by_key(|at| {
            let group = near
                .iter()
                .filter(|other| at.x.abs_diff(other.x) <= 6 && at.y.abs_diff(other.y) <= 4)
                .count();
            (
                group,
                std::cmp::Reverse(at.x.abs_diff(TOWN.x).max(at.y.abs_diff(TOWN.y))),
            )
        })
        .copied()
        .ok_or_else(|| "step=npc-route observed=no-reachable-town-npc".into())
}

/// How many of the four straight neighbours a wild animal may step on. Protection zones and houses
/// are closed to it (Crystal `tile.cpp` `queryAdd`).
fn animal_room(world: &BundleWorld, at: TilePos) -> usize {
    [
        StepDirection::North,
        StepDirection::East,
        StepDirection::South,
        StepDirection::West,
    ]
    .into_iter()
    .filter_map(|direction| destination(world, at, direction))
    .filter(|next| {
        world
            .base()
            .tile(next.x, next.y, next.floor)
            .is_some_and(|tile| !tile.protection_zone())
            && world.facts().house_id(*next).is_none()
    })
    .count()
}

/// Close enough to see the NPC move, and not on a tile it may want to step on.
fn beside(tile: TilePos, npc: TilePos) -> bool {
    tile.floor == npc.floor && matches!(tile.x.abs_diff(npc.x).max(tile.y.abs_diff(npc.y)), 2 | 3)
}

async fn journey(clients: &SeamClients<'_>) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let metadata = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes,
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut client = connect_world(clients, 0xf5).await?;
    // Both parts always run: an NPC failure must not hide what the animals do.
    let npcs: TestResult = async {
        let npc = npc_group(world, &metadata.npcs)?;
        let from = tile(client.world_spatial().actor_position)?;
        let path = route(world, from, |at| beside(at, npc))
            .ok_or("step=npc-route observed=no-route-from-the-start")?;
        walk(&mut client, world, &path).await?;
        watch(&mut client, "npc-movement", None, |entry| {
            entry.kind == EntityKind::Npc
        })
        .await
    }
    .await;
    let animals: TestResult = async {
        // A yard may pen its animal in; the watch needs one that has room to walk.
        let mut roomy = None;
        for animal in ANIMALS {
            let from = tile(client.world_spatial().actor_position)?;
            if authored_spawn_path(world, from, &metadata.spawns, animal).is_none() {
                evidence(&format!(
                    "W25_ANIMAL key={animal} skipped=no-reachable-spawn"
                ));
                continue;
            }
            travel_to_spawn(&mut client, world, &metadata.spawns, animal).await?;
            let name = creature_sweep::display_name(animal)?;
            let room = client
                .world_entities()
                .into_iter()
                .flat_map(|entities| entities.others())
                .filter(|entry| creature_sweep::creature_named(entry, name))
                .filter_map(|entry| tile(entry.position).ok())
                .map(|at| animal_room(world, at))
                .max()
                .unwrap_or(0);
            evidence(&format!("W25_ANIMAL key={animal} room={room}"));
            if room >= ROOM {
                roomy = Some((animal, name));
                break;
            }
        }
        let (animal, name) = roomy.ok_or("step=animal-route observed=no-animal-with-room")?;
        for entry in client
            .world_entities()
            .into_iter()
            .flat_map(|entities| entities.others())
            .filter(|entry| creature_sweep::creature_named(entry, name))
        {
            let free = tile(entry.position).map(|at| animal_room(world, at));
            evidence(&format!(
                "W25_ANIMAL key={animal} position={:?} open_neighbours={free:?} player={:?}",
                entry.position,
                client.world_spatial().actor_position
            ));
        }
        watch(&mut client, "idle-monster-movement", Some(world), |entry| {
            creature_sweep::creature_named(entry, name)
        })
        .await
    }
    .await;
    let (logout, detail, _, _) = fixture_logout_retrying_busy(&mut client).await?;
    let failures: Vec<_> = [npcs, animals]
        .into_iter()
        .filter_map(Result::err)
        .map(|error| error.to_string())
        .collect();
    if !failures.is_empty() {
        return Err(failures.join(";").into());
    }
    if logout != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("step=logout observed={detail} need=accepted").into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: i32, y: i32) -> ActorPosition {
        ActorPosition { x, y, floor: -7 }
    }

    fn animal(position: ActorPosition, direction: StepDirection) -> WorldSpatialEntity {
        WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: EntityKind::Creature,
            entity: EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            position,
            detail: EntityDetail::Actor {
                direction,
                appearance_ref: 1,
                health_percent: 100,
            },
        }
    }

    #[test]
    fn a_diagonal_step_faces_sideways_and_a_jump_is_no_step() {
        assert_eq!(step_facing(at(5, 5), at(4, 6)), Some(StepDirection::West));
        assert_eq!(step_facing(at(5, 5), at(5, 4)), Some(StepDirection::North));
        assert_eq!(step_facing(at(5, 5), at(5, 5)), None);
        assert_eq!(step_facing(at(5, 5), at(7, 5)), None);
    }

    #[test]
    fn an_actor_that_walks_backwards_is_reported() {
        let mut watch = Watch::default();
        watch.observe(&animal(at(5, 5), StepDirection::South));
        watch.observe(&animal(at(5, 6), StepDirection::South));
        assert!(watch.wrong.is_empty());
        watch.observe(&animal(at(5, 5), StepDirection::South));
        assert_eq!((watch.steps, watch.wrong.len()), (2, 1));
    }
}
