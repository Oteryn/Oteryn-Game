//! The tests here need more than one window; the code they test is in `client-cyclopedia`.
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::FeatureForm;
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
use communication::communication_caption;
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_forms::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_cyclopedia::bevy_shell::game_ui::feature_forms::{
    Control, Field, FormWindow, HirelingPreview, Host, Layout, Shown, Summary, finish, install,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
mod batch25;
pub(crate) mod native;
pub(crate) mod services;
#[cfg(test)]
#[path = "feature_forms/tests.rs"]
mod tests;

#[cfg(test)]
pub(super) use native::{choose_row, shown_lines};
