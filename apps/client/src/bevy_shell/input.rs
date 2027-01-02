//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[cfg(all(test, any(test, feature = "live-ui")))]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::input::live_editor_key;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::input::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::input::{
    ChatComposer, RouteInput, belongs_to_window, route_keyboard, route_other,
};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_input_actions::NormalizedInputEvent;

pub(crate) mod hits;
#[cfg(test)]
mod tests;
