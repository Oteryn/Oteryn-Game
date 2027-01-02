//! The tests here need more than one window; the code they test is in `client-options`.
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::theme::live::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_options::bevy_shell::game_ui::options::theme::live::{
    Inbox, Reader, Slot, install, watch,
};
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
mod tests;
