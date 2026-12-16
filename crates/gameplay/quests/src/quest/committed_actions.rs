//! Source quest bindings for successful, character-owned gameplay transactions.

#[derive(Clone, Copy)]
pub enum CommittedAction {
    DailyReward,
    StashDeposit,
    StashWithdrawal,
}

pub struct Binding {
    pub quest: &'static str,
    pub transition: &'static str,
    pub track: &'static str,
    pub before: i64,
    pub after: i64,
}

macro_rules! targuna_task {
    ($task:literal) => {
        Binding {
            quest: super::targuna_ram::QUEST,
            transition: concat!(
                "oteryn:quest-transition/crystalserver/quest/u15_24/targuna/secondary_tasks/",
                $task,
                "/event_callback_1"
            ),
            track: concat!(
                "oteryn:quest-progress/crystalserver/quest/u15_24/targuna/secondary_tasks/",
                $task
            ),
            before: 1,
            after: 2,
        }
    };
}

// Crystal 201189f, scripts/quests/targuna/eventcallbacks_secondary_tasks.lua:12–51.
const DAILY: &[Binding] = &[targuna_task!("daily_reward")];
const DEPOSIT: &[Binding] = &[targuna_task!("stash_item")];
const WITHDRAWAL: &[Binding] = &[targuna_task!("take_from_stash")];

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
