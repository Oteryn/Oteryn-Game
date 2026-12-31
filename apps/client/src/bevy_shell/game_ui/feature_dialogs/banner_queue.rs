//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::banner_queue::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::banner_queue::{
    Banner, Queue, feed, install,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::character_info_panel::CharacterTitle;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::task_board::task_board::full;
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
mod batch21_wire;
#[cfg(test)]
mod leader_monster_tests;
#[cfg(test)]
mod progress_tests;
#[cfg(test)]
mod tests;
