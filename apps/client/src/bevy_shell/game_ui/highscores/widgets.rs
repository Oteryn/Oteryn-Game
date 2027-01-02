//! The tests here need more than one window; the code they test is in `client-character`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::highscores::widgets::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::highscores::widgets::{
    button, cells, page_sign, table,
};

#[cfg(test)]
mod picture_tests;
