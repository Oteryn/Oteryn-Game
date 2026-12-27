//! Imbuement descriptions from `rulesets/items/imbuements/descriptions.json`, decoded at
//! compile time. tools/content-migration/imbuement_catalogue.py writes the document from the
//! pinned Canary XML and the qualified catalogue.

use oteryn_gameplay_domain::domain::const_json::ConstJson;

pub const DESCRIPTION_COUNT: usize = 75;

/// `(family, tier, name, description)`, ascending by `(family, tier)`.
pub const DESCRIPTIONS: &[(u8, u8, &str, &str)] = &read(include_str!(
    "../../../../../../rulesets/items/imbuements/descriptions.json"
));

pub const fn read(
    document: &'static str,
) -> [(u8, u8, &'static str, &'static str); DESCRIPTION_COUNT] {
    let mut json = ConstJson::new(document);
    json.token(b'{');
    json.field("schema");
    json.literal("OTERYN_IMBUEMENT_DESCRIPTIONS/v1");
    json.next_field("generated_by");
    json.text();
    json.next_field("descriptions");
    json.token(b'[');
    let mut rows = [(0, 0, "", ""); DESCRIPTION_COUNT];
    let mut previous = (0, 0);
    let mut index = 0;
    while index < DESCRIPTION_COUNT {
        json.element(index);
        json.token(b'[');
        let family = json.u8();
        json.token(b',');
        let tier = json.u8();
        assert!(
            previous.0 < family || previous.0 == family && previous.1 < tier,
            "imbuement descriptions must ascend"
        );
        previous = (family, tier);
        json.token(b',');
        let name = json.text();
        json.token(b',');
        rows[index] = (family, tier, name, json.text());
        json.token(b']');
        index += 1;
    }
    json.token(b']');
    json.token(b'}');
    json.finish();
    rows
}
