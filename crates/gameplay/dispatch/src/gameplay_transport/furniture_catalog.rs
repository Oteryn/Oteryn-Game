//! Crystal 201189f871d23597b82caf88fd611454a2ddefb8 furniture catalogue.
//! Wraps are the wrapableto attributes in data/items/items.xml:17035-89534,
//! names are item names in data/items/items.xml:4091-89532, both in ID order.
//! Kits follow data-crystal/scripts/actions/other/construction_kits.lua:2-57.

use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue {
    wrap_transforms: Vec<(u32, u32, u32)>,
    construction_kits: Vec<(u32, u32)>,
    names: Vec<(u32, String)>,
}

fn parse(source: &str) -> Option<Catalogue> {
    // Serde also accepts positional sequences for structs. Require named tables.
    if !source.trim_start().starts_with('{') {
        return None;
    }
    let data: Catalogue = serde_json::from_str(source).ok()?;
    let valid = !data.wrap_transforms.is_empty()
        && data
            .wrap_transforms
            .iter()
            .all(|&(lo, hi, target)| lo > 0 && lo <= hi && target > 0)
        && data.wrap_transforms.windows(2).all(|r| r[0].1 < r[1].0)
        && !data.construction_kits.is_empty()
        && data
            .construction_kits
            .iter()
            .all(|&(id, target)| id > 0 && target > 0)
        && data.construction_kits.windows(2).all(|r| r[0].0 < r[1].0)
        && !data.names.is_empty()
        && data
            .names
            .iter()
            .all(|(id, name)| *id > 0 && !name.trim().is_empty())
        && data.names.windows(2).all(|r| r[0].0 < r[1].0);
    valid.then_some(data)
}

// A malformed embedded catalogue is a build defect. Never serve a partial table.
#[allow(clippy::expect_used)]
static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| {
    parse(include_str!("../../../../../content/houses/furniture.json"))
        .expect("invalid embedded furniture catalogue")
});

pub(super) fn preload_content() {
    LazyLock::force(&CATALOGUE);
}

pub(super) static WRAP_TRANSFORMS: LazyLock<&[(u32, u32, u32)]> =
    LazyLock::new(|| &CATALOGUE.wrap_transforms);

// The house and placement tests iterate the old slice directly, including nested loops.
#[cfg(test)]
pub(super) const CONSTRUCTION_KITS: Kits = Kits;

#[cfg(test)]
pub(super) struct Kits;

#[cfg(test)]
impl std::ops::Deref for Kits {
    type Target = [(u32, u32)];

    fn deref(&self) -> &Self::Target {
        &CATALOGUE.construction_kits
    }
}

#[cfg(test)]
impl IntoIterator for Kits {
    type Item = &'static (u32, u32);
    type IntoIter = std::slice::Iter<'static, (u32, u32)>;

    fn into_iter(self) -> Self::IntoIter {
        CATALOGUE.construction_kits.iter()
    }
}

pub(super) fn name(item: u32) -> Option<&'static str> {
    let names = &CATALOGUE.names;
    names
        .binary_search_by_key(&item, |row| row.0)
        .ok()
        .map(|index| names[index].1.as_str())
}

pub fn wrapped_to(source: u32) -> Option<u32> {
    let index = WRAP_TRANSFORMS.partition_point(|row| row.0 <= source);
    index.checked_sub(1).and_then(|i| {
        let row = WRAP_TRANSFORMS[i];
        (source <= row.1).then_some(row.2)
    })
}

pub fn construction_kit_to(source: u32) -> Option<u32> {
    CATALOGUE
        .construction_kits
        .binary_search_by_key(&source, |row| row.0)
        .ok()
        .map(|index| CATALOGUE.construction_kits[index].1)
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn donor_catalogues_are_complete_and_sorted() {
        assert_eq!(WRAP_TRANSFORMS.len(), 1533);
        assert_eq!(CONSTRUCTION_KITS.len(), 56);
        assert!(WRAP_TRANSFORMS.windows(2).all(|r| r[0].0 < r[1].0));
        assert!(CONSTRUCTION_KITS.windows(2).all(|r| r[0].0 < r[1].0));
        assert_eq!(wrapped_to(6355), Some(6371));
        assert_eq!(wrapped_to(24433), Some(23398));
        assert_eq!(construction_kit_to(6371), Some(6355));
    }

    #[test]
    fn matches_ordered_rust_tables() -> Result<(), serde_json::Error> {
        use sha2::{Digest, Sha256};

        // Compact JSON of the three original slices at 55bc1012, in declaration order.
        let data = &*CATALOGUE;
        assert_eq!(data.names.len(), 1732);
        let bytes =
            serde_json::to_vec(&(&data.wrap_transforms, &data.construction_kits, &data.names))?;
        let actual: [u8; 32] = Sha256::digest(bytes).into();
        assert_eq!(
            actual,
            [
                0x53, 0xcb, 0xd7, 0xbb, 0x76, 0x69, 0x9f, 0x94, 0x96, 0xf1, 0x09, 0x52, 0xfc, 0x63,
                0x71, 0xf5, 0xea, 0x39, 0xbf, 0x27, 0x12, 0x48, 0xb5, 0xc6, 0x71, 0xae, 0x8e, 0x5f,
                0xf6, 0xbb, 0x1c, 0xa7
            ]
        );
        for &(lo, hi, target) in &data.wrap_transforms {
            for id in lo..=hi {
                assert_eq!(wrapped_to(id), Some(target));
            }
        }
        for &(id, target) in CONSTRUCTION_KITS {
            assert_eq!(construction_kit_to(id), Some(target));
        }
        for (id, expected) in &data.names {
            assert_eq!(name(*id), Some(expected.as_str()));
        }
        Ok(())
    }

    #[test]
    fn rejects_malformed_or_ambiguous_tables() {
        let valid =
            r#"{"wrap_transforms":[[1,2,3]],"construction_kits":[[3,1]],"names":[[1,"a"]]}"#;
        assert!(parse(valid).is_some());
        for (old, bad) in [
            ("{", r#"{"extra":0,"#),
            ("{", r#"{"names":[],"#),
            ("[1,2,3]", "[1,2,3],[1,2,4]"),
            ("[1,2,3]", "[1,2,3],[2,4,5]"),
            ("[1,2,3]", "[2,1,3]"),
            ("[1,2,3]", "[1,2]"),
            ("[3,1]", "[3,1],[3,2]"),
            ("[3,1]", "[3,1],[2,1]"),
            ("[3,1]", "[3,-1]"),
            (r#"[1,"a"]"#, r#"[1,"a"],[1,"b"]"#),
            (r#"[1,"a"]"#, r#"[1,""]"#),
        ] {
            assert!(parse(&valid.replace(old, bad)).is_none(), "{bad}");
        }
    }
}
