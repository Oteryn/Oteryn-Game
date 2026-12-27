//! Crystal 201189f8, data-global/npc/mordecai.lua:38-101. Category membership
//! filters the admitted shop offers in the existing trade window.

use serde::Deserialize;
use std::collections::BTreeSet;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
struct Shop {
    schema: u8,
    npc: String,
    categories: Vec<Category>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(deny_unknown_fields)]
pub(super) struct Category {
    name: String,
    items: Vec<u32>,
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

const SHOP_JSON: &str = include_str!("../../../../../../content/npcs/mordecai-shop.json");

fn parse_shop(text: &str) -> Result<Shop, String> {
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

fn shop() -> Result<&'static Shop, &'static String> {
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

    pub(super) fn reply(&self) -> String {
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

    // SHA-256 of the ordered table at 55bc1012, encoded as compact schema 1 JSON.
    #[test]
    fn mordecai_shop_matches_original_table() -> Result<(), String> {
        use sha2::{Digest, Sha256};
        let data = shop().map_err(Clone::clone)?;
        assert_eq!(
            data.categories
                .iter()
                .map(|c| c.items.len())
                .collect::<Vec<_>>(),
            [33, 16, 6, 1]
        );
        let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
        assert_eq!(
            Sha256::digest(bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            "5edd740980dccbbb141a7f9789b26167cf3e927902662c861d95958c28425535"
        );
        Ok(())
    }

    #[test]
    fn rejects_duplicate_names_items_and_unknown_fields() -> Result<(), serde_json::Error> {
        let original: serde_json::Value = serde_json::from_str(SHOP_JSON)?;
        let mut doc = original.clone();
        doc["categories"][1]["name"] = original["categories"][0]["name"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_uppercase()
            .into();
        assert!(parse_shop(&doc.to_string()).is_err());
        let mut doc = original.clone();
        doc["categories"][1]["items"][0] = original["categories"][0]["items"][0].clone();
        assert!(parse_shop(&doc.to_string()).is_err());
        let mut doc = original;
        doc["categories"][0]["extra"] = true.into();
        assert!(parse_shop(&doc.to_string()).is_err());
        Ok(())
    }
}
