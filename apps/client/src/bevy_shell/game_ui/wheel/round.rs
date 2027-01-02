//! The tests here need more than one window; the code they test is in `client-character`.
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::wheel::round::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::wheel::round::{
    Look, SIZE, image, slice_centre,
};

pub(crate) mod art;
