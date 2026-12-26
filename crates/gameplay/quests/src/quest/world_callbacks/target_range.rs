//! A shooting lane whose dummy changes while a player stands in it.
use super::{ActorKind, Callback, Position, Trigger};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Crystal movements_task_shooting.lua:21: the target dummy and the innocent target.
pub const TARGETS: [u16; 2] = [15710, 15711];

/// A step on the lane starts it. It ends when the player leaves the tile.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TargetRange {
    pub position: Position,
    /// One of [`TARGETS`] is drawn again after this time.
    pub every_seconds: u8,
}

/// The use row runs only while this target of the user's own lane is up, and takes it down.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TargetHit {
    pub position: Position,
    pub appearance: u16,
}

fn placed(at: Position) -> bool {
    at.x != 0 && at.y != 0 && (-15..=0).contains(&at.floor)
}

pub(super) fn valid(callback: &Callback) -> bool {
    let effects = &callback.effects;
    let player = callback.actor_kind == ActorKind::Player;
    effects.target_range.is_none_or(|range| {
        player
            && callback.trigger == Trigger::StepIn
            && callback
                .selector
                .position
                .is_some_and(|at| at != range.position)
            && placed(range.position)
            && (1..=60).contains(&range.every_seconds)
    }) && effects.target_hit.is_none_or(|hit| {
        player
            && callback.trigger == Trigger::Use
            && callback.has_state_writes()
            && placed(hit.position)
            && TARGETS.contains(&hit.appearance)
    })
}

/// Two rows of one cannon that ask for different targets never both apply.
pub(super) fn separate_targets(left: &Callback, right: &Callback) -> bool {
    matches!(
        (left.effects.target_hit, right.effects.target_hit),
        (Some(left), Some(right)) if left != right
    )
}

/// A hit without a lane that raises its target could never run.
pub(super) fn check_registry(callbacks: &[Callback]) -> Result<(), String> {
    let lanes = callbacks
        .iter()
        .filter_map(|row| row.effects.target_range)
        .map(|range| (range.position.x, range.position.y, range.position.floor))
        .collect::<BTreeSet<_>>();
    callbacks
        .iter()
        .find(|row| {
            row.effects.target_hit.is_some_and(|hit| {
                !lanes.contains(&(hit.position.x, hit.position.y, hit.position.floor))
            })
        })
        .map_or(Ok(()), |row| {
            Err(format!("callback {}: no lane raises its target", row.key))
        })
}
