//! The tests here need more than one window; the code they test is in `client-kit`.
#[allow(unused_imports)]
#[cfg(test)]
use crate::ClientBootstrap;
#[allow(unused_imports)]
#[cfg(test)]
use crate::native_login::error_text;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::PlayEnd;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::PlayLink;
#[allow(unused_imports)]
#[cfg(test)]
use crate::play::PlayView;
#[allow(unused_imports)]
#[cfg(test)]
use crate::reentry::Reentry;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::owner::*;
#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::owner::{
    ActivePlay, BossTab, Draft, GraphicsDraft, HostOwner, Phase, offline_training_logout_status,
};

#[cfg(test)]
#[path = "owner/admission_tests.rs"]
mod admission_tests;
#[cfg(test)]
mod batch26_channels;
#[cfg(test)]
mod reconnect_tests;
#[cfg(test)]
mod reentry_tests;
#[cfg(test)]
mod session_end_click_tests;
#[cfg(test)]
#[path = "tests.rs"]
mod tests;
