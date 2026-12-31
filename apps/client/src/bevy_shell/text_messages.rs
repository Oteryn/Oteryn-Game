//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::game_ui::GameRegions;
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use super::ui::Skins;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::PlayView;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::feature_local_text_messages::view::LookMessage;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::text_messages::*;
#[allow(unused_imports)]
#[cfg(test)]
use oteryn_session::ServerMessage;
#[allow(unused_imports)]
#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
mod tests;
