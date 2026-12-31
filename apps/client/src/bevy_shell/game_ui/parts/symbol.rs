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
#[cfg(test)]
use bevy::ui::InteractionDisabled;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::parts::symbol::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::parts::symbol::{Symbol, Words, resolve};

#[cfg(test)]
mod tests;
