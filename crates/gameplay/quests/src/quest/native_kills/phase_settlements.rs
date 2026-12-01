//! Source progress for terminal deaths proved by the shared encounter owner.
use super::{Counter, QuestComparison, QuestEffect, QuestEffectKind};

pub(super) const DREAM_COURTS: &str = "oteryn:quest.the_dream_courts_quest";

// Crystal 201189f, creaturescripts_bosses_mission_cults.lua:4,48-52:
// https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/cults_of_tibia/creaturescripts_bosses_mission_cults.lua
const DRUME: &str = "oteryn:quest-transition/native-kills/drume";

pub(super) const COUNTERS: &[Counter] = &[
    Counter {
        authored_stage: false,
        transition: "oteryn:quest-transition/native-kills/cults-essence",
        creature: "oteryn:creature.essence_of_malice",
        quest: "oteryn:quest.cults_of_tibia_quest",
        track: "oteryn:quest-progress/quest/u11_40/cults_of_tibia/humans/mission",
        gate: "oteryn:quest-progress/quest/u11_40/cults_of_tibia/humans/mission",
        maximum: 2,
        world_change: None,
        death_area: None,
    },
    Counter {
        authored_stage: false,
        transition: "oteryn:quest-transition/native-kills/dream-courts-faceless-bane",
        creature: "oteryn:creature.faceless_bane",
        quest: DREAM_COURTS,
        track: "oteryn:quest-progress/crystalserver/quest/u12_00/the_dream_courts/haunted_house/questline",
        gate: "oteryn:quest-progress/crystalserver/quest/u12_00/the_dream_courts/haunted_house/questline",
        maximum: 5,
        world_change: None,
        death_area: None,
    },
    Counter {
        authored_stage: false,
        transition: "oteryn:quest-transition/native-kills/dream-courts-nightmare-beast",
        creature: "oteryn:creature.the_nightmare_beast",
        quest: DREAM_COURTS,
        track: "oteryn:quest-progress/quest/u12_00/the_dream_courts/ward_stones/questline",
        gate: "oteryn:quest-progress/quest/u12_00/the_dream_courts/ward_stones/questline",
        maximum: 3,
        world_change: None,
        death_area: None,
    },
    Counter {
        authored_stage: false,
        transition: DRUME,
        creature: "oteryn:creature.drume",
        quest: super::super::hero_of_bounac::QUEST,
        track: super::super::hero_of_bounac::MISSION,
        gate: super::super::hero_of_bounac::MISSION,
        maximum: 5,
        world_change: None,
        death_area: None,
    },
];

pub(super) fn gate_bounds(counter: &Counter) -> Option<(i64, i64)> {
    if counter.transition == DRUME {
        return Some((4, 4));
    }
    COUNTERS
        .iter()
        .any(|entry| entry.transition == counter.transition)
        .then(|| {
            let before = counter.maximum - 1;
            // Dream Courts advances the donor pre-boss stage by one.
            (
                if counter.quest == DREAM_COURTS {
                    before
                } else {
                    0
                },
                before,
            )
        })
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
    #[test]
    fn drume_credit_requires_stage_four_and_the_terminal_encounter() -> Result<(), String> {
        let counter = super::super::counter(super::DRUME).ok_or("Drume terminal counter")?;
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
    for counter in COUNTERS {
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
