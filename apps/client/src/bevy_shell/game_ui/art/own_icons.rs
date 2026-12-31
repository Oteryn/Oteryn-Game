//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::local_icons::Icons;
#[allow(unused_imports)]
#[cfg(test)]
use super::local_icons::MapStrips;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::Art;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::LocalArt;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::art::own_icons::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::art::own_icons::{
    BOOST, BUTTONS, FLOORS, GREY, PURSE, Pair, Part, SHEETS, SHIELD_STRIP, SIDEBAR, SKULL_STRIP,
    SMALL_BUTTONS, STATES, SYMBOLS, TIME, WHOLE, fill, mark, slot,
};

#[cfg(test)]
mod tests;
