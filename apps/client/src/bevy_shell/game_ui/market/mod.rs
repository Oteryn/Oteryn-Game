//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::ActivePlay;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use actions::Kind;
#[allow(unused_imports)]
#[cfg(test)]
use actions::activate;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::FocusCause;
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
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::market::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::market::{
    Action, Key, Overlay, Search, install, project, setup,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::market::Intent;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::market::MarketPanel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::market::MarketView;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::market::details::Query as MarketQuery;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::market::details::Ware;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use state::State;

pub(crate) mod offers;
#[cfg(test)]
pub(super) mod tests;
