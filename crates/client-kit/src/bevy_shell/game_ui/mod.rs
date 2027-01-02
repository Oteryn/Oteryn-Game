//! The part of the game interface that this package holds.
pub mod amount_slider;
pub mod anchors;
pub mod art;
pub mod clipboard_writer;
pub mod condition_icon;
pub mod dialog;
pub mod hud_panes;
pub mod inspect_player;
pub mod item_facts;
pub mod layout;
pub mod loot_pick;
pub mod map_window;
pub mod modal;
pub mod open;
pub mod otui;
#[path = "../../../../client-play/src/features/0025-appearance/preview.rs"]
pub mod outfit_preview;
#[allow(dead_code, unused_imports)]
pub mod parts;
pub mod party_target;
pub mod portraits;
pub mod projection;
pub mod regions;
pub mod row_menu;
pub mod rule_violation_target;
pub mod shared;
pub mod species;
pub mod spell_art;
pub mod spell_dock_state;
pub mod viewport;
pub mod window_focus;
pub use super::owner::HostOwner;
pub use super::ui::Skins;
pub use anchors::*;
#[allow(unused_imports)]
use bevy::prelude::*;
pub use dialog::dialog_frame;
pub use loot_pick::LootPick;
pub use open::*;
#[allow(unused_imports)]
use oteryn_client_ui_bevy as source;
pub use projection::project;
pub use regions::setup;
pub use shared::PreyTracker;
