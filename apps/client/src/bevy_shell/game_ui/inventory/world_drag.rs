//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::GameRegions;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::WorldRegion;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::viewport::WorldViewport;
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::GroundItem;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::diagnostic::FrameCount;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::inventory::world_drag::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::inventory::world_drag::{
    Gesture, ItemPointerCapture, after_press, before, install, setup,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_input_actions::ButtonState;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_input_actions::MouseButton;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_input_actions::NormalizedInputEvent;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_renderer::TileCoord;

#[cfg(test)]
mod tests;
