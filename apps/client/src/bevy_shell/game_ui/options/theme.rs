//! The tests here need more than one window; the code they test is in `client-options`.
#[allow(unused_imports)]
#[cfg(test)]
use super::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::OptionsDialog;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::InterfaceTheme;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::Checked;
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::theme::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::theme::{
    Drawn, Ink, Paint, Role, Surface, Theme, choices, embedded_fill, frames, inks, install,
    surfaces,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

pub(crate) mod live;
#[cfg(test)]
mod tests;
