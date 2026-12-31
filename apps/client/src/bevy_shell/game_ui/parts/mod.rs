//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use super::modal::ModalGuard;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::ValueChange;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::parts::*;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

pub(crate) mod local;
pub(crate) mod symbol;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(in crate::bevy_shell::game_ui) use local::probe;
