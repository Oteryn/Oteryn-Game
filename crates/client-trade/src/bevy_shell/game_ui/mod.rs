//! The part of the game interface that this package holds.
pub mod coin_market;
pub mod forge;
pub mod imbuement_tracker;
pub mod imbuing;
pub mod market;
pub mod npc_shop;
pub mod reward_calendar;
pub mod reward_wall;
pub mod store;
pub mod task_board;

#[allow(unused_imports)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::*;
#[allow(unused_imports)]
use oteryn_client_ui_bevy as source;
