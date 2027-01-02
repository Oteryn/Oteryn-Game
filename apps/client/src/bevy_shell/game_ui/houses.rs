//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::EditableText;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::houses::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::houses::{
    HouseWindow, Kind, install, keyboard, window,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::localization::Language;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::localization::current;
#[allow(unused_imports)]
#[cfg(test)]
use rows::Act;
#[allow(unused_imports)]
#[cfg(test)]
use rows::Date;

#[cfg(test)]
#[path = "houses/tests.rs"]
mod tests;
