//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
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
use bevy::ui::InteractionDisabled;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::cui3::store::CoinHistoryPage;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::cui3::store::StoreHistoryPage;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::cui3::store::browse::Category;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::cui3::store::cosmetic_tokens;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::store::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::store::{
    Action, Dialog, Field, HIRE_OFFER, HIRELING, Key, Kind, NEW_NAME, Overlay, Page, RECIPIENT,
    SEARCH, SEX, Snapshot, State, install,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::store;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::store::StorePanel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;
