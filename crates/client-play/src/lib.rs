//! The game logic of the native client: login, session, play state, input and world view.
//!
//! The window code is in `oteryn-client` (`src/bevy_shell`). This library has no window
//! or ECS dependency; `cfg(bevy_shell)` here only selects the logic that the window host uses.

// `test-support` compiles the fixtures without the tests that use most of them.
#![cfg_attr(
    all(feature = "test-support", not(test)),
    allow(dead_code, unused_imports, unused_macros)
)]
// Some fixtures that are public for the window tests name types that stay private.
#![cfg_attr(
    any(test, feature = "test-support"),
    allow(private_bounds, private_interfaces)
)]
// These lints read an exported API. The items are public only for the window package.
#![allow(
    async_fn_in_trait,
    clippy::len_without_is_empty,
    clippy::missing_safety_doc,
    clippy::new_without_default,
    clippy::result_unit_err,
    clippy::should_implement_trait
)]

#[macro_use]
extern crate oteryn_client_ui;

#[path = "features/local-account-services/mod.rs"]
pub mod account_services;
#[cfg(any(test, feature = "test-support", bevy_shell))]
#[path = "features/0025-appearance/mount_binding.rs"]
pub mod appearance_mount_binding;
pub mod atomic_file;
#[cfg(any(bevy_shell, test, feature = "test-support"))]
pub mod automation;
pub mod bulletin;
#[path = "features/local-character-selection/mod.rs"]
pub mod character_selection;
#[path = "features/local-coin-shop/mod.rs"]
pub mod coin_shop;
pub mod combat_input;
pub mod crash_report;
pub mod device_login;
// E01 shop and bank replay of the routed server recordings; the wire decoding stays out of client-ui.
pub mod build_info;
#[cfg(any(test, feature = "test-support"))]
#[path = "features/0081-npc-shop/tests/e01_recording.rs"]
pub mod e01_recording;
pub mod input;
pub mod map;
pub mod native_entry;
#[path = "features/local-native-login/mod.rs"]
pub mod native_login;
pub mod play;
#[cfg(bevy_shell)]
pub mod play_trace;
#[path = "features/local-premium/mod.rs"]
pub mod premium;
pub mod reentry;
#[cfg(any(test, feature = "test-support"))]
pub mod registration_tests;
pub mod scene;
pub mod screenshots;
pub mod spell;
pub mod support_delivery;
#[cfg(any(test, feature = "test-support"))]
pub mod tests;
pub mod traffic;
#[path = "features/local-web-links/mod.rs"]
pub mod web_links;
#[cfg(windows)]
pub mod win_mutex;
#[deprecated(note = "use map")]
pub mod world;

use oteryn_client_runtime::{ClientRuntime, RuntimeError};
use oteryn_foundation::ProcessGeneration;
use oteryn_identity::{IdentityError, PkceMaterial};
use oteryn_input_actions::{ActionId, InputError};
use oteryn_input_platform::InputPlatformAdapter;
use oteryn_platform_client::native_login::PublicClass;
use oteryn_platform_client::{PlatformClientConfig, PlatformClientError};
use oteryn_platform_contracts::GameplayAvailability;
use oteryn_renderer::SurfaceState;
use std::time::Duration;

pub use native_entry::{AdmittedSession, NativeLoginConfig, NativeLoginSettingError};

pub use build_info::{CLIENT_BUILD, RELEASE_ID, is_contract_release_id, is_valid_release_id};
pub use oteryn_platform_client::gameplay_entry::GameplayEntryError;

pub struct ClientBootstrap {
    shared_frontend: bool,
    runtime: ClientRuntime,
    renderer_state: SurfaceState,
    input_adapter: InputPlatformAdapter,
    native_login: Option<NativeLoginConfig>,
}

impl ClientBootstrap {
    pub fn new() -> Result<Self, RuntimeError> {
        Ok(Self {
            runtime: ClientRuntime::new()?,
            shared_frontend: false,
            renderer_state: SurfaceState::new(ProcessGeneration::new(1)),
            input_adapter: InputPlatformAdapter::new(),
            native_login: None,
        })
    }

    /// Select the shared frontend before admission starts its session task.
    #[must_use]
    pub fn with_shared_frontend(mut self) -> Self {
        self.shared_frontend = true;
        self
    }

    /// Enables native gameplay entry (ADR-0011 order: availability, credential, connect).
    #[must_use]
    pub fn with_native_login(mut self, config: NativeLoginConfig) -> Self {
        self.set_native_login(config);
        self
    }

    fn set_native_login(&mut self, mut config: NativeLoginConfig) {
        config.bind_system_browser(
            self.native_login
                .as_ref()
                .map(|previous| previous.system_browser.clone())
                .unwrap_or_default(),
        );
        self.native_login = Some(config);
    }

    #[must_use]
    pub const fn availability(&self) -> GameplayAvailability {
        GameplayAvailability::PreNativeProtocol
    }

    #[must_use]
    pub const fn renderer_state(&self) -> &SurfaceState {
        &self.renderer_state
    }

    #[must_use]
    pub const fn input_adapter(&self) -> &InputPlatformAdapter {
        &self.input_adapter
    }

    pub fn platform_config(base_url: &str) -> Result<PlatformClientConfig, PlatformClientError> {
        PlatformClientConfig::new(base_url)
    }

    pub fn pkce_from_entropy(entropy: &[u8]) -> Result<PkceMaterial, IdentityError> {
        PkceMaterial::from_entropy(entropy)
    }

    pub fn validate_action_id(value: &str) -> Result<ActionId, InputError> {
        ActionId::new(value.to_owned())
    }

    /// Runs native login to an admitted session, or returns the public class that stopped it.
    /// Without native login configured it fails before any route or credential request.
    pub fn request_gameplay_entry(&self) -> Result<AdmittedSession, GameplayEntryError> {
        let Some(config) = &self.native_login else {
            return Err(GameplayEntryError::NativeProtocolUnavailable);
        };
        self.runtime
            .block_on(native_entry::enter(config, self.runtime.cancellation()))
            .map_err(|_error| GameplayEntryError::Rejected(PublicClass::TemporarilyUnavailable))?
    }

    /// Starts the admitted session's task on the client runtime, whose reactor its stream is
    /// bound to, and returns the placeholder view with the shell's link to the task.
    pub fn start_play(
        &self,
        admitted: AdmittedSession,
    ) -> Result<(play::PlayView, play::PlayLink), GameplayEntryError> {
        let unavailable = || GameplayEntryError::Rejected(PublicClass::SessionUnavailable);
        let mut view = admitted.play_view().map_err(|_error| unavailable())?;
        let (link, commands, events) =
            play::PlayLink::admitted_play_channel(admitted.world_id(), admitted.character_id());
        events.begin_exchange_admission();
        if self.shared_frontend {
            view.use_shared_frontend();
            link.use_shared_frontend();
        }
        link.configure_store_receipt(self.native_login.as_ref(), admitted.character_id());
        link.configure_coin_shop(self.native_login.clone(), admitted.character_id());
        link.party_own_character(admitted.character_name());
        link.world_channels(
            admitted.character_id(),
            admitted.channel_id(),
            admitted.channels(),
        );
        link.channel_probe_platform(
            self.native_login
                .as_ref()
                .map(|config| config.platform_url.clone()),
        );
        link.house_world(admitted.world_id());
        link.set_traffic(admitted.traffic());
        if admitted.training_requested() {
            let remaining = self
                .native_login
                .as_ref()
                .map_or(0, |config| config.training_queue.remaining());
            link.training_batch_label(admitted.character_name(), remaining);
            link.training_open();
        }
        let task = self
            .runtime
            .spawn(play::run_session(admitted.into_session(), commands, events))
            .map_err(|_error| unavailable())?;
        #[cfg(bevy_shell)]
        link.set_session_task(task.abort_handle());
        drop(task);
        Ok((view, link))
    }

    pub fn shutdown(self) {
        if let Some(config) = self.native_login {
            config.system_browser.shutdown();
        }
        self.runtime.shutdown(Duration::from_millis(250));
    }
}

#[must_use]
pub const fn pre_native_status() -> &'static str {
    GameplayAvailability::PreNativeProtocol.player_message()
}
