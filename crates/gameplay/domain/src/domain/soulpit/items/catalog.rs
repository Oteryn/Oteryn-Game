//! Donor Item catalogue, not native identity authority.
//! Crystal 201189f871d23597b82caf88fd611454a2ddefb8: full runtime union of XML primarytype
//! SoulCores and appearances.dat market.category26 (items.cpp:215-219).
//! Game.getSoulCoreItems iterates Item::items by source id (game_functions.cpp:323-338).
//! XML blob ea4196beae8f77be898f05de89db81de134886b6; appearances blob37ce9c8ee497b7edffe809f40d02c5d12ec4ccf0.

use std::{collections::BTreeSet, sync::LazyLock};

use serde::Deserialize;

const DATA: &str = include_str!("../../../../../../../content/encounters/soulpit/soul-cores.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(borrow)]
    cores: Vec<Core<'a>>,
    #[serde(borrow)]
    variations: Vec<Variation<'a>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Core<'a> {
    id: u32,
    name: &'a str,
    source: &'a str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Variation<'a> {
    monster: &'a str,
    id: u32,
    entry: bool,
    source: &'a str,
}

fn parse(data: &str) -> Result<Catalogue<'_>, String> {
    let catalogue: Catalogue<'_> = serde_json::from_str(data).map_err(|e| e.to_string())?;
    let mut names = BTreeSet::new();
    let mut previous = 0;
    for core in &catalogue.cores {
        if core.id <= previous
            || core.name.trim().is_empty()
            || core.source.trim().is_empty()
            || !names.insert(core.name.to_ascii_lowercase())
        {
            return Err(format!(
                "invalid, duplicate or out-of-order core {}",
                core.id
            ));
        }
        previous = core.id;
    }
    if catalogue.cores.is_empty() || catalogue.variations.is_empty() {
        return Err("empty Soulpit table".into());
    }
    let mut monsters = BTreeSet::new();
    let mut entries = BTreeSet::new();
    for row in &catalogue.variations {
        if row.monster.trim().is_empty()
            || row.source.trim().is_empty()
            || !monsters.insert(row.monster)
            || catalogue
                .cores
                .binary_search_by_key(&row.id, |core| core.id)
                .is_err()
            || (row.entry && !entries.insert(row.id))
        {
            return Err(format!("invalid or duplicate variation {}", row.monster));
        }
    }
    if catalogue
        .variations
        .iter()
        .any(|row| !entries.contains(&row.id))
    {
        return Err("variation without canonical entry".into());
    }
    Ok(catalogue)
}

// Invalid embedded content must stop initialization before any partial draw can occur.
#[allow(clippy::expect_used)]
static CATALOGUE: LazyLock<Catalogue<'static>> =
    LazyLock::new(|| parse(DATA).expect("invalid embedded Soulpit catalogue"));

pub static SOUL_CORE_SOURCE_IDS: LazyLock<Box<[u32]>> =
    LazyLock::new(|| CATALOGUE.cores.iter().map(|core| core.id).collect());

pub fn is_soul_core_output(source_id: u32) -> bool {
    SOUL_CORE_SOURCE_IDS.binary_search(&source_id).is_ok()
}

pub fn soul_core_name(source_id: u32) -> Option<&'static str> {
    let index = SOUL_CORE_SOURCE_IDS.binary_search(&source_id).ok()?;
    Some(CATALOGUE.cores[index].name)
}

pub(super) fn variation_id(monster: &str) -> Option<u32> {
    CATALOGUE
        .variations
        .iter()
        .find(|row| row.monster == monster)
        .map(|row| row.id)
}

pub(super) fn entry_name(id: u32) -> Option<&'static str> {
    CATALOGUE
        .variations
        .iter()
        .find(|row| row.entry && row.id == id)
        .map(|row| row.monster)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_malformed_duplicate_and_unordered_rows() -> Result<(), serde_json::Error> {
        let original: serde_json::Value = serde_json::from_str(DATA)?;
        for (key, field, value) in [
            ("cores", "id", original["cores"][1]["id"].clone()),
            ("cores", "id", original["cores"][2]["id"].clone()),
            ("cores", "name", original["cores"][1]["name"].clone()),
            ("cores", "unknown", true.into()),
            ("cores", "name", serde_json::Value::Null),
            (
                "variations",
                "monster",
                original["variations"][1]["monster"].clone(),
            ),
            ("variations", "id", original["variations"][1]["id"].clone()),
            ("variations", "id", 0.into()),
            ("variations", "entry", false.into()),
        ] {
            let mut bad = original.clone();
            bad[key][0][field] = value;
            assert!(parse(&bad.to_string()).is_err(), "{key}.{field}");
        }
        assert!(parse(&DATA.replacen("\"id\":", "\"id\": 1, \"id\":", 1)).is_err());
        Ok(())
    }
}
