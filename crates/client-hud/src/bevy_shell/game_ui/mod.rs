//! The part of the game interface that this package holds.
pub mod analyser;
pub mod chat;
pub mod hud;
pub mod map_zoom;
pub mod minimap;
pub mod party;
pub mod spell_dock;
pub mod unjustified_points;

#[allow(unused_imports)]
use bevy::prelude::*;
#[cfg(any(test, feature = "test-support"))]
pub use chat::fixture_transcript_text;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::*;
#[allow(unused_imports)]
use oteryn_client_ui_bevy as source;
