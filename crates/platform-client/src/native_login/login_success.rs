use super::{
    AttemptRef, GAME_ALPN, GATEWAY_PROTOCOL_VERSION, GRANT_PROFILE, GameEndpoint,
    MAX_GRANT_TOKEN_BYTES, MAX_LOGIN_RESPONSE_BYTES, NativeLoginGrant, SecretText, parse_uuid_v7,
};
use crate::PlatformClientError;
use serde::Deserialize;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// Exactly `{"protocol_version":2,"attempt_ref",...}` of N4-P §3.2. Unknown, duplicate, missing
/// and `null` members are rejected by the derived decoders.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoginSuccess {
    pub(super) protocol_version: u64,
    pub(super) attempt_ref: String,
    pub(super) world_id: String,
    pub(super) channel_id: String,
    pub(super) endpoint: LoginEndpoint,
    pub(super) grant: LoginGrant,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoginEndpoint {
    host: String,
    port: u16,
    tls_server_name: String,
    alpn: String,
    protocol_major: u64,
    transport_profile: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LoginGrant {
    profile: String,
    token: String,
    pub(super) valid_for_seconds: u64,
}

/// Decodes and validates a `200` Gateway body.
pub fn parse_login_success(
    body: &[u8],
    attempt_ref: &AttemptRef,
    received: Instant,
) -> Result<NativeLoginGrant, PlatformClientError> {
    if body.len() > MAX_LOGIN_RESPONSE_BYTES {
        return Err(PlatformClientError::ResponseTooLarge);
    }
    let success: LoginSuccess =
        serde_json::from_slice(body).map_err(|_error| PlatformClientError::InvalidPayload)?;
    checked_grant(
        success,
        attempt_ref,
        GATEWAY_PROTOCOL_VERSION,
        GRANT_PROFILE,
        received,
    )
}

pub(super) fn checked_grant(
    success: LoginSuccess,
    attempt_ref: &AttemptRef,
    protocol_version: u64,
    profile: &str,
    received: Instant,
) -> Result<NativeLoginGrant, PlatformClientError> {
    let endpoint = success.endpoint;
    let grant = success.grant;
    let valid = success.protocol_version == protocol_version
        && success.attempt_ref == attempt_ref.as_str()
        && parse_uuid_v7(&success.world_id).is_some()
        && parse_uuid_v7(&success.channel_id).is_some()
        && is_host(&endpoint.host)
        && endpoint.port != 0
        && is_host(&endpoint.tls_server_name)
        && endpoint.alpn == GAME_ALPN
        && endpoint.protocol_major == 1
        && endpoint.transport_profile == 1
        && grant.profile == profile
        && is_jws_compact(&grant.token)
        && grant.valid_for_seconds >= 1;
    if !valid {
        return Err(PlatformClientError::InvalidPayload);
    }
    Ok(NativeLoginGrant {
        world_id: success.world_id,
        channel_id: success.channel_id,
        endpoint: GameEndpoint {
            host: endpoint.host,
            port: endpoint.port,
            tls_server_name: endpoint.tls_server_name,
        },
        grant: SecretText(grant.token),
        usable_until: received + Duration::from_secs(grant.valid_for_seconds.min(3600)),
    })
}

/// A DNS name (1..253 bytes, LDH labels of 1..63) or an IP literal.
fn is_host(value: &str) -> bool {
    if value.parse::<IpAddr>().is_ok() {
        return true;
    }
    !value.is_empty()
        && value.len() <= 253
        && value.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
}

/// JWS compact serialization: three base64url segments, at most 4096 bytes.
fn is_jws_compact(value: &str) -> bool {
    value.len() <= MAX_GRANT_TOKEN_BYTES
        && value.split('.').count() == 3
        && value.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        })
}
