//! The tests here need more than one window; the code they test is in `client-items`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::BarAction;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::ItemUseMode;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::PassiveAbility;
#[allow(unused_imports)]
#[cfg(test)]
use assign::REFUSED;
#[allow(unused_imports)]
#[cfg(test)]
use assign::apply;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input_focus::InputFocus;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::EditableText;
#[allow(unused_imports)]
#[cfg(test)]
use kinds::EditorKind;
#[allow(unused_imports)]
#[cfg(test)]
use kinds::ShownFor;
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::editor::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_items::bevy_shell::game_ui::actions::editor::{
    Edit, EditorState, Feedback, Field, Panel, Pending, install, keyboard, project, setup,
    slot_binding,
};

pub(crate) mod assign;
pub(crate) mod capture;
pub(crate) mod catalog;
#[cfg(test)]
mod equip_tests;
#[cfg(test)]
mod gift_of_life_tests;
#[cfg(test)]
mod tests;
