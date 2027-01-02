//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use crate::window_layout::WINDOW;
#[allow(unused_imports)]
#[cfg(test)]
use crate::window_layout::WindowLayout;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::camera::NormalizedRenderTarget;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::events::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::pointer::PointerButton;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::pointer::PointerId;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::PrimaryWindow;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::WindowFocused;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::WindowPosition;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::WindowRef;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::layout::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::layout::{
    LayoutStore, Splitter, install, remember, spawn,
};

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
