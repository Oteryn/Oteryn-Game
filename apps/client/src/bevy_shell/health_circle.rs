//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::health_circle::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::health_circle::{
    ArcLayer, drawn_segments, health_colour, install,
};

#[cfg(test)]
#[path = "health_circle/batch14_live_arcs.rs"]
mod batch14_live_arcs;
