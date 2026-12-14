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
}

impl SeasonalItem {
    pub fn demand(&self, satisfied: u8) -> &Demand {
        &self.demands[usize::from(satisfied) % self.demands.len()]
    }
}

// Keep the three targets of the authored quest and repeat them over the six
// source-documented care cycles. Each ration is one unit, as in the authored route.
pub const DEMONS_LULLABY: SeasonalItem = SeasonalItem {
    quest: "oteryn:quest.authored.demon_s_lullaby",
    item: 12178,
    rules: Rules {
        goal: 6,
        rest_ms: 20 * 60 * 60 * 1000,
        attention_ms: 15_000,
    },
    demands: &[
        Demand {
            item: 3120,
            quantity: 1,
            consumes: true,
            prompt: "The infant wants mouldy cheese.",
        },
        Demand {
            item: 3583,
            quantity: 1,
            consumes: true,
            prompt: "The infant wants dragon ham.",
        },
        Demand {
            item: 2966,
            quantity: 1,
            consumes: false,
            prompt: "The infant wants to hear a war drum.",
        },
    ],
    rewards: &[12575, 12576, 12577, 12578, 30362, 30363, 30364],
    month: 5,
    starts: 7,
    closes: 14,
    bonus_ends: 21,
    world_goal: 500,
};

pub const LULLABY_NPC: &str = "oteryn:npc.demon_mother";

pub const LULLABY_TRACK: &str = "oteryn:quest-progress/demon-s-lullaby/care";

pub(super) fn extend(
    catalogue: super::QuestStateCatalogue,
) -> Result<super::QuestStateCatalogue, String> {
    let mut tracks: Vec<_> = catalogue.tracks.into_values().collect();
    tracks.push(super::QuestTrack {
        key: LULLABY_TRACK.into(),
        quest: DEMONS_LULLABY.quest.into(),
        initial: 0,
        min: 0,
        max: i64::from(DEMONS_LULLABY.rules.goal) + 2,
    });
    super::QuestStateCatalogue::new(
        catalogue.content_revision,
        tracks,
        catalogue.transitions.into_values().collect(),
    )
    .map_err(|error| format!("{error:?}"))
}

pub(in crate::quest) fn journal() -> super::log::QuestLogQuest {
    use super::log::{JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest};
    let profile = &DEMONS_LULLABY;
    let goal = i64::from(profile.rules.goal);
    let stages = (0..profile.rules.goal)
        .map(|completed| (i64::from(completed) + 1, profile.demand(completed).prompt))
        .chain([
            (goal + 1, "Return the pleased infant to Demon Mother."),
            (goal + 2, "You returned the pleased infant."),
        ])
        .map(|(value, text)| (value, JournalText::Text(text.into())))
        .collect();
    QuestLogQuest {
        title: "Demon's Lullaby".into(),
        key: profile.quest.into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((LULLABY_TRACK.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Care for a demon infant".into(),
            track: LULLABY_TRACK.into(),
            start_value: 1,
            end_value: goal + 2,
            journal: QuestJournal::PerStage(stages),
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        super::super::log::loader::load_embedded_quest_log(&lowered)?;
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
