//! Loader facts from `rulesets/movement/source-immovable.json`, decoded at compile time.
//! tools/content-schema/native-gameplay/build_bundle_immovable.py writes the document from
//! Canary 47dfd51f45280a59a1d3e50ba7edd573d7234446; OTS_HYPOTHESIS_ONLY.
//! ASCII A..P encode solid=1, pathfind=2, magic_field=4, movable=8; ? is unknown.
//! Index is the source appearance id. Placement overrides are applied by immovable.rs.

use oteryn_gameplay_domain::domain::const_json::ConstJson;

const ROW_COUNT: usize = 566;
const FLAG_COUNT: usize = 54_267;

pub(super) const FLAGS: &[u8] = &read(include_str!(
    "../../../../../../rulesets/movement/source-immovable.json"
));

const fn read(document: &'static str) -> [u8; FLAG_COUNT] {
    let mut json = ConstJson::new(document);
    json.token(b'{');
    json.field("schema");
    json.literal("OTERYN_SOURCE_IMMOVABLE_FLAGS/v1");
    json.next_field("source");
    json.text();
    json.next_field("generated_by");
    json.text();
    json.next_field("flags");
    json.token(b'[');
    let mut flags = [b'?'; FLAG_COUNT];
    let mut id = 0;
    let mut row = 0;
    while row < ROW_COUNT {
        json.element(row);
        let text = json.text().as_bytes();
        let mut column = 0;
        while column < text.len() {
            assert!(
                matches!(text[column], b'A'..=b'P' | b'?'),
                "unknown source flag"
            );
            flags[id] = text[column];
            id += 1;
            column += 1;
        }
        row += 1;
    }
    assert!(id == FLAG_COUNT, "source flags are missing");
    json.token(b']');
    json.token(b'}');
    json.finish();
    flags
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    #[test]
    fn the_embedded_document_is_the_reviewed_capture() {
        let document = include_bytes!("../../../../../../rulesets/movement/source-immovable.json");
        assert_eq!(
            Sha256::digest(document)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "c0417d09e65afee3555d1a025c355e2b09f90063b5d56b05093a55aefe063ca6"
        );
    }
}
