//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::hover::Hovered;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::ScrollArea;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::PrimaryWindow;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::blessings::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::blessings::{
    BLESSINGS, Details, Owned, Promotion, PromotionText, Rules, STORE, Slot, ToggleDetails, close,
    hover, icon, spawn,
};
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
#[path = "blessings/tests.rs"]
mod tests;
