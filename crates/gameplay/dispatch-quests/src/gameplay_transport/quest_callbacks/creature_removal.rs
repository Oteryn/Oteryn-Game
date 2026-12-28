//! Select and retire exact live generations in the committed callback's owner turn.

use crate::foundation::ChannelRuntimeV1;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::native;
use oteryn_gameplay_quests::quest::world_callbacks::{CreatureRemoval, Position};

pub fn publish(runtime: &mut ChannelRuntimeV1, removal: &CreatureRemoval) {
    let Ok(actors) = runtime.current_live_creature_census() else {
        return;
    };
    let Ok(stamp) = runtime.issue_owner_work() else {
        return;
    };
    let content = runtime.content_pin().server_artifact_digest();
    for actor in actors {
        let Some(position) = runtime
            .read_actor_position(actor)
            .ok()
            .and_then(|snapshot| native(snapshot.position()))
        else {
            continue;
        };
        if !removal.contains(Position {
            x: position.x,
            y: position.y,
            floor: position.floor,
        }) {
            continue;
        }
        let Ok(key) = runtime.current_live_creature_identity(actor) else {
            continue;
        };
        let Ok(key) = std::str::from_utf8(key) else {
            continue;
        };
        if removal.creatures.is_empty() || removal.creatures.iter().any(|name| name == key) {
            let key = key.to_owned();
            // Like a Crystal remove loop, each removal is independent. The native owner
            // refuses reserved or stale generations and supplies no death or reward.
            let _ = runtime.remove_current_native_encounter_subject(stamp, actor, &key, content);
        }
    }
}
