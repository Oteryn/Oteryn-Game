//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::Phase;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::gameplay_dialogs::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::gameplay_dialogs::{
    Choice, Content, Reply, Request, install, refresh_house_auction,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::world_interaction::menu::Action;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::world_interaction::menu::Target;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_renderer::TileCoord;

#[cfg(test)]
mod batch11_furniture;
#[cfg(test)]
mod lane01_end_tests;
#[cfg(test)]
mod pointer_tests;
#[cfg(test)]
mod world_menu_tests;
