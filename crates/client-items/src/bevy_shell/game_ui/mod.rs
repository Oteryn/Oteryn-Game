//! The part of the game interface that this package holds.
pub mod actions;
pub mod container_tools;
pub mod depot;
pub mod inventory;
pub mod item_details;
pub mod quick_loot;
pub mod stash;
pub mod store_inbox;
pub mod trade;

#[allow(unused_imports)]
use bevy::prelude::*;
pub use inventory::ItemPointerCapture;
#[cfg(any(test, feature = "test-support"))]
pub use inventory::initialize_item_pointer_test_state;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::*;
#[allow(unused_imports)]
use oteryn_client_ui_bevy as source;
