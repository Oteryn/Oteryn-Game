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
use bevy::ui::InteractionDisabled;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::ValueChange;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_dialogs::{
    Action, ActionKind, Focused, Key, NoticeInputForTest, Overlay, State, ValueField, current,
    install, install_notice_input_for_test, keyboard, paging_sweep_houses, project, remember,
    setup, submit,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::server_modal::Answer;

pub(crate) mod banner_queue;
pub(crate) mod guide;
#[path = "houses.rs"]
pub(crate) mod houses;
pub(crate) mod notices;
#[cfg(test)]
mod tests;
