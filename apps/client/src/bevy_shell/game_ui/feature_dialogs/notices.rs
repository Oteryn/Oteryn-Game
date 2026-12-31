//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::notices::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::notices::{
    Banner, DeathOverlay, DeathText, NoticeOverlay, NoticeText, install, keyboard, project, setup,
};

#[cfg(test)]
#[path = "batch27_protection.rs"]
mod batch27_protection;
#[cfg(test)]
#[path = "notices_click_tests.rs"]
mod player_click_tests;
