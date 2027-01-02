//! Native client process and component composition.
#[macro_use]
extern crate oteryn_client_ui;

pub mod about;
#[cfg(bevy_shell)]
pub mod bevy_shell;
pub mod cast_watch;
pub mod cyclopedia;
#[cfg(bevy_shell)]
pub mod desktop_startup;
pub mod hud_error;
#[cfg(all(target_os = "linux", feature = "bevy-shell"))]
pub mod linux_instance;
pub mod package_integrity;
pub mod updater;
#[cfg(all(test, bevy_shell))]
mod window_tests;

#[cfg(bevy_shell)]
#[allow(unused_imports)]
pub(crate) use oteryn_client_kit::window_layout;
// The game logic is in `oteryn-client-play`; its modules keep their paths here.
#[allow(unused_imports)]
#[cfg(any(test, bevy_shell))]
pub(crate) use oteryn_client_play::appearance_mount_binding;
#[allow(unused_imports)]
#[cfg(any(bevy_shell, test))]
pub(crate) use oteryn_client_play::automation;
#[allow(unused_imports)]
#[cfg(bevy_shell)]
pub(crate) use oteryn_client_play::play_trace;
#[cfg(windows)]
pub use oteryn_client_play::win_mutex;
#[allow(deprecated)]
pub use oteryn_client_play::world;
pub use oteryn_client_play::{
    AdmittedSession, CLIENT_BUILD, ClientBootstrap, GameplayEntryError, NativeLoginConfig,
    NativeLoginSettingError, RELEASE_ID, is_contract_release_id, is_valid_release_id,
    pre_native_status,
};
pub use oteryn_client_play::{
    account_services, bulletin, character_selection, coin_shop, combat_input, crash_report,
    device_login, input, map, native_login, play, premium, reentry, scene, screenshots, spell,
    traffic, web_links,
};
#[allow(unused_imports)]
pub(crate) use oteryn_client_play::{atomic_file, build_info, native_entry, support_delivery};
#[allow(unused_imports)]
#[cfg(test)]
pub(crate) use oteryn_client_play::{registration_tests, tests};
