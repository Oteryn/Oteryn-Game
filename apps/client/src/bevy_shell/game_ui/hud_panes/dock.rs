//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::Dock;
#[allow(unused_imports)]
#[cfg(test)]
use super::SidebarWidgets;
#[allow(unused_imports)]
#[cfg(test)]
use super::Widget;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::ui::window_layout::LayoutReset;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::hud_panes::dock::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::hud_panes::dock::{
    Persistence, SAVE_DELAY, persist, reset, zoom,
};
#[allow(unused_imports)]
#[cfg(test)]
use std::io;

#[cfg(test)]
mod staging_tests;
