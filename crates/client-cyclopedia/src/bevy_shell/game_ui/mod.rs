//! The part of the game interface that this package holds.
pub mod bestiary;
pub mod bosstiary;
pub mod cyclopedia;
pub mod cyclopedia_frame;
pub mod cyclopedia_items;
pub mod cyclopedia_map;
pub mod cyclopedia_navigation;
pub mod cyclopedia_tracker;
pub mod feature_dialogs;
pub mod feature_forms;
pub mod journal;
pub mod satellite_map;

#[allow(unused_imports)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::*;
#[allow(unused_imports)]
use oteryn_client_ui_bevy as source;
