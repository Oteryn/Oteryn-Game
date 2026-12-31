//! The tests here need more than one window; the code they test is in `client-character`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::game_ui::wheel::art;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::Art;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::LocalArt;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::wheel::round::art::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::wheel::round::art::{
    CORNER_SIZES, CORNERS, Corner, FRONTS, Faces, GROUND, MARKER, Pixels,
};

#[cfg(test)]
mod tests;
