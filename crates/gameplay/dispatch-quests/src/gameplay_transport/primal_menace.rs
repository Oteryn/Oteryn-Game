//! Crystal 201189f the_primal_menace.lua:156-347: the actual Instance owner's
//! cadence schedules source beasts/pods and retires beasts into Fungosaurus.

use crate::foundation::{ChannelRuntimeV1, ExactActorRef, MovementLocalPosition};

pub fn admit_source_creature(
    runtime: &mut ChannelRuntimeV1,
    key: &str,
    position: MovementLocalPosition,
) -> Option<ExactActorRef> {
    let policy = runtime.companion_policy(key).ok()?;
    if policy.definition_key != key {
        return None;
    }
    let actor = runtime
        .admit_encounter_actor(key, policy.maximum_health, position)
        .ok()?;
    if runtime.install_creature_policy(actor, key).is_err() {
        let _ = runtime.remove_encounter_actor(actor);
        return None;
    }
    Some(actor)
}

pub const PLUNDER_PATRIARCH_KEY: &str = "oteryn:creature.plunder_patriarch";

/// Crystal creature.lua:1-34 with radius 4: the first ring around the death that has a free
/// tile, and on that ring the tile nearest the player. Radius 0 is the dying creature's own
/// tile, which the donor's creature count always refuses.
pub fn closest_free(
    around: MovementLocalPosition,
    player: MovementLocalPosition,
    free: impl Fn(MovementLocalPosition) -> bool,
) -> Option<MovementLocalPosition> {
    (1..=4_i32).find_map(|radius| {
        // The donor's walk: from the south-west corner north, east, south, then west.
        let start = (around.x - radius, around.y + radius);
        (0..radius * 8)
            .scan(start, |at, step| {
                let (x, y) = match step / (radius * 2) {
                    0 => (0, -1),
                    1 => (1, 0),
                    2 => (0, 1),
                    _ => (-1, 0),
                };
                *at = (at.0 + x, at.1 + y);
                Some(MovementLocalPosition {
                    x: at.0,
                    y: at.1,
                    floor: around.floor,
                })
            })
            .filter(|at| free(*at))
            .min_by_key(|at| (at.x - player.x).abs().max((at.y - player.y).abs()))
    })
}
