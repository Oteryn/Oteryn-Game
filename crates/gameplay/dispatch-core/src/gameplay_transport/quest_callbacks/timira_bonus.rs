//! Core part of `gameplay_transport::quest_callbacks::timira_bonus`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use oteryn_gameplay_quests::quest::world_callbacks::timira_chest;
use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::APPEARANCE;
use oteryn_gameplay_quests::quest::world_callbacks::timira_chest::Room;
use oteryn_gameplay_quests::quest::world_callbacks::timira_group::Operation;
use std::sync::Mutex;

pub(super) fn matches_source(callback: &Callback, pos: TilePos, appearance: u16) -> bool {
    appearance == APPEARANCE
        && timira_chest::room(callback).is_some_and(|room| tile(room.position()) == pos)
}

pub type Player = (ExactActorRef, GameSessionId);

pub type Scope = (
    crate::foundation::RuntimeScopeRefV1,
    crate::foundation::ScopeOwnershipGeneration,
);

pub struct Attempt {
    pub scope: Scope,
    pub party: Vec<Player>,
    pub opened: [bool; 2],
    pub admission: CommandRef,
    pub expires: u64,
    pub group: GroupProgress,
}

impl Attempt {
    pub fn admits(&self, runtime: &ChannelRuntimeV1, player: Player, room: Room) -> bool {
        self.scope == runtime.encounter_owner_scope()
            && self.party.contains(&player)
            && self.opened[room.index()]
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
pub struct GroupTurn {
    pub admission: CommandRef,
    pub operation: Operation,
    joins_existing: bool,
}

impl GroupTurn {
    pub const fn admission(self) -> CommandRef {
        self.admission
    }

    pub const fn joins_existing(self) -> bool {
        self.joins_existing
    }
}

#[derive(Default)]
pub struct GroupProgress {
    pub charges: [Vec<CommandRef>; 2],
    pub claims: [Vec<(Player, CommandRef)>; 2],
    pub downstream_started: [bool; 2],
}

impl GroupProgress {
    pub fn minimum(room: Room) -> usize {
        match room {
            Room::Water => BONUS_TRIAL.water_minimum,
            Room::Corruption => BONUS_TRIAL.corruption_minimum,
        }
    }
}

impl Attempt {
    pub fn live(&self, runtime: &ChannelRuntimeV1, spells: &ChannelSpellStates, now: u64) -> bool {
        self.scope == runtime.encounter_owner_scope()
            && now < self.expires
            && self.party.iter().any(|(actor, _)| {
                !spells.is_dead(*actor)
                    && runtime
                        .read_actor_position(*actor)
                        .is_ok_and(|at| in_trial(at.position()))
            })
    }

    pub fn group_member(&self, player: Player) -> bool {
        self.party.len() > 1 && self.party.contains(&player)
    }

    pub fn try_open(&mut self, map: &BundleMap, room: Room) {
        let index = room.index();
        if !self.opened[index] && self.group.charges[index].len() == GroupProgress::minimum(room) {
            self.opened[index] = project_passage(map, room, true);
        }
    }

    pub fn prepare_group_turn(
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

pub fn command(cause: QuestCause) -> Option<CommandRef> {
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

pub fn project_passage(map: &BundleMap, room: Room, opened: bool) -> bool {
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
pub struct BonusTrial {
    pub water_x: (i32, i32),
    pub water_y: (i32, i32),
    pub corruption_x: (i32, i32),
    pub corruption_y: (i32, i32),
    pub passage_x: (i32, i32),
    pub passage_y: (i32, i32),
    pub water_gate: (u16, u16, i8),
    pub corruption_gate: (u16, u16, i8),
    pub duration_us: u64,
    pub open: u16,
    pub closed: u16,
    pub water_minimum: usize,
    pub water_floor: i16,
    pub corruption_minimum: usize,
    pub corruption_floor: i16,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static BONUS_TRIAL: std::sync::LazyLock<BonusTrial> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/quests/timira-bonus.json"
    ))
    .expect("invalid timira-bonus content")
});

#[test]
fn loads_bonus_trial() {
    assert!(BONUS_TRIAL.closed != BONUS_TRIAL.open);
}
