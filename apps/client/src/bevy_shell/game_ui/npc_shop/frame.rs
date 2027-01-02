//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::npc_shop::frame::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::npc_shop::frame::{
    PODIUM, Place, Portrait, RIBBON, Widgets, build, cut_out, hint, project,
};

#[cfg(test)]
mod tests;
