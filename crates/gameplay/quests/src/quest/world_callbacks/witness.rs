//! Canonical callback rows used by admission predicates. Decode without calling
//! admission recursively. Never choose one of several rows with the same key.
use super::{Callback, Document};
use crate::quest::authored_bindings::Bindings;
use std::{collections::BTreeMap, sync::LazyLock};

crate::quest::const_profile::profile! { "callback-identities.json";
    pub(super) ARBAZILOTH: &'static str = arbaziloth: text,
    pub(super) ASURA_PREFIX: &'static str = asura_prefix: text,
    pub(super) REEF_DIVE: &'static str = reef_dive: text,
    pub(super) PEARL_DIVE: &'static str = pearl_dive: text,
    pub(super) ANNIVERSARY_USE: &'static str = anniversary_use: text,
    pub(super) ANNIVERSARY_PREFIX: &'static str = anniversary_prefix: text,
    pub(super) PITS_ENTRY: &'static str = pits_entry: text,
    pub(super) AMPHORA_PREFIX: &'static str = amphora_prefix: text,
    pub(super) PIE_PREFIX: &'static str = pie_prefix: text,
    pub(super) FEATHER_PREFIX: &'static str = feather_prefix: text,
    pub(super) FLOWER_PREFIX: &'static str = flower_prefix: text,
    pub(super) EXPLORE_PREFIX: &'static str = explore_prefix: text,
    pub(super) PITS: &'static str = pits: text,
    pub(super) WINDOW_KEY: &'static str = window_key: text,
    pub(super) ALTERNATE_WINDOW: &'static str = alternate_window: text,
    pub(super) HOARD: &'static str = hoard: text,
    pub(super) TOKENS: &'static str = tokens: text,
    pub(super) DAMSELFLY: &'static str = damselfly: text,
    pub(super) SARINA_BREAK: &'static str = sarina_break: text,
    pub(super) SARINA_VASE: &'static str = sarina_vase: text,
}

pub(super) struct Witness(LazyLock<Option<BTreeMap<String, Callback>>>);

impl Witness {
    pub(super) fn get(&self, key: &str) -> Option<&Callback> {
        self.0.as_ref()?.get(key)
    }
}

fn index(rows: impl IntoIterator<Item = Callback>) -> Option<BTreeMap<String, Callback>> {
    let mut result = BTreeMap::new();
    for row in rows {
        if result.insert(row.key.clone(), row).is_some() {
            return None;
        }
    }
    Some(result)
}

fn world(text: &str) -> Option<BTreeMap<String, Callback>> {
    let document: Document = serde_json::from_str(text).ok()?;
    if document.schema != 1 {
        return None;
    }
    index(document.callbacks)
}

fn single(text: &str) -> Option<BTreeMap<String, Callback>> {
    let rows = world(text)?;
    (rows.len() == 1).then_some(rows)
}

fn authored(text: &str) -> Option<BTreeMap<String, Callback>> {
    let bindings: Bindings = serde_json::from_str(text).ok()?;
    let [quest] = bindings.quests.as_slice() else {
        return None;
    };
    if bindings.schema != 1
        || bindings
            .world_callbacks()
            .any(|row| row.quest != quest.quest)
    {
        return None;
    }
    index(bindings.world_callbacks().cloned())
}

macro_rules! witnesses {
    ($($name:ident: $read:ident($file:literal)),+ $(,)?) => {
        $(pub(super) static $name: Witness = Witness(LazyLock::new(|| {
            $read(include_str!(concat!("../../../../../../content/quests/", $file)))
        }));)+
    }
}

witnesses! {
    ASURA: authored("authored-bindings/engenc-asura-palace.json"),
    CONTACTS: world("world-callbacks/quest-contacts.json"),
    COURT: single("native-mechanics/court-warlock-lever.json"),
    DRAGON: world("world-callbacks/great-dragon-hunt.json"),
    DREAMER: authored("authored-bindings/dreamers_challenge_journey.json"),
    FEASTER: world("world-callbacks/feaster-phase-routes.json"),
    FOOLISH: world("world-callbacks/what-a-foolish-quest.json"),
    THREATENED: authored("authored-bindings/threatened_dreams_journey.json"),
    TIDES: authored("authored-bindings/within_the_tides_journey.json"),
    TREASURE: world("world-callbacks/m09-treasure.json"),
    WINDOW: single("native-mechanics/nomads-window.json"),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admission_sources_are_typed_and_unambiguous() -> Result<(), String> {
        for witness in [
            &ASURA,
            &CONTACTS,
            &COURT,
            &DRAGON,
            &DREAMER,
            &FEASTER,
            &FOOLISH,
            &THREATENED,
            &TIDES,
            &TREASURE,
            &WINDOW,
        ] {
            let rows = witness.0.as_ref().ok_or("invalid callback witness")?;
            let row = rows.values().next().ok_or("empty callback witness")?;
            assert!(index([row.clone(), row.clone()]).is_none());
        }
        for key in [REEF_DIVE, PEARL_DIVE, DAMSELFLY] {
            assert!(TIDES.get(key).is_some(), "{key}");
        }
        for key in [SARINA_BREAK, SARINA_VASE] {
            assert!(CONTACTS.get(key).is_some(), "{key}");
        }
        assert!(DRAGON.get(HOARD).is_some());
        assert!(DREAMER.get(TOKENS).is_some());
        assert!(WINDOW.get(WINDOW_KEY).is_some());
        Ok(())
    }
}
