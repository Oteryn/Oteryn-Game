//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use super::owner::HostOwner;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::AudioOutput;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::AudioSettings;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::SoundCue;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::UiSound;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(test)]
use bevy::window::PrimaryWindow;
#[allow(unused_imports)]
#[cfg(test)]
use driver::Output;
#[allow(unused_imports)]
#[cfg(test)]
use driver::Player;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::audio::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::audio::{Playback, install};

#[cfg(test)]
mod tests;
