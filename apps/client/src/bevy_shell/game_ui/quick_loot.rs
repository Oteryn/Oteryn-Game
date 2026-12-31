//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use super::item_facts;
#[allow(unused_imports)]
#[cfg(test)]
use super::loot_pick::Key;
#[allow(unused_imports)]
#[cfg(test)]
use super::loot_pick::LootPick;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_0098_quick_loot::view::QuickLootControl as Kind;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::InputFocus;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::quick_loot::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::quick_loot::{
    Control, Overlay, State, install, keyboard,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::quick_loot::Action;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::quick_loot::Panel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::quick_loot::QuickLootCategory as Category;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::quick_loot::QuickLootFilterMode as Mode;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::quick_loot::QuickLootRecipient as Recipient;

#[cfg(test)]
mod tests;
