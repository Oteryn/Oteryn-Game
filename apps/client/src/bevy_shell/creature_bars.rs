//! The tests here need more than one window; the code they test is in `client-hud`.
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::scene::smooth::Vertices;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_0023_presentation::view::health_rgb;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::creature_bars::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_hud::bevy_shell::creature_bars::{BarLight, Batch, Strip, install};
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_renderer::lighting::SceneLighting;

#[cfg(test)]
mod tests;
