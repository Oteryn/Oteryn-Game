//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::input::*;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_input_actions::NormalizedInputEvent;

pub(crate) mod hits;
#[cfg(test)]
mod tests;
