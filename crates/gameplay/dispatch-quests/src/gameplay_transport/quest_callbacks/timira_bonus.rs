//! A live Timira attempt owns its two shared chest placements and eligible players.

use crate::durability::quest_state::QuestCause;
use crate::foundation::ChannelRuntimeV1;
use crate::map::boot::BundleMap;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::timira_bonus::{
    Attempt, BONUS_TRIAL, GroupProgress, GroupTurn, Player, command, project_passage,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_callbacks::{PendingCallbacks, tile};
use oteryn_gameplay_quests::quest::world_callbacks::Callback;
use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::{APPEARANCE, Room};
use oteryn_gameplay_quests::quest::world_callbacks::timira_group::{Operation, Route, route};
use std::sync::Mutex;

pub fn start(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    party: &[Player],
    cause: QuestCause,
    now: u64,
) {
    let QuestCause::Use(admission) = cause else {
        return;
    };
    let Ok(mut owner) = owner.lock() else { return };
    *owner = Some(Attempt {
        scope: runtime.encounter_owner_scope(),
        party: party.to_vec(),
        opened: [false; 2],
        admission,
        expires: now.saturating_add(BONUS_TRIAL.duration_us),
        group: GroupProgress::default(),
    });
    project(map, [false; 2]);
}

pub fn complete_room(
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
        attempt.scope == runtime.encounter_owner_scope() && attempt.party == [player]
    }) {
        attempt.opened[room.index()] = true;
        project(map, attempt.opened);
    }
}

pub fn sync(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    map: &BundleMap,
    now: u64,
) {
    let Ok(mut owner) = owner.lock() else { return };
    let Some(attempt) = owner.as_mut() else {
        return;
    };
    let scope = runtime.encounter_owner_scope();
    if attempt.scope.0 != scope.0 {
        return;
    }
    if !attempt.live(runtime, states, now) {
        if attempt.party.len() > 1 {
            for room in Room::ALL
                .into_iter()
                .filter(|room| attempt.opened[room.index()])
            {
                project_passage(map, room, false);
            }
        }
        project(map, [false; 2]);
        *owner = None;
    } else {
        for room in Room::ALL {
            attempt.try_open(map, room);
        }
        project(map, attempt.opened);
    }
}

pub fn project(map: &BundleMap, opened: [bool; 2]) {
    for room in Room::ALL {
        let position = tile(room.position());
        map.facts
            .project_light_period_item(position, APPEARANCE, opened[room.index()], 0);
    }
}

pub fn holds_trial(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    now: u64,
) -> bool {
    owner.lock().map_or(true, |active| {
        active
            .as_ref()
            .is_some_and(|attempt| attempt.live(runtime, states, now))
    })
}

#[allow(clippy::result_unit_err)]
pub fn group_turn(
    callbacks: &PendingCallbacks,
    runtime: &ChannelRuntimeV1,
    player: Player,
    callback: &Callback,
    cause: QuestCause,
    now: u64,
) -> Result<Option<GroupTurn>, ()> {
    let Some(route) = route(callback) else {
        return Ok(None);
    };
    let current = callbacks.timira_bonus.lock().map_err(|_| ())?;
    let Some(attempt) = current.as_ref().filter(|attempt| {
        attempt.scope == runtime.encounter_owner_scope()
            && attempt.party.len() > 1
            && now < attempt.expires
    }) else {
        return Ok(None);
    };
    let Route::Shared(operation) = route else {
        return Err(());
    };
    attempt
        .prepare_group_turn(
            runtime,
            player,
            operation,
            callback,
            cause,
            &callbacks.records,
        )
        .map(Some)
        .ok_or(())
}

pub fn group_settle(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    map: &BundleMap,
    turn: GroupTurn,
    player: Player,
    cause: QuestCause,
) {
    let Some(command) = command(cause) else {
        return;
    };
    let Ok(mut owner) = owner.lock() else { return };
    let Some(attempt) = owner.as_mut().filter(|attempt| {
        attempt.scope == runtime.encounter_owner_scope()
            && attempt.admission == turn.admission
            && attempt.group_member(player)
    }) else {
        return;
    };
    match turn.operation {
        Operation::Charge(room) => {
            let charges = &mut attempt.group.charges[room.index()];
            if charges.len() < GroupProgress::minimum(room) && !charges.contains(&command) {
                charges.push(command);
            }
            attempt.try_open(map, room);
            project(map, attempt.opened);
        }
        Operation::Claim(room) => {
            let claims = &mut attempt.group.claims[room.index()];
            if !claims.iter().any(|(who, _)| *who == player) {
                claims.push((player, command));
            }
        }
        Operation::Bucket | Operation::Passage(_) | Operation::Exit => {}
    }
}

pub fn passage_party(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    player: Player,
    callback: &Callback,
) -> Option<(Room, Vec<Player>, u64)> {
    let Route::Shared(Operation::Passage(room)) = route(callback)? else {
        return None;
    };
    let owner = owner.lock().ok()?;
    let attempt = owner.as_ref().filter(|attempt| {
        attempt.scope == runtime.encounter_owner_scope() && attempt.group_member(player)
    })?;
    Some((room, attempt.party.clone(), attempt.expires))
}

pub fn passage_started(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    room: Room,
    player: Player,
) {
    if let Ok(mut current) = owner.lock()
        && let Some(attempt) = current.as_mut().filter(|attempt| {
            attempt.scope == runtime.encounter_owner_scope() && attempt.group_member(player)
        })
    {
        attempt.group.downstream_started[room.index()] = true;
    }
}
