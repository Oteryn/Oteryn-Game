//! Source progress for terminal deaths proved by the shared encounter owner.
use super::{Counter, QuestComparison, QuestEffect, QuestEffectKind};
use crate::quest::rule_bindings::KILLS;

pub(super) const DREAM_COURTS: &str = KILLS.dream_courts;

pub(super) fn counters() -> &'static [Counter] {
    &super::table::get().phase_settlements
}

/// The stored stages that one terminal death settles, from the row's `settles_from`.
pub(super) fn gate_bounds(counter: &Counter) -> Option<(i64, i64)> {
    super::table::get()
        .settles_from
        .iter()
        .find(|(transition, _, _)| *transition == counter.transition)
        .map(|&(_, minimum, maximum)| (minimum, maximum))
}

pub(super) fn effects(counter: &Counter) -> Option<Vec<QuestEffect>> {
    let (minimum, maximum) = gate_bounds(counter)?;
    let mut effects = vec![QuestEffect {
        track: counter.track.into(),
        from: if minimum == maximum {
            QuestComparison::Eq(minimum)
        } else {
            QuestComparison::Between(minimum, maximum)
        },
        effect: QuestEffectKind::Set(counter.maximum),
    }];
    if let Some(repeat) = super::repeat::for_transition(counter.transition) {
        effects.extend(repeat.effects());
    }
    Some(effects)
}

#[cfg(test)]
#[path = "phase_settlements_tests.rs"]
mod tests;

#[cfg(test)]
#[test]
fn review18_phase_settlements_registered_for_loader_and_progress() -> Result<(), String> {
    assert!(!counters().is_empty());
    for counter in counters() {
        assert!(!super::counters().any(|entry| entry.transition == counter.transition));
        assert!(super::counter(counter.transition).is_some());
        assert!(!super::active(&std::collections::BTreeMap::new()).contains(&counter.transition));
        let original = counter.transition();
        crate::quest::admission_binding::validate(&original, false)?;
        let mut changed = original;
        changed.effects[0].effect = crate::quest::QuestEffectKind::Add(2);
        assert!(crate::quest::admission_binding::validate(&changed, false).is_err());
        assert!(super::registered_counters()?.any(|entry| entry.transition == counter.transition));
    }
    Ok(())
}
