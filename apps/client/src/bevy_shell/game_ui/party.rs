//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use super::PartyDock;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::events::PointerClick;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::picking::pointer::PointerButton;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui::InteractionDisabled;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ui_widgets::Activate;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::party::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::party::{Control, Kind, install};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::party::Intent;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::party::PartyPanel;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::EntityRef;

#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod player_click_tests;
#[cfg(test)]
mod tests;
