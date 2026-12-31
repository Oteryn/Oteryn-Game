//! The tests here need more than one window; the code they test is in `client-character`.
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::highscores::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::highscores::{Action, Kind, install};

#[cfg(test)]
mod batch23_filters;
#[cfg(test)]
mod layout_tests;
pub(crate) mod widgets;
