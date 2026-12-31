//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::gameplay_dialogs::popup::context_caption as caption;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::ActivePlay;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::BossTab;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::Phase;
#[allow(unused_imports)]
#[cfg(test)]
use super::bestiary::widgets::row;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts::HoverText;
#[allow(unused_imports)]
#[cfg(test)]
use actions::activate;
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
#[cfg(test)]
use controls::BossFind;
#[allow(unused_imports)]
#[cfg(test)]
use controls::BossList;
#[allow(unused_imports)]
#[cfg(test)]
use controls::SLOT_LISTS;
#[allow(unused_imports)]
#[cfg(test)]
use frame::Page;
#[allow(unused_imports)]
#[cfg(test)]
use model::Model;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::bosstiary::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::bosstiary::{
    Action, Kind, Shell, State, TabButton, TrackToggle, View, Window, encounter_icon, install,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::boss_encounter::Intent;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(super) fn open_encounter_tab(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    tests::tab(app, BossTab::Encounter)
}

/// Picks a boss of the Encounter page's list.
#[cfg(test)]
pub(super) fn pick_boss(app: &mut App, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    tests::pick(app, SLOT_LISTS, name)
}
