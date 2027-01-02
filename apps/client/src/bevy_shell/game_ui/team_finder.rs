//! The tests here need more than one window; the code they test is in `client-character`.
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
use crate::play::feature_0232_team_finder_members::input::TeamControl as Kind;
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
use bevy::ui::Pressed;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::team_finder::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::team_finder::{
    Control, Field, Key, Snapshot, State, install, keyboard,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::localization::Language;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::localization::translate;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::team_finder::Panel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::team_finder_leader::LeaderListing;

#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod tests;
