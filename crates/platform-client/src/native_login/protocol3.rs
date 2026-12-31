//! Opt-in Protocol 3 login and device-bound recovery (§19).
use super::{gateway_refusal::deserialize_object, gateway_request::valid_recovery_handle, *};
use crate::device_sessions::{DeviceSigningKey, sha256_hex};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

const VERSION: u64 = 3;
const RECOVERY_PATH: &str = "v1/recover";
const RECOVERY_PROFILE: &str = "oteryn-reauth-recovery-v1";
const HANDLE_LIFETIME_SECONDS: u64 = 43_200;

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelSelection {
    Requested,
    Automatic,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GatewayChannel {
    pub channel_id: String,
    pub key: String,
    pub label: String,
}

#[derive(Debug)]
pub struct Protocol3Login {
    pub admission: NativeLoginGrant,
    pub channel_selection: ChannelSelection,
    pub channels: Vec<GatewayChannel>,
    pub recovery: Option<RecoveryHandle>,
}

/// Process-memory-only recovery credential bound to the chosen Character and World.
pub struct RecoveryHandle {
    secret: SecretText,
    gateway: Url,
    character_id: String,
    world_id: String,
    usable_until: Instant,
}

impl Debug for RecoveryHandle {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RecoveryHandle([REDACTED])")
    }
}

/// A single recovery attempt. Retries retain the same serialized request and budget.
pub struct RecoveryAttempt<'a> {
    handle: &'a RecoveryHandle,
    attempt_ref: AttemptRef,
    body: Vec<u8>,
    requests_sent: AtomicU32,
}

/// The grant is presented only as ClientResume. Its endpoint and Channel are routing evidence.
#[derive(Debug)]
pub struct RecoveryGrant(NativeLoginGrant);

impl RecoveryGrant {
    pub fn world_id(&self) -> &str {
        &self.0.world_id
    }

    pub fn channel_id(&self) -> &str {
        &self.0.channel_id
    }

    pub fn endpoint(&self) -> &GameEndpoint {
        &self.0.endpoint
    }

    pub fn grant_bytes(&self) -> &[u8] {
        self.0.grant_bytes()
    }

    pub fn usable_until(&self) -> Instant {
        self.0.usable_until()
    }
}

impl NativeLoginClient {
    /// Use only for a qualified protocol 3 environment. Protocol 2 callers use
    /// gateway_login. A channel refusal returns the Gateway's display labels.
    pub async fn gateway_login3(
        &self,
        ticket: &NativeTicket,
        login: &GatewayLogin<'_>,
        cancellation: CancellationToken,
    ) -> Result<Protocol3Login, NativeLoginError> {
        let result = self
            .gateway_login_version(ticket, login, VERSION, cancellation, |body, received| {
                login_success(body, login, &self.gateway, received)
            })
            .await;
        if let Err(NativeLoginError::ChannelUnavailable(_)) = &result
            && login.channel_id.is_none()
        {
            return Err(PlatformClientError::InvalidPayload.into());
        }
        result
    }

    /// Build the bound request. Use the same device key throughout the family.
    pub fn prepare_recovery<'a>(
        &self,
        handle: &'a RecoveryHandle,
        attempt_ref: AttemptRef,
        client_build: &str,
        key: &dyn DeviceSigningKey,
    ) -> Result<RecoveryAttempt<'a>, NativeLoginError> {
        if handle.gateway != self.gateway {
            return Err(PlatformClientError::InvalidBaseUrl.into());
        }
        if Instant::now() >= handle.usable_until {
            return Err(NativeLoginError::RecoveryExpired);
        }
        let kid = URL_SAFE_NO_PAD.encode(Sha256::digest(key.public_key()));
        let input = serde_jcs::strict::to_vec(&serde_json::json!({
            "attempt_ref": attempt_ref.as_str(),
            "character_id": handle.character_id,
            "device_key_thumbprint": kid,
            "purpose": "oteryn-native-recovery-pop-v1",
            "recovery_handle_sha256": sha256_hex(handle.secret.expose().as_bytes()),
        }))
        .map_err(|_| PlatformClientError::InvalidPayload)?;
        let sig = URL_SAFE_NO_PAD.encode(key.sign(&input)?);
        let proof = RecoveryDeviceProof {
            kid: &kid,
            sig: &sig,
        };
        let body = self.recovery_request(
            handle.secret.expose(),
            &attempt_ref,
            &handle.character_id,
            client_build,
            Some(&proof),
        )?;
        Ok(RecoveryAttempt {
            handle,
            attempt_ref,
            body,
            requests_sent: AtomicU32::new(0),
        })
    }

    pub async fn gateway_recover(
        &self,
        attempt: &RecoveryAttempt<'_>,
        cancellation: CancellationToken,
    ) -> Result<RecoveryGrant, NativeLoginError> {
        if attempt.handle.gateway != self.gateway {
            return Err(PlatformClientError::InvalidBaseUrl.into());
        }
        let endpoint = self
            .gateway
            .join(RECOVERY_PATH)
            .map_err(|_| PlatformClientError::InvalidBaseUrl)?;
        run(cancellation, async {
            loop {
                if Instant::now() >= attempt.handle.usable_until {
                    return Err(NativeLoginError::RecoveryExpired);
                }
                let previous = attempt
                    .requests_sent
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                        (count < MAX_LOGIN_REQUESTS).then_some(count + 1)
                    })
                    .map_err(|_| NativeLoginError::RecoveryExpired)?;
                let result = self
                    .gateway_once(
                        &endpoint,
                        &attempt.body,
                        &attempt.attempt_ref,
                        VERSION,
                        true,
                        |body, received| recovery_success(body, attempt, received),
                    )
                    .await;
                let (error, retry_after) = match result {
                    Ok(grant) => return Ok(grant),
                    Err(failure) => failure,
                };
                let retryable = match error {
                    NativeLoginError::Gateway(GatewayErrorCode::RecoveryAttemptPending) => {
                        retry_after.is_some()
                    }
                    NativeLoginError::Gateway(code) => code.progression() == Progression::Retryable,
                    NativeLoginError::Platform(PlatformClientError::Request) => true,
                    _ => false,
                };
                let backoff =
                    retry_after.unwrap_or_else(|| self.pacing.unit.saturating_mul(1 << previous));
                if !retryable
                    || previous + 1 >= MAX_LOGIN_REQUESTS
                    || backoff > self.pacing.max_retry_after
                    || backoff
                        >= attempt
                            .handle
                            .usable_until
                            .saturating_duration_since(Instant::now())
                {
                    return Err(error);
                }
                #[cfg(test)]
                let backoff = tests::delay(backoff);
                tokio::time::sleep(backoff).await;
            }
        })
        .await
    }

    /// Drops the local handle even if the idempotent revocation request fails.
    pub async fn revoke_recovery(
        &self,
        handle: RecoveryHandle,
        cancellation: CancellationToken,
    ) -> Result<(), NativeLoginError> {
        #[derive(Serialize)]
        struct Revoke<'a> {
            protocol_version: u64,
            recovery_handle: &'a str,
        }

        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Revoked {
            protocol_version: u64,
            revoked: bool,
        }

        if handle.gateway != self.gateway {
            return Err(PlatformClientError::InvalidBaseUrl.into());
        }
        let endpoint = self
            .gateway
            .join("v1/recover/revoke")
            .map_err(|_| PlatformClientError::InvalidBaseUrl)?;
        run(cancellation, async {
            let response = self
                .client
                .post(endpoint)
                .json(&Revoke {
                    protocol_version: VERSION,
                    recovery_handle: handle.secret.expose(),
                })
                .send()
                .await
                .map_err(|_| PlatformClientError::Request)?;
            if response.status() != StatusCode::OK {
                return Err(PlatformClientError::HttpStatus(response.status().as_u16()).into());
            }
            let body = read_bounded(response, MAX_LOGIN_RESPONSE_BYTES).await?;
            let reply: Object<Revoked> =
                serde_json::from_slice(&body).map_err(|_| PlatformClientError::InvalidPayload)?;
            if reply.0.protocol_version != VERSION || !reply.0.revoked {
                return Err(PlatformClientError::InvalidPayload.into());
            }
            Ok(())
        })
        .await
    }
}

#[derive(Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de>"))]
struct Object<T>(#[serde(deserialize_with = "deserialize_object")] T);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Login3Body {
    protocol_version: u64,
    attempt_ref: String,
    world_id: String,
    channel_id: String,
    channel_selection: ChannelSelection,
    channels: Vec<Object<GatewayChannel>>,
    endpoint: Object<LoginEndpoint>,
    grant: Object<LoginGrant>,
    #[serde(deserialize_with = "gateway_refusal::required_nullable")]
    recovery: Option<Object<HandleBody>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HandleBody {
    handle: String,
    expires_in: u64,
}

pub(super) fn login_success(
    body: &[u8],
    login: &GatewayLogin<'_>,
    gateway: &Url,
    received: Instant,
) -> Result<Protocol3Login, PlatformClientError> {
    let invalid = PlatformClientError::InvalidPayload;
    let Object(reply): Object<Login3Body> = serde_json::from_slice(body).map_err(|_| invalid)?;
    let selected = match &reply.channel_selection {
        ChannelSelection::Requested => login.channel_id == Some(reply.channel_id.as_str()),
        ChannelSelection::Automatic => login.channel_id.is_none(),
    };
    if !selected || reply.world_id == reply.channel_id || reply.grant.0.valid_for_seconds > 30 {
        return Err(invalid);
    }
    let admission = checked_grant(
        LoginSuccess {
            protocol_version: reply.protocol_version,
            attempt_ref: reply.attempt_ref,
            world_id: reply.world_id,
            channel_id: reply.channel_id,
            endpoint: reply.endpoint.0,
            grant: reply.grant.0,
        },
        login.attempt_ref,
        VERSION,
        GRANT_PROFILE,
        received,
    )?;
    let channels = checked_channels(reply.channels, Some(&admission.world_id)).ok_or(invalid)?;
    // Platform selects from these candidates.
    if !channels
        .iter()
        .any(|channel| channel.channel_id == admission.channel_id)
    {
        return Err(invalid);
    }
    let recovery = match reply.recovery {
        None => None,
        Some(Object(handle)) => {
            if !valid_recovery_handle(&handle.handle)
                || !(1..=HANDLE_LIFETIME_SECONDS).contains(&handle.expires_in)
            {
                return Err(invalid);
            }
            Some(RecoveryHandle {
                secret: SecretText(handle.handle),
                gateway: gateway.clone(),
                character_id: login.character_id.to_owned(),
                world_id: admission.world_id.clone(),
                usable_until: received + Duration::from_secs(handle.expires_in),
            })
        }
    };
    Ok(Protocol3Login {
        admission,
        channel_selection: reply.channel_selection,
        channels,
        recovery,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecoveryBody {
    protocol_version: u64,
    attempt_ref: String,
    world_id: String,
    channel_id: String,
    endpoint: Object<LoginEndpoint>,
    grant: Object<LoginGrant>,
}

fn recovery_success(
    body: &[u8],
    attempt: &RecoveryAttempt<'_>,
    received: Instant,
) -> Result<RecoveryGrant, PlatformClientError> {
    let invalid = PlatformClientError::InvalidPayload;
    let Object(reply): Object<RecoveryBody> = serde_json::from_slice(body).map_err(|_| invalid)?;
    if reply.world_id != attempt.handle.world_id
        || reply.channel_id == reply.world_id
        || reply.grant.0.valid_for_seconds > 30
    {
        return Err(invalid);
    }
    checked_grant(
        LoginSuccess {
            protocol_version: reply.protocol_version,
            attempt_ref: reply.attempt_ref,
            world_id: reply.world_id,
            channel_id: reply.channel_id,
            endpoint: reply.endpoint.0,
            grant: reply.grant.0,
        },
        &attempt.attempt_ref,
        VERSION,
        RECOVERY_PROFILE,
        received,
    )
    .map(RecoveryGrant)
}

fn checked_channels(
    channels: Vec<Object<GatewayChannel>>,
    world_id: Option<&str>,
) -> Option<Vec<GatewayChannel>> {
    if !(1..=16).contains(&channels.len())
        || !channels
            .windows(2)
            .all(|pair| pair[0].0.channel_id < pair[1].0.channel_id)
        || !channels.iter().all(|Object(channel)| {
            let key = channel.key.as_bytes();
            parse_uuid_v7(&channel.channel_id).is_some()
                && Some(channel.channel_id.as_str()) != world_id
                && key.len() <= 64
                && key
                    .first()
                    .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
                && key
                    .iter()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
                && !channel.label.is_empty()
                && !channel.label.chars().any(char::is_control)
        })
    {
        return None;
    }
    Some(
        channels
            .into_iter()
            .map(|Object(channel)| channel)
            .collect(),
    )
}

pub(super) fn channel_refusal(
    status: StatusCode,
    body: &[u8],
    attempt: &AttemptRef,
) -> Option<Vec<GatewayChannel>> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Detail {
        code: String,
        public_class: String,
    }

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Refusal {
        protocol_version: u64,
        attempt_ref: String,
        error: Object<Detail>,
        channels: Vec<Object<GatewayChannel>>,
    }

    if status != StatusCode::CONFLICT {
        return None;
    }
    let Object(refusal): Object<Refusal> = serde_json::from_slice(body).ok()?;
    if refusal.protocol_version != VERSION
        || refusal.attempt_ref != attempt.as_str()
        || refusal.error.0.code != "NATIVE_LOGIN_CHANNEL_UNAVAILABLE"
        || refusal.error.0.public_class != "TEMPORARILY_UNAVAILABLE"
    {
        return None;
    }
    checked_channels(refusal.channels, None)
}
