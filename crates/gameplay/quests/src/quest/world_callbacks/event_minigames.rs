//! Server-owned scoring policy for physical quest callbacks.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::OnceLock};

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Currency {
    Reward,
    Entry,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Join {},
    Score {
        activity: u8,
        hits: u16,
        points: u32,
        max_awards: u16,
        cooldown_seconds: i64,
        currency: Currency,
    },
    EnterFeast {
        cost: u32,
        duration_seconds: i64,
    },
    FeastStep {
        phase: u8,
        hits: u16,
    },
    Settle {
        phase: u8,
        points: u32,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub event: String,
    pub quest: String,
    pub months: Vec<i32>,
    /// ISO weekday and ordinal within the month. Each window lasts one week.
    pub weekday: i32,
    pub week: i32,
    pub action: Action,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    policies: BTreeMap<String, Policy>,
}

impl Policy {
    fn valid(&self) -> bool {
        !self.event.is_empty()
            && self.event.len() <= 64
            && !self.months.is_empty()
            && self.months.iter().all(|month| (1..=12).contains(month))
            && (1..=7).contains(&self.weekday)
            && (1..=3).contains(&self.week)
            && match self.action {
                Action::Join {} => true,
                Action::Score {
                    hits,
                    points,
                    max_awards,
                    cooldown_seconds,
                    ..
                } => {
                    hits > 0
                        && points > 0
                        && max_awards > 0
                        && (0..=86_400).contains(&cooldown_seconds)
                }
                Action::EnterFeast {
                    cost,
                    duration_seconds,
                } => cost > 0 && (1..=86_400).contains(&duration_seconds),
                Action::FeastStep { phase, hits } => phase < u8::MAX && hits > 0,
                Action::Settle { points, .. } => points > 0,
            }
    }
}

pub fn policy(callback: &super::Callback) -> Result<Option<&'static Policy>, String> {
    static DOCUMENT: OnceLock<Result<Document, String>> = OnceLock::new();
    let document = DOCUMENT
        .get_or_init(|| {
            let document: Document = serde_json::from_str(include_str!(
                "../../../../../../content/quests/event-minigames/orcsoberfest.json"
            ))
            .map_err(|error| error.to_string())?;
            if document.policies.values().any(|policy| !policy.valid()) {
                return Err("invalid event minigame policy".into());
            }
            Ok(document)
        })
        .as_ref()
        .map_err(Clone::clone)?;
    let policy = document.policies.get(&callback.key);
    if policy
        .is_some_and(|policy| policy.quest != callback.quest || !callback.requires_world_admission)
    {
        return Err(
            "event minigame callback requires its registered quest and physical admission".into(),
        );
    }
    Ok(policy)
}

pub(in crate::quest) fn orcsoberfest_journal(
    catalogue: &crate::quest::QuestStateCatalogue,
) -> Option<crate::quest::log::QuestLogQuest> {
    use crate::quest::log::{
        JournalText, QuestJournal, QuestLogKind, QuestLogMission, QuestLogQuest,
    };

    const TRACK: &str = "oteryn:quest-progress/orcsoberfest/arrival";
    let track = catalogue.track(TRACK)?;
    Some(QuestLogQuest {
        key: track.quest.clone(),
        title: "Orcsoberfest".into(),
        kind: QuestLogKind::Storyline,
        shown_in_quest_log: true,
        start: Some((TRACK.into(), 1)),
        hide_when_completed: false,
        missions: vec![QuestLogMission {
            name: "Festival ferry".into(),
            track: TRACK.into(),
            start_value: 1,
            end_value: 1,
            journal: QuestJournal::Fixed(JournalText::Text(
                "You took the festival ferry from south of Thais to Orcsoberfest Island.".into(),
            )),
        }],
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn event_minigame_ferry_lowers_its_physical_policy_and_opens_journal() -> Result<(), String> {
        use super::*;
        let lowered = crate::quest::loader::load_embedded_quest_state("event-minigame")
            .map_err(|error| format!("{error:?}"))?;
        let callbacks = super::super::load_for(lowered.catalogue())?;
        let ferry = callbacks
            .iter()
            .find(|callback| callback.key == "oteryn:quest-callback/orcsoberfest/ferry")
            .ok_or("missing ferry")?;
        assert!(matches!(
            policy(ferry)?.ok_or("missing ferry policy")?.action,
            Action::Join {}
        ));
        assert!(ferry.requires_live_premium());
        assert!(lowered.catalogue().transition(&ferry.key).is_some());
        assert!(orcsoberfest_journal(lowered.catalogue()).is_some());
        let mut detached = ferry.clone();
        detached.requires_world_admission = false;
        assert!(policy(&detached).is_err());
        Ok(())
    }
}
