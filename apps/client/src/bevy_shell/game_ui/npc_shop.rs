//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts::HoverText;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::InputFocus;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::EditableText;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::npc_shop::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::npc_shop::{
    Action, Field, Kind, Panel, Sort, State, activate, install, perform, project,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::npc_shop::NpcTradeSide;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
mod batch10_options;
pub(crate) mod conversation;
pub(crate) mod frame;
#[cfg(test)]
mod player_click_tests;
#[cfg(test)]
mod tests;
