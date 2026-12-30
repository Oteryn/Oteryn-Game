//! Reuse the exact destruction weapons accepted by the furnishing action.
use super::ItemOnTarget;
use serde::{Deserialize, Deserializer};
use std::sync::LazyLock;

#[derive(Deserialize)]
struct Weapons {
    destroy_weapons: Vec<u32>,
}

static KEYS: LazyLock<Vec<String>> = LazyLock::new(|| {
    #[allow(clippy::expect_used)]
    let weapons: Weapons = serde_json::from_str(include_str!(
        "../../../../../../content/houses/destroy-weapons.json"
    ))
    .expect("invalid embedded destruction weapons");
    weapons
        .destroy_weapons
        .into_iter()
        .map(|id| format!("oteryn:item.tibia.i{id}"))
        .collect()
});

#[derive(Deserialize)]
#[serde(untagged)]
enum Alternatives {
    Explicit(Vec<String>),
    Group(Group),
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Group {
    RemainingDestructionWeapons,
}

pub(super) fn alternatives<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<String>, D::Error> {
    Ok(match Alternatives::deserialize(de)? {
        Alternatives::Explicit(items) => items,
        Alternatives::Group(Group::RemainingDestructionWeapons) => {
            KEYS.iter().skip(1).cloned().collect()
        }
    })
}

impl ItemOnTarget {
    #[must_use]
    pub fn uses_destruction_weapons(&self) -> bool {
        self.reusable
            && self.selected_instance
            && std::iter::once(&self.item)
                .chain(&self.alternatives)
                .eq(KEYS.iter())
    }
}
