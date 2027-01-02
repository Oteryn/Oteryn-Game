//! Player interactions that connect otherwise disjoint STEP routes in the town bundle.
use super::*;
use crate::map::view::MapFacts;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TownAction {
    Step(StepDirection),
    OpenDoor { key: u64, step: StepDirection },
    ChangeFloor { key: u64, landing: TilePos },
}

pub(super) const CARDINAL_STEPS: [StepDirection; 4] = [
    StepDirection::North,
    StepDirection::East,
    StepDirection::South,
    StepDirection::West,
];

pub(super) fn town_action_route(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    allow_floor_uses: bool,
) -> Option<Vec<TownAction>> {
    town_action_route_avoiding(world, from, goal, allow_floor_uses, |_| true)
}

/// The nearest of many goals and the way there, in one search. A search per candidate can
/// outlast server liveness.
pub(super) fn nearest_town_goal<T: Copy>(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> Option<T>,
) -> Option<(T, Vec<TownAction>)> {
    let found = std::cell::Cell::new(None);
    let path = town_action_route(
        world,
        from,
        |at| {
            found.set(goal(at));
            found.get().is_some()
        },
        true,
    )?;
    Some((found.get()?, path))
}

pub(super) fn town_action_route_avoiding(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    allow_floor_uses: bool,
    available: impl Fn(TilePos) -> bool,
) -> Option<Vec<TownAction>> {
    let available = &available;
    find_route_with_edges(from, goal, |at| {
        let steps = CARDINAL_STEPS.into_iter().filter_map(move |direction| {
            if let Some(next) = destination(world, at, direction) {
                return Some((next, TownAction::Step(direction)));
            }
            let (dx, dy) = direction.delta();
            let next = offset(at, dx as i16, dy as i16)?;
            let key = world.qualification_door_to_open(next)?;
            // Opening and entering a doorway is only a simple STEP edge when the
            // door tile itself is the landing.
            if world.floors().contains(next) || world.floors().teleport(next).is_some() {
                return None;
            }
            Some((
                next,
                TownAction::OpenDoor {
                    key,
                    step: direction,
                },
            ))
        });
        let floor_uses = (-1..=1).flat_map(move |dy| {
            (-1..=1).filter_map(move |dx| {
                if !allow_floor_uses {
                    return None;
                }
                let object = offset(at, dx, dy)?;
                sewer_descent(world, object).or_else(|| ladder_ascent(world, object))
            })
        });
        steps
            .chain(floor_uses)
            .filter(move |(next, _)| map_journey::in_town(*next, from) && available(*next))
    })
    .ok()
}

pub(super) fn route_near_placement<T: Copy>(
    world: &BundleWorld,
    from: TilePos,
    placements: &BTreeMap<TilePos, T>,
    min_range: i16,
    max_range: i16,
) -> Option<((TilePos, T), Vec<StepDirection>)> {
    if placements.is_empty() {
        return None;
    }
    let selected = std::cell::Cell::new(None);
    let path = route(world, from, |at| {
        let target = (-max_range..=max_range)
            .flat_map(|dy| {
                (-max_range..=max_range)
                    .filter(move |dx| dx.abs().max(dy.abs()) >= min_range)
                    .filter_map(move |dx| offset(at, dx, dy))
            })
            .find_map(|pos| placements.get(&pos).map(|&value| (pos, value)));
        selected.set(target);
        target.is_some()
    })?;
    Some((selected.get()?, path))
}

pub(super) fn offset(at: TilePos, dx: i16, dy: i16) -> Option<TilePos> {
    Some(TilePos {
        x: at.x.checked_add_signed(dx)?,
        y: at.y.checked_add_signed(dy)?,
        ..at
    })
}

/// A place beside one of these authored points where nothing narrows the cave, so neither of two
/// members bars the other's way to the creature that comes to them.
pub(super) fn open_beside(world: &BundleWorld, points: &[(TilePos, u32)], at: TilePos) -> bool {
    points.iter().any(|(point, _)| {
        at.floor == point.floor && at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) <= 3
    }) && (-1..=1).all(|dy| {
        (-1..=1).all(|dx| {
            offset(at, dx, dy).is_some_and(|at| {
                world
                    .base()
                    .tile(at.x, at.y, at.floor)
                    .is_some_and(|tile| tile.walkable() && !tile.protection_zone())
            })
        })
    })
}

/// The open place under this town with the fewest authored creatures in view. The sewer way to
/// the nearest one leads through a corridor full of rats, which starting members fight one by one.
pub(super) fn quiet_meeting_place(
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &str,
) -> Option<TilePos> {
    let points = full_row_p05::spawn_points(spawns, creature);
    let crowd = |at: TilePos| {
        spawns
            .sources
            .iter()
            .filter(|source| source.floor == at.floor)
            .flat_map(|source| &source.points)
            .filter(|point| at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) <= 8)
            .count()
    };
    let mut places = BTreeMap::new();
    for (point, _) in &points {
        // Native floors fall with depth.
        if point.floor != TOWN.floor - 1 || apart_from(*point, TOWN) > 40 {
            continue;
        }
        for (dx, dy) in (-3..=3).flat_map(|dy| (-3..=3).map(move |dx| (dx, dy))) {
            if let Some(at) = offset(*point, dx, dy)
                && open_beside(world, &points, at)
            {
                places.insert(at, crowd(at));
            }
        }
    }
    let crowds: std::collections::BTreeSet<_> = places.values().copied().collect();
    // Only a place on the town's own ways: both members walk home from it.
    crowds.into_iter().find_map(|fewest| {
        nearest_town_goal(world, TOWN, |at| {
            (places.get(&at) == Some(&fewest)).then_some(at)
        })
        .map(|(at, _)| at)
    })
}

pub(super) fn apart_from(a: TilePos, b: TilePos) -> u16 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

fn map_object_key(
    world: &BundleWorld,
    pos: TilePos,
    matches: impl Fn(crate::map::view::EntryFacts) -> bool,
) -> Option<u64> {
    let cell = world.base().tile(pos.x, pos.y, pos.floor)?;
    cell.ids()
        .iter()
        .zip(cell.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .find_map(|(ordinal, (&id, _))| {
            let ordinal = u8::try_from(ordinal).ok()?;
            matches(world.facts().base_entry(pos, ordinal, id)?)
                .then(|| crate::map::view::placement_key(pos, ordinal))
                .flatten()
        })
}

pub(super) fn sewer_descent(world: &BundleWorld, sewer: TilePos) -> Option<(TilePos, TownAction)> {
    // The server's sewer USE handler (objects/dropdown.rs) owns this descent.
    let key = map_object_key(world, sewer, |entry| entry.appearance_id == 435)?;
    let landing = TilePos {
        floor: sewer.floor.checked_sub(1).filter(|floor| *floor >= -15)?,
        ..sewer
    };
    if world.facts().house_tile(sewer)
        || world.qualification_step_ground(landing) != crate::map::floor::Ground::Walkable
    {
        return None;
    }
    // Qualification characters are reused. Select a grate with a usable
    // return ladder instead of dropping the character into a dead end.
    ladder_ascent(world, landing)?;
    Some((landing, TownAction::ChangeFloor { key, landing }))
}

pub(super) fn ladder_ascent(world: &BundleWorld, ladder: TilePos) -> Option<(TilePos, TownAction)> {
    let key = map_object_key(world, ladder, |entry| {
        !entry.bound
            && !entry.pickupable
            && crate::map::floor::is_ladder_appearance(entry.appearance_id)
    })?;
    if world.facts().house_tile(ladder) {
        return None;
    }
    let landing = world.qualification_ladder_landing(ladder)?;
    Some((landing, TownAction::ChangeFloor { key, landing }))
}

pub(super) fn observed_object(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    pos: TilePos,
    ordinal: u8,
) -> TestResult<(u16, u64)> {
    use oteryn_protocol_oteryn::world_map::MapOrigin;

    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("town route has no live map")?;
    if map.header.bundle_digest != world.base().digest() {
        return Err("town route and live map use different bundles".into());
    }
    map.tiles
        .iter()
        .find(|cell| tile(cell.position).ok() == Some(pos))
        .and_then(|cell| {
            cell.items.iter().find_map(|item| match item.origin {
                MapOrigin::BaseOrdinal {
                    ordinal: seen,
                    object_revision,
                } if seen == ordinal => Some((item.appearance_id, object_revision)),
                _ => None,
            })
        })
        .ok_or_else(|| format!("town route object at {pos:?} ordinal {ordinal} not visible").into())
}

pub(super) async fn walk_town_actions(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    actions: &[TownAction],
) -> TestResult {
    walk_town_actions_observed(client, world, actions, None, |_| {}).await
}

pub(super) async fn walk_town_actions_observed(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    actions: &[TownAction],
    deadline: Option<tokio::time::Instant>,
    mut observe: impl FnMut(&oteryn_dev_client::SessionEvent),
) -> TestResult {
    let mut steps = Vec::new();
    let landing = |at, direction| destination(world, at, direction);
    for action in actions {
        if let TownAction::Step(direction) = *action {
            steps.push(direction);
            continue;
        }
        walk_with_landing_budget(client, &steps, landing, None, None, deadline, &mut observe)
            .await?;
        steps.clear();
        check_route_deadline(deadline)?;
        if let Some((direction, arrival)) = use_town_action(client, world, *action).await? {
            walk_with_landing_budget(
                client,
                &[direction],
                |_, _| Some(arrival),
                None,
                None,
                deadline,
                &mut observe,
            )
            .await?;
        }
        for event in client.take_events() {
            observe(&event);
        }
    }
    walk_with_landing_budget(client, &steps, landing, None, None, deadline, observe).await
}

pub(super) async fn use_town_action(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    action: TownAction,
) -> TestResult<Option<(StepDirection, TilePos)>> {
    use oteryn_protocol_oteryn::world_object::UseDisposition;

    let (key, after) = match action {
        TownAction::OpenDoor { key, step } => (key, Ok(step)),
        TownAction::ChangeFloor { key, landing } => (key, Err(landing)),
        TownAction::Step(_) => return Err("STEP does not have a map USE target".into()),
    };
    let (object, ordinal) = crate::map::view::placement_of(key).ok_or("town route placement")?;
    let (appearance, revision) = observed_object(client, world, object, ordinal)?;
    let already_open = after.is_ok()
        && world
            .base()
            .tile(object.x, object.y, object.floor)
            .and_then(|cell| {
                cell.ids()
                    .iter()
                    .zip(cell.depths())
                    .filter(|(_, depth)| **depth == 0)
                    .nth(usize::from(ordinal))
                    .and_then(|(&id, _)| world.facts().base_entry(object, ordinal, id))
            })
            .and_then(|entry| crate::map::door::open_of(u32::from(entry.appearance_id)))
            == Some(u32::from(appearance));
    if !already_open {
        let mut placement = world.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let mut result = client.use_object(&placement, revision).await?;
        // A busy server refuses the USE and changes nothing: use the door or ladder again, as a
        // player does. The same holds for the short exhaustion after another use. A refusal that
        // has another cause still fails when the time is up.
        let busy_until = tokio::time::Instant::now() + Duration::from_secs(10);
        while matches!(
            result.disposition,
            UseDisposition::Rejected | UseDisposition::Exhausted
        ) && tokio::time::Instant::now() < busy_until
        {
            evidence(&format!("town_route use_repeated object={object:?}"));
            client.service_liveness(Duration::from_millis(500)).await?;
            result = client.use_object(&placement, revision).await?;
        }
        // A creature standing on the landing tile refuses the floor change, as it does a step.
        // The travelling character stays put and tries again until the creature has moved.
        let landing_until = tokio::time::Instant::now() + Duration::from_secs(20);
        // The server lets a player use the ladder from its own tile or one beside it. A push or a
        // chase during the walk can leave the character farther away: it walks back into reach
        // within the same time. The refusal of a character that is in reach stays an error.
        while after.is_err() && tokio::time::Instant::now() < landing_until {
            let here = tile(client.world_spatial().actor_position)?;
            let in_reach = |at| full_row_w01b::distance(at, object) <= 1;
            if result.disposition == UseDisposition::NotPossible {
                evidence(&format!(
                    "town_route landing_blocked object={object:?} landing={after:?}"
                ));
                client.service_liveness(Duration::from_secs(1)).await?;
            } else if result.disposition == UseDisposition::TooFar && !in_reach(here) {
                evidence(&format!(
                    "town_route out_of_reach object={object:?} at={here:?}"
                ));
                let steps = route(world, here, in_reach).ok_or_else(|| {
                    format!("no way back from {here:?} to the ladder or sewer at {object:?}")
                })?;
                walk_with_landing_budget(
                    client,
                    &steps,
                    |at, direction| destination(world, at, direction),
                    None,
                    None,
                    Some(landing_until),
                    |_| {},
                )
                .await?;
            } else {
                break;
            }
            result = client.use_object(&placement, revision).await?;
        }
        if result.disposition != UseDisposition::Committed {
            return Err(format!(
                "town route {action:?} USE refused: actor={:?} object={object:?} disposition={:?} result={result:?}",
                client.world_spatial().actor_position,
                result.disposition,
            )
            .into());
        }
    }
    match after {
        Ok(step) => Ok(Some((step, object))),
        Err(landing) => {
            // A floor USE can publish position before the destination map.
            // The next authored action needs that map to resolve its object.
            let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
            loop {
                let position = tile(client.world_spatial().actor_position)?;
                let map_at = client
                    .session_mut()
                    .world_map_snapshot()
                    .and_then(|map| tile(map.header.origin).ok());
                let map_at_landing = map_at == Some(landing);
                if position == landing && map_at_landing {
                    return Ok(None);
                }
                // A ladder puts the character beside its usual exit while a creature stands
                // there (Position:moveUpstairs); walk the last steps to the planned tile.
                if map_at == Some(position)
                    && position.floor == landing.floor
                    && full_row_w01b::distance(position, landing) <= 2
                {
                    evidence(&format!(
                        "town_route side_landing object={object:?} at={position:?} landing={landing:?}"
                    ));
                    let steps = route(world, position, |at| at == landing)
                        .ok_or("no way from the side landing to the planned tile")?;
                    walk_with_landing_budget(
                        client,
                        &steps,
                        |at, direction| destination(world, at, direction),
                        None,
                        None,
                        None,
                        |_| {},
                    )
                    .await?;
                    return Ok(None);
                }
                if tokio::time::Instant::now() >= deadline {
                    return Err(format!(
                        "town floor USE did not project {landing:?}: position={position:?} map_at_landing={map_at_landing}"
                    )
                    .into());
                }
                client.service_liveness(Duration::from_millis(50)).await?;
            }
        }
    }
}
