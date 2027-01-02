//! Source quest bindings for successful, character-owned gameplay transactions.

#[derive(Clone, Copy)]
pub enum CommittedAction {
    DailyReward,
    StashDeposit,
    StashWithdrawal,
}

#[derive(Clone, Copy)]
pub struct Binding {
    pub quest: &'static str,
    pub transition: &'static str,
    pub track: &'static str,
    pub before: i64,
    pub after: i64,
}

use super::native_facts::{Reader, facts, record, rows, same_key};

const fn read_binding(reader: &mut Reader) -> Binding {
    record!(
        reader,
        Binding {
            quest: text,
            transition: text,
            track: text,
            before: i64,
            after: i64,
        }
    )
}

// Crystal 201189f, scripts/quests/targuna/eventcallbacks_secondary_tasks.lua:12–51.
// In event registration order: daily reward, deposit, withdrawal.
const TASKS: [Binding; 3] = rows!(
    "../../../../../content/quests/native-facts/committed-actions.json",
    3,
    read_binding,
    |a, b| same_key(a.transition, b.transition) || same_key(a.track, b.track)
);
const DAILY: &[Binding] = &[TASKS[0]];
const DEPOSIT: &[Binding] = &[TASKS[1]];
const WITHDRAWAL: &[Binding] = &[TASKS[2]];

pub fn bindings(action: CommittedAction) -> &'static [Binding] {
    match action {
        CommittedAction::DailyReward => DAILY,
        CommittedAction::StashDeposit => DEPOSIT,
        CommittedAction::StashWithdrawal => WITHDRAWAL,
    }
}

pub fn owns_transition(key: &str) -> bool {
    [DAILY, DEPOSIT, WITHDRAWAL]
        .into_iter()
        .flatten()
        .any(|binding| binding.transition == key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::{QuestRefusal, QuestTrackChange, loader};
    use std::collections::BTreeMap;

    #[test]
    fn targuna_committed_actions_require_the_matching_active_task() -> Result<(), String> {
        let state = loader::load_embedded_quest_state("content-1").map_err(|e| format!("{e:?}"))?;
        let catalogue = state.catalogue();
        for binding in [DAILY, DEPOSIT, WITHDRAWAL].into_iter().flatten() {
            assert!(owns_transition(binding.transition));
            let transition = catalogue
                .transition(binding.transition)
                .ok_or(binding.transition)?;
            assert_eq!(transition.quest, binding.quest);
            assert!(!transition.completes);
            assert!(transition.experience.is_none());
            assert!(transition.world_change.is_none());
            for stage in [0, binding.before, binding.after] {
                let result = catalogue.evaluate(
                    transition,
                    &BTreeMap::from([(binding.track.into(), stage)]),
                    0,
                );
                if stage == binding.before {
                    assert_eq!(
                        result,
                        Ok(vec![QuestTrackChange {
                            track: binding.track.into(),
                            before: binding.before,
                            after: binding.after,
                        }])
                    );
                } else {
                    assert_eq!(result, Err(QuestRefusal::StageMismatch));
                }
            }
        }
        Ok(())
    }
}
