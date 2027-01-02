//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use super::item_facts;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as caption;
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
pub(crate) use oteryn_client_items::bevy_shell::game_ui::item_details::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::item_details::{
    Control, Key, Kind, Overlay, State, activate, copy_text, current, install, keyboard,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::inspection::InspectedItem;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::inspection::Panel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::inspection::Request;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::EntityRef;

#[cfg(test)]
mod tests;
pub(crate) mod widgets;
