//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::inventory::view::slots::*;

#[cfg(test)]
#[path = "windows_tests.rs"]
mod windows_tests;
