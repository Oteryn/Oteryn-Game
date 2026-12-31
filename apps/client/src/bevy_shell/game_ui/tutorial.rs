//! The tests here need more than one window; the code they test is in `client-character`.
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::tutorial::install;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::tutorial::*;

#[path = "tutorial/vocation.rs"]
pub(crate) mod vocation;
