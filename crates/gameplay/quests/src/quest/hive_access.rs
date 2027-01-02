//! Hive Born's personal scent permit uses the existing QuestState timestamp owner.
//! Wiki56902@930222:20 (c8dd90a99df4f596c9db4b3231b19e9d3c1ad70b306d37f9e4b37d90fb207d0b):
//! fifty Favour Points buy seven days. Eastern access is stage2, western stage3.
//! Gate positions/appearances and outer-route stairs are native B3. Per-floor west/east
//! gate families and entry sides are explicit native choices, not donor Lua conditions.
//! In particular, floor5's western gate has x33534: a global x threshold is incorrect.
//! Outward crossings remain available after the personal scent or World stage expires.
//! Crystal hive_gates.lua:3-24 SHA4bb33cb5df62c5619cea16effdc571f1765e60065866813c6228ab273218834b
//! supplies the per-appearance axis and opposite-side destination.
use super::world_callbacks::{Callback, Position, Selector, Trigger};
use crate::quest::native_facts::{Reader, facts, record, rows};

facts! {
    "../../../../../content/quests/native-facts/hive-access.json",
    pub FAVOUR: text,
    pub PURCHASED: text,
    pub BUY: text,
    pub DURATION_SECONDS: i64,
    pub INSECTOID_QUEST: text,
    pub COSTUME_ROOM_STAGE: u8,
    BONUS_TASK: u8,
    BASE_FAVOUR: i64,
    BONUS_FAVOUR: i64,
    GATE_PREFIX: text,
    X_AXIS_START: u16,
    Y_AXIS_FIRST: u16,
    Y_AXIS_LAST: u16,
    REJECTION: text,
    FIRST_KEY: text,
    FIRST_REQUIRED: i64,
    SECOND_KEY: text,
    SECOND_REQUIRED: i64,
    THIRD_KEY: text,
    THIRD_REQUIRED: i64,
    EAST_CELL: text,
    WEST_CELL: text,
    EAST_KEY: text,
    EAST_REQUIRED: u8,
    WEST_KEY: text,
    WEST_REQUIRED: u8,
}

pub const fn favour_reward(task: u8) -> i64 {
    if task < BONUS_TASK {
        BASE_FAVOUR
    } else {
        BONUS_FAVOUR
    }
}
pub fn permit_valid(purchased: i64, now: i64) -> bool {
    purchased > 0
        && now >= purchased
        && i128::from(now) - i128::from(purchased) < i128::from(DURATION_SECONDS)
}
/// BR 45931@401315: each claim checks the lifetime total without spending it.
pub fn costume_claim_requirement(key: &str) -> Option<i64> {
    match key {
        FIRST_KEY => Some(FIRST_REQUIRED),
        SECOND_KEY => Some(SECOND_REQUIRED),
        THIRD_KEY => Some(THIRD_REQUIRED),
        _ => None,
    }
}

/// Each committed Orockle turn-in awards as much War Experience as Favour.
/// The receipt survives both scent purchases and World occurrence changes.
pub fn war_experience_sources() -> impl Iterator<Item = (&'static str, i64)> {
    use super::shared_world_progress::{BINDINGS, SharedAction};
    BINDINGS.iter().filter_map(|binding| match binding.action {
        SharedAction::HiveTask(task) => Some((binding.key, favour_reward(task))),
        _ => None,
    })
}

#[derive(Clone, Copy, Debug)]
pub struct Gate {
    pub appearance: u16,
    pub position: Position,
    pub minimum_stage: u8,
    pub outer_route: Position,
}
const fn position(reader: &mut Reader) -> Position {
    record!(
        reader,
        Position {
            x: u16,
            y: u16,
            floor: i8
        }
    )
}

const fn read_gate(reader: &mut Reader) -> Gate {
    record!(
        reader,
        Gate {
            appearance: u16,
            position: position,
            minimum_stage: u8,
            outer_route: position
        }
    )
}

pub const GATES: [Gate; 48] = rows!(
    "../../../../../content/quests/native-facts/hive-gates.json",
    48,
    read_gate,
    |a, b| a.position.x == b.position.x
        && a.position.y == b.position.y
        && a.position.floor == b.position.floor
);
pub fn gate_key(index: usize) -> String {
    format!("{GATE_PREFIX}{index}")
}
pub fn gate(key: &str) -> Option<&'static Gate> {
    let index = key.strip_prefix(GATE_PREFIX)?.parse::<usize>().ok()?;
    GATES.get(index).filter(|_| key == gate_key(index))
}

/// Inner journal checkpoints observe the same stage and scent as their gates.
pub fn checkpoint_stage(key: &str) -> Option<u8> {
    match key {
        _ if key.starts_with(EAST_CELL) => Some(EAST_REQUIRED),
        _ if key.starts_with(WEST_CELL) => Some(WEST_REQUIRED),
        EAST_KEY => Some(EAST_REQUIRED),
        WEST_KEY => Some(WEST_REQUIRED),
        _ => None,
    }
}
/// The frozen actor is on the inner side; crossing moves toward the bound outer route.
pub fn is_egress(key: &str, actor: Position) -> bool {
    let Some(gate) = gate(key) else {
        return false;
    };
    if actor.floor != gate.position.floor {
        return false;
    }
    let (source, barrier, outer) = if gate.appearance < X_AXIS_START {
        (actor.y, gate.position.y, gate.outer_route.y)
    } else {
        (actor.x, gate.position.x, gate.outer_route.x)
    };
    (outer > barrier && source < barrier) || (outer < barrier && source > barrier)
}
/// This key is derived only by the server from its frozen actor snapshot. It is not
/// registered as a callback selector and never replaces the original source/CAS key.
pub fn observation_key(key: &str, actor: Position) -> String {
    if is_egress(key, actor) {
        format!("{key}/exit")
    } else {
        key.into()
    }
}
pub fn exit_gate(key: &str) -> Option<&'static Gate> {
    gate(key.strip_suffix("/exit")?)
}

pub fn destination(key: &str, actor: Position) -> Option<Position> {
    let gate = gate(key)?;
    if actor.floor != gate.position.floor {
        return None;
    }
    let mut target = gate.position;
    if (Y_AXIS_FIRST..=Y_AXIS_LAST).contains(&gate.appearance) {
        if actor.y == target.y {
            return None;
        }
        target.y = if actor.y > target.y {
            target.y.checked_sub(1)?
        } else {
            target.y.checked_add(1)?
        };
    } else {
        if actor.x == target.x {
            return None;
        }
        target.x = if actor.x > target.x {
            target.x.checked_sub(1)?
        } else {
            target.x.checked_add(1)?
        };
    }
    Some(target)
}
/// The Hive callbacks on objects of the map: the gates, then the objects of the shared tasks.
pub fn callbacks() -> Vec<Callback> {
    let mut callbacks = gate_callbacks();
    callbacks.extend(super::shared_world_progress::object_callbacks());
    callbacks
}
fn gate_callbacks() -> Vec<Callback> {
    GATES.iter().enumerate().map(|(index,gate)|Callback {
        step_requirements: None,
        use_range: 1,
        disguise: None,
        state_operations: Vec::new(),
        completes: false,
        premium_required: false,
        present: Vec::new(),
        required_travel: Vec::new(),
        failure_teleport: None, track_initials: Default::default(), required_completed_quests: Vec::new(), admission: None, requires_premium: false,actor_kind: Default::default(), opening_only: false, requires_world_admission: false, facing: None, state_ops: Vec::new(), world_requirements: Vec::new(),
        key:gate_key(index),quest:super::shared_world_progress::HIVE_QUEST.into(),trigger:Trigger::Use,
        selector:Selector { target_definition: None,
        position_aliases: Vec::new(),
        ordinal: None,native: None,position:Some(gate.position),unique:None,action:None,appearance:Some(gate.appearance)},
        lever:None,reversible:false,passages:vec![],teleport:Some(gate.position),storage:vec![],minimum_level:None, character_requirements: None,
        experience: None, world_change: None,monk_reward:None,offerings:vec![],item_on_target:None,return_on_failure:false,
        failure_message:Some(REJECTION.into()),success_message:None,native_rule:None,effects:Default::default(),remote_teleport:None,item_reward:None,reward_bundle:false,achievements:vec![],activation:None,requirements:None,
        sources:vec!["crystalserver:9f5a72c64b87b222a0c8f7c130dadf8e2f125c6d:data/scripts/actions/objects/hive_gates.lua:3-24; wiki56902@930222:20; native B3 exact gates, authored east/west membership".into()],
    }).collect()
}

#[cfg(test)]
#[path = "hive_access_tests.rs"]
mod tests;
