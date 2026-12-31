//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::Art;
#[allow(unused_imports)]
#[cfg(test)]
use super::LocalArt;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::Checked;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::ControlOrientation;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Scrollbar;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::ScrollbarThumb;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Slider;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::local_art::skin::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::local_art::skin::{
    BRIGHT_LINE, Base, ButtonColor, CHECKED, DARK_LINE, Dress, FRAME, INSET, Original, SLIDER,
    SLIDER_THUMB, STONE, TABS, THUMB, TRACK, base, button, install, points_fill, progress_fill,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui_bevy as source;

#[cfg(test)]
#[path = "skin_tests.rs"]
mod tests;
