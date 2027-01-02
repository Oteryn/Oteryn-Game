//! Whether the player is choosing a container for a loot category with the target cursor.
use bevy::prelude::*;
use oteryn_client_ui::quick_loot::{DestinationKind, QuickLootCategory as Category};
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub generation: u64,
    pub revision: u64,
}

#[derive(Clone, Copy)]
pub struct Target {
    pub key: Key,
    pub kind: DestinationKind,
    pub category: Option<Category>,
    /// Below the row of the category, for an answer to the player.
    pub notes: Entity,
}

pub struct Picking {
    pub target: Target,
    pub overlay: Entity,
}

#[derive(Resource, Default)]
pub struct LootPick(pub Option<Picking>);

impl LootPick {
    pub fn active(&self) -> bool {
        self.0.is_some()
    }
}
