//! Read-only adapter to the shared QMECH ordered Ground rule owner.
use super::super::ground_stack::{
    GroundStackEntry as NativeGroundStackFact, GroundStackRequirement, GroundStackSnapshot,
    StackItemRequirement, match_stack,
};
use super::Position;
use serde::{Deserialize, Serialize};

/// Stable M02 wire shape, shared with the durable Ground participant.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GroundStackEntry {
    pub item: String,
    pub count: u32,
}

/// The caller proves exact custody and definition revision before supplying facts.
pub struct GroundStackFact<'a> {
    pub instance: [u8; 16],
    pub item: &'a str,
    pub count: u32,
}

fn requirement(position: Position, required: &[GroundStackEntry]) -> GroundStackRequirement {
    GroundStackRequirement {
        position,
        items: required
            .iter()
            .map(|r| StackItemRequirement {
                item: r.item.clone(),
                revision: "definition-r1".into(),
                quantity: r.count,
            })
            .collect(),
    }
}

pub(super) fn valid(required: &[GroundStackEntry]) -> bool {
    !required.is_empty()
        && required.len() <= super::MAX_EFFECTS
        && required.iter().all(|r| r.count <= 100)
        && requirement(
            Position {
                x: 0,
                y: 0,
                floor: 0,
            },
            required,
        )
        .validate()
        .is_ok()
}

/// Compare native facts with their actual append ordinals and definition revisions.
/// A readset is never a write permit; the durable participant retains its own locks.
pub fn ground_stack_matches_at(
    position: Position,
    required: &[GroundStackEntry],
    mut observed: impl Iterator<Item = Option<NativeGroundStackFact>>,
) -> bool {
    if !valid(required) {
        return false;
    }
    let mut entries = Vec::with_capacity(required.len());
    for _ in required {
        let Some(Some(actual)) = observed.next() else {
            return false;
        };
        if actual.instance == [0; 16] {
            return false;
        }
        entries.push(actual);
    }
    if observed.next().is_some() {
        return false;
    }
    match_stack(
        &requirement(position, required),
        &GroundStackSnapshot { position, entries },
    )
    .is_ok_and(|witness| witness.is_some())
}

/// Compatibility for already-qualified ordered observations. Global position,
/// revision and custody are proved by the caller; this compares the local sequence.
pub fn ground_stack_matches<'a>(
    required: &[GroundStackEntry],
    observed: impl Iterator<Item = Option<GroundStackFact<'a>>>,
) -> bool {
    ground_stack_matches_at(
        Position {
            x: 0,
            y: 0,
            floor: 0,
        },
        required,
        observed.enumerate().map(|(ordinal, fact)| {
            let fact = fact?;
            Some(NativeGroundStackFact {
                instance: fact.instance,
                item: fact.item.into(),
                revision: "definition-r1".into(),
                quantity: fact.count,
                ordinal: u64::try_from(ordinal).ok()?.checked_add(1)?,
            })
        }),
    )
}

#[cfg(test)]
#[path = "ground_stack_contract_tests.rs"]
mod tests;
