//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::controls::Sign;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::npc_shop::conversation::widgets::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::npc_shop::conversation::widgets::{
    Widgets, build, button, keywords,
};

#[cfg(test)]
mod tests;
