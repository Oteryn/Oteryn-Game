//! Imbuement recipes and basic scrolls from `rulesets/items/imbuements/recipes.json`, decoded
//! at compile time. tools/content-migration/imbuement_catalogue.py writes the document from
//! imports/canary/imbuements-xml/imbuements.xml (opentibiabr/canary
//! 47dfd51f45280a59a1d3e50ba7edd573d7234446, data/XML/imbuements.xml), cross-checked against
//! imports/crystalserver/facts/imbuement-materials.json. Do not edit; rerun the generator.
//! Application fees: https://www.tibia.com/news/?subtopic=newsarchive&id=8396.

use super::{ImbuementRecipe, ImbuementScroll};
use oteryn_gameplay_domain::domain::const_json::ConstJson;

const RECIPE_COUNT: usize = 72;
const BASIC_SCROLL_COUNT: usize = 24;
const MATERIALS_MAX: usize = 3;

struct Table {
    revision: &'static str,
    recipes: [ImbuementRecipe; RECIPE_COUNT],
    materials: [[(&'static str, u32); MATERIALS_MAX]; RECIPE_COUNT],
    material_counts: [usize; RECIPE_COUNT],
    basic_scrolls: [ImbuementScroll; BASIC_SCROLL_COUNT],
}

const TABLE: Table = read(include_str!(
    "../../../../rulesets/items/imbuements/recipes.json"
));
const MATERIALS: &[[(&str, u32); MATERIALS_MAX]; RECIPE_COUNT] = &TABLE.materials;

/// SHA-256 of the pinned source; the durable `imbuement_revision`.
pub const IMBUEMENT_CATALOGUE_REVISION: &str = TABLE.revision;

/// Ascending by `(family, tier)`.
pub const IMBUEMENT_RECIPES: [ImbuementRecipe; RECIPE_COUNT] = {
    let table = TABLE;
    let mut recipes = table.recipes;
    let mut index = 0;
    while index < RECIPE_COUNT {
        recipes[index].materials = MATERIALS[index].split_at(table.material_counts[index]).0;
        index += 1;
    }
    recipes
};

/// Basic USE-with ids from Crystal 201189f871d23597b82caf88fd611454a2ddefb8,
/// data/XML/imbuements.xml.
pub(super) const BASIC_IMBUEMENT_SCROLLS: [ImbuementScroll; BASIC_SCROLL_COUNT] =
    TABLE.basic_scrolls;

const fn read(document: &'static str) -> Table {
    let mut json = ConstJson::new(document);
    json.token(b'{');
    json.field("schema");
    json.literal("OTERYN_IMBUEMENT_RECIPE_TABLE/v1");
    json.next_field("generated_by");
    json.text();
    json.next_field("imbuement_revision");
    let revision = json.text();
    json.next_field("recipes");
    json.token(b'[');
    let mut recipes = [ImbuementRecipe {
        family: 0,
        tier: 0,
        key: "",
        requires_premium: false,
        apply_gold: 0,
        materials: &[],
    }; RECIPE_COUNT];
    let mut materials = [[("", 0); MATERIALS_MAX]; RECIPE_COUNT];
    let mut material_counts = [0; RECIPE_COUNT];
    let mut previous = (0, 0);
    let mut index = 0;
    while index < RECIPE_COUNT {
        json.element(index);
        json.token(b'{');
        json.field("family");
        let family = json.u8();
        json.next_field("tier");
        let tier = json.u8();
        assert!(
            previous.0 < family || previous.0 == family && previous.1 < tier,
            "imbuement recipes must ascend"
        );
        previous = (family, tier);
        recipes[index].family = family;
        recipes[index].tier = tier;
        json.next_field("key");
        recipes[index].key = json.text();
        json.next_field("requires_premium");
        recipes[index].requires_premium = json.boolean();
        json.next_field("apply_gold");
        recipes[index].apply_gold = json.u64();
        json.next_field("materials");
        let mut ahead = json;
        let count = ahead.skip_array();
        json.token(b'[');
        let mut material = 0;
        while material < count {
            json.element(material);
            json.token(b'[');
            materials[index][material].0 = json.text();
            json.token(b',');
            materials[index][material].1 = json.u32();
            json.token(b']');
            material += 1;
        }
        json.token(b']');
        material_counts[index] = count;
        json.token(b'}');
        index += 1;
    }
    json.token(b']');
    json.next_field("basic_scrolls");
    json.token(b'[');
    let mut basic_scrolls = [ImbuementScroll {
        item_id: 0,
        family: 0,
        tier: 0,
    }; BASIC_SCROLL_COUNT];
    index = 0;
    while index < BASIC_SCROLL_COUNT {
        json.element(index);
        json.token(b'{');
        json.field("item_id");
        basic_scrolls[index].item_id = json.u32();
        json.next_field("family");
        basic_scrolls[index].family = json.u8();
        json.next_field("tier");
        basic_scrolls[index].tier = json.u8();
        json.token(b'}');
        index += 1;
    }
    json.token(b']');
    json.token(b'}');
    json.finish();
    Table {
        revision,
        recipes,
        materials,
        material_counts,
        basic_scrolls,
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    #[test]
    fn the_embedded_document_is_the_reviewed_table() {
        let document = include_bytes!("../../../../rulesets/items/imbuements/recipes.json");
        assert_eq!(
            Sha256::digest(document)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "4b74f9ff8efc41ec4e9558094dbcccb3623dcdf96e7079302c383e39355eb198"
        );
        assert_eq!(super::IMBUEMENT_RECIPES[0].materials.len(), 1);
        assert_eq!(super::IMBUEMENT_RECIPES[71].materials.len(), 3);
    }
}
