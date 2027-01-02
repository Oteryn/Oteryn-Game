//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::Control;
#[allow(unused_imports)]
#[cfg(test)]
use crate::bevy_shell::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::ui::toolbar::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::ui::toolbar::{
    Manager, open_toolbar, project_manager, project_toolbar,
};

#[cfg(feature = "live-ui")]
pub(crate) mod editor;
#[cfg(test)]
mod pointer_tests;
