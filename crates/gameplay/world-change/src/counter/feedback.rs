//! Fandom The Mage's Tower World Change/Spoiler, Details, and Crystal
//! 201189f8 creaturescripts_raging_mage_{1,2}.lua for the world broadcasts.
use super::{CounterKind, Credit, Key, PERSONAL_PHASE_GATES, PersonalPhaseGate};

crate::content_constants! {
    "../../../../../content/encounters/world-changes/phase-feedback.json",
    hit_lane: u8,
    early: Key,
    conversion: Key,
    defeat: Key,
    refusal: Key,
    destabilized: Key,
    collapse: Key,
}

pub const HIT_LANE: u8 = FACTS.hit_lane;
pub fn speech(
    kind: CounterKind,
    credit: Credit,
    changed: bool,
) -> Option<(PersonalPhaseGate, Key)> {
    let gate = PERSONAL_PHASE_GATES.into_iter().find(|g| g.kind == kind)?;
    let text = match (kind, credit, changed) {
        (CounterKind::MagesTower, Credit::Kill(1), false) => FACTS.early,
        (CounterKind::MagesTower, Credit::Kill(1), true) => FACTS.conversion,
        (CounterKind::MagesTower, Credit::Kill(2), true) => FACTS.defeat,
        _ => return None,
    };
    Some((gate, text))
}

pub fn refusal(kind: CounterKind) -> Option<Key> {
    (kind == CounterKind::MagesTower).then_some(FACTS.refusal)
}

pub fn announcement(kind: CounterKind, previous: u8, current: u8) -> Option<Key> {
    match (kind, previous, current) {
        (CounterKind::MagesTower, 1 | 2, 3) => Some(FACTS.destabilized),
        (CounterKind::MagesTower, 3, 4) => Some(FACTS.collapse),
        _ => None,
    }
}

#[test]
fn announce_each_transition_once() {
    let kind = CounterKind::MagesTower;
    assert_eq!(announcement(kind, 2, 3), Some(FACTS.destabilized));
    assert_eq!(announcement(kind, 3, 3), None);
    assert_eq!(announcement(kind, 3, 4), Some(FACTS.collapse));
    assert_eq!(announcement(kind, 4, 4), None);
    assert_eq!(
        refusal(kind),
        Some("You have not proven worthy in the dimensional struggle against the yielothax.")
    );
    assert!(speech(kind, Credit::Kill(2), false).is_none());
}
