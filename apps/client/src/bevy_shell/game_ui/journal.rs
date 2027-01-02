//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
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
use super::open_quests;
#[allow(unused_imports)]
#[cfg(test)]
use super::open_spells;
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
use bevy::ui::Checked;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::journal::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::journal::{
    Action, Count, Detail, Field, Key, Kind, Overlay, QuestTitle, State, Status, Tab, Tick,
    VOCATION_QUEUED, Validation, WAITING_FOR_VOCATION, activate, install, keyboard, project, setup,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::quest_log::QuestSort;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

pub(crate) mod actions;
pub(crate) mod archive;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
#[path = "journal/server_info_tests.rs"]
mod server_info_tests;
#[cfg(test)]
mod tests;
pub(crate) mod widgets;
