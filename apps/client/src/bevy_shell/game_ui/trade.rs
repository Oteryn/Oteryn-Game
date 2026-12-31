//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::trade::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::trade::{
    Action, Kind, OfferSlot, State, install,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::player_trade::Intent;

#[cfg(test)]
mod player_click_tests;
