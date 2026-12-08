//! A live Timira attempt owns its two shared chest placements and eligible players.
use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::{self, APPEARANCE, Room};
use std::sync::Mutex;

pub(super) const LEVER: &str = "oteryn:quest-callback/authored-within-the-tides/timira-lever";
type Player = (ExactActorRef, GameSessionId);
type Scope = (
    crate::foundation::RuntimeScopeRefV1,
    crate::foundation::ScopeOwnershipGeneration,
);

pub(super) struct Attempt {
    scope: Scope,
    party: Vec<Player>,
    opened: [bool; 2],
}

impl Attempt {
    pub(super) fn admits(&self, runtime: &ChannelRuntimeV1, player: Player, room: Room) -> bool {
        self.scope == runtime.encounter_owner_scope()
            && self.party.contains(&player)
            && self.opened[room.index()]
    }
}

pub(super) fn matches_source(callback: &Callback, pos: TilePos, appearance: u16) -> bool {
    appearance == APPEARANCE
        && timira_chest::room(callback).is_some_and(|room| tile(room.position()) == pos)
}

pub(super) fn start(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    party: &[Player],
) {
    let Ok(mut owner) = owner.lock() else { return };
    *owner = Some(Attempt {
        scope: runtime.encounter_owner_scope(),
        party: party.to_vec(),
        opened: [false; 2],
    });
    project(map, [false; 2]);
}

pub(super) fn complete_room(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    player: Player,
    callback: &str,
) {
    let Some(room) = Room::from_completed_crystal(callback) else {
        return;
    };
    let Ok(mut owner) = owner.lock() else { return };
    if let Some(attempt) = owner.as_mut().filter(|attempt| {
        attempt.scope == runtime.encounter_owner_scope() && attempt.party.contains(&player)
    }) {
        attempt.opened[room.index()] = true;
        project(map, attempt.opened);
    }
}

pub(super) fn sync(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    map: &BundleMap,
) {
    let Ok(mut owner) = owner.lock() else { return };
    let Some(attempt) = owner.as_ref() else {
        return;
    };
    let scope = runtime.encounter_owner_scope();
    if attempt.scope.0 != scope.0 {
        return;
    }
    if attempt.scope != scope
        || !attempt.party.iter().any(|(actor, _)| {
            !states.is_dead(*actor)
                && runtime
                    .read_actor_position(*actor)
                    .is_ok_and(|at| in_trial(at.position()))
        })
    {
        project(map, [false; 2]);
        *owner = None;
    } else {
        project(map, attempt.opened);
    }
}

fn project(map: &BundleMap, opened: [bool; 2]) {
    for room in Room::ALL {
        let position = tile(room.position());
        map.facts
            .project_light_period_item(position, APPEARANCE, opened[room.index()], 0);
    }
}

fn in_trial(at: MovementLocalPosition) -> bool {
    match at.floor {
        10 => (33777..=33801).contains(&at.x) && (32673..=32700).contains(&at.y),
        9 => {
            ((33784..=33805).contains(&at.x) && (32701..=32713).contains(&at.y))
                || ((33806..=33828).contains(&at.x) && (32690..=32715).contains(&at.y))
        }
        _ => false,
    }
}
