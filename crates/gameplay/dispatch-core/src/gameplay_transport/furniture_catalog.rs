//! Core part of `gameplay_transport::furniture_catalog`, moved unchanged from `oteryn-gameplay-dispatch-house`.

use serde::Deserialize;
use std::sync::LazyLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalogue {
    pub wrap_transforms: Vec<(u32, u32, u32)>,
    pub construction_kits: Vec<(u32, u32)>,
    pub names: Vec<(u32, String)>,
}

pub fn parse(source: &str) -> Option<Catalogue> {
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
pub static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| {
    parse(include_str!("../../../../../content/houses/furniture.json"))
        .expect("invalid embedded furniture catalogue")
});

pub fn preload_content() {
    LazyLock::force(&CATALOGUE);
}

pub static WRAP_TRANSFORMS: LazyLock<&[(u32, u32, u32)]> =
    LazyLock::new(|| &CATALOGUE.wrap_transforms);

pub fn name(item: u32) -> Option<&'static str> {
    let names = &CATALOGUE.names;
    names
        .binary_search_by_key(&item, |row| row.0)
        .ok()
        .map(|index| names[index].1.as_str())
}
