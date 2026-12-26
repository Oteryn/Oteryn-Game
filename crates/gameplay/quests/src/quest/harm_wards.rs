//! Creatures that only a prepared player can hurt: the `harm_ward` rows of
//! `content/quests/mechanic-tables`. No row of this kind is needed.
use super::mechanic_tables;
use serde::Deserialize;
use std::collections::BTreeMap;

const MAX_ITEMS: usize = 64;

/// Every hit of a player on `creature` does nothing until he wears one of the items in `worn`,
/// or until he began the time of `timer`. A row names exactly one of the two.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HarmWard {
    pub key: String,
    pub creature: String,
    #[serde(default)]
    pub worn: Vec<String>,
    #[serde(default)]
    pub timer: Option<Timer>,
    pub sources: Vec<String>,
}

/// The track holds the second since 1970 in which the time began. It lasts `lasts_s`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timer {
    pub track: String,
    pub lasts_s: u32,
}

/// What the Channel knows about one player now.
#[derive(Clone, Copy)]
pub struct Bearer<'a> {
    pub worn: &'a [&'a str],
    pub tracks: &'a BTreeMap<String, i64>,
    pub clock_s: Option<i64>,
}

impl HarmWard {
    #[must_use]
    pub fn lets(&self, bearer: Bearer<'_>) -> bool {
        match &self.timer {
            None => bearer
                .worn
                .iter()
                .any(|item| self.worn.iter().any(|key| key == item)),
            Some(timer) => bearer
                .tracks
                .get(&timer.track)
                .copied()
                .zip(bearer.clock_s)
                .is_some_and(|(began, now)| {
                    began > 0 && now < began.saturating_add(i64::from(timer.lasts_s))
                }),
        }
    }

    pub(super) fn check(&self) -> Result<(), String> {
        let key = |key: &str, family: &str| {
            super::valid_quest_key(key)
                && key
                    .strip_prefix(super::KEY_PREFIX)
                    .is_some_and(|tail| tail.starts_with(family))
        };
        let valid = key(&self.creature, "creature.")
            && self.worn.is_empty() == self.timer.is_some()
            && self.worn.len() <= MAX_ITEMS
            && self.worn.iter().all(|item| key(item, "item."))
            && self
                .timer
                .as_ref()
                .is_none_or(|timer| timer.lasts_s != 0 && key(&timer.track, "quest-progress/"))
            && !self.sources.is_empty();
        valid
            .then_some(())
            .ok_or_else(|| format!("invalid harm ward {}", self.key))
    }
}

#[must_use]
pub fn rows() -> &'static [HarmWard] {
    &mechanic_tables::get().harm_wards
}

#[cfg(test)]
#[path = "harm_wards_tests.rs"]
mod tests;
