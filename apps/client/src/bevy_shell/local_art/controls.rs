//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::Art;
#[allow(unused_imports)]
#[cfg(test)]
use super::LocalArt;
#[allow(unused_imports)]
#[cfg(test)]
use super::skin::CHECKED;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::Checked;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::InteractionDisabled;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::local_art::controls::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::local_art::controls::{
    BuiltIn, ButtonArt, CHECKED_OFF, CLOSE, LEFT, RADIO, RADIO_ON, RadioMark, STEPS, Sign, install,
    sign,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
#[path = "controls_tests.rs"]
mod tests;
