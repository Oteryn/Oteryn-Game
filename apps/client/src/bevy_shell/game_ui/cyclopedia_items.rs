//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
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
use bevy::ui_widgets::ValueChange;
#[allow(unused_imports)]
#[cfg(test)]
use captions::caption;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::cyclopedia_items::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::cyclopedia_items::{
    Check, State, Toggle, install,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::inspection::InspectedItem;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::inspection::Request;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::inspection::catalogue;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::quick_loot::Action as LootAction;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::quick_loot::QuickLootFilterMode as Mode;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
mod tests;
