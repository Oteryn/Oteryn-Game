//! The tests here need more than one window; the code they test is in `client-character`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::Sidebar;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::task_tracker::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::task_tracker::{
    Destination, OpenReads, State, TaskRow, Tracker, TrackerControl, content, control, install,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::prey;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::task_board;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use std::collections::BTreeMap;
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
mod tests;
