//! Rules shared by quests whose carried item asks for a series of timed interactions.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub satisfied: u8,
    pub remaining: u8,
    pub ready_at_ms: i64,
    pub attentive_until_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub goal: u8,
    pub rest_ms: i64,
    pub attention_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Sleeping,
    Demand,
    RequiresAttention,
    WrongTarget,
    Satisfied,
    ReadyToReturn,
}

impl Rules {
    /// The caller resolves the exact demand target and holds the item owner's fence.
    /// The persisted deadline and server time determine whether it can advance.
    pub fn step(
        self,
        state: &mut State,
        now_ms: i64,
        matching_target: Option<bool>,
    ) -> Option<Event> {
        if self.goal == 0 || self.rest_ms <= 0 || self.attention_ms <= 0 {
            return None;
        }
        if state.satisfied == self.goal {
            return Some(Event::ReadyToReturn);
        }
        if state.satisfied > self.goal || state.remaining == 0 {
            return None;
        }
        if now_ms < state.ready_at_ms {
            return Some(Event::Sleeping);
        }
        match matching_target {
            None => {
                state.attentive_until_ms = now_ms.checked_add(self.attention_ms)?;
                Some(Event::Demand)
            }
            Some(_) if now_ms >= state.attentive_until_ms => Some(Event::RequiresAttention),
            Some(false) => Some(Event::WrongTarget),
            Some(true) if state.remaining > 1 => {
                state.remaining -= 1;
                Some(Event::Demand)
            }
            Some(true) => {
                let satisfied = state.satisfied.checked_add(1)?;
                let ready_at_ms = now_ms.checked_add(self.rest_ms)?;
                *state = State {
                    satisfied,
                    remaining: 0,
                    ready_at_ms,
                    attentive_until_ms: 0,
                };
                Some(if satisfied == self.goal {
                    Event::ReadyToReturn
                } else {
                    Event::Satisfied
                })
            }
        }
    }
}

/// One authored demand fulfilled with an exact carried item.
#[derive(Clone, Copy)]
pub struct Demand {
    pub item: u32,
    pub quantity: u8,
    pub consumes: bool,
    pub prompt: &'static str,
}

pub struct SeasonalItem {
    pub quest: &'static str,
    pub item: u32,
    pub rules: Rules,
    pub demands: &'static [Demand],
    pub rewards: &'static [u32],
    pub month: i32,
    pub starts: i32,
    pub closes: i32,
    pub bonus_ends: i32,
    pub world_goal: i64,
    /// Stages the quest log counts after the last care cycle.
    pub return_stages: i64,
    /// Granted on every return; the last one only from `last_achievement_returns` seasons on.
    pub achievements: [&'static str; 3],
    pub last_achievement_returns: i64,
    pub bonus_percent: i64,
    pub care_topic: &'static str,
    pub return_topic: &'static str,
}

impl SeasonalItem {
    /// The stored stage of a returned item.
    pub fn last_stage(&self) -> i64 {
        i64::from(self.rules.goal) + self.return_stages
    }

    pub fn demand(&self, satisfied: u8) -> &Demand {
        &self.demands[usize::from(satisfied) % self.demands.len()]
    }
}

// Keep the three targets of the authored quest and repeat them over the six
// source-documented care cycles. Each ration is one unit, as in the authored route.
super::const_facts::facts!(include_str!("../../../../../content/quests/demons-lullaby-care.json"),
    quest: Key,
    npc: Key,
    track: Key,
    item: u32,
    goal: u8,
    rest_ms: i64,
    attention_ms: i64,
    demands: [(u32,u8,bool,Key); 3],
    rewards: [u32; 7],
    month: i32,
    starts: i32,
    closes: i32,
    bonus_ends: i32,
    world_goal: i64,
    return_stages: i64,
    achievements: [Key; 3],
    last_achievement_returns: i64,
    bonus_percent: i64,
    care_topic: Key,
    return_topic: Key,
);

const fn demand((item, quantity, consumes, prompt): (u32, u8, bool, Key)) -> Demand {
    Demand {
        item,
        quantity,
        consumes,
        prompt,
    }
}

pub const DEMONS_LULLABY: SeasonalItem = SeasonalItem {
    quest: DATA.quest,
    item: DATA.item,
    rules: Rules {
        goal: DATA.goal,
        rest_ms: DATA.rest_ms,
        attention_ms: DATA.attention_ms,
    },
    demands: &[
        demand(DATA.demands[0]),
        demand(DATA.demands[1]),
        demand(DATA.demands[2]),
    ],
    rewards: &DATA.rewards,
    month: DATA.month,
    starts: DATA.starts,
    closes: DATA.closes,
    bonus_ends: DATA.bonus_ends,
    world_goal: DATA.world_goal,
    return_stages: DATA.return_stages,
    achievements: DATA.achievements,
    last_achievement_returns: DATA.last_achievement_returns,
    bonus_percent: DATA.bonus_percent,
    care_topic: DATA.care_topic,
    return_topic: DATA.return_topic,
};

pub const LULLABY_NPC: &str = DATA.npc;
pub const LULLABY_TRACK: &str = DATA.track;

pub(super) fn extend(
    catalogue: super::QuestStateCatalogue,
) -> Result<super::QuestStateCatalogue, String> {
    let mut tracks: Vec<_> = catalogue.tracks.into_values().collect();
    tracks.push(super::QuestTrack {
        key: LULLABY_TRACK.into(),
        quest: DEMONS_LULLABY.quest.into(),
        initial: 0,
        min: 0,
        max: DEMONS_LULLABY.last_stage(),
    });
    super::QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks,
        catalogue.transitions.into_values().collect(),
    )
    .map_err(|error| format!("{error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quest::log::{JournalText, QuestJournal};

    #[test]
    fn carried_demand_journal_is_admitted_by_the_production_loader() -> Result<(), String> {
        let lowered = super::super::loader::load_embedded_quest_state("lullaby-journal-test")
            .map_err(|error| format!("{error:?}"))?;
        let track = lowered
            .catalogue()
            .track(LULLABY_TRACK)
            .ok_or("missing demand track")?;
        assert_eq!(track.quest, DEMONS_LULLABY.quest);
        assert_eq!(track.max, i64::from(DEMONS_LULLABY.rules.goal) + 2);
        let log = super::super::log::loader::load_embedded_quest_log(&lowered)?;
        let mission = log
            .content
            .active()
            .quests()
            .iter()
            .find(|journal| journal.key == DEMONS_LULLABY.quest)
            .and_then(|journal| journal.missions.first())
            .ok_or("missing demand journal")?;
        assert_eq!(mission.end_value, track.max);
        let QuestJournal::PerStage(stages) = &mission.journal else {
            return Err("demand journal stages".into());
        };
        // The journal entry repeats the prompt that each care stage asks for.
        for satisfied in 0..DEMONS_LULLABY.rules.goal {
            assert_eq!(
                stages.get(&(i64::from(satisfied) + 1)),
                Some(&JournalText::Text(
                    DEMONS_LULLABY.demand(satisfied).prompt.into()
                ))
            );
        }
        let npcs = super::super::authored_bindings::native_dialogue_npcs()?;
        assert!(npcs.iter().any(|npc| npc == LULLABY_NPC));
        Ok(())
    }

    #[test]
    fn carried_demand_requires_attention_and_preserves_partial_progress() {
        let rules = Rules {
            goal: 2,
            rest_ms: 100,
            attention_ms: 10,
        };
        let mut state = State {
            satisfied: 0,
            remaining: 2,
            ready_at_ms: 100,
            attentive_until_ms: 0,
        };
        assert_eq!(rules.step(&mut state, 99, None), Some(Event::Sleeping));
        assert_eq!(
            rules.step(&mut state, 100, Some(true)),
            Some(Event::RequiresAttention)
        );
        assert_eq!(rules.step(&mut state, 100, None), Some(Event::Demand));
        assert_eq!(
            rules.step(&mut state, 101, Some(false)),
            Some(Event::WrongTarget)
        );
        assert_eq!(state.remaining, 2);
        assert_eq!(rules.step(&mut state, 102, Some(true)), Some(Event::Demand));
        assert_eq!(state.remaining, 1);
        assert_eq!(
            rules.step(&mut state, 110, Some(true)),
            Some(Event::RequiresAttention)
        );
        assert_eq!(rules.step(&mut state, 111, None), Some(Event::Demand));
        assert_eq!(
            rules.step(&mut state, 112, Some(true)),
            Some(Event::Satisfied)
        );
        assert_eq!(state.ready_at_ms, 212);
        state.remaining = 1;
        assert_eq!(rules.step(&mut state, 211, None), Some(Event::Sleeping));
        assert_eq!(rules.step(&mut state, 212, None), Some(Event::Demand));
        assert_eq!(
            rules.step(&mut state, 213, Some(true)),
            Some(Event::ReadyToReturn)
        );
        assert_eq!(state.satisfied, rules.goal);
    }
}
