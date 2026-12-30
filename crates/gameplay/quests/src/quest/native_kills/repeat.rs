//! Personal requirements spent on a terminal death, including repeat wins.
use super::{QuestComparison, QuestEffect, QuestEffectKind, table};
use crate::quest::{entry_cooldowns, valid_quest_key};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Repeat {
    pub(super) boss: String,
    reset: Vec<String>,
    minimum: i64,
    maximum: i64,
}

impl Repeat {
    pub(super) fn valid(&self, creature: &str, track: &str) -> bool {
        self.boss.starts_with("oteryn:boss.")
            && self.boss.strip_prefix("oteryn:boss.") == creature.strip_prefix("oteryn:creature.")
            && (1..=self.maximum).contains(&self.minimum)
            && !self.reset.is_empty()
            && self.reset.iter().enumerate().all(|(i, key)| {
                key != track
                    && key.starts_with("oteryn:quest-progress/")
                    && valid_quest_key(key)
                    && !self.reset[..i].contains(key)
            })
    }

    pub(super) fn effects(&self) -> impl Iterator<Item = QuestEffect> + '_ {
        self.reset.iter().map(|key| QuestEffect {
            track: key.clone(),
            from: QuestComparison::Between(self.minimum, self.maximum),
            effect: QuestEffectKind::Set(0),
        })
    }
}

pub(super) fn for_transition(key: &str) -> Option<&'static Repeat> {
    table::get()
        .repeat
        .iter()
        .find(|(transition, _)| *transition == key)
        .map(|(_, rule)| rule)
}

/// The room still preflights its whole roster at entry.
#[must_use]
pub fn charges_at_death(boss: &str) -> bool {
    table::get()
        .repeat
        .iter()
        .any(|(_, rule)| rule.boss == boss)
}

#[must_use]
pub fn death_cooldown(key: &str) -> Option<&'static entry_cooldowns::EntryCooldown> {
    entry_cooldowns::of_boss(&for_transition(key)?.boss)
}

#[test]
fn repeat_win_is_still_active_after_permanent_credit() -> Result<(), String> {
    for (key, rule) in &table::get().repeat {
        let counter = super::counter(key).ok_or("missing counter")?;
        let tracks = [(counter.track.to_owned(), counter.maximum)]
            .into_iter()
            .collect();
        assert!(super::active_encounter(&tracks).contains(key));
        assert!(!super::active(&tracks).contains(key));
        assert_eq!(
            death_cooldown(key).map(|row| row.boss_key),
            Some(rule.boss.as_str())
        );
        assert_eq!(counter.transition().effects.len(), 1 + rule.reset.len());
    }
    Ok(())
}
