//! Which World changes the World Board and the Towncryer can announce by key.
use crate::counter::{CounterKind, CounterState};
use crate::daily::{DailyWorldChanges, NIGHTMARE_LAYERS};
use crate::escort::NOODLES_CHANGE;
use crate::owner::{encounters, is_active};
use crate::{recipes, seasonal};
use std::collections::BTreeMap;

/// Authored text per World-change key, in key order.
pub type Texts = BTreeMap<String, String>;

/// Changes the saved day itself decides, beside the encounters and daily recipes.
const DAY_KEYS: [&str; 12] = [
    "down_the_drain",
    "fire_from_the_earth",
    "grimvale",
    "nomads",
    "oriental_trader",
    "river_runs_deep",
    "spirit_grounds",
    "stampede",
    "swamp_fever",
    "thawing",
    "their_masters_voice",
    "twisted_waters",
];

/// Changes whose current state has its own row beside the saved day.
pub fn is_live(key: &str) -> bool {
    key == "fury_gates" || seasonal::KEYS.contains(&key)
}

/// A slash followed by a canonical decimal stage selects a projected World counter.
fn population(key: &str) -> Option<(CounterKind, u8)> {
    let (name, number) = key.split_once('/')?;
    let kind = CounterKind::from_key(name)?;
    let stage: u8 = number.parse().ok()?;
    if number != stage.to_string() {
        return None;
    }
    let mut state = CounterState::new(kind, 1, false);
    state.stage = stage;
    state.validate(kind).ok()?;
    Some((kind, stage))
}

/// Whether the saved day announces `key`. A Nightmare Isles key names one of its variants.
pub fn on_day(day: &DailyWorldChanges, key: &str) -> bool {
    if key == NOODLES_CHANGE {
        return day.reset_epoch != 0 && day.noodles_anchor.is_some();
    }
    if NIGHTMARE_LAYERS.contains(&key) {
        return day.reset_epoch != 0 && day.nightmare_isles == key;
    }
    if let Some((kind, stage)) = population(key) {
        return day.reset_epoch != 0
            && day.counter_enabled(kind)
            && day.counter_stages[kind.index()] == stage;
    }
    is_active(day, key)
}

/// Every key must name a change that can be active, and every text one plain line.
pub fn valid(texts: &Texts, max_bytes: usize) -> bool {
    texts.iter().all(|(key, text)| {
        !text.trim().is_empty()
            && text.len() <= max_bytes
            && !text.contains(|c: char| c.is_control() || matches!(c, '{' | '}'))
            && (is_live(key)
                || key == NOODLES_CHANGE
                || population(key).is_some()
                || DAY_KEYS.contains(&key.as_str())
                || NIGHTMARE_LAYERS.contains(&key.as_str())
                || encounters::definitions()
                    .iter()
                    .any(|entry| entry.key == *key)
                || recipes::definitions()
                    .is_ok_and(|entries| entries.iter().any(|entry| entry.key == *key)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(key: &str, text: &str) -> Texts {
        Texts::from([(key.to_owned(), text.to_owned())])
    }

    #[test]
    fn one_nightmare_variant_is_announced_on_its_day() {
        let day = DailyWorldChanges::roll(1, 6, 13, |_| 0);
        let announced: Vec<_> = NIGHTMARE_LAYERS
            .iter()
            .filter(|key| on_day(&day, key))
            .collect();
        assert_eq!(announced, [&day.nightmare_isles]);
        // The quest and travel gates keep refusing a variant key.
        assert!(!is_active(&day, day.nightmare_isles));
        let unset = DailyWorldChanges::roll(0, 6, 13, |_| 0);
        assert!(!on_day(&unset, unset.nightmare_isles));
    }

    #[test]
    fn a_day_change_is_announced_only_while_it_is_active() {
        let active = DailyWorldChanges::roll(1, 1, 1, |_| 0);
        let quiet = DailyWorldChanges::roll(1, 1, 1, |_| u64::MAX);
        for key in ["nomads", "oriental_trader", "spider_nest", "stampede"] {
            assert!(on_day(&active, key), "{key}");
            assert!(!on_day(&quiet, key), "{key}");
        }
    }

    #[test]
    fn unknown_keys_and_unprintable_texts_are_refused() {
        for key in [
            "tinder_box",
            "fury_gates",
            "spider_nest",
            "hive_outpost",
            "nightmare_isle/darashia-west",
        ] {
            assert!(valid(&texts(key, "Hear ye!"), 8), "{key}");
        }
        for (key, text) in [
            ("nightmare_isle/thais", "Hear ye!"),
            ("steamship", "Hear ye!"),
            ("poacher_caves/01", "Hear ye!"),
            ("poacher_caves/4", "Hear ye!"),
            ("nomads", " "),
            ("nomads", "Hear ye!!"),
            ("nomads", "a{b}"),
            ("nomads", "a\nb"),
        ] {
            assert!(!valid(&texts(key, text), 8), "{key} {text:?}");
        }
        assert!(valid(&Texts::new(), 0));
    }
}
