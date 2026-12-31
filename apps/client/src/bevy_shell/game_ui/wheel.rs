//! The tests here need more than one window; the code they test is in `client-character`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::GameModal;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts::Answer;
#[allow(unused_imports)]
#[cfg(test)]
use super::parts::List;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::local_art::LocalArt;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::PlayLink;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::WheelChange;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::WheelControl;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input::ButtonState;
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
use bevy::ui::RelativeCursorPosition;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::wheel::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_character::bevy_shell::game_ui::wheel::{
    Control, GEMS, HOLD, Kind, Modifier, Round, State, Step, WHEEL, WORKSHOP, hover, install,
    keyboard, review, step,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::wheel_allocation as model;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::wheel_allocation::WheelPanel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::wheel_allocation::diagram;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::wheel_allocation::gems;
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Duration;

pub(crate) mod round;
#[cfg(test)]
mod tests;
