//! The tests here need more than one window; the code they test is in `client-trade`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::Phase;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_0068_imbue::input::ImbueViewAction;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_runtime::depot::ItemEntry;
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::imbuing::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_trade::bevy_shell::game_ui::imbuing::{
    Control, Kind, Picker, Selection, State, install, offer_rows, perform, slot_label, slot_rows,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::imbue::ImbuePanel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::imbue::Intent;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::imbue::ItemHandle;

#[cfg(test)]
mod tests;
