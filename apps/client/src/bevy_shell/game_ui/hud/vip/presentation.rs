//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::LocalArt;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::vip::presentation::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::vip::presentation::{
    GroupHeading, Icon, OWN, Preferences, project, setup,
};

#[path = "presentation/picture_tests.rs"]
#[cfg(test)]
mod picture_tests;
