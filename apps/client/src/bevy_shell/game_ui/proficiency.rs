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
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts::List;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_0195_weapon_proficiency::protocol::receipt::RecoveryPresentation;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_0195_weapon_proficiency::view::ProficiencyAction as ModelAction;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::InputFocus;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::InteractionDisabled;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::ValueChange;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::proficiency::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::proficiency::{
    Control, Kind, Overlay, Page, Question, State, install, keyboard, listed, project,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::weapon_proficiency::Intent;

#[cfg(test)]
mod tests;
