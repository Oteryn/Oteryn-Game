//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::art::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::art::{
    ArtFallback, ArtSlot, MapStrips, SLOTS, fallback, fixed, install, spawn,
};

pub(crate) mod own_icons;
