//! The tests here need more than one window; the code they test is in `client-character`.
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
use super::parts;
#[allow(unused_imports)]
#[cfg(test)]
use super::portraits;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::Art;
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
pub(crate) use oteryn_client_character::bevy_shell::game_ui::prey::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::prey::{
    Action, Kind, RerollClock, State, activate, affordable, button, install, resolve, slot_actions,
    slot_title, wildcards,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::prey::Intent;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Duration;
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Instant;

#[cfg(test)]
mod tests;
