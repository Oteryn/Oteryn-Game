//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::Art;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::LocalArt;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::parts::local::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::parts::local::{
    LocalPicture, Wanted, draw_pictures, icon, over, resolve,
};

/// What the tests of the windows ask about the drawn pictures.
#[cfg(test)]
pub(in crate::bevy_shell::game_ui) mod probe;
#[cfg(test)]
mod tests;
