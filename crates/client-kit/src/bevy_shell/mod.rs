//! The part of the window code of `oteryn-client` that this package holds.
pub mod account_bridge;
pub mod audio;
pub mod controls;
pub mod frame_pacing;
pub mod game_ui;
pub mod gameplay_dialogs;
pub mod hints;
pub mod input;
pub mod live_assets;
#[cfg(any(test, feature = "live-ui"))]
pub mod live_shaders;
pub mod local_art;
pub mod login_state;
pub mod owner;
pub mod owner_poll;
pub mod pending_text;
#[cfg(feature = "live-ui")]
pub mod preview_mode;
pub mod primary_button;
pub mod scene;
pub mod selection_bridge;
#[cfg(feature = "system-profile")]
pub mod system_profile;
pub mod text_messages;
pub mod text_outline;
pub mod ui;
pub mod window_drag;
#[allow(unused_imports)]
use bevy::asset::AssetPlugin;
#[allow(unused_imports)]
use bevy::image::ImagePlugin;
#[allow(unused_imports)]
use bevy::prelude::*;
#[allow(unused_imports)]
#[cfg(any(test, feature = "test-support", feature = "live-ui"))]
use bevy::window::PrimaryWindow;
pub use owner::HostOwner;
#[cfg(any(test, feature = "test-support"))]
pub use owner::offline_training_logout_status;
pub use owner_poll::poll_owner;
#[allow(unused_imports)]
use std::ffi::OsString;
#[allow(unused_imports)]
use std::path::PathBuf;
pub use ui::BuiltInFont;
pub use ui::install_font_fallback;
pub use ui::ui_font;
