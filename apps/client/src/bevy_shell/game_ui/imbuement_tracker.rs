//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::imbuement_tracker::install;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::imbuement_tracker::*;

#[cfg(test)]
mod batch23_bands;
