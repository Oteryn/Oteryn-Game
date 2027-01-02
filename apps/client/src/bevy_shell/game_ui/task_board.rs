//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::task_board::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::task_board::{
    Action, Choices, Entry, Kind, Root, SearchField, State, Tab, activate, entries, install,
    intent, keyboard, place, setup, unopened,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::task_board as model;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::task_board::TaskBoardPanel;

#[cfg(test)]
mod batch23_preferences;
#[cfg(test)]
mod batch28_daily_token;
#[cfg(test)]
mod batch34_results;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) use tests::delivery_market::click_delivery_market_fixture;
