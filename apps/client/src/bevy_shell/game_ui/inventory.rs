//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::controls::ContainerTool;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::inventory::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::inventory::{
    Control, InventoryUi, ItemPointerCapture, Location, Prompt, Slot, activate,
    initialize_item_pointer_test_state, install, slot_showing,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::inventory::movement::DragItem;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::ItemEntry;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::ItemMoveDestination;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::item_movement::EquipmentSlot;

pub(crate) mod actions;
pub(crate) mod bulk;
#[cfg(test)]
mod bulk_tests;
#[cfg(test)]
mod manual_sort_tests;
#[cfg(test)]
mod tests;
pub(crate) mod view;
pub(crate) mod world_drag;
