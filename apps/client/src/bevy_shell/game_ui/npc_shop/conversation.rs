//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::npc_shop::conversation::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::npc_shop::conversation::{
    Control, Copied, Kind, Message, Ui, Widgets, build, close, install, project,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::EntityRef;

pub(crate) mod widgets;
