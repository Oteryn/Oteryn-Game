//! Hireling trade catalogue from `rulesets/economy/hireling-trade.json`, decoded at compile
//! time. tools/content-schema/hireling/generate_catalogue.py writes the document from Crystal
//! 201189f871d23597b82caf88fd611454a2ddefb8, data-global/npc/hireling.lua, and appends the
//! three exercise shields of the Global Cyclopedia items.jsonl; do not edit it by hand.
use super::{DisabledRow, Package, TradeRow};
use crate::domain::const_json::ConstJson;

const CATEGORY_COUNT: usize = 12;
const DISABLED_COUNT: usize = 2;
const ROW_COUNT: usize = 1678;
const PACKAGE_COUNT: usize = 23;

struct Table {
    source_sha256: &'static str,
    categories: [&'static str; CATEGORY_COUNT],
    disabled: [DisabledRow; DISABLED_COUNT],
    rows: [TradeRow; ROW_COUNT],
    packages: [Package; PACKAGE_COUNT],
}

static TABLE: Table = DOCUMENT;
// Read at compile time only; the constants below take their values from it.
#[allow(clippy::large_const_arrays)]
const DOCUMENT: Table = read(include_str!(
    "../../../../../../../rulesets/economy/hireling-trade.json"
));

pub const SOURCE_SHA256: &str = DOCUMENT.source_sha256;
pub const CATEGORIES: [&str; CATEGORY_COUNT] = DOCUMENT.categories;
pub const DISABLED_ROWS: [DisabledRow; DISABLED_COUNT] = DOCUMENT.disabled;
pub static ROWS: &[TradeRow] = &TABLE.rows;
pub static PACKAGES: &[Package] = &TABLE.packages;

const fn read(document: &'static str) -> Table {
    let mut json = ConstJson::new(document);
    json.token(b'{');
    json.field("schema");
    json.literal("OTERYN_HIRELING_TRADE_CATALOGUE/v1");
    json.next_field("generated_by");
    json.text();
    json.next_field("source_sha256");
    let source_sha256 = json.text();

    json.next_field("categories");
    json.token(b'[');
    let mut categories = [""; CATEGORY_COUNT];
    let mut index = 0;
    while index < CATEGORY_COUNT {
        json.element(index);
        categories[index] = json.text();
        index += 1;
    }
    json.token(b']');

    json.next_field("disabled_rows");
    json.token(b'[');
    let mut disabled = [DisabledRow {
        name: "",
        source_line: 0,
    }; DISABLED_COUNT];
    index = 0;
    while index < DISABLED_COUNT {
        json.element(index);
        json.token(b'{');
        json.field("name");
        disabled[index].name = json.text();
        json.next_field("source_line");
        disabled[index].source_line = json.u16();
        json.token(b'}');
        index += 1;
    }
    json.token(b']');

    json.next_field("rows");
    json.token(b'[');
    let mut rows = [TradeRow {
        category: 0,
        item_id: 0,
        buy: 0,
        sell: 0,
        sub_type: 0,
        source_line: 0,
    }; ROW_COUNT];
    index = 0;
    while index < ROW_COUNT {
        json.element(index);
        json.token(b'{');
        json.field("category");
        rows[index].category = json.u8();
        json.next_field("item_id");
        rows[index].item_id = json.u32();
        json.next_field("buy");
        rows[index].buy = json.u64();
        json.next_field("sell");
        rows[index].sell = json.u64();
        json.next_field("sub_type");
        rows[index].sub_type = json.u32();
        json.next_field("source_line");
        rows[index].source_line = json.u16();
        json.token(b'}');
        index += 1;
    }
    json.token(b']');

    json.next_field("packages");
    json.token(b'[');
    let mut packages = [Package {
        name: "",
        gold: 0,
        items: [(0, 0); 3],
        source_line: 0,
    }; PACKAGE_COUNT];
    index = 0;
    while index < PACKAGE_COUNT {
        json.element(index);
        json.token(b'{');
        json.field("name");
        packages[index].name = json.text();
        json.next_field("gold");
        packages[index].gold = json.u64();
        json.next_field("items");
        json.token(b'[');
        let mut item = 0;
        while item < 3 {
            json.element(item);
            json.token(b'[');
            packages[index].items[item].0 = json.u32();
            json.token(b',');
            packages[index].items[item].1 = json.u32();
            json.token(b']');
            item += 1;
        }
        json.token(b']');
        json.next_field("source_line");
        packages[index].source_line = json.u16();
        json.token(b'}');
        index += 1;
    }
    json.token(b']');
    json.token(b'}');
    json.finish();
    Table {
        source_sha256,
        categories,
        disabled,
        rows,
        packages,
    }
}

#[cfg(test)]
mod tests {
    use sha2::{Digest, Sha256};

    #[test]
    fn the_embedded_document_is_the_reviewed_catalogue() {
        let document = include_bytes!("../../../../../../../rulesets/economy/hireling-trade.json");
        assert_eq!(
            Sha256::digest(document)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "8e78e0c800a9cebfdffd40d75df9cd35fe1a90e677c01582c3f4b9b6044ac713"
        );
    }
}
