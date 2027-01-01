//! Names for a look at a map entry or an item whose own definition carries none: ground, walls
//! and other scenery. The words are those of the donor's item list.

use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
struct Row {
    name: String,
    article: String,
    /// Inclusive runs of item ids.
    ids: Vec<(u16, u16)>,
}

#[derive(serde::Deserialize)]
struct Source {
    names: Vec<Row>,
}

/// The rows and the row of each id. A file that does not parse names nothing; its test fails.
static NAMES: LazyLock<(Vec<Row>, HashMap<u16, usize>)> = LazyLock::new(|| {
    let rows =
        serde_json::from_str::<Source>(include_str!("../../../../content/items/look-names.json"))
            .map(|source| source.names)
            .unwrap_or_default();
    let ids = rows
        .iter()
        .enumerate()
        .flat_map(|(row, names)| names.ids.iter().map(move |run| (row, *run)))
        .flat_map(|(row, (from, to))| (from..=to).map(move |id| (id, row)))
        .collect();
    (rows, ids)
});

/// Parses the large embedded content of this module before the node serves.
pub fn preload_content() {
    LazyLock::force(&NAMES);
}

/// The article and the name of `id`, for one of it.
fn named(id: u16) -> Option<(&'static str, &'static str)> {
    let (rows, ids) = &*NAMES;
    let row = rows.get(*ids.get(&id)?)?;
    Some((&row.article, &row.name))
}

/// What a look calls `count` of the item `id` (Crystal 201189f8, item.cpp:3295-3325).
pub(crate) fn look_name(id: u16, count: u32) -> String {
    match named(id) {
        Some((_, name)) if count > 1 => format!("{count} {name}"),
        Some(("", name)) => name.to_owned(),
        Some((article, name)) => format!("{article} {name}"),
        None => format!("an item of type {id}"),
    }
}

/// The whole look at scenery that has no item facts beside its name.
pub(crate) fn look_at_scenery(id: u16) -> String {
    format!("You see {}.", look_name(id, 1))
}

#[test]
fn scenery_is_named_as_the_donor_names_it() {
    assert_eq!(look_at_scenery(106), "You see grass.");
    assert_eq!(look_at_scenery(105), "You see a poison field.");
    assert_eq!(look_at_scenery(9290), "You see an item of type 9290.");
    assert_eq!(look_name(50065, 1), "a Rotrender scalp");
    assert_eq!(look_name(50065, 3), "3 Rotrender scalp");
    // Ids whose own definition carries no name.
    assert_eq!(look_at_scenery(1058), "You see jungle grass.");
    assert_eq!(look_at_scenery(4457), "You see a mountain.");
    assert!(
        NAMES.1.len() >= 38_577,
        "a name of the donor's list is missing"
    );
}
