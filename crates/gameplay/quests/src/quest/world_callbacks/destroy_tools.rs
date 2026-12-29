//! Expand the same exact weapon keys for command selection and locked custody.
use super::ItemOnTarget;
use serde::{Deserialize, Deserializer};
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Catalogue {
    destroy_weapons: Vec<u32>,
}

static WEAPONS: LazyLock<Result<Vec<String>, String>> = LazyLock::new(|| {
    let rows: Catalogue = serde_json::from_str(include_str!(
        "../../../../../../content/houses/destroy-weapons.json"
    ))
    .map_err(|e| e.to_string())?;
    if !(1..=255).contains(&rows.destroy_weapons.len()) {
        return Err("invalid destruction weapon count".into());
    }
    Ok(rows
        .destroy_weapons
        .into_iter()
        .map(|id| format!("oteryn:item.tibia.i{id}"))
        .collect())
});

pub(super) fn read<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Alternatives {
        Keys(Vec<String>),
        Group(String),
    }
    match Alternatives::deserialize(input)? {
        Alternatives::Keys(keys) => Ok(keys),
        Alternatives::Group(group) if group == "destroy_weapons" => {
            WEAPONS.clone().map_err(serde::de::Error::custom)
        }
        Alternatives::Group(_) => Err(serde::de::Error::custom("unknown tool group")),
    }
}

impl ItemOnTarget {
    pub fn has_weapon_alternatives(&self) -> bool {
        self.reusable
            && self.selected_instance
            && !self.alternatives.is_empty()
            && WEAPONS
                .as_ref()
                .is_ok_and(|weapons| self.alternatives == *weapons)
    }
}
