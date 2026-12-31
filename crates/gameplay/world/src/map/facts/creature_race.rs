//! SPELL-PRESENT-0 §3: the race that colours the physical damage a creature takes.
use crate::foundation::{ChannelRuntimeV1, ExactActorRef};
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CreatureRace {
    /// Players, and every creature without another race.
    #[default]
    Blood,
    Venom,
    Undead,
    Fire,
    Energy,
    Ink,
    Candy,
    Chocolate,
}

impl CreatureRace {
    /// The race of `actor`, a creature at zero health included.
    pub fn of(runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> Self {
        runtime
            .registered_creature_identity(actor)
            .map(Self::of_key)
            .unwrap_or_default()
    }

    fn of_key(key: &[u8]) -> Self {
        RACES.get(key).copied().unwrap_or_default()
    }
}

#[derive(serde::Deserialize)]
struct Document {
    records: Vec<Record>,
}

#[derive(serde::Deserialize)]
struct Record {
    creature: Creature,
    race: CreatureRace,
}

#[derive(serde::Deserialize)]
struct Creature {
    key: String,
}

/// Every creature whose race is not blood. Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static RACES: LazyLock<HashMap<Box<[u8]>, CreatureRace>> = LazyLock::new(|| {
    serde_json::from_str::<Document>(include_str!(
        "../../../../../../content/creatures/definitions/creature-races.json"
    ))
    .expect("invalid creatures/definitions/creature-races")
    .records
    .into_iter()
    .filter(|record| record.race != CreatureRace::Blood)
    .map(|record| (record.creature.key.into_bytes().into(), record.race))
    .collect()
});

pub(super) fn preload_content() {
    LazyLock::force(&RACES);
}

#[test]
fn the_creature_content_names_each_race() {
    for (key, race) in [
        ("rat", CreatureRace::Blood),
        ("acid_blob", CreatureRace::Venom),
        ("angry_demon", CreatureRace::Fire),
        ("magical_sphere", CreatureRace::Energy),
        ("a_carved_stone_tile", CreatureRace::Undead),
        ("biting_book", CreatureRace::Ink),
        ("honey_elemental", CreatureRace::Candy),
        ("chocolate_blob", CreatureRace::Chocolate),
    ] {
        let key = format!("oteryn:creature.{key}");
        assert_eq!(CreatureRace::of_key(key.as_bytes()), race, "{key}");
    }
}
