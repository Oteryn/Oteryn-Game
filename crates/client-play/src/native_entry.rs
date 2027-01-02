//! Native login composition: Platform credentials, runtime retry and TCP transport adapters.
#[cfg(any(test, feature = "test-support"))]
#[path = "features/local-account-services/tests/entry.rs"]
mod account_services_tests;
#[cfg(any(test, feature = "test-support"))]
#[path = "play/admission_scene_test.rs"]
mod admission_scene_test;
mod admitted;
mod authorize;
mod challenge;
#[cfg(any(test, feature = "test-support"))]
#[path = "native_entry/tests/channel_switch.rs"]
mod channel_switch_tests;
mod coin_shop_entry;
mod config;
mod picker_probes;
pub(crate) use coin_shop_entry::open as open_coin_shop;
#[cfg(any(test, feature = "test-support"))]
#[path = "native_entry/tests/live_bulletin.rs"]
mod live_bulletin_tests;
#[cfg(any(test, feature = "test-support"))]
#[path = "native_entry/tests/queue_progress.rs"]
mod queue_progress_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(any(test, feature = "test-support"))]
mod tests;
mod topology;
mod world_info;

use crate::GameplayEntryError;
pub use admitted::AdmittedSession;
pub(crate) use config::BrowserEpoch;
pub use config::{NativeLoginConfig, NativeLoginSettingError};
use oteryn_client_runtime::connection::{AdmissionAttempt, AdmissionWait};
use oteryn_foundation::CancellationToken;
use oteryn_identity::{IdentityFlow, LoopbackRedirect, PkceMaterial, StateNonce};
use oteryn_platform_client::PlatformClientConfig;
use oteryn_platform_client::gameplay_entry::{PremiumAdmissionFeature, login_client};
use oteryn_platform_client::native_login::{
    AttemptRef, GatewayErrorCode, GatewayLogin, NativeLoginClient, NativeLoginError,
    NativeLoginGrant, NativeTicket, PublicClass, parse_uuid_v7, secure_random,
};
use oteryn_session::premium_refusal::PremiumTriggerKind;
use oteryn_session::{Admission, AdmissionPublicClass, CharacterId};
use oteryn_session_tcp::connection::CONNECT_DEADLINE;
use rustls::pki_types::CertificateDer;
use std::time::Instant;

/// FND-02 `ClientBootstrap.schema_revision` this client sends.
const SCHEMA_REVISION: u32 = 1;
/// What the sign-in offers beyond `CLIENT_SUPPORTED_CAPABILITIES`.
pub const NATIVE_CAPABILITIES: [u32; 8] = [
    753,
    615,
    616,
    617,
    799,
    800,
    802,
    oteryn_client_runtime::party_skull::CAPABILITY_PVP_SITUATION_ATTACKER_V1,
];

const fn rejected(class: PublicClass) -> GameplayEntryError {
    GameplayEntryError::Rejected(class)
}

/// Any failure of the browser sign-in itself: the player starts the login again.
fn retry_login<E>(_error: E) -> GameplayEntryError {
    rejected(PublicClass::RetryLogin)
}

/// A closed classification, never a formatted transport error, identifier or URL.
/// The daily log redacts entire records containing sensitive vocabulary.
#[cfg(any(bevy_shell, test, feature = "test-support"))]
fn entry_log_class(error: &GameplayEntryError) -> &'static str {
    match error {
        GameplayEntryError::Rejected(PublicClass::AuthenticationRequired) => "identity_required",
        GameplayEntryError::Rejected(PublicClass::SessionUnavailable)
        | GameplayEntryError::AccountCharacterConflict => "play_unavailable",
        _ => error.class(),
    }
}
pub fn report_stage(stage: &'static str, error: &GameplayEntryError) {
    #[cfg(bevy_shell)]
    tracing::warn!(target: "oteryn_client::entry", "stage={} class={}", stage, entry_log_class(error));
    #[cfg(not(bevy_shell))]
    let _ = (stage, error);
}
#[cfg(any(bevy_shell, test, feature = "test-support"))]
fn join_log_class(error: Option<&oteryn_session::SessionError>) -> &'static str {
    use oteryn_session::SessionError as Failure;
    match error {
        None => "transport_unavailable",
        Some(Failure::Io(_)) => "io",
        Some(Failure::ServerProtocolError { code: 1051, .. }) => "join_unavailable",
        Some(Failure::ServerProtocolError { .. }) => "server_protocol",
        Some(Failure::Protocol(_)) => "local_protocol",
        Some(Failure::NotAdmitted(_)) => "not_admitted",
        Some(Failure::Timeout(_)) => "timeout",
        Some(Failure::UnexpectedMessage { .. }) => "unexpected_message",
        Some(Failure::WorldSpatial(_)) => "world_spatial",
        Some(Failure::WorldObject(_)) => "world_object",
        _ => "other_join_failure",
    }
}

/// The updater is in the application package; without it no update starts from the login.
static START_UPDATE: std::sync::OnceLock<
    fn(&oteryn_platform_client::native_login::UpdatePointer) -> bool,
> = std::sync::OnceLock::new();

/// The application gives the login its updater before the first login.
pub fn set_update_starter(start: fn(&oteryn_platform_client::native_login::UpdatePointer) -> bool) {
    let _ = START_UPDATE.set(start);
}

fn login_rejected(error: NativeLoginError) -> GameplayEntryError {
    match error {
        NativeLoginError::UpdateRequired(update) => {
            let updater_started = START_UPDATE.get().is_some_and(|start| start(&update));
            GameplayEntryError::ClientUpdateRequired {
                manual_download_url: update.manual_download_url,
                updater_started,
            }
        }
        NativeLoginError::Maintenance { retry_at } => GameplayEntryError::Maintenance { retry_at },
        error => rejected(error.public_class()),
    }
}

const fn admission_error(class: AdmissionPublicClass) -> GameplayEntryError {
    let class = match class {
        AdmissionPublicClass::RetryLogin => PublicClass::RetryLogin,
        AdmissionPublicClass::AuthenticationRequired => PublicClass::AuthenticationRequired,
        AdmissionPublicClass::TemporarilyUnavailable => PublicClass::TemporarilyUnavailable,
        AdmissionPublicClass::SessionUnavailable => PublicClass::SessionUnavailable,
        AdmissionPublicClass::ClientUpdateRequired => PublicClass::ClientUpdateRequired,
        AdmissionPublicClass::CharacterAlreadyActive => PublicClass::CharacterAlreadyActive,
        AdmissionPublicClass::PremiumRequired => {
            return GameplayEntryError::PremiumRequired { feature: None };
        }
    };
    rejected(class)
}

pub async fn enter(
    config: &NativeLoginConfig,
    cancellation: CancellationToken,
) -> Result<AdmittedSession, GameplayEntryError> {
    let mut config = config.clone();
    config.open_browser = config.scoped_browser(cancellation.clone());
    enter_observed(&config, cancellation, None, None).await
}

pub(crate) async fn enter_observed(
    config: &NativeLoginConfig,
    cancellation: CancellationToken,
    progress: Option<tokio::sync::watch::Sender<Option<AdmissionWait>>>,
    world_info: Option<tokio::sync::watch::Sender<Option<String>>>,
) -> Result<AdmittedSession, GameplayEntryError> {
    let platform = PlatformClientConfig::new(&config.platform_url)
        .map_err(|_error| GameplayEntryError::InvalidConfiguration)?;
    let gateway = PlatformClientConfig::new(&config.gateway_url)
        .map_err(|_error| GameplayEntryError::InvalidConfiguration)?;
    // OAuth code + PKCE, owner character selection, then the consuming ticket.
    let client = login_client(
        &platform,
        &gateway,
        &config.oauth_client_id,
        config.retry_unit,
    )?
    .with_release(crate::build_info::login_release(&config.gateway_url));
    let mut authorized = authorize::authorize(&client, config, cancellation.clone(), None)
        .await
        .inspect_err(|e| report_stage("selection", e))?;
    let character_id = parse_uuid_v7(&authorized.character_id)
        .and_then(|bytes| CharacterId::decode(&bytes).ok())
        .ok_or(GameplayEntryError::InvalidConfiguration)?;
    let (attempt_ref, grant) =
        match initial_gateway_login(&client, &authorized, config, cancellation.clone())
            .await
            .inspect_err(|e| report_stage("gateway", e))?
        {
            Some(login) => login,
            None => {
                authorized =
                    authorize::authorize(&client, config, cancellation.clone(), Some(&authorized))
                        .await
                        .inspect_err(|e| report_stage("renew", e))?;
                initial_gateway_login(&client, &authorized, config, cancellation.clone())
                    .await
                    .and_then(|result| result.ok_or_else(|| rejected(PublicClass::RetryLogin)))
                    .inspect_err(|e| report_stage("gateway_retry", e))?
            }
        };
    let authorize::Authorized {
        ticket,
        character_id: selected_character,
        pair,
        character_name,
        training_requested,
        channels,
        #[cfg(bevy_shell)]
        roster,
        #[cfg(bevy_shell)]
        worlds,
        ..
    } = authorized;

    let login = GatewayLogin {
        attempt_ref: &attempt_ref,
        character_id: &selected_character,
        channel_id: Some(&pair.channel_id),
        client_build: &config.client_build,
    };

    // Gameplay TLS applies only after the Gateway has issued a grant.
    let root = crate::native_login::trust_root(&config.dev_root, &config.gateway_url)
        .map_err(|_error| GameplayEntryError::InvalidConfiguration)?;

    let mut attempt = NativeAttempt {
        queue: None,
        terminal_refusal: None,
        progress,
        client,
        ticket,
        login,
        grant,
        root,
        character_id,
        character_name,
        training_requested,
        channels,
        #[cfg(bevy_shell)]
        roster,
        #[cfg(bevy_shell)]
        worlds,
        config,
    };
    let admitted = oteryn_client_runtime::connection::enter(
        &mut attempt,
        config.retry_unit,
        cancellation.clone(),
    )
    .await
    .inspect_err(|e| report_stage("admission", e))?;
    let (world, channel) = admitted
        .session
        .admission_route()
        .ok_or(GameplayEntryError::TopologyUnavailable)
        .inspect_err(|e| report_stage("route_missing", e))?;
    if parse_uuid_v7(&pair.world_id) != Some(world) {
        report_stage("world_check", &GameplayEntryError::TopologyUnavailable);
        return Err(GameplayEntryError::TopologyUnavailable);
    }
    if parse_uuid_v7(&pair.channel_id) != Some(channel) {
        report_stage("channel_check", &GameplayEntryError::TopologyUnavailable);
        return Err(GameplayEntryError::TopologyUnavailable);
    }
    // Only an entry that worked is the one quick login repeats.
    config
        .device_sessions
        .remember_entry(&selected_character, &pair);
    // A public statistics request must never compete with admission or queue retries.
    // Probe the final verified endpoint: a retry may have refreshed the grant.
    if let Some(world_info) = world_info
        && config.channel_switch.is_none()
        && !cancellation.is_cancelled()
    {
        let world = attempt.grant.world_id.clone();
        let endpoint = attempt.grant.endpoint.clone();
        let probe_root = attempt.root.clone();
        tokio::spawn(async move {
            tokio::select! {
                () = cancellation.cancelled() => {}
                () = world_info.closed() => {}
                result = world_info::probe(&world, &endpoint, &probe_root) => {
                    world_info.send_replace(Some(result));
                }
            }
        });
    }
    Ok(admitted)
}

async fn initial_gateway_login(
    client: &NativeLoginClient,
    authorized: &authorize::Authorized,
    config: &NativeLoginConfig,
    cancel: CancellationToken,
) -> Result<Option<(AttemptRef, NativeLoginGrant)>, GameplayEntryError> {
    let attempt_ref =
        AttemptRef::generate().map_err(|_| rejected(PublicClass::TemporarilyUnavailable))?;
    let login = GatewayLogin {
        attempt_ref: &attempt_ref,
        character_id: &authorized.character_id,
        channel_id: Some(&authorized.pair.channel_id),
        client_build: &config.client_build,
    };
    match client
        .gateway_login(&authorized.ticket, &login, cancel)
        .await
    {
        Ok(grant) => {
            verify_grant(
                &grant,
                &authorized.pair.world_id,
                &authorized.pair.channel_id,
            )?;
            Ok(Some((attempt_ref, grant)))
        }
        Err(error)
            if authorized.from_device
                && (matches!(
                    error,
                    NativeLoginError::Gateway(GatewayErrorCode::AuthenticationRequired)
                ) || (matches!(error, NativeLoginError::TicketSpent)
                    && Instant::now() >= authorized.ticket.usable_until())) =>
        {
            Ok(None)
        }
        Err(error) => Err(login_rejected(error)),
    }
}

fn verify_grant(
    grant: &NativeLoginGrant,
    world_id: &str,
    channel_id: &str,
) -> Result<(), GameplayEntryError> {
    if grant.world_id != world_id {
        report_stage("gateway_world", &GameplayEntryError::TopologyUnavailable);
        return Err(GameplayEntryError::TopologyUnavailable);
    }
    if grant.channel_id != channel_id {
        report_stage("gateway_channel", &GameplayEntryError::TopologyUnavailable);
        return Err(GameplayEntryError::TopologyUnavailable);
    }
    Ok(())
}

/// Only the validated public protocol code, never the grant, player or refusal payload.
fn report_admission_refusal(code: u32) {
    use oteryn_error_codes::{FieldValue, Level, Line};
    #[cfg(bevy_shell)]
    tracing::warn!(target: "oteryn_client::entry", "stage=admit class=refused reason=E{}", code);
    let line = Line::new(Level::Warn, "admission", "admission_refused")
        .field("stage", FieldValue::Token("admit"))
        .field("server_code", FieldValue::U64(u64::from(code)));
    oteryn_error_codes::emit("oteryn-client", &line);
}

/// Writes why a connected admission ended without a server refusal. The player sees only the
/// generic temporarily-unavailable class, so this line carries the session error: a server
/// `ProtocolError` after acceptance names its code and connection trace (for example
/// `E1051`, session join unavailable). No grant, ticket or character material is written.
fn report_admission_failure(stage: &'static str, error: Option<&oteryn_session::SessionError>) {
    #[cfg(bevy_shell)]
    tracing::warn!(target: "oteryn_client::entry", "stage={} class={}", stage, join_log_class(error));
    use oteryn_error_codes::{FieldValue, Level, Line};
    let detail = error.map(ToString::to_string);
    let trace = match error {
        Some(oteryn_session::SessionError::ServerProtocolError {
            connection_trace: Some(trace),
            ..
        }) => Some(
            trace
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
        ),
        _ => None,
    };
    let mut line = Line::new(Level::Warn, "admission", "admission_failed")
        .field("stage", FieldValue::Token(stage));
    if let Some(oteryn_session::SessionError::ServerProtocolError { code, .. }) = error {
        line = line.field("server_code", FieldValue::U64(u64::from(*code)));
    }
    if let Some(trace) = &trace {
        line = line.trace(trace);
    }
    if let Some(detail) = &detail {
        line = line.detail(detail);
    }
    oteryn_error_codes::emit("oteryn-client", &line);
}

struct NativeAttempt<'a> {
    terminal_refusal: Option<GameplayEntryError>,
    queue: Option<oteryn_session::AdmissionQueue>,
    progress: Option<tokio::sync::watch::Sender<Option<AdmissionWait>>>,
    client: NativeLoginClient,
    ticket: NativeTicket,
    login: GatewayLogin<'a>,
    grant: NativeLoginGrant,
    root: CertificateDer<'static>,
    character_id: CharacterId,
    character_name: String,
    training_requested: bool,
    channels: Vec<crate::character_selection::ChannelChoice>,
    #[cfg(bevy_shell)]
    roster: Vec<crate::character_selection::CharacterRow>,
    #[cfg(bevy_shell)]
    worlds: Vec<(String, String)>,
    config: &'a NativeLoginConfig,
}

impl AdmissionAttempt for NativeAttempt<'_> {
    type Output = AdmittedSession;
    type Error = GameplayEntryError;

    fn terminal_refusal(&self) -> Option<Self::Error> {
        self.terminal_refusal.clone()
    }

    fn queue(&self) -> Option<oteryn_session::AdmissionQueue> {
        self.queue
    }

    fn waiting(&mut self, wait: AdmissionWait) {
        if let Some(progress) = &self.progress {
            progress.send_replace(Some(wait));
        }
    }

    async fn admit(&mut self) -> Result<Self::Output, Option<u32>> {
        let mut capabilities = crate::play::feature_0179_hotkey_equip::view::supported_capabilities(
            *self.character_id.as_bytes(),
            self.config.preference_path.as_deref(),
        );
        #[cfg(not(bevy_shell))]
        capabilities.retain(|id| {
            *id != oteryn_session::CAPABILITY_SUBAREA_V1
                && *id != oteryn_session::world_context::world_object::CAPABILITY_MULTI_OFFLINE_TRAINING_V1
        });
        #[cfg(not(bevy_shell))]
        capabilities.retain(|id| {
            *id != oteryn_session::container_batch::CAPABILITY_MANAGED_CONTAINER_MOVE_V1
        });
        #[cfg(not(bevy_shell))]
        capabilities.retain(|id| *id != oteryn_session::item_rotate::CAPABILITY_ITEM_ROTATE_V1);
        #[cfg(not(bevy_shell))]
        capabilities
            .retain(|id| *id != oteryn_session::quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1);
        capabilities.extend(NATIVE_CAPABILITIES);
        capabilities.sort_unstable();
        self.queue = None;
        self.terminal_refusal = None;
        let traffic = std::sync::Arc::new(crate::traffic::Traffic::default());
        let counted = std::sync::Arc::clone(&traffic);
        let optimized = self
            .config
            .preference_path
            .as_deref()
            .and_then(|path| {
                let character = *self.character_id.as_bytes();
                crate::play::PreferenceStore::load_for_character(path, character).ok()
            })
            .is_some_and(|store| store.preferences().optimise_connection);
        let Some(stream) = oteryn_session_tcp::connection::connect_routed(
            &self.grant.endpoint.host,
            self.grant.endpoint.port,
            &self.grant.endpoint.tls_server_name,
            &self.root,
            optimized,
        )
        .await
        else {
            report_admission_failure("connect", None);
            return Err(None);
        };
        let mut session = oteryn_session::Session::admit_with_language(
            crate::traffic::Counting::game(stream, counted),
            Admission {
                appearance_items: None,
                schema_revision: SCHEMA_REVISION,
                character_id: self.character_id,
                admission_material: self.grant.grant_bytes(),
                client_build_id: &self.config.client_build,
                supported_capabilities: &capabilities,
                deadline: CONNECT_DEADLINE,
            },
            oteryn_client_ui::localization::current().code(),
        )
        .await
        .map_err(|error| {
            let refusal = oteryn_session_tcp::connection::refusal_info(&error);
            if refusal.is_none() {
                report_admission_failure("admit", Some(&error));
            }
            refusal
        })
        .map_err(|refusal| {
            refusal.map(|refusal| {
                // Queue updates are ordinary progress, not failures.
                if refusal.queue.is_none() {
                    report_admission_refusal(refusal.code);
                }
                self.queue = refusal.queue;
                self.terminal_refusal = match refusal.premium_trigger {
                    Some(PremiumTriggerKind::PremiumOnlyChannel) => {
                        Some(GameplayEntryError::PremiumRequired {
                            feature: Some(PremiumAdmissionFeature::PremiumOnlyChannel),
                        })
                    }
                    None if refusal.code
                        == oteryn_session::FoundationProtocolError::AdmissionAccountCharacterConflict.code() =>
                    {
                        Some(GameplayEntryError::AccountCharacterConflict)
                    }
                    None => refusal
                        .channel_full
                        .then_some(GameplayEntryError::ChannelFull),
                };
                refusal.code
            })
        })?;
        #[cfg(bevy_shell)]
        if let Some(trace) = &self.config.automation_trace {
            trace.mark(crate::automation::trace::Milestone::Admitted);
        }
        let endpoint = self.grant.endpoint.clone();
        let root = self.root.clone();
        let reconnect_traffic = std::sync::Arc::clone(&traffic);
        session.configure_receipt_resume(
            SCHEMA_REVISION,
            self.config.client_build.clone(),
            move || {
                let endpoint = endpoint.clone();
                let root = root.clone();
                let reconnect_traffic = reconnect_traffic.clone();
                async move {
                    let stream = oteryn_session_tcp::connection::connect_routed(
                        &endpoint.host,
                        endpoint.port,
                        &endpoint.tls_server_name,
                        &root,
                        optimized,
                    )
                    .await
                    .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotConnected))?;
                    Ok::<_, std::io::Error>(crate::traffic::Counting::game(
                        stream,
                        reconnect_traffic,
                    ))
                }
            },
        );
        Ok(AdmittedSession {
            character_id: self.login.character_id.to_owned(),
            preference_character_id: self.character_id,
            character_name: self.character_name.clone(),
            training_requested: self.training_requested,
            session,
            traffic,
            world_id: self.grant.world_id.clone(),
            channel_id: self.grant.channel_id.clone(),
            channels: self.channels.clone(),
            #[cfg(bevy_shell)]
            roster: self.roster.clone(),
            #[cfg(bevy_shell)]
            worlds: self.worlds.clone(),
        })
    }

    async fn reconcile(&mut self, cancellation: CancellationToken) -> Result<(), Self::Error> {
        // An identical committed attempt can return its stored grant across a gate change.
        let grant = self
            .client
            .gateway_login(&self.ticket, &self.login, cancellation)
            .await
            .map_err(login_rejected)?;
        verify_grant(&grant, &self.grant.world_id, &self.grant.channel_id)?;
        self.grant = grant;
        Ok(())
    }

    fn usable_until(&self) -> Instant {
        self.grant.usable_until()
    }

    fn rejected(class: AdmissionPublicClass) -> Self::Error {
        admission_error(class)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "features/local-coin-shop/tests/entry.rs"]
mod coin_shop_tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "features/local-premium/entry_tests.rs"]
mod premium_tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "native_entry/training_tests.rs"]
mod training_tests;

#[cfg(any(test, feature = "test-support"))]
#[path = "native_entry/training_batch_tests.rs"]
mod training_batch_tests;

#[cfg(any(test, feature = "test-support"))]
mod admission_failure_tests {
    #[test]
    fn entry_stage_classes_are_payload_free_and_survive_redaction() {
        use super::{GameplayEntryError, PublicClass, entry_log_class, join_log_class};
        let update = GameplayEntryError::ClientUpdateRequired {
            manual_download_url: "https://example.invalid/redacted".into(),
            updater_started: false,
        };
        let transport = oteryn_session::SessionError::ServerProtocolError {
            code: 1051,
            connection_trace: Some([0xab; 16]),
        };
        let io = oteryn_session::SessionError::Io(std::io::Error::other("private data"));
        for (class, expected) in [
            (
                entry_log_class(&GameplayEntryError::Rejected(
                    PublicClass::AuthenticationRequired,
                )),
                "identity_required",
            ),
            (
                entry_log_class(&GameplayEntryError::Rejected(
                    PublicClass::SessionUnavailable,
                )),
                "play_unavailable",
            ),
            (entry_log_class(&update), "client_update_required"),
            (join_log_class(Some(&transport)), "join_unavailable"),
            (join_log_class(Some(&io)), "io"),
            (join_log_class(None), "transport_unavailable"),
        ] {
            assert_eq!(class, expected);
            let text = format!("WARN oteryn_client::entry: stage=admission class={class}");
            assert_eq!(crate::crash_report::redact(&text), text);
        }
    }

    #[test]
    fn admission_refusal_distinguishes_public_codes_without_payloads() {
        for code in [1105, 1113] {
            let lines = oteryn_error_codes::capture(|| super::report_admission_refusal(code));
            assert_eq!(lines.len(), 1);
            let line = &lines[0];
            assert!(line.contains("module=admission event=admission_refused"));
            assert!(line.contains("stage=admit"));
            assert!(line.contains(&format!("server_code={code}")));
            assert!(!line.contains("trace=") && !line.contains("detail="));
            let text =
                format!("WARN oteryn_client::entry: stage=admit class=refused reason=E{code}");
            assert_eq!(crate::crash_report::redact(&text), text);
        }
    }

    #[test]
    fn join_refusal_after_acceptance_is_logged_with_code_and_trace() {
        let error = oteryn_session::SessionError::ServerProtocolError {
            code: 1051,
            connection_trace: Some([0xab; 16]),
        };
        let lines =
            oteryn_error_codes::capture(|| super::report_admission_failure("admit", Some(&error)));
        assert_eq!(lines.len(), 1, "{lines:?}");
        let line = &lines[0];
        assert!(
            line.contains("module=admission event=admission_failed"),
            "{line}"
        );
        assert!(line.contains("server_code=1051"), "{line}");
        assert_eq!(
            line.split_ascii_whitespace()
                .find_map(|field| field.strip_prefix("trace=")),
            Some("abababababababababababababababab"),
            "{line}"
        );
        assert!(line.contains("stage=admit"), "{line}");
    }

    #[test]
    fn server_join_error_reaches_client_admission_failure_text()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::test_support::{Stack, admitted_frames};
        use oteryn_protocol_oteryn::{FoundationProtocolError, encode_protocol_error};

        crate::account_services::test_server::test_thread(|| {
            let mut frames = admitted_frames();
            frames.truncate(1);
            frames.push(encode_protocol_error(
                FoundationProtocolError::SessionJoinUnavailable,
                1,
            )?);
            let stack = Stack::start_with_frames(Vec::new(), frames)?;
            let mut result = None;
            let lines = oteryn_error_codes::capture(|| result = Some(stack.entry(stack.config())));
            let error = result.ok_or("missing entry result")??;
            assert_eq!(
                error,
                super::GameplayEntryError::Rejected(super::PublicClass::TemporarilyUnavailable)
            );
            assert!(
                lines.iter().any(
                    |line| line.contains("module=admission event=admission_failed")
                        && line.contains("server closed the connection with E1051")
                ),
                "{lines:?}"
            );
            stack.finish();
            Ok(())
        })
    }

    #[test]
    fn connect_failure_is_logged_without_detail() {
        let lines =
            oteryn_error_codes::capture(|| super::report_admission_failure("connect", None));
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("stage=connect"), "{}", lines[0]);
    }
}
