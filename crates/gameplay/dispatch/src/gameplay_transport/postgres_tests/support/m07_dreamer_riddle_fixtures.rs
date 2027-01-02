use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
    l6_world_pickups_fixtures::{NativeCrop, native_scene_with_tile_edit},
    quest_world_callbacks_fixtures::{callback, local, wire},
};
use crate::{
    content::native_gameplay::NativeGameplayState,
    map::{
        overlay::TilePos,
        view::{MapFacts, placement_key},
    },
};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, GroundScene, Position};
use oteryn_protocol_oteryn::world_spatial::{
    StepDirection, StepDisposition, decode_step_result, encode_step_intent,
};
use std::collections::BTreeMap;

const PREFIX: &str = "m07/dreamer-riddle-";

pub(super) fn matches(name: &str) -> bool {
    name.starts_with(PREFIX)
}

pub(super) fn scenario(suffix: &str) -> TestResult {
    let name = format!("{PREFIX}{suffix}");
    let callback = callback(name.split_once('#').map_or(&name, |(key, _)| key))?;
    let at = callback
        .selector
        .native
        .as_ref()
        .ok_or("source placement")?
        .position;
    super::quest_world_callbacks_fixtures::scenario(&name, at, false)
}

pub(super) fn start(name: &str, at: Position) -> Position {
    if name.ends_with("exit") {
        Position { x: at.x - 1, ..at }
    } else {
        Position { y: at.y - 1, ..at }
    }
}

pub(super) fn world(
    native: &NativeGameplayState,
    callback: &Callback,
    solved: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    let at = callback
        .selector
        .native
        .as_ref()
        .ok_or("source placement")?
        .position;
    let start = start(&callback.key, at);
    let mut specs = vec![NativeCrop {
        bytes: include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/region-z09-x128-y126.b3"
        )),
        region: (9, 128, 126),
        bounds: if callback.teleport.is_some() {
            (32817, 32330, 32827, 32348)
        } else {
            (32815, 32330, 32825, 32340)
        },
        start: (start.x, start.y),
        expected: Vec::new(),
    }];
    if let Some(landing) = callback.teleport {
        specs.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z14-x127-y126.b3"
            )),
            region: (14, 127, 126),
            bounds: (landing.x, landing.y, landing.x + 1, landing.y + 1),
            start: (landing.x, landing.y),
            expected: Vec::new(),
        });
    }
    native_scene_with_tile_edit(native, specs, &[], &[], |floor, tile, palette| {
        if !solved {
            return Ok(());
        }
        let Some(GroundScene::Solve { groups }) = &callback.effects.ground_scene else {
            return Err("exit scene".into());
        };
        let at = Position {
            x: tile.x,
            y: tile.y,
            floor: -i8::try_from(floor)?,
        };
        if let Some(group) = groups.iter().find(|group| group.cells.contains(&at)) {
            let appearance = group.appearances.last().ok_or("solution appearance")?;
            let definition = format!("oteryn:item.tibia.i{appearance}");
            let index = palette
                .iter()
                .position(|key| key == &definition)
                .ok_or("pillow palette")?;
            tile.items.get_mut(1).ok_or("pillow placement")?.palette = u32::try_from(index)?;
        }
        Ok(())
    })
}

/// Every board tile as its pillow's appearance and, once durable, its item.
async fn pillows(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    callback: &Callback,
) -> TestResult<BTreeMap<Position, (u16, Option<[u8; 16]>)>> {
    use crate::gameplay_transport::{item_ref_admission::pinned_index, loop_move::loop_ground};
    use crate::map::view::{EntrySource, compose_tile};
    let Some(GroundScene::Solve { groups }) = &callback.effects.ground_scene else {
        return Err("exit scene".into());
    };
    let map = owner.bundle_map().ok_or("map")?;
    let index = {
        let runtime = owner.runtime.lock().await;
        pinned_index(&runtime, owner.active_generation).ok_or("Item index")?
    };
    let ground = loop_ground(owner, map.overlay.base(), Some(index))
        .await
        .ok_or("Ground")?;
    let facts = ground.facts(&map.facts);
    let mut board = BTreeMap::new();
    for position in groups.iter().flat_map(|group| &group.cells) {
        let at = TilePos {
            x: position.x,
            y: position.y,
            floor: position.floor,
        };
        let stack = compose_tile(ground.overlay(), &facts, at)
            .map_err(debug)?
            .ok_or("board tile")?;
        let [_, pillow] = stack.entries.as_slice() else {
            return Err("one pillow per tile between two attempts".into());
        };
        let item = match pillow.source {
            EntrySource::Ground(item) => Some(item),
            _ => None,
        };
        board.insert(*position, (pillow.facts.appearance_id, item));
    }
    Ok(board)
}

/// Stop the solved exit between two MINT passes and then in the pass of the moves.
/// The player comes back each time, the board looks untouched, and the next step
/// keeps every pillow that is already a Ground item.
async fn interrupt(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    callback: &Callback,
    origin: Position,
) -> TestResult {
    const STOPS: [(&str, &str); 2] = [
        (
            "game_map_item_mint_receipts",
            "IF (SELECT count(*) FROM game_map_item_mint_receipts) >= 8 THEN
               RAISE EXCEPTION 'test stop between two mint passes'; END IF; RETURN NEW;",
        ),
        (
            "game_item_loop_move_receipts",
            "RAISE EXCEPTION 'test stop in the pass of the moves';",
        ),
    ];
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let before = pillows(owner, callback).await?;
    assert!(before.values().all(|(_, item)| item.is_none()));
    let mut durable = BTreeMap::new();
    for (stop, (table, body)) in STOPS.into_iter().enumerate() {
        let create = format!(
            "CREATE FUNCTION stop_test_riddle() RETURNS trigger LANGUAGE plpgsql AS
               $$ BEGIN {body} END $$;
             CREATE TRIGGER stop_test_riddle BEFORE INSERT ON {table}
               FOR EACH ROW EXECUTE FUNCTION stop_test_riddle();"
        );
        sqlx::raw_sql(sqlx::AssertSqlSafe(create))
            .execute(&harness.pool)
            .await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(1))
            .ok_or("pacing")?;
        let command = u64::try_from(stop)? + 1;
        let payload = encode_step_intent(StepDirection::East);
        let reply = wire(owner, admitted, command, 1, payload).await?;
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
        assert!(
            owner
                .settle_step_publications(actor, admitted.game_session_id)
                .await
        );
        let position = owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        assert_eq!(position, local(origin), "a stopped exit returns the player");
        let after = pillows(owner, callback).await?;
        assert!(
            after
                .iter()
                .zip(&before)
                .all(|((at, now), (was_at, was))| at == was_at && now.0 == was.0),
            "a stopped exit moves no pillow"
        );
        let minted: BTreeMap<_, _> = after
            .into_iter()
            .filter_map(|(at, (_, item))| Some((at, item?)))
            .collect();
        if stop == 0 {
            assert_eq!(minted.len(), 8, "the first mint pass stays");
        } else {
            assert!(minted.len() > durable.len(), "the second attempt goes on");
        }
        assert!(
            durable
                .iter()
                .all(|(at, item)| minted.get(at) == Some(item)),
            "a finished mint is never repeated"
        );
        durable = minted;
        let undo =
            format!("DROP TRIGGER stop_test_riddle ON {table}; DROP FUNCTION stop_test_riddle();");
        sqlx::raw_sql(sqlx::AssertSqlSafe(undo))
            .execute(&harness.pool)
            .await?;
    }
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    callback: &Callback,
    variant: &str,
) -> TestResult {
    let solved = variant.starts_with("solved");
    let source = callback
        .selector
        .native
        .as_ref()
        .ok_or("source placement")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let at = source.position;
    let origin = start(&callback.key, at);
    let tile = |p: Position| TilePos {
        x: p.x,
        y: p.y,
        floor: p.floor,
    };
    let source_key = placement_key(tile(at), source.ordinal).ok_or("source key")?;
    let direction = if callback.teleport.is_some() {
        StepDirection::East
    } else {
        StepDirection::South
    };
    let original = {
        let map = owner.bundle_map().ok_or("map")?;
        match callback.effects.ground_scene.as_ref().ok_or("scene")? {
            GroundScene::Rotate { cells } => GroundScene::rotation_edges(cells)
                .map(|(from, to)| {
                    let pos = tile(from);
                    let base = map
                        .overlay
                        .base()
                        .tile(pos.x, pos.y, pos.floor)
                        .ok_or("board tile")?;
                    let id = *base.ids().get(1).ok_or("pillow")?;
                    let appearance = map
                        .facts
                        .base_entry(pos, 1, id)
                        .ok_or("pillow facts")?
                        .appearance_id;
                    Ok((tile(to), appearance))
                })
                .collect::<TestResult<Vec<_>>>()?,
            GroundScene::Solve { .. } => Vec::new(),
        }
    };
    let command = if variant == "solved-stopped" {
        interrupt(owner, admitted, harness, callback, origin).await?;
        3
    } else {
        1
    };
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(1))
        .ok_or("pacing")?;
    let payload = encode_step_intent(direction);
    let reply = wire(owner, admitted, command, 1, payload.clone()).await?;
    // The STEP is acknowledged before its callback publishes.
    let settled = owner
        .settle_step_publications(actor, admitted.game_session_id)
        .await;
    // Name the drain result that stopped the settle, only when the assert below fails.
    let mut stopped = String::new();
    if !settled {
        let pending = owner
            .states
            .step_publications
            .contains(actor, admitted.game_session_id);
        let drain = owner
            .drain_step_publication(actor, admitted.game_session_id)
            .await;
        stopped = format!("pending={pending} next_drain={drain:?}");
    }
    assert!(settled, "{stopped}");
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    let expected = match callback.teleport {
        Some(landing) if solved => landing,
        Some(_) => origin,
        None => at,
    };
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(expected)
    );
    if let Some(GroundScene::Solve { groups }) = &callback.effects.ground_scene {
        use crate::gameplay_transport::{item_ref_admission::pinned_index, loop_move::loop_ground};
        use crate::map::view::compose_tile;
        let map = owner.bundle_map().ok_or("map")?;
        let index = {
            let runtime = owner.runtime.lock().await;
            pinned_index(&runtime, owner.active_generation).ok_or("Item index")?
        };
        let ground = loop_ground(owner, map.overlay.base(), Some(index))
            .await
            .ok_or("Ground")?;
        let facts = ground.facts(&map.facts);
        let mut distribution = std::collections::BTreeMap::new();
        for position in groups.iter().flat_map(|group| &group.cells) {
            let stack = compose_tile(ground.overlay(), &facts, tile(*position))
                .map_err(debug)?
                .ok_or("board tile")?;
            let [_, pillow] = stack.entries.as_slice() else {
                return Err("one pillow per tile after exit".into());
            };
            *distribution
                .entry(pillow.facts.appearance_id)
                .or_insert(0_usize) += 1;
            assert_eq!(
                matches!(pillow.source, crate::map::view::EntrySource::Ground(_)),
                ground
                    .overlay()
                    .tile(tile(*position))
                    .is_some_and(|view| view.is_hidden(1))
            );
        }
        let expected = groups
            .iter()
            .map(|group| {
                Ok((
                    *group.appearances.last().ok_or("solution appearance")?,
                    group.cells.len(),
                ))
            })
            .collect::<TestResult<std::collections::BTreeMap<_, _>>>()?;
        assert_eq!(distribution, expected);
        assert_eq!(
            map.facts.movement_effects_since(0).last().map(|e| e.1),
            Some(tile(if solved {
                callback.teleport.ok_or("exit landing")?
            } else {
                origin
            }))
        );
        if solved {
            assert!(!GroundScene::solved(groups, |at| {
                compose_tile(ground.overlay(), &facts, tile(at))
                    .ok()??
                    .entries
                    .get(1)
                    .map(|entry| entry.facts.appearance_id)
            }));
        }
        return Ok(());
    }
    let board = async |owner: &ComposedFreshAdmission<'_, '_, '_>| -> TestResult<Vec<[u8; 16]>> {
        use crate::gameplay_transport::{item_ref_admission::pinned_index, loop_move::loop_ground};
        use crate::map::overlay::AddedItem;

        let map = owner.bundle_map().ok_or("map")?;
        let index = {
            let runtime = owner.runtime.lock().await;
            pinned_index(&runtime, owner.active_generation).ok_or("Item index")?
        };
        let ground = loop_ground(owner, map.overlay.base(), Some(index))
            .await
            .ok_or("Ground")?;
        let facts = ground.facts(&map.facts);
        let mut ids = Vec::new();
        for &(to, appearance) in &original {
            let tile = ground.overlay().tile(to).ok_or("moved Ground tile")?;
            let [entry] = tile.added() else {
                return Err("one moved pillow per tile".into());
            };
            let AddedItem::Ground(item) = entry.item() else {
                return Err("durable pillow".into());
            };
            assert!(tile.is_hidden(1), "base pillow consumed through MINT");
            assert_eq!(
                facts
                    .added_entry(entry.item())
                    .ok_or("Ground facts")?
                    .appearance_id,
                appearance
            );
            ids.push(item.item_instance_id);
        }
        Ok(ids)
    };
    let ids = board(owner).await?;
    assert_eq!(
        ids.iter()
            .copied()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        original.len()
    );
    let plate = |map: &crate::map::boot::BundleMap| -> TestResult<u16> {
        let base = map
            .overlay
            .base()
            .tile(at.x, at.y, at.floor)
            .ok_or("plate tile")?;
        let id = *base
            .ids()
            .get(usize::from(source.ordinal))
            .ok_or("plate ordinal")?;
        Ok(map
            .facts
            .base_entry(tile(at), source.ordinal, id)
            .ok_or("plate facts")?
            .appearance_id)
    };
    let map = owner.bundle_map().ok_or("map")?;
    assert_eq!(plate(map)?, 430);
    let press_revision = map.facts.object_revision(source_key);
    assert!(press_revision > 0);
    let reply = wire(owner, admitted, 1, 1, payload).await?;
    // The STEP is acknowledged before its callback publishes.
    assert!(
        owner
            .settle_step_publications(actor, admitted.game_session_id)
            .await
    );
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    assert_eq!(board(owner).await?, ids);
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(1))
        .ok_or("pacing")?;
    let reply = wire(
        owner,
        admitted,
        2,
        1,
        encode_step_intent(StepDirection::North),
    )
    .await?;
    assert_eq!(
        decode_step_result(&reply).map_err(debug)?,
        StepDisposition::Moved
    );
    let map = owner.bundle_map().ok_or("map")?;
    assert_eq!(plate(map)?, source.appearance);
    assert!(map.facts.object_revision(source_key) > press_revision);
    Ok(())
}
