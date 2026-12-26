//! Read-only quest predicates (QUEST-STATE-0 §7, ruling A3; QUEST-PRED-1).
//!
//! A predicate reads the session's quest copy (the tracks and quest states loaded at admission
//! and advanced by each committed receipt) and never writes. It is advisory: the transition
//! writer re-checks every `from` comparison under lock.
//!
//! The closed kinds of §7: `track op value`, `elapsed(track) >= s`, `quest_completed(key)` (the
//! Character's own record), `account_completed(key)` (the Character's own completion, D46, or
//! the account's, D45, only while the ruleset enables account completion and the quest's pinned
//! revision declares `grant`), `level >= n` and
//! `holds_item(definition)`. The last two, and the account facts, come from their own owners
//! through [`QuestPredicateFacts`].

use super::{QuestComparison, QuestStateCatalogue};

/// One §7 predicate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestPredicate {
    /// `track op value`: the closed comparisons of §4 on the copy's value, or the track's
    /// declared initial value when the copy has no row.
    Track {
        track: String,
        comparison: QuestComparison,
    },
    /// `elapsed(track) >= s`: `now` minus the track value, in seconds.
    Elapsed { track: String, seconds: i64 },
    /// The Character's own completed quest state.
    QuestCompleted(String),
    /// The account's completion of the quest (D45), or the Character's own (D46).
    AccountCompleted(String),
    /// `level >= n`.
    LevelAtLeast(u32),
    /// The Character holds at least one Item of this definition.
    HoldsItem(String),
}

/// What a predicate reads: the session copy and the facts of the other owners.
pub trait QuestPredicateFacts {
    /// The copy's stored value of `track`; `None` when it has no row.
    fn track_value(&self, track: &str) -> Option<i64>;
    /// The Character's quest state for `quest` is completed.
    fn quest_completed(&self, quest: &str) -> bool;
    /// The ruleset of the Character's World enables account completion.
    fn account_completion_enabled(&self) -> bool;
    /// The revision `quest` is pinned to declares `grant`.
    fn quest_grants_account_completion(&self, quest: &str) -> bool;
    /// The account holds an `AccountQuestCompletion` for `quest` in this profile family.
    fn account_quest_completed(&self, quest: &str) -> bool;
    /// The Character's level, from its progression owner.
    fn level(&self) -> u32;
    /// The Character holds an Item of `definition`, from its inventory owner.
    fn holds_item(&self, definition: &str) -> bool;
    /// The clock `elapsed` reads, in Unix seconds.
    fn now(&self) -> i64;
}

impl QuestPredicate {
    /// Evaluate against `catalogue` (the Character's content revision) and `facts`. A track or
    /// quest the catalogue does not declare, a negative `elapsed` bound, or an inverted
    /// `in [a, b]` reads as false: a predicate fails closed.
    #[must_use]
    pub fn holds(&self, catalogue: &QuestStateCatalogue, facts: &impl QuestPredicateFacts) -> bool {
        match self {
            Self::Track { track, comparison } => {
                let valid = match *comparison {
                    QuestComparison::Between(low, high) => low <= high,
                    QuestComparison::ElapsedAtLeast(seconds) => seconds >= 0,
                    QuestComparison::ElapsedLessThan(seconds) => {
                        (1..=366 * 24 * 60 * 60).contains(&seconds)
                    }
                    _ => true,
                };
                valid
                    && track_value(catalogue, facts, track)
                        .is_some_and(|value| comparison.holds(value, facts.now()))
            }
            Self::Elapsed { track, seconds } => {
                *seconds >= 0
                    && track_value(catalogue, facts, track).is_some_and(|value| {
                        QuestComparison::ElapsedAtLeast(*seconds).holds(value, facts.now())
                    })
            }
            Self::QuestCompleted(quest) => {
                declared(catalogue, quest) && facts.quest_completed(quest)
            }
            // The policy gates only the shared account fact; the own completion always counts.
            Self::AccountCompleted(quest) => {
                declared(catalogue, quest)
                    && (facts.quest_completed(quest)
                        || (facts.account_completion_enabled()
                            && facts.quest_grants_account_completion(quest)
                            && facts.account_quest_completed(quest)))
            }
            Self::LevelAtLeast(level) => facts.level() >= *level,
            Self::HoldsItem(definition) => facts.holds_item(definition),
        }
    }
}

/// The catalogue declares `quest`: it owns a track or a transition.
fn declared(catalogue: &QuestStateCatalogue, quest: &str) -> bool {
    catalogue.definition_hash(quest).is_some()
}

fn track_value(
    catalogue: &QuestStateCatalogue,
    facts: &impl QuestPredicateFacts,
    track: &str,
) -> Option<i64> {
    let declared = catalogue.track(track)?;
    Some(facts.track_value(track).unwrap_or(declared.initial))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
#[path = "predicate_tests.rs"]
mod tests;
