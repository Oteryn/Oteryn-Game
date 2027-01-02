//! Gate the NPC's purchases without replacing the ordinary catalogue or prices.
use super::{Requirement, valid_requirements};
use serde::Deserialize;
use std::{collections::BTreeSet, sync::LazyLock};

pub(super) const SOURCE: &str =
    include_str!("../../../../../../../content/npcs/quest-sale-requirements.json");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sale {
    pub npc: String,
    items: Option<BTreeSet<String>>,
    pub requirement: Requirement,
    sources: Vec<String>,
}

impl Sale {
    pub fn covers(&self, item: &str) -> bool {
        self.items.as_ref().is_none_or(|items| items.contains(item))
    }

    pub fn eligible(&self, value: Option<i64>) -> bool {
        let r = &self.requirement;
        (r.minimum..=r.maximum).contains(&value.unwrap_or(r.initial))
    }
}

pub fn rules() -> Option<&'static [Sale]> {
    static RULES: LazyLock<Option<Vec<Sale>>> = LazyLock::new(|| {
        let rules: Vec<Sale> = serde_json::from_str(SOURCE).ok()?;
        let mut npcs = BTreeSet::new();
        for rule in &rules {
            if !rule.npc.starts_with("oteryn:npc.")
                || !npcs.insert(&rule.npc)
                || rule.sources.is_empty()
                || rule.items.as_ref().is_some_and(|items| {
                    items.is_empty() || items.iter().any(|item| !item.starts_with("oteryn:item."))
                })
                || !valid_requirements(std::slice::from_ref(&rule.requirement))
                || rule.eligible(None)
            {
                return None;
            }
        }
        Some(rules)
    });
    RULES.as_deref()
}

pub fn matching(npc: &str, item: &str) -> Result<Option<&'static Sale>, &'static str> {
    Ok(rules()
        .ok_or("sale requirements")?
        .iter()
        .find(|sale| sale.npc == npc && sale.covers(item)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commoner_products_do_not_lock_empty_flasks() -> Result<(), &'static str> {
        let npc = "oteryn:npc.alaistar";
        let sale = matching(npc, "oteryn:item.tibia.i21204")?.ok_or("cowbell")?;
        assert!(!sale.eligible(None));
        assert!(!sale.eligible(Some(0)));
        assert!(sale.eligible(Some(1)));
        assert!(sale.eligible(Some(4)));
        assert!(matching(npc, "oteryn:item.tibia.i283")?.is_none());
        Ok(())
    }

    #[test]
    fn equipment_sales_require_inhabitant_even_for_common_weapons() -> Result<(), &'static str> {
        for item in ["oteryn:item.tibia.i21168", "oteryn:item.tibia.i3274"] {
            let rule = matching("oteryn:npc.flint", item)?.ok_or("equipment")?;
            assert!(!rule.eligible(Some(1)));
            assert!(rule.eligible(Some(2)));
            assert!(rule.eligible(Some(4)));
        }
        Ok(())
    }
}
