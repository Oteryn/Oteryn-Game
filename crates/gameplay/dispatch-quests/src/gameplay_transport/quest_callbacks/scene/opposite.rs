use super::*;
use oteryn_gameplay_dispatch_core::gameplay_transport::map_door::doorway_occupied;
use oteryn_gameplay_quests::quest::world_callbacks::SceneEdits;

pub(super) fn closes(map: &BundleMap, scene: &SceneEdits) -> Result<bool, UseDisposition> {
    let mut present = 0;
    for edit in &scene.open {
        present += map
            .facts
            .movement_items(tile(edit.position))
            .iter()
            .filter(|entry| Some(entry.facts.appearance_id) == edit.remove)
            .count();
    }
    match present {
        0 => Ok(true),
        n if n == scene.open.len() => Ok(false),
        _ => Err(UseDisposition::StaleState),
    }
}

pub(crate) fn occupied(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
    at: TilePos,
    scene: &SceneEdits,
    close: bool,
) -> bool {
    scene.open.iter().any(|edit| {
        at.x == edit.position.x
            || (close && doorway_occupied(runtime, actor, at, tile(edit.position)))
    })
}
