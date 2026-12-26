//! A live Timira attempt owns its two shared chest placements and eligible players.
use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::{self, APPEARANCE, Room};
use oteryn_gameplay_quests::quest::world_callbacks::timira_group::{Operation, Route, route};
use std::sync::Mutex;

type Player = (ExactActorRef, GameSessionId);
type Scope = (
    crate::foundation::RuntimeScopeRefV1,
    crate::foundation::ScopeOwnershipGeneration,
);

pub(super) struct Attempt {
    scope: Scope,
    party: Vec<Player>,
    opened: [bool; 2],
    admission: CommandRef,
    expires: u64,
    group: GroupProgress,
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
        attempt.scope == runtime.encounter_owner_scope() && attempt.party == [player]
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

fn project(map: &BundleMap, opened: [bool; 2]) {
    for room in Room::ALL {
        let position = tile(room.position());
        map.facts
            .project_light_period_item(position, APPEARANCE, opened[room.index()], 0);
    }
}

fn in_trial(at: MovementLocalPosition) -> bool {
    match at.floor {
        floor if floor == BONUS_TRIAL.water_floor => {
            (BONUS_TRIAL.water_x.0..=BONUS_TRIAL.water_x.1).contains(&at.x)
                && (BONUS_TRIAL.water_y.0..=BONUS_TRIAL.water_y.1).contains(&at.y)
        }
        floor if floor == BONUS_TRIAL.corruption_floor => {
            ((BONUS_TRIAL.corruption_x.0..=BONUS_TRIAL.corruption_x.1).contains(&at.x)
                && (BONUS_TRIAL.corruption_y.0..=BONUS_TRIAL.corruption_y.1).contains(&at.y))
                || ((BONUS_TRIAL.passage_x.0..=BONUS_TRIAL.passage_x.1).contains(&at.x)
                    && (BONUS_TRIAL.passage_y.0..=BONUS_TRIAL.passage_y.1).contains(&at.y))
        }
        _ => false,
    }
}

#[derive(Clone, Copy)]
pub(super) struct GroupTurn {
    admission: CommandRef,
    operation: Operation,
    joins_existing: bool,
}

impl GroupTurn {
    pub(super) const fn admission(self) -> CommandRef {
        self.admission
    }

    pub(super) const fn joins_existing(self) -> bool {
        self.joins_existing
    }
}

#[derive(Default)]
struct GroupProgress {
    charges: [Vec<CommandRef>; 2],
    claims: [Vec<(Player, CommandRef)>; 2],
    downstream_started: [bool; 2],
}

impl GroupProgress {
    fn minimum(room: Room) -> usize {
        match room {
            Room::Water => BONUS_TRIAL.water_minimum,
            Room::Corruption => BONUS_TRIAL.corruption_minimum,
        }
    }
}

impl Attempt {
    fn live(&self, runtime: &ChannelRuntimeV1, spells: &ChannelSpellStates, now: u64) -> bool {
        self.scope == runtime.encounter_owner_scope()
            && now < self.expires
            && self.party.iter().any(|(actor, _)| {
                !spells.is_dead(*actor)
                    && runtime
                        .read_actor_position(*actor)
                        .is_ok_and(|at| in_trial(at.position()))
            })
    }

    pub(super) fn group_member(&self, player: Player) -> bool {
        self.party.len() > 1 && self.party.contains(&player)
    }

    fn try_open(&mut self, map: &BundleMap, room: Room) {
        let index = room.index();
        if !self.opened[index] && self.group.charges[index].len() == GroupProgress::minimum(room) {
            self.opened[index] = project_passage(map, room, true);
        }
    }

    fn prepare_group_turn(
        &self,
        runtime: &ChannelRuntimeV1,
        player: Player,
        operation: Operation,
        callback: &Callback,
        cause: QuestCause,
        pending: &Mutex<std::collections::HashMap<GameSessionId, Pending>>,
    ) -> Option<GroupTurn> {
        if !self.group_member(player) {
            return None;
        }
        let at = runtime.read_actor_position(player.0).ok()?.position();
        let command = command(cause)?;
        let others = || -> Option<usize> {
            Some(
                pending
                    .lock()
                    .ok()?
                    .values()
                    .filter(|turn| {
                        turn.callback == callback.key
                            && turn.cause != cause
                            && self.party.contains(&(turn.actor, turn.session))
                    })
                    .count(),
            )
        };
        let joins_existing = matches!(operation, Operation::Passage(room) if self.group.downstream_started[room.index()]);
        let admitted = match operation {
            Operation::Bucket => in_chamber(at, Room::Water) && !self.opened[Room::Water.index()],
            Operation::Charge(room) => {
                let charges = &self.group.charges[room.index()];
                in_chamber(at, room)
                    && (charges.contains(&command)
                        || charges.len() + others()? < GroupProgress::minimum(room))
            }
            Operation::Claim(room) => {
                in_chamber(at, room)
                    && self.opened[room.index()]
                    && !self.group.claims[room.index()]
                        .iter()
                        .any(|(who, paid)| *who == player && *paid != command)
            }
            Operation::Passage(room) => {
                in_chamber(at, room)
                    && self.opened[room.index()]
                    && (joins_existing || others()? == 0)
            }
            Operation::Exit => in_trial(at),
        };
        admitted.then_some(GroupTurn {
            admission: self.admission,
            operation,
            joins_existing,
        })
    }
}

pub(super) fn holds_trial(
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

pub(super) fn shared_charge_active(
    owner: &Mutex<Option<Attempt>>,
    runtime: &ChannelRuntimeV1,
    player: Player,
    now: u64,
) -> Option<bool> {
    let current = owner.lock().ok()?;
    let attempt = current.as_ref().filter(|attempt| {
        attempt.scope == runtime.encounter_owner_scope() && attempt.group_member(player)
    })?;
    Some(now < attempt.expires && !attempt.opened[Room::Corruption.index()])
}

pub(super) fn group_turn(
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

pub(super) fn group_settle(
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

pub(super) fn passage_party(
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

pub(super) fn passage_started(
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

fn command(cause: QuestCause) -> Option<CommandRef> {
    match cause {
        QuestCause::Use(command) | QuestCause::Step(command) => Some(command),
        _ => None,
    }
}

fn in_chamber(at: MovementLocalPosition, room: Room) -> bool {
    match room {
        Room::Water => {
            at.floor == BONUS_TRIAL.water_floor
                && (BONUS_TRIAL.water_x.0..=BONUS_TRIAL.water_x.1).contains(&at.x)
                && (BONUS_TRIAL.water_y.0..=BONUS_TRIAL.water_y.1).contains(&at.y)
        }
        Room::Corruption => {
            at.floor == BONUS_TRIAL.corruption_floor
                && (BONUS_TRIAL.corruption_x.0..=BONUS_TRIAL.corruption_x.1).contains(&at.x)
                && (BONUS_TRIAL.corruption_y.0..=BONUS_TRIAL.corruption_y.1).contains(&at.y)
        }
    }
}

fn project_passage(map: &BundleMap, room: Room, opened: bool) -> bool {
    use crate::map::view::MapFacts;
    let (x, y, floor) = match room {
        Room::Water => BONUS_TRIAL.water_gate,
        Room::Corruption => BONUS_TRIAL.corruption_gate,
    };
    let pos = TilePos { x, y, floor };
    let Some(base) = map.overlay.base().tile(x, y, floor) else {
        return false;
    };
    let Some((id, _)) = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(1)
    else {
        return false;
    };
    let Some(key) = placement_key(pos, 1) else {
        return false;
    };
    let appearance = if opened {
        BONUS_TRIAL.open
    } else {
        BONUS_TRIAL.closed
    };
    if map
        .facts
        .base_entry(pos, 1, *id)
        .is_some_and(|entry| entry.appearance_id == appearance)
    {
        return true;
    }
    let Some(after) = map.facts.movement_item_facts(appearance) else {
        return false;
    };
    map.facts.apply_quest_callback(
        key,
        map.facts.object_revision(key),
        after,
        &[],
        &[(key, after, opened)],
        false,
        None,
    )
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct BonusTrial {
    water_x: (i32, i32),
    water_y: (i32, i32),
    corruption_x: (i32, i32),
    corruption_y: (i32, i32),
    passage_x: (i32, i32),
    passage_y: (i32, i32),
    water_gate: (u16, u16, i8),
    corruption_gate: (u16, u16, i8),
    duration_us: u64,
    open: u16,
    closed: u16,
    water_minimum: usize,
    water_floor: i16,
    corruption_minimum: usize,
    corruption_floor: i16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static BONUS_TRIAL: std::sync::LazyLock<BonusTrial> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-bonus.json"
    ))
    .expect("invalid timira-bonus content")
});

#[test]
fn loads_bonus_trial() {
    assert!(BONUS_TRIAL.closed != BONUS_TRIAL.open);
}
