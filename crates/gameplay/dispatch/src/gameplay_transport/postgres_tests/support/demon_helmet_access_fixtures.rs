//! The pinned World retains the bare Global lever and both unbound pad tiles.
use super::{
    TestResult,
    fixture::{debug, id},
    qc_pinned_world,
    quest_world_callbacks_fixtures::{callback, local},
    questpc8_authored_programmes_fixtures::{self, object_target, use_target},
};
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::GameSessionId;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::map::{
    boot::BundleWorld,
    overlay::TilePos,
    view::{MapFacts, placement_key},
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};

pub(super) const LEVER: &str = "demon-helmet-lever";
pub(super) const PADS: &str = "demon-helmet-walls-open";

pub(super) fn matches(name: &str) -> bool {
    matches!(name, LEVER | PADS)
}

pub(super) fn source(name: &str) -> TestResult<Position> {
    let selector = callback(name)?.selector;
    selector
        .position
        .or(selector.native.map(|native| native.position))
        .ok_or_else(|| "Demon Helmet source".into())
}

pub(super) fn start(name: &str) -> TestResult<Position> {
    let source = source(name)?;
    Ok(Position {
        x: source.x - u16::from(name == LEVER),
        y: source.y + 1,
        ..source
    })
}

fn tile(position: Position) -> TilePos {
    TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    }
}

pub(super) fn world(native: &NativeGameplayState, name: &str) -> TestResult<BundleWorld> {
    let row = callback(name)?;
    let scene = row.effects.scene.as_ref().ok_or("scene")?;
    let positions: Vec<_> = scene
        .open
        .iter()
        .flat_map(|edit| std::iter::once(edit.position).chain(edit.destination))
        .chain(scene.player_pads.iter().copied())
        .chain(scene.evacuate_close.iter().map(|move_| move_.players_to))
        .chain([source(name)?])
        .collect();
    qc_pinned_world::crop(native, start(name)?, &positions)
}

/// STEP acknowledges the tile before its callback runs, so settle the callback as well.
async fn step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    direction: StepDirection,
) -> TestResult {
    questpc8_authored_programmes_fixtures::step(owner, admitted, command, direction).await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    assert!(
        crate::gameplay_transport::within_operation(
            tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
            owner.settle_step_publications(actor, admitted.game_session_id),
        )
        .await?,
        "command={command} publication must settle"
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    name: &str,
) -> TestResult {
    if name == PADS {
        return exercise_pads(owner, admitted).await;
    }
    let lever = callback(LEVER)?;
    let source = lever.selector.native.ok_or("lever selector")?;
    let scene = lever.effects.scene.as_ref().ok_or("lever scene")?;
    let teleport = scene
        .open
        .iter()
        .find(|edit| edit.destination.is_some())
        .ok_or("portal edit")?;
    let landing = teleport.destination.ok_or("portal landing")?;
    let stone = scene
        .open
        .iter()
        .find(|edit| edit.remove.is_some())
        .ok_or("stone edit")?;
    let portal = tile(teleport.position);
    let stone_key = placement_key(tile(stone.position), 1).ok_or("stone placement")?;
    for (command, open) in [(1, true), (2, false), (3, true)] {
        let target = object_target(owner, tile(source.position), source.ordinal)?;
        assert_eq!(
            use_target(owner, admitted, command, &target).await?,
            UseDisposition::Committed
        );
        let map = owner.bundle_map().ok_or("map")?;
        assert_eq!(map.facts.base_hidden(stone_key), open);
        assert_eq!(
            map.facts.quest_portal_destination(portal, 0),
            open.then_some(tile(landing))
        );
        assert_eq!(
            map.facts
                .movement_items(portal)
                .iter()
                .any(|entry| Some(entry.facts.appearance_id) == teleport.create),
            open
        );
    }
    step(owner, admitted, 4, StepDirection::West).await?;
    step(owner, admitted, 5, StepDirection::North).await?;
    let west_steps = start(LEVER)?.x - 1 - portal.x;
    for command in 6..6 + u64::from(west_steps) {
        step(owner, admitted, command, StepDirection::West).await?;
    }
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(admitted.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        local(landing)
    );
    Ok(())
}

async fn exercise_pads(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let row = callback(PADS)?;
    let scene = row.effects.scene.as_ref().ok_or("wall scene")?;
    let [_, second] = scene.player_pads.as_slice() else {
        return Err("two source pads".into());
    };
    let walls = scene
        .open
        .iter()
        .map(|edit| placement_key(tile(edit.position), 1).ok_or("wall placement"))
        .collect::<Result<Vec<_>, _>>()?;

    step(owner, admitted, 1, StepDirection::North).await?;
    assert_walls(owner, &walls, false, "")?;
    step(owner, admitted, 2, StepDirection::South).await?;
    let other = {
        let mut runtime = owner.runtime.lock().await;
        let session = GameSessionId::decode(&id(51)).map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let other = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(other, local(*second))
            .map_err(debug)?;
        other
    };
    step(owner, admitted, 3, StepDirection::North).await?;
    let state = opener_state(owner, admitted, other, &scene.player_pads).await?;
    assert_walls(owner, &walls, true, &state)?;
    step(owner, admitted, 4, StepDirection::South).await?;
    assert_walls(owner, &walls, false, "")?;
    Ok(())
}

/// Every fact both wall openers read, for the failure message: they return without a reason.
async fn opener_state(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    other: crate::foundation::ExactActorRef,
    pads: &[Position],
) -> TestResult<String> {
    let map = owner.bundle_map().ok_or("map")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let pads: Vec<_> = pads
        .iter()
        .filter_map(|pad| placement_key(tile(*pad), 0))
        .map(|key| (map.facts.base_hidden(key), map.facts.object_revision(key)))
        .collect();
    Ok(format!(
        "fence={:?} walker={:?} dead={} control={:?} idle={} other={:?} dead={} melee={:?} scene={:?} pads={pads:?}",
        runtime.owner_fence().is_ok(),
        runtime.read_actor_position(actor),
        states.is_dead(actor),
        runtime
            .player_control_facts(actor, admitted.game_session_id)
            .map(|facts| facts.control_loss.is_none()),
        states.spell_idle(&runtime, actor, admitted.game_session_id),
        runtime.read_actor_position(other),
        states.is_dead(other),
        runtime.positioned_melee_census(),
        runtime.scene_actor_census(),
    ))
}

fn assert_walls(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    walls: &[u64],
    open: bool,
    state: &str,
) -> TestResult {
    let map = owner.bundle_map().ok_or("map")?;
    assert!(
        walls
            .iter()
            .all(|wall| map.facts.base_hidden(*wall) == open),
        "walls expected hidden={open}, hidden={:?} {state}",
        walls
            .iter()
            .map(|wall| map.facts.base_hidden(*wall))
            .collect::<Vec<_>>()
    );
    Ok(())
}
