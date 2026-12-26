//! Native floor masks from `rulesets/movement/floor-changes.json`, decoded at compile time.
//! tools/content-migration/build_floor_catalogue.py writes the document from the WorldObject
//! and Terrain catalogues (ADR-0021). Known facts only.
//! Directions: down 1, north 2, south 4, east 8, west 16, southalt 32, eastalt 64.

use oteryn_gameplay_domain::domain::const_json::ConstJson;

const DOCUMENT: &str = include_str!("../../../../../rulesets/movement/floor-changes.json");
const TABLES: [&str; 4] = ["objects", "terrain", "items", "walkable_traversal_fixtures"];

pub(super) const OBJECT: &[(u16, u8)] = &masks::<{ table(0).skip_array() }>(0);
pub(super) const TERRAIN: &[(u16, u8)] = &masks::<{ table(1).skip_array() }>(1);
pub(super) const ITEM: &[(u16, u8)] = &masks::<{ table(2).skip_array() }>(2);

/// Source-qualified collision fallback for fixed Items on these traversal routes.
pub(super) const WALKABLE_TRAVERSAL_FIXTURES: &[u16] = &{
    let mut json = table(3);
    let mut rows = [0; table(3).skip_array()];
    json.token(b'[');
    let mut index = 0;
    while index < rows.len() {
        json.element(index);
        rows[index] = json.u16();
        index += 1;
    }
    json.token(b']');
    json.token(b'}');
    json.finish();
    rows
};

/// The reader at the array of `TABLES[wanted]`.
const fn table(wanted: usize) -> ConstJson {
    let mut json = ConstJson::new(DOCUMENT);
    json.token(b'{');
    json.field("schema");
    json.literal("OTERYN_FLOOR_CHANGES/v1");
    json.next_field("generated_by");
    json.text();
    let mut index = 0;
    while index < wanted {
        json.next_field(TABLES[index]);
        json.skip_array();
        index += 1;
    }
    json.next_field(TABLES[wanted]);
    json
}

/// `(appearance, mask)` rows; the lookup is a binary search, so appearances must ascend.
const fn masks<const N: usize>(wanted: usize) -> [(u16, u8); N] {
    let mut json = table(wanted);
    let mut rows = [(0, 0); N];
    json.token(b'[');
    let mut index = 0;
    while index < N {
        json.element(index);
        json.token(b'[');
        rows[index].0 = json.u16();
        json.element(1);
        rows[index].1 = json.u8();
        json.token(b']');
        assert!(
            index == 0 || rows[index - 1].0 < rows[index].0,
            "floor appearances must ascend"
        );
        index += 1;
    }
    json.token(b']');
    rows
}

#[cfg(test)]
mod tests {
    use super::{ITEM, OBJECT, TERRAIN, WALKABLE_TRAVERSAL_FIXTURES};

    #[test]
    fn the_embedded_document_keeps_the_reviewed_rows() {
        assert!(OBJECT.starts_with(&[(855, 32), (856, 64), (868, 1)]));
        assert!(TERRAIN.ends_with(&[(50085, 1), (50121, 1)]));
        assert_eq!(ITEM, [(166, 1), (167, 1)]);
        assert_eq!(WALKABLE_TRAVERSAL_FIXTURES.len(), 11);
    }
}
