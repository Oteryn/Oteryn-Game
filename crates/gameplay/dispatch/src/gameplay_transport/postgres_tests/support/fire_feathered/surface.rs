//! Western Plains raid sources in the shipped map, one live actor per scout kind.
use super::{CHANGE, ChannelRuntimeV1, TestResult, bindings, debug};
use oteryn_gameplay_entities::carrier::WorldSpawnProjection;
use oteryn_gameplay_world_change::daily::DailyWorldChanges;
use std::collections::BTreeMap;

#[derive(serde::Deserialize)]
pub(super) struct Scout {
    creature: String,
    cell: Cell,
    respawn_ms: u64,
}

#[derive(serde::Deserialize)]
struct Cell {
    x: i32,
    y: i32,
    floor: i16,
}

pub(super) fn activate(runtime: &mut ChannelRuntimeV1) -> TestResult<Vec<Scout>> {
    let map: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../../../content/world/spawns/spawns-10000-11999.json"
    ))?;
    let mut scouts = Vec::new();
    let mut sources = BTreeMap::new();
    for record in map["records"].as_array().ok_or("spawn records")? {
        for point in record["declaration"]["points"]
            .as_array()
            .ok_or("spawn points")?
        {
            let scout: Scout = serde_json::from_value(point.clone())?;
            if scout.cell.floor == 7 && scout.creature.starts_with("oteryn:creature.quara_") {
                let at = &scout.cell;
                sources.entry(scout.creature.clone()).or_insert((
                    vec![(at.x, at.y, at.floor)],
                    scout.respawn_ms,
                    5_000,
                    scout.creature.clone(),
                    20,
                ));
                scouts.push(scout);
            }
        }
    }
    assert_eq!(sources.len(), 4);
    runtime
        .realize_activation_spawns(sources.into_values().collect())
        .map_err(debug)?;
    let live = runtime.spawn_point_creatures();
    assert_eq!(live.len(), 4);
    assert!(live.iter().all(|(_, _, actor)| actor.is_some()));
    Ok(scouts)
}

pub(super) fn project(
    runtime: &mut ChannelRuntimeV1,
    day: &DailyWorldChanges,
    scouts: &[Scout],
    active: bool,
) -> TestResult {
    let rules = bindings()?;
    let apply = |runtime: &mut ChannelRuntimeV1| {
        runtime
            .project_world_spawn_points(|base, at| {
                let creature =
                    rules.spawn_projection(base, (at.x, at.y, at.floor), day.counter_stages)?;
                Some(WorldSpawnProjection {
                    change_key: CHANGE.key().into(),
                    generation: day.counter_generations[CHANGE.index()],
                    creature: creature.map(|key| (key.to_owned(), 20, false)),
                })
            })
            .map_err(debug)
    };
    apply(runtime)?;
    assert_eq!(apply(runtime)?, 0);
    if active
        && runtime
            .spawn_point_creatures()
            .iter()
            .any(|(_, _, live)| live.is_none())
    {
        // First drive opens the rearmed window. The next admits the actors.
        runtime
            .drive_spawn_respawns(300_000_000, |_, _| false)
            .map_err(debug)?;
        runtime
            .drive_spawn_respawns(304_200_000, |_, _| false)
            .map_err(debug)?;
    }
    if active {
        assert!(
            runtime
                .spawn_point_creatures()
                .iter()
                .all(|(_, _, live)| live.is_some())
        );
    }
    if !active {
        assert!(
            runtime
                .spawn_point_creatures()
                .iter()
                .all(|(_, _, live)| live.is_none())
        );
    }
    for scout in scouts {
        let at = &scout.cell;
        let projection = |floor| {
            rules.spawn_projection(&scout.creature, (at.x, at.y, floor), day.counter_stages)
        };
        assert_eq!(
            projection(at.floor),
            Some(active.then_some(scout.creature.as_str()))
        );
        assert_eq!(projection(at.floor + 1), None);
    }
    Ok(())
}
