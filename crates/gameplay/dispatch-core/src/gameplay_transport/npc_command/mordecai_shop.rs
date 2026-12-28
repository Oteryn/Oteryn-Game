//! Core part of `gameplay_transport::npc_command::mordecai_shop`, moved unchanged from `oteryn-gameplay-dispatch-npc`.

use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "test-support"), derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
pub struct Shop {
    schema: u8,
    npc: String,
    pub categories: Vec<Category>,
}

#[derive(Deserialize)]
#[cfg_attr(any(test, feature = "test-support"), derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
pub struct Category {
    name: String,
    pub items: Vec<u32>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ShopDialogue<'a> {
    separator: &'a str,
    last_separator: &'a str,
    alternative_separator: &'a str,
    reply: &'a str,
}

// Malformed embedded content is a build defect.
#[allow(clippy::expect_used)]
static DIALOGUE: std::sync::LazyLock<ShopDialogue<'static>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/npcs/mordecai-dialogue.json"
    ))
    .expect("invalid embedded mordecai-dialogue")
});

#[test]
fn loads_mordecai_dialogue() {
    assert!(DIALOGUE.reply.matches("{alternatives}").count() == 1);
}

pub const SHOP_JSON: &str = include_str!("../../../../../../content/npcs/mordecai-shop.json");

pub fn parse_shop(text: &str) -> Result<Shop, String> {
    let shop: Shop = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if shop.schema != 1
        || shop
            .npc
            .strip_prefix("oteryn:npc.")
            .is_none_or(|id| id.is_empty() || id.chars().any(char::is_whitespace))
        || shop.categories.is_empty()
    {
        return Err("invalid Mordecai shop".into());
    }
    let mut names = BTreeSet::new();
    let mut items = BTreeSet::new();
    for category in &shop.categories {
        if category.name.is_empty()
            || category.name.trim() != category.name
            || !names.insert(category.name.to_ascii_lowercase())
            || category.items.is_empty()
            || category
                .items
                .iter()
                .any(|&id| id == 0 || !items.insert(id))
        {
            return Err(format!(
                "invalid or duplicate shop category or item in {}",
                category.name
            ));
        }
    }
    Ok(shop)
}

pub fn shop() -> Result<&'static Shop, &'static String> {
    static SHOP: OnceLock<Result<Shop, String>> = OnceLock::new();
    SHOP.get_or_init(|| parse_shop(SHOP_JSON)).as_ref()
}

fn categories(npc: &str) -> Option<&'static [Category]> {
    let shop = shop().ok()?;
    (npc == shop.npc).then_some(&shop.categories)
}

pub(super) fn formatted_category_names(npc: &str) -> Option<String> {
    let (last, preceding) = categories(npc)?.split_last()?;
    let preceding = preceding
        .iter()
        .map(|category| format!("{{{}}}", category.name))
        .collect::<Vec<_>>()
        .join(DIALOGUE.separator);
    Some(format!(
        "{preceding}{}{{{}}}",
        DIALOGUE.last_separator, last.name
    ))
}

impl Category {
    pub(super) fn for_message(npc: &str, text: &str) -> Option<&'static Self> {
        categories(npc)?
            .iter()
            .find(|category| text.eq_ignore_ascii_case(&category.name))
    }

    pub(super) fn includes(&self, item_key: &str) -> bool {
        item_key
            .strip_prefix("oteryn:item.tibia.i")
            .and_then(|id| id.parse::<u32>().ok())
            .is_some_and(|id| self.items.contains(&id))
    }

    pub fn reply(&self) -> String {
        let alternatives = shop()
            .into_iter()
            .flat_map(|shop| &shop.categories)
            .filter(|category| category.name != self.name)
            .map(|category| format!("{{{}}}", category.name))
            .collect::<Vec<_>>()
            .join(DIALOGUE.alternative_separator);
        DIALOGUE.reply.replace("{alternatives}", &alternatives)
    }
}
