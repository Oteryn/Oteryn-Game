//! Whether the player is choosing a container for a loot category with the target cursor.
use bevy::prelude::*;
use oteryn_client_ui::quick_loot::{DestinationKind, QuickLootCategory as Category};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::bevy_shell) struct Key {
    pub(in crate::bevy_shell) generation: u64,
    pub(in crate::bevy_shell) revision: u64,
}

#[derive(Clone, Copy)]
pub(in crate::bevy_shell) struct Target {
    pub key: Key,
    pub kind: DestinationKind,
    pub category: Option<Category>,
    /// Below the row of the category, for an answer to the player.
    pub notes: Entity,
}

pub(in crate::bevy_shell) struct Picking {
    pub(in crate::bevy_shell) target: Target,
    pub(in crate::bevy_shell) overlay: Entity,
}

#[derive(Resource, Default)]
pub(in crate::bevy_shell) struct LootPick(pub(in crate::bevy_shell) Option<Picking>);

impl LootPick {
    pub(in crate::bevy_shell) fn active(&self) -> bool {
        self.0.is_some()
    }
}
