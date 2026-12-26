use super::*;
use std::collections::BTreeMap;

#[test]
fn lower_spike_counts_only_deaths_inside_the_source_bounds() {
    let lower = party_hunt("oteryn:quest-transition/spike/lower/kill").expect("lower Spike");
    assert!(lower.contains(32120, 32470, 13));
    assert!(lower.contains(32345, 32710, 15));
    assert!(!lower.contains(32539, 32000, 15));
    assert!(!lower.contains(32539, 32000, 14));
    assert!(!lower.contains(32539, 32400, 15));
    assert!(!SPIKE_HUNTS[1].contains(32539, 32000, 15));
}

#[test]
fn exact_native_tower_floors_and_defender_multiplicity() {
    let catalogue =
        super::super::loader::load_embedded_quest_state("content-1").expect("catalogue");
    let catalogue = catalogue.catalogue();
    let mut state = BTreeMap::from([(PHASE.to_owned(), 2)]);
    for rule in OBJECTIVES.into_iter().filter(|rule| rule.quest == QUEST) {
        if let Some((track, _)) = rule.counter {
            state.insert(track.into(), 0);
        }
    }
    let dragon = OBJECTIVES[0];
    assert!(dragon.contains(32590, 31645, 5));
    assert!(!dragon.contains(32590, 31645, -5));
    assert!(!dragon.contains(32799, 31559, 5));
    for rule in OBJECTIVES
        .into_iter()
        .filter(|rule| rule.quest == QUEST)
        .skip(1)
    {
        let transition = catalogue
            .transition(rule.transition)
            .expect("bound transition");
        assert!(
            catalogue.evaluate(transition, &state, 0).is_err(),
            "upper defenders require the actual Dragon stage"
        );
    }
    let advance = |state: &mut BTreeMap<String, i64>, rule: KillObjective| {
        for change in catalogue
            .evaluate(
                catalogue.transition(rule.transition).expect("transition"),
                state,
                0,
            )
            .expect("earned stage")
        {
            state.insert(change.track, change.after);
        }
    };
    advance(&mut state, dragon);
    assert_eq!(state[PHASE], 3);
    assert!(
        catalogue
            .evaluate(
                catalogue.transition(dragon.transition).expect("dragon"),
                &state,
                0
            )
            .is_err()
    );
    for rule in OBJECTIVES
        .into_iter()
        .filter(|rule| rule.quest == QUEST)
        .skip(1)
    {
        let (counter, maximum) = rule.counter.expect("counter");
        for _ in 0..maximum {
            advance(&mut state, rule);
        }
        assert_eq!(state[counter], maximum);
        assert!(
            catalogue
                .evaluate(
                    catalogue.transition(rule.transition).expect("transition"),
                    &state,
                    0
                )
                .is_err(),
            "excess kills grant nothing"
        );
    }
}
