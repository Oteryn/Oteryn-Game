use crate::foundation::{
    ChannelRuntimeV1, MovementFacing, MovementLocalPosition, NpcPlacement, NpcPlacementError,
};
use oteryn_gameplay_world_change::daily::DailyWorldChanges;
use oteryn_gameplay_world_change::escort::{
    DOG_LADY, EscortState, NOODLES_NPC, PALACE, ROAMING, SETTLEMENT,
};

fn local((x, y, z): (u16, u16, i8)) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(x),
        y: i32::from(y),
        floor: i16::from(z),
    }
}

fn placement(at: MovementLocalPosition) -> Option<NpcPlacement> {
    Some(NpcPlacement {
        x: at.x.try_into().ok()?,
        y: at.y.try_into().ok()?,
        floor: (-at.floor).try_into().ok()?,
        direction: MovementFacing::South,
    })
}

fn reconcile(
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    destination: Option<MovementLocalPosition>,
    enterable: &impl Fn(MovementLocalPosition) -> bool,
    prefer_current: bool,
) -> Result<(), NpcPlacementError> {
    let visible = runtime.visible_players_and_npcs();
    let current = visible
        .npcs
        .iter()
        .find(|npc| runtime.npc_key(npc.actor) == Some(key));
    let Some(destination) = destination else {
        if let Some(npc) = current {
            runtime.remove_dynamic_npc_actor(npc.actor)?;
        }
        return Ok(());
    };
    if prefer_current
        && current.is_some_and(|npc| {
            npc.position.floor == destination.floor
                && npc.position.x.abs_diff(destination.x) <= 1
                && npc.position.y.abs_diff(destination.y) <= 1
        })
    {
        return Ok(());
    }
    let candidate = [
        (0, 0),
        (0, -1),
        (1, 0),
        (0, 1),
        (-1, 0),
        (1, -1),
        (1, 1),
        (-1, 1),
        (-1, -1),
    ]
    .into_iter()
    .map(|(dx, dy)| MovementLocalPosition {
        x: destination.x + dx,
        y: destination.y + dy,
        ..destination
    })
    .find(|position| {
        enterable(*position)
            && !visible
                .players
                .iter()
                .chain(&visible.creatures)
                .chain(visible.npcs.iter().filter(|npc| Some(*npc) != current))
                .any(|actor| actor.position == *position)
    });
    match (current, candidate.and_then(placement)) {
        (Some(npc), Some(next)) => {
            runtime.relocate_service_npc(npc.actor, next)?;
        }
        (None, Some(next)) => {
            runtime.place_dynamic_npc(key, next)?;
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn project(
    runtime: &mut ChannelRuntimeV1,
    day: &DailyWorldChanges,
    admitted: impl Fn(&str) -> bool,
    enterable: impl Fn(MovementLocalPosition) -> bool,
) -> Result<(), NpcPlacementError> {
    if let (Some(anchor), Some(state)) = (day.noodles_anchor, day.noodles_state)
        && admitted(NOODLES_NPC)
    {
        let wanted = match state {
            EscortState::Available => ROAMING.get(usize::from(anchor)).copied().map(local),
            EscortState::Following(character) => runtime.bound_character_position(&character),
            EscortState::Returned => Some(local(PALACE)),
        };
        reconcile(
            runtime,
            NOODLES_NPC,
            wanted,
            &enterable,
            matches!(state, EscortState::Following(_)),
        )?;
    }
    if day.dog_lady && admitted(DOG_LADY) {
        reconcile(
            runtime,
            DOG_LADY,
            Some(local(SETTLEMENT)),
            &enterable,
            false,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{PALACE, local, placement};

    #[test]
    fn escort_local_floor_is_runtime_and_placement_floor_is_native() {
        let at = local(PALACE);
        assert_eq!(at.floor, i16::from(PALACE.2));
        let placed = placement(at);
        assert_eq!(
            placed.map(|p| i16::from(p.floor)),
            Some(-i16::from(PALACE.2))
        );
    }
}
