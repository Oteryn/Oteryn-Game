//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::cyclopedia_map::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::cyclopedia_map::{
    Control, PERSONAL, QUEST, SEA, State, install, keyboard,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::cyclopedia_map::geometry::Area;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::cyclopedia_map::geometry::Request;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::cyclopedia_map::Intent;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::localization::Language;

#[cfg(test)]
mod tests;
