//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::item_details::widgets::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::item_details::widgets::{
    COPY, Widgets, button, player,
};

#[cfg(test)]
mod picture_tests;
