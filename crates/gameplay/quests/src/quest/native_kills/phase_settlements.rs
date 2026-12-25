//! Source progress for terminal deaths proved by the shared encounter owner.
use super::{Counter, QuestComparison, QuestEffect, QuestEffectKind};

pub(super) const DREAM_COURTS: &str = "oteryn:quest.the_dream_courts_quest";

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
    Some(vec![QuestEffect {
        track: counter.track.into(),
        from: if minimum == maximum {
            QuestComparison::Eq(minimum)
        } else {
            QuestComparison::Between(minimum, maximum)
        },
        effect: QuestEffectKind::Set(counter.maximum),
    }])
}

#[cfg(test)]
mod tests {
    const DRUME: &str = "oteryn:quest-transition/native-kills/drume";

    #[test]
    fn drume_credit_requires_stage_four_and_the_terminal_encounter() -> Result<(), String> {
        let counter = super::super::counter(DRUME).ok_or("Drume terminal counter")?;
        assert_eq!(counter.gate_bounds(), (4, 4));
        assert_eq!(
            counter.transition().effects[0].effect,
            super::QuestEffectKind::Set(5)
        );
        for stage in 0..=5 {
            let tracks = [(counter.track.to_owned(), stage)].into_iter().collect();
            assert!(!super::super::active(&tracks).contains(&counter.transition));
            assert_eq!(
                super::super::active_encounter(&tracks).contains(&counter.transition),
                stage == 4
            );
        }
        Ok(())
    }

    #[test]
    fn cults_terminal_death_sets_humans_mission_to_two() {
        let counter = super::super::counter("oteryn:quest-transition/native-kills/cults-essence");
        assert!(
            counter.is_some(),
            "Cults terminal settlement is not registered"
        );
        if let Some(counter) = counter {
            let transition = counter.transition();
            assert_eq!(transition.effects.len(), 1);
            assert_eq!(transition.effects[0].effect, super::QuestEffectKind::Set(2));
            assert_eq!(counter.gate_bounds(), (0, 1));
            let mut tracks = std::collections::BTreeMap::new();
            assert!(super::super::active_encounter(&tracks).contains(&counter.transition));
            assert!(!super::super::active(&tracks).contains(&counter.transition));
            tracks.insert(counter.track.into(), 1);
            assert!(super::super::active_encounter(&tracks).contains(&counter.transition));
            assert!(!super::super::active(&tracks).contains(&counter.transition));
            tracks.insert(counter.track.into(), 2);
            assert!(!super::super::active_encounter(&tracks).contains(&counter.transition));
        }
    }
}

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
