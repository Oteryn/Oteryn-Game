//! Canonical callback rows used by admission predicates. Decode without calling
//! admission recursively. Never choose one of several rows with the same key.
use super::{Callback, Document};
use crate::quest::authored_bindings::Bindings;
use std::{collections::BTreeMap, sync::LazyLock};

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
    COURT: world("native-mechanics/court-warlock-lever.json"),
    DRAGON: world("world-callbacks/great-dragon-hunt.json"),
    DREAMER: authored("authored-bindings/dreamers_challenge_journey.json"),
    FEASTER: world("world-callbacks/feaster-phase-routes.json"),
    FOOLISH: world("world-callbacks/what-a-foolish-quest.json"),
    THREATENED: authored("authored-bindings/threatened_dreams_journey.json"),
    TIDES: authored("authored-bindings/within_the_tides_journey.json"),
    TREASURE: world("world-callbacks/m09-treasure.json"),
    WINDOW: world("native-mechanics/nomads-window.json"),
}
