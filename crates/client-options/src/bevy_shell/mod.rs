//! The part of the window code of `oteryn-client` that this package holds.
pub mod diagnostics;
pub mod frame_profile;
pub mod game_ui;
#[cfg(feature = "system-profile")]
pub mod ui_churn;

#[allow(unused_imports)]
use bevy::asset::AssetPlugin;
#[allow(unused_imports)]
use bevy::image::ImagePlugin;
#[allow(unused_imports)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(any(test, feature = "test-support", feature = "live-ui"))]
use bevy::window::PrimaryWindow;
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::bevy_shell::*;
#[allow(unused_imports)]
use std::ffi::OsString;
#[allow(unused_imports)]
use std::path::PathBuf;
