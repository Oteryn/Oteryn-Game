//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::parts;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::parts::Combo;
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_forms::services::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_forms::services::{
    Body, Kind, Line, Native, Portrait, Slot, caption, listed, pick,
};

#[cfg(test)]
pub(super) mod picks;
