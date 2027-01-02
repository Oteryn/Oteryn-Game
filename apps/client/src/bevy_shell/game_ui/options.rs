//! The tests here need more than one window; the code they test is in `client-options`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::InputFocus;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use metadata::Editor;
#[allow(unused_imports)]
#[cfg(test)]
use metadata::Page;
#[allow(unused_imports)]
#[cfg(test)]
use metadata::Row;
#[allow(unused_imports)]
#[cfg(test)]
use metadata::Value;
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::{
    ChoiceCaption, Control, Indicator, Navigation, OptionsDialog, OptionsState, activate, install,
    keyboard, slide, toggle,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

pub(crate) mod audio_device;
pub(crate) mod bar_clear;
pub(crate) mod conditions;
#[cfg(test)]
mod frame_tests;
pub(crate) mod guide;
pub(crate) mod keys;
pub(crate) mod language;
pub(crate) mod metadata;
pub(crate) mod minimap_transfer;
#[cfg(test)]
mod navigation_tests;
pub(crate) mod order;
pub(crate) mod profiles;
pub(crate) mod screenshots;
pub(crate) mod shortcuts;
#[cfg(test)]
mod tests;
pub(crate) mod theme;
pub(crate) mod transfer;
