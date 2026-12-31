//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts::List;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::InputFocus;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::cui3::item_forge::Operation;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::cui3::item_forge::Request;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::forge_preview as wire;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::forge::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::forge::{
    Control, Kind, Pending, State, Tab, convergence, install, keyboard, open_tab, perform, timeout,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::item_forge::ItemForgePanel as Panel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::item_forge::reply::Receipt;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::item_forge::reply::Reply;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::item_forge::resource_dialog::Content;
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Duration;

pub(crate) mod shell;
#[cfg(test)]
mod tests;
