//! Bounded asynchronous Platform directory client.

pub mod channel_probe;
pub mod gameplay_entry;
pub mod native_login;

use oteryn_foundation::{BoundedText, Cancellable, CancellationToken, cancellable};
use oteryn_platform_contracts::{
    ClientDirectoryEpoch, DirectoryChannel, DirectoryChannelRef, DirectoryCharacter,
    DirectoryCharacterRef, DirectoryPvpType, DirectorySnapshot, DirectoryWorld, DirectoryWorldRef,
    MAX_DIRECTORY_REGION_BYTES,
};
use reqwest::{Client, Url, redirect::Policy};
use serde_json::{Map, Value};
use std::fmt::{self, Display, Formatter};
use std::time::Duration;

const PLATFORM_SLOW_OPERATION: Duration = Duration::from_secs(2);

fn platform_error_code(error: PlatformClientError) -> oteryn_error_codes::ErrorCode {
    use oteryn_error_codes::{Category, ErrorCode, Progression};
    match error {
        PlatformClientError::HttpStatus(429) => ErrorCode::new(
            5005,
            "PLATFORM_RATE_LIMITED",
            Category::CapacityExceeded,
            Progression::Retryable,
        ),
        PlatformClientError::HttpStatus(500..=599)
        | PlatformClientError::Request
        | PlatformClientError::Cancelled => ErrorCode::new(
            5007,
            "PLATFORM_UNAVAILABLE",
            Category::DependencyUnavailable,
            Progression::Retryable,
        ),
        _ => ErrorCode::new(
            5006,
            "PLATFORM_RESPONSE_INVALID",
            Category::InternalUnavailable,
            Progression::Terminal,
        ),
    }
}

const PRODUCTION_WEB_ORIGIN: &str = "https://oteryn.com/";
const PRODUCTION_API_ORIGIN: &str = "https://api.oteryn.com/";

pub const DEFAULT_MAX_RESPONSE_BYTES: usize = 1_048_576;
pub const MAX_WORLDS: usize = 256;
pub const MAX_CHANNELS_PER_WORLD: usize = 128;
pub const MAX_CHARACTERS_PER_WORLD: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformClientError {
    InvalidBaseUrl,
    InsecureBaseUrl,
    ClientCreation,
    Cancelled,
    Request,
    HttpStatus(u16),
    ResponseTooLarge,
    InvalidPayload,
    ForbiddenGameplayField,
    /// HTTP 401 `{"error":"unauthenticated"}`: the bearer token was refused.
    Unauthenticated,
}

impl Display for PlatformClientError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBaseUrl => formatter.write_str("invalid Platform base URL"),
            Self::InsecureBaseUrl => formatter.write_str("Platform URL must use HTTPS"),
            Self::ClientCreation => formatter.write_str("Platform HTTP client creation failed"),
            Self::Cancelled => formatter.write_str("Platform operation was cancelled"),
            Self::Request => formatter.write_str("Platform request failed"),
            Self::HttpStatus(status) => write!(formatter, "Platform returned HTTP status {status}"),
            Self::ResponseTooLarge => formatter.write_str("Platform response exceeded its bound"),
            Self::InvalidPayload => formatter.write_str("Platform response payload is invalid"),
            Self::ForbiddenGameplayField => {
                formatter.write_str("Platform directory exposed a forbidden gameplay field")
            }
            Self::Unauthenticated => formatter.write_str("Platform refused the access token"),
        }
    }
}

impl std::error::Error for PlatformClientError {}

#[derive(Debug, Clone)]
pub struct PlatformClientConfig {
    base_url: Url,
    api_base_url: Url,
    max_response_bytes: usize,
    connect_timeout: Duration,
    request_timeout: Duration,
}

impl PlatformClientConfig {
    pub fn new(base_url: &str) -> Result<Self, PlatformClientError> {
        let base_url =
            Url::parse(base_url).map_err(|_error| PlatformClientError::InvalidBaseUrl)?;
        let loopback = ["http://localhost/", "http://127.0.0.1/", "http://[::1]/"]
            .into_iter()
            .any(|allowed| {
                Url::parse(allowed).is_ok_and(|allowed| base_url.host() == allowed.host())
            });
        if base_url.scheme() != "https" && !(loopback && base_url.scheme() == "http") {
            return Err(PlatformClientError::InsecureBaseUrl);
        }
        let api_base_url = if base_url.as_str() == PRODUCTION_WEB_ORIGIN {
            Url::parse(PRODUCTION_API_ORIGIN).map_err(|_| PlatformClientError::InvalidBaseUrl)?
        } else {
            base_url.clone()
        };
        Ok(Self {
            base_url,
            api_base_url,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BYTES,
            connect_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(15),
        })
    }

    /// Compares the resolved native login URL used by the Gateway client.
    #[must_use]
    pub fn matches_gateway_login_endpoint(&self, confirmed: &Self) -> bool {
        self.base_url
            .join(native_login::GATEWAY_LOGIN_PATH)
            .is_ok_and(|endpoint| {
                confirmed
                    .base_url
                    .join(native_login::GATEWAY_LOGIN_PATH)
                    .is_ok_and(|other| endpoint == other)
            })
    }

    #[must_use]
    pub fn with_max_response_bytes(mut self, max_response_bytes: usize) -> Self {
        self.max_response_bytes = max_response_bytes.clamp(1, DEFAULT_MAX_RESPONSE_BYTES);
        self
    }
}

pub struct PlatformClient {
    client: Client,
    config: PlatformClientConfig,
}

impl PlatformClient {
    pub fn new(config: PlatformClientConfig) -> Result<Self, PlatformClientError> {
        let client = Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .build()
            .map_err(|_error| PlatformClientError::ClientCreation)?;
        Ok(Self { client, config })
    }

    /// The anonymous directory: every World and Channel, `characters` always empty.
    pub async fn fetch_directory(
        &self,
        cancellation: CancellationToken,
    ) -> Result<DirectorySnapshot, PlatformClientError> {
        self.fetch_directory_as(None, cancellation).await
    }

    /// The directory with the owner's characters when `token` (the native OAuth access token
    /// of native-characters-v1) is given as `Authorization: Bearer`.
    pub async fn fetch_directory_as(
        &self,
        token: Option<&native_login::AccessToken>,
        cancellation: CancellationToken,
    ) -> Result<DirectorySnapshot, PlatformClientError> {
        self.fetch_json(
            "v1/client/directory",
            "directory",
            token,
            cancellation,
            parse_directory,
        )
        .await
    }

    /// One bounded JSON `GET` under the shared span, metric and error mapping.
    async fn fetch_json<T>(
        &self,
        path: &str,
        label: &'static str,
        token: Option<&native_login::AccessToken>,
        cancellation: CancellationToken,
        parse: fn(&[u8]) -> Result<T, PlatformClientError>,
    ) -> Result<T, PlatformClientError> {
        let endpoint = self
            .config
            .api_base_url
            .join(path)
            .map_err(|_error| PlatformClientError::InvalidBaseUrl)?;
        let mut span = oteryn_error_codes::Span::start(
            oteryn_error_codes::Level::Info,
            "platform",
            "platform_call",
            None,
        )
        .slow_after(PLATFORM_SLOW_OPERATION);
        span.field("endpoint", label);
        span.field("attempts", 1_u64);
        let started = std::time::Instant::now();
        let request = async {
            let mut request = self.client.get(endpoint);
            if let Some(token) = token {
                request = request.bearer_auth(token.expose());
            }
            let mut response = request
                .send()
                .await
                .map_err(|_error| PlatformClientError::Request)?;
            if response.status() == reqwest::StatusCode::UNAUTHORIZED {
                return Err(PlatformClientError::Unauthenticated);
            }
            if !response.status().is_success()
                || (label == "directory" && response.status() != reqwest::StatusCode::OK)
            {
                return Err(PlatformClientError::HttpStatus(response.status().as_u16()));
            }
            if response
                .content_length()
                .is_some_and(|length| length > self.config.max_response_bytes as u64)
            {
                return Err(PlatformClientError::ResponseTooLarge);
            }
            let mut body = Vec::new();
            while let Some(chunk) = response
                .chunk()
                .await
                .map_err(|_error| PlatformClientError::Request)?
            {
                let next_len = body
                    .len()
                    .checked_add(chunk.len())
                    .ok_or(PlatformClientError::ResponseTooLarge)?;
                if next_len > self.config.max_response_bytes {
                    return Err(PlatformClientError::ResponseTooLarge);
                }
                body.extend_from_slice(&chunk);
            }
            parse(&body)
        };
        let result = match cancellable(cancellation, request).await {
            Cancellable::Completed(result) => result,
            Cancellable::Cancelled => Err(PlatformClientError::Cancelled),
        };
        oteryn_error_codes::metrics::Registry::global()
            .histogram("platform_call_ms", &[("endpoint", label)])
            .observe(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        match result {
            Ok(value) => {
                span.set_outcome("ok");
                span.field("status", 200_u64);
                Ok(value)
            }
            Err(error) => {
                span.set_outcome("failed");
                span.set_code(platform_error_code(error));
                if let PlatformClientError::HttpStatus(status) = error {
                    span.field("status", u64::from(status));
                }
                Err(error)
            }
        }
    }
}

pub fn parse_directory(bytes: &[u8]) -> Result<DirectorySnapshot, PlatformClientError> {
    if bytes.len() > DEFAULT_MAX_RESPONSE_BYTES {
        return Err(PlatformClientError::ResponseTooLarge);
    }
    let value: Value =
        serde_json::from_slice(bytes).map_err(|_error| PlatformClientError::InvalidPayload)?;
    if contains_forbidden_gameplay_field(&value) {
        return Err(PlatformClientError::ForbiddenGameplayField);
    }
    let root = value
        .as_object()
        .ok_or(PlatformClientError::InvalidPayload)?;
    let epoch = root
        .get("epoch")
        .and_then(Value::as_u64)
        .ok_or(PlatformClientError::InvalidPayload)?;
    let world_values = root
        .get("worlds")
        .and_then(Value::as_array)
        .ok_or(PlatformClientError::InvalidPayload)?;
    if world_values.len() > MAX_WORLDS {
        return Err(PlatformClientError::InvalidPayload);
    }
    let mut worlds = Vec::with_capacity(world_values.len());
    for world_value in world_values {
        worlds.push(parse_world(
            world_value
                .as_object()
                .ok_or(PlatformClientError::InvalidPayload)?,
        )?);
    }
    Ok(DirectorySnapshot {
        epoch: ClientDirectoryEpoch::new(epoch),
        worlds,
    })
}

fn parse_world(object: &Map<String, Value>) -> Result<DirectoryWorld, PlatformClientError> {
    let channel_values = object
        .get("channels")
        .and_then(Value::as_array)
        .ok_or(PlatformClientError::InvalidPayload)?;
    let character_values = object
        .get("characters")
        .and_then(Value::as_array)
        .ok_or(PlatformClientError::InvalidPayload)?;
    if channel_values.len() > MAX_CHANNELS_PER_WORLD
        || character_values.len() > MAX_CHARACTERS_PER_WORLD
    {
        return Err(PlatformClientError::InvalidPayload);
    }
    let mut channels = Vec::with_capacity(channel_values.len());
    for value in channel_values {
        let entry = value
            .as_object()
            .ok_or(PlatformClientError::InvalidPayload)?;
        channels.push(DirectoryChannel {
            channel_ref: DirectoryChannelRef::new(required_string(entry, "id")?)
                .map_err(|_error| PlatformClientError::InvalidPayload)?,
            display_name: BoundedText::new(required_string(entry, "name")?, 96)
                .map_err(|_error| PlatformClientError::InvalidPayload)?,
            pvp_type: DirectoryPvpType::parse(required_string(entry, "pvp_type")?)
                .ok_or(PlatformClientError::InvalidPayload)?,
            region: BoundedText::new(
                required_string(entry, "region")?,
                MAX_DIRECTORY_REGION_BYTES,
            )
            .map_err(|_error| PlatformClientError::InvalidPayload)?,
        });
    }
    let mut characters = Vec::with_capacity(character_values.len());
    for value in character_values {
        let entry = value
            .as_object()
            .ok_or(PlatformClientError::InvalidPayload)?;
        characters.push(DirectoryCharacter {
            character_ref: DirectoryCharacterRef::new(required_string(entry, "id")?)
                .map_err(|_error| PlatformClientError::InvalidPayload)?,
            display_name: BoundedText::new(required_string(entry, "name")?, 96)
                .map_err(|_error| PlatformClientError::InvalidPayload)?,
        });
    }
    Ok(DirectoryWorld {
        world_ref: DirectoryWorldRef::new(required_string(object, "id")?)
            .map_err(|_error| PlatformClientError::InvalidPayload)?,
        display_name: BoundedText::new(required_string(object, "name")?, 96)
            .map_err(|_error| PlatformClientError::InvalidPayload)?,
        channels,
        characters,
    })
}

fn required_string<'a>(
    object: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a str, PlatformClientError> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or(PlatformClientError::InvalidPayload)
}

fn contains_forbidden_gameplay_field(value: &Value) -> bool {
    const FORBIDDEN: [&str; 12] = [
        "host",
        "port",
        "endpoint",
        "endpoint_uri",
        "protocol",
        "protocol_profile",
        "ticket",
        "credential",
        "game_session",
        "admission",
        "route",
        "address",
    ];
    match value {
        Value::Object(object) => object.iter().any(|(key, child)| {
            FORBIDDEN.contains(&key.as_str()) || contains_forbidden_gameplay_field(child)
        }),
        Value::Array(values) => values.iter().any(contains_forbidden_gameplay_field),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAFE: &[u8] = br#"{"epoch":7,"worlds":[{"id":"w-alpha","name":"Alpha","channels":[{"id":"c-1","name":"Default","pvp_type":"OPTIONAL_PVP","region":"EU"}],"characters":[{"id":"char-1","name":"Ari"}]}]}"#;

    fn assert_platform_routes(web: &str, api: &str) -> Result<(), Box<dyn std::error::Error>> {
        let config = PlatformClientConfig::new(web)?;
        for path in [
            "/api/v1/game-auth/tickets",
            "/oauth/token",
            "/v1/client/directory",
            "/api/v1/native-account/premium",
            "/api/v1/native-account/coin-purchases/catalogue",
            "/api/v1/native-account/bazaar/auctions",
        ] {
            let url = config.api_base_url.join(path)?;
            assert_eq!(url.as_str(), format!("{}{path}", api.trim_end_matches('/')));
        }

        let native = native_login::NativeLoginClient::new(&config, &config, "native-test")?;
        let authorize =
            native.authorization_url("http://127.0.0.1:1234/callback", "state", "pkce")?;
        assert_eq!(authorize.origin(), Url::parse(web)?.origin());
        assert_eq!(authorize.path(), "/oauth/authorize");
        assert!(
            authorize
                .query_pairs()
                .any(|(key, value)| key == "state" && value == "state")
        );
        Ok(())
    }

    #[test]
    fn nonproduction_uses_one_origin_for_machine_calls_and_authorize()
    -> Result<(), Box<dyn std::error::Error>> {
        let base = "https://platform.preprod.oteryn.internal/";
        assert_platform_routes(base, base)
    }

    #[test]
    fn production_api_selection_respects_normalized_origin_and_url_boundaries()
    -> Result<(), Box<dyn std::error::Error>> {
        for web in ["https://OTERYN.com", "https://oteryn.com:443/"] {
            assert_platform_routes(web, PRODUCTION_API_ORIGIN)?;
        }
        for web in [
            "https://oteryn.com:8443/",
            "https://oteryn.com.example.invalid/",
        ] {
            assert_platform_routes(web, web)?;
        }
        let configured_path = "https://oteryn.com/preprod/";
        assert_eq!(
            PlatformClientConfig::new(configured_path)?
                .api_base_url
                .as_str(),
            configured_path
        );
        Ok(())
    }

    #[test]
    fn safe_directory_contains_no_route() -> Result<(), PlatformClientError> {
        let directory = parse_directory(SAFE)?;
        assert_eq!(directory.epoch.get(), 7);
        assert_eq!(directory.worlds.len(), 1);
        Ok(())
    }

    #[test]
    fn gameplay_fields_fail_closed() {
        let payload = br#"{"epoch":1,"worlds":[],"host":"127.0.0.1"}"#;
        assert_eq!(
            parse_directory(payload),
            Err(PlatformClientError::ForbiddenGameplayField)
        );
    }

    #[test]
    fn transport_scheme_and_loopback_allowlist_are_enforced() {
        for accepted in [
            "http://localhost/",
            "http://127.0.0.1/",
            "http://[::1]/",
            "http://[0:0:0:0:0:0:0:1]/",
            "https://example.invalid/",
        ] {
            assert!(
                PlatformClientConfig::new(accepted).is_ok(),
                "expected {accepted} to be accepted"
            );
        }

        for rejected in [
            "http://example.invalid/",
            "http://192.0.2.1/",
            "http://[2001:db8::1]/",
        ] {
            assert!(matches!(
                PlatformClientConfig::new(rejected),
                Err(PlatformClientError::InsecureBaseUrl)
            ));
        }
    }
}

pub mod updates;

pub mod device_sessions;
