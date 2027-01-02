//! The tests here need more than one window; the code they test is in `client-items`.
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
use super::item_facts;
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
use bevy::ui::Pressed;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use filters::Combo;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::stash::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::stash::{
    Amount, AmountTarget, Control, Kind, Quantity, Row, Search, State, install, keyboard,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::stash::stash::StashRowAction;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::container_batch::Request as ContainerRequest;
#[allow(unused_imports)]
#[cfg(test)]
use supply_filter::SupplySelection;

#[cfg(test)]
mod tests;
