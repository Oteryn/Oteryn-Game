//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameRegions;
#[allow(unused_imports)]
#[cfg(test)]
use super::art;
#[allow(unused_imports)]
#[cfg(test)]
use super::shared::MINIMAP_SIZE as SIZE;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::camera::visibility::RenderLayers;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::RelativeCursorPosition;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::minimap::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::minimap::{
    LayerKnob, MiniImage, State, TRACK, caption, click, install, project, setup,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
mod tests;
