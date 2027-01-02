//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::editor::assign::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::editor::assign::{
    REFUSED, aim, apply, spell_catalogue,
};

#[cfg(test)]
mod gift_of_life_replacement_tests;
