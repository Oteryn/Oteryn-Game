//! Dedicated starting-loadout input, adapted from Crystal 201189f871d23597b82caf88fd611454a2ddefb8
//! `data/scripts/creaturescripts/player/send_first_items.lua:1-101` (also Canary 47dfd51f).
//! Slot codes use the existing durable equipment ABI; zero means backpack contents.

/// (Tibia item id, quantity, durable equipment slot or zero for a backpack entry).
pub type StartingItem = (u32, u32, u8);

type Departure<'a> = (u16, &'a str, (i32, i32, i16));

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: &'a str,
    loadouts: Vec<(&'a str, Vec<StartingItem>)>,
    departures: Vec<Departure<'a>>,
    prohibited: Vec<u32>,
}

// A malformed embedded catalogue is a build defect.
#[allow(clippy::expect_used)]
static CATALOGUE: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../content/starter/first-items.json"))
        .expect("invalid embedded first-items catalogue")
});

/// The source grants only unpromoted vocations and only at first login (:106-125).
pub fn items(vocation: &str) -> Option<&'static [StartingItem]> {
    CATALOGUE
        .loadouts
        .iter()
        .find_map(|(name, items)| (*name == vocation).then_some(items.as_slice()))
}

/// Crystal `data-global/scripts/actions/dawnport/vocation_door.lua:1-22`.
/// No Monk door is authored; the existing Oressa route also redirects Monk elsewhere.
pub fn departure(unique: u16) -> Option<(&'static str, (i32, i32, i16))> {
    CATALOGUE
        .departures
        .iter()
        .find_map(|&(id, name, position)| (id == unique).then_some((name, position)))
}

/// Crystal `data-global/lib/others/dawnport.lua:145-171`: all carried quantities,
/// including equipped items and items inside containers, are removed before teleporting.
pub static PROHIBITED: std::sync::LazyLock<&'static [u32]> =
    std::sync::LazyLock::new(|| CATALOGUE.prohibited.as_slice());

#[cfg(test)]
#[test]
fn loadout_catalogue_invariants() {
    assert_eq!(
        CATALOGUE
            .loadouts
            .iter()
            .map(|r| r.0)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        6
    );
    assert_eq!(
        CATALOGUE
            .departures
            .iter()
            .map(|r| r.0)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        4
    );
    assert_eq!(
        CATALOGUE
            .prohibited
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        17
    );
    assert_eq!(
        CATALOGUE
            .loadouts
            .iter()
            .map(|(_, items)| items.len())
            .sum::<usize>(),
        56
    );
}
