//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::status_icons::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::game_ui::hud::status_icons::{
    TIMER_LABELS, project, setup,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::actor_live_state::view;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_client_ui::condition_status::icon_key;
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
#[path = "status_icons/tests.rs"]
mod tests;
