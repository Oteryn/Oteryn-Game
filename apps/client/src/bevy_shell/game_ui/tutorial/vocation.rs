//! The tests here need more than one window; the code they test is in `client-character`.
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::tutorial::vocation::Choice;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::tutorial::vocation::*;

#[cfg(test)]
#[path = "batch13_vocation.rs"]
mod batch13_vocation;
#[cfg(test)]
#[path = "batch34_hints.rs"]
mod batch34_hints;
