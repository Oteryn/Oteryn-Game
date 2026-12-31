//! The tests here need more than one window; the code they test is in `client-options`.
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::Phase;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ecs::error::BevyError;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ecs::error::ErrorContext;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::ecs::error::Severity;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::diagnostics::*;
#[allow(unused_imports)]
#[cfg(test)]
use std::path::PathBuf;

#[cfg(test)]
mod tests;
