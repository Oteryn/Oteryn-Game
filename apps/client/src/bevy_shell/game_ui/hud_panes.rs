//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::window_layout::WindowId;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::window_layout::WindowLayouts;
#[allow(unused_imports)]
#[cfg(test)]
use super::art;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::events::PointerDrag;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::events::PointerDragEnd;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::events::PointerDragStart;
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
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use containers::ContainerPanes;
#[allow(unused_imports)]
#[cfg(test)]
use drag::resize;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::hud_panes::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::game_ui::hud_panes::{
    BORDER, BattleFilterHost, BattleHeader, Body, Column, Dock, Entry, FillPane, HEADER, Handle,
    MAX_CONTENT, MIN_CONTENT, MINIMISED, Resize, Side, SidebarArrow, SidebarWidgets, TitleBar,
    TitleButton, Widget, WidgetFrame, activate, arrows, close, frame, install, shown,
};

pub(crate) mod carry;
pub(crate) mod containers;
#[cfg(test)]
#[path = "hud_panes_context_menu_tests.rs"]
mod context_menu_tests;
pub(crate) mod dock;
pub(crate) mod room;
#[cfg(test)]
#[path = "hud_panes_tests.rs"]
pub(super) mod tests;
