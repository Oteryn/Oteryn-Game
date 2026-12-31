//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input::ButtonState;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::map_zoom::install;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::map_zoom::*;

#[cfg(test)]
mod tests;
