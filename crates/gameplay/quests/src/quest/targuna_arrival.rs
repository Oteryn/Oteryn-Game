//! Crystal 201189f, movements_main_continent_hint.lua:6–56.
use super::targuna_ram::QUEST;
use super::{NpcDefinitionPredecessor, QuestStateCatalogue, definition_hash};

crate::quest::native_facts::objects::facts!("targuna-arrival.json",
    main: &'static str => text,
    east: &'static str => text,
    hint: &'static str => text,
);

const MAIN: &str = FACTS.main;
const EAST: &str = FACTS.east;
const HINT: &str = FACTS.hint;

pub(super) fn retain_predecessor(catalogue: &mut QuestStateCatalogue) {
    let tracks = catalogue
        .tracks
        .iter()
        .filter(|(_, track)| track.quest == QUEST && track.key != HINT)
        .map(|(key, track)| (key.clone(), track.clone()))
        .collect();
    let transitions = catalogue
        .transitions
        .iter()
        .filter(|(_, transition)| {
            transition.quest == QUEST && !matches!(transition.key.as_str(), MAIN | EAST)
        })
        .map(|(key, transition)| (key.clone(), transition.clone()))
        .collect();
    catalogue
        .predecessors
        .entry(QUEST.into())
        .or_default()
        .push(NpcDefinitionPredecessor {
            hash: definition_hash(QUEST, &tracks, &transitions),
            defaults: Default::default(),
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn targuna_arrival_starts_tasks_without_resetting_earned_progress() -> Result<(), String> {
        let state = super::super::loader::load_embedded_quest_state("content-1")
            .map_err(|e| format!("{e:?}"))?;
        let catalogue = state.catalogue();
        let callbacks = super::super::world_callbacks::load_for(catalogue)?
            .into_iter()
            .filter(|c| matches!(c.key.as_str(), MAIN | EAST))
            .collect::<Vec<_>>();
        assert_eq!(
            callbacks
                .iter()
                .map(|c| 1 + c.selector.position_aliases.len())
                .sum::<usize>(),
            9
        );
        let transition = catalogue.transition(MAIN).ok_or(MAIN)?;
        let stash = super::super::committed_actions::bindings(
            super::super::committed_actions::CommittedAction::StashDeposit,
        )[0]
        .track;
        let mut stored = BTreeMap::from([(stash.into(), 2)]);
        let changes = catalogue
            .evaluate(transition, &stored, 0)
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(changes.len(), 8);
        for change in changes {
            assert_eq!(change.after, if change.track == stash { 2 } else { 1 });
            stored.insert(change.track, change.after);
        }
        assert!(catalogue.evaluate(transition, &stored, 0).is_err());
        Ok(())
    }
}
