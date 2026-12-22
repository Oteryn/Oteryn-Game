//! Personal policy of each shared world event, one typed row per Quest in
//! `content/quests/personal-events/r4_<name>.json`. Shared event recurrence never invents a
//! personal requirement or turns an absent donor mission into an offer.
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::OnceLock,
};

use serde::Deserialize;

use super::RewardCallback;
use crate::quest::{QuestStateCatalogue, valid_quest_key};
use crate::r4_entries::{R4_PERSONAL_EVENTS, parse_rows, present};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersonalEventProfile {
    Unavailable { source: &'static str, line: u32 },
    SharedWorldOnly { source: &'static str, line: u32 },
    Counter { helper: &'static str },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    quest: String,
    personal: Personal,
    /// The Quest whose guarded completion completes this one.
    #[serde(default, deserialize_with = "present")]
    counter_helper: Option<String>,
    /// NPC callbacks that stay offered although the donor has no personal mission.
    #[serde(default)]
    offered_callbacks: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Personal {
    Unavailable(Source),
    SharedWorldOnly(Source),
    Counter,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    source: String,
    line: u32,
}

/// Rows by Quest, each with the name of its file.
type Events<'a> = BTreeMap<String, (&'a str, Row)>;

fn parse<'a>(documents: &[(&'a str, &str)]) -> Result<Events<'a>, String> {
    let mut events = Events::new();
    let mut helpers = BTreeSet::new();
    for (name, row) in parse_rows::<Row>(documents)? {
        let refuse = |error: &str| Err(format!("{name}: {error} {}", row.quest));
        if !valid_quest_key(&row.quest) {
            return refuse("invalid personal event Quest");
        }
        if let Personal::Unavailable(source) | Personal::SharedWorldOnly(source) = &row.personal
            && (source.source.is_empty() || source.line == 0)
        {
            return refuse("personal event without its donor source:");
        }
        match &row.counter_helper {
            Some(helper) => {
                if !valid_quest_key(helper) || !helpers.insert(helper.clone()) {
                    return refuse("invalid or repeated counter helper of");
                }
            }
            None => {
                if matches!(row.personal, Personal::Counter) {
                    return refuse("counter event without a helper:");
                }
            }
        }
        let offered: BTreeSet<_> = row.offered_callbacks.iter().collect();
        if offered.len() != row.offered_callbacks.len()
            || !offered.iter().all(|key| valid_quest_key(key))
        {
            return refuse("invalid or repeated offered callback of");
        }
        if events.contains_key(&row.quest) {
            return refuse("duplicate personal event");
        }
        events.insert(row.quest.clone(), (name, row));
    }
    if let Some((quest, (name, _))) = events
        .iter()
        .find(|(quest, _)| helpers.contains(quest.as_str()))
    {
        return Err(format!("{name}: counter helper is itself an event {quest}"));
    }
    Ok(events)
}

fn events() -> Result<&'static Events<'static>, String> {
    #[cfg(test)]
    if let Some(error) = tests::refusal() {
        return Err(error);
    }
    static EVENTS: OnceLock<Result<Events<'static>, String>> = OnceLock::new();
    EVENTS
        .get_or_init(|| parse(R4_PERSONAL_EVENTS))
        .as_ref()
        .map_err(Clone::clone)
}

/// Refuse the boot when an entry document is invalid; the readers below cannot report it.
pub(in crate::quest) fn check() -> Result<(), String> {
    events().map(|_| ())
}

/// Every row names a known Quest, a catalogued helper and callbacks of its own Quest.
pub(in crate::quest) fn verify(catalogue: &QuestStateCatalogue) -> Result<(), String> {
    verify_rows(events()?, catalogue)
}

fn verify_rows(events: &Events<'_>, catalogue: &QuestStateCatalogue) -> Result<(), String> {
    for (quest, (name, row)) in events {
        if !super::embedded::known_quest(catalogue, quest) {
            return Err(format!("{name}: unknown Quest {quest}"));
        }
        if let Some(helper) = &row.counter_helper
            && catalogue.definition_hash(helper).is_none()
        {
            return Err(format!("{name}: unknown counter helper {helper}"));
        }
        for key in &row.offered_callbacks {
            if catalogue
                .transition(key)
                .is_none_or(|transition| transition.quest != *quest)
            {
                return Err(format!("{name}: unknown callback {key} of {quest}"));
            }
        }
    }
    Ok(())
}

/// The event policy of a Quest. Empty donor entries are typed unavailable; unrelated Item and
/// taming cooldowns never manufacture personal event missions.
pub fn personal_event_profile(quest: &str) -> Option<PersonalEventProfile> {
    let Ok(events) = events() else {
        // The boot refuses the document; until then no event mission opens.
        return Some(PersonalEventProfile::Unavailable {
            source: "content/quests/personal-events",
            line: 0,
        });
    };
    let (_, row) = events.get(quest)?;
    Some(match &row.personal {
        Personal::Unavailable(Source { source, line }) => PersonalEventProfile::Unavailable {
            source,
            line: *line,
        },
        Personal::SharedWorldOnly(Source { source, line }) => {
            PersonalEventProfile::SharedWorldOnly {
                source,
                line: *line,
            }
        }
        Personal::Counter => PersonalEventProfile::Counter {
            helper: row.counter_helper.as_deref()?,
        },
    })
}

/// Each canonical Quest with its helper.
fn counters() -> impl Iterator<Item = (&'static str, &'static str)> {
    events()
        .into_iter()
        .flatten()
        .filter_map(|(quest, (_, row))| Some((quest.as_str(), row.counter_helper.as_deref()?)))
}

/// Helpers retain their durable identity; only their guarded completion can
/// complete the corresponding canonical quest. This mapping grants no progress.
pub fn counter_canonical_quest(helper: &str) -> Option<&'static str> {
    counters()
        .find(|(_, listed)| *listed == helper)
        .map(|(quest, _)| quest)
}

/// The current source-cycle snapshot backs both helper and canonical observers.
pub fn counter_helper_quest(quest: &str) -> Option<&'static str> {
    counters()
        .find(|(canonical, helper)| *canonical == quest || *helper == quest)
        .map(|(_, helper)| helper)
}

/// The event's row names this callback of its Quest as offered.
pub(super) fn offers(callback: &RewardCallback) -> bool {
    events().is_ok_and(|events| {
        events
            .get(&callback.quest)
            .is_some_and(|(_, row)| row.offered_callbacks.contains(&callback.key))
    })
}

#[cfg(test)]
#[path = "personal_events_tests.rs"]
mod tests;
