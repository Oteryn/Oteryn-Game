//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::cyclopedia_navigation::Subject;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::ui::window_layout::window;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::cyclopedia_frame::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::cyclopedia_frame::{
    Balance, Close, Frame, Purse, balances, comma, escape, frame, panel,
};

#[cfg(test)]
pub(super) mod tests;
