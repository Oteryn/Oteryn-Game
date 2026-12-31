//! The tests here need more than one window; the code they test is in `client-character`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use super::outfit_preview as preview;
#[allow(unused_imports)]
#[cfg(test)]
use actions::activate;
#[allow(unused_imports)]
#[cfg(test)]
use actions::edit;
#[allow(unused_imports)]
#[cfg(test)]
use actions::intent;
#[allow(unused_imports)]
#[cfg(test)]
use actions::send;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use labels::appearance_name;
#[allow(unused_imports)]
#[cfg(test)]
use labels::caption;
#[allow(unused_imports)]
#[cfg(test)]
use labels::outfit_labels;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::outfit::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::outfit::{
    Action, Kind, PARTS, State, Window, button, install, outfits, picture,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::appearance::Intent;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::appearance::Panel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
mod tests;
