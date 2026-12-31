//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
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
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use controls::toggle;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::ui::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::ui::{
    ArtFallback, ArtSlot, BuiltInFont, Control, Dialog, EXTERNAL_FONT, Feedback, Indicator,
    OptionalArt, Skins, assert_editor_acquires_focus, install_font_fallback, keyboard, project,
    project_art, project_manager, project_toolbar, setup, ui_font, validate_assets,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;
#[allow(unused_imports)]
#[cfg(test)]
use std::path::Path;

pub(crate) mod toolbar;
pub(crate) mod window_layout;
