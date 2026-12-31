//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::controls::BuiltIn;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::forge::shell::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::forge::shell::{
    DOWN, QUESTION, RIGHT, RIGHT_FILLED, SHORT, THREE, Window, arrow, button, dialog, down,
    draw_arrow, label, place, pointer, tier,
};

#[cfg(test)]
mod tests;
