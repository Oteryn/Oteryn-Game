//! The part of an item use that changes only the user: a pool, a condition, a wait before the
//! next use and a slot in which the item must be worn.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PersonalChange {
    Health(u32),
    Mana(u32),
    Food(u16),
    /// The delayed curse of the Noxious Spawn.
    Curse,
    CurePoison,
}

/// The next use of an item with the same key waits this long after the committed one.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PersonalCooldown {
    pub key: String,
    pub duration_ms: u64,
    /// What the user reads while it waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
}

/// The equipment slot from which alone the item works.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct WornUse {
    pub slot: u8,
    /// What the user reads when the item is elsewhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elsewhere: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct PersonalUse {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change: Option<PersonalChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown: Option<PersonalCooldown>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worn: Option<WornUse>,
    /// A text for the user alone, beside a public one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

impl PersonalUse {
    /// The refusal of an item used from `slot`; None for an item outside the equipment.
    /// The inner None is a refusal without a text.
    pub fn refused_at(&self, slot: Option<u8>) -> Option<Option<&str>> {
        let worn = self.worn.as_ref()?;
        (slot != Some(worn.slot)).then_some(worn.elsewhere.as_deref())
    }
}
