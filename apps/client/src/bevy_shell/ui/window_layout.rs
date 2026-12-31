//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::game_ui::otui;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::input::mouse::AccumulatedMouseScroll;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::hover::HoverMap;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::pointer::PointerId;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::FontSize;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::text::LineHeight;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::PrimaryWindow;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::ui::window_layout::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::ui::window_layout::{
    ContentMenu, Geometry, Layout, LayoutReset, MAX_ZOOM, MIN_ZOOM, ResizeCursor, Scaled, WINDOWS,
    WindowId, WindowLayer, WindowLayouts, WindowStack, install, panel, project, window, zoom,
};
#[allow(unused_imports)]
#[cfg(test)]
use std::io;
#[allow(unused_imports)]
#[cfg(test)]
use std::path::Path;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub(in crate::bevy_shell) use tests::stacking::ui_layout as test_ui_layout;
