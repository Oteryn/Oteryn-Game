//! Exact source-qualified tentacle callback geometry and item definitions.
// Exact pinned donor callback geometry/item IDs. Constructor proof and source hashes retained in lane.
// Validation only; source-qualified death registry remains the caller, current Map owner grants mutation.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Row<'a> {
    creature: &'a str,
    line: Vec<(i32, i32, i16)>,
    end: (i32, i32, i16),
    line_item: u32,
    end_item: u32,
    replacement: u32,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue<'a> {
    #[serde(rename = "source")]
    _source: String,
    #[serde(borrow)]
    rows: [Row<'a>; 10],
    colliding_items: [u32; 4],
}

// Malformed embedded data is a build defect.
#[allow(clippy::expect_used)]
static DATA: std::sync::LazyLock<Catalogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/encounters/bosses/tentacles.json"
    ))
    .expect("invalid embedded tentacles")
});
pub static TENTACLE_SOURCE_MAP_ROWS: std::sync::LazyLock<[TentacleSourceMapRow; 10]> =
    std::sync::LazyLock::new(|| {
        DATA.rows.each_ref().map(|r| {
            (
                r.creature,
                r.line.as_slice(),
                r.end,
                r.line_item,
                r.end_item,
                r.replacement,
            )
        })
    });

#[test]
fn embedded_rows_preserve_source_invariants() {
    assert_eq!(DATA.rows.len(), 10);
    assert!(DATA.rows.iter().enumerate().all(|(i, row)| {
        !DATA.rows[..i]
            .iter()
            .any(|other| other.creature == row.creature)
    }));
    assert!(DATA.colliding_items.windows(2).all(|w| w[0] < w[1]));
}

pub type TentacleSourceMapRow = (
    &'static str,
    &'static [(i32, i32, i16)],
    (i32, i32, i16),
    u32,
    u32,
    u32,
);

/// Source item states that retain physical collision after a tentacle callback.
pub static TENTACLE_COLLIDING_ITEM_IDS: std::sync::LazyLock<[u32; 4]> =
    std::sync::LazyLock::new(|| DATA.colliding_items);
