//! N009/N014/P1-a: Game pulls Platform's sanction, loyalty and security-revocation streams (`PLATFORM_SANCTION_LOYALTY_EXPORT_V1`,
//! owner decision 2026-11-11) over private `/internal/v1` mutual TLS, built by the shared Platform
//! client builder ([`crate::premium::client`]). Each stream has its own client identity, never the
//! Premium one and never the other stream's. Platform never calls Game SQL.
//!
//! Each enabled stream has one task: it reads the durable cursor, requests the next page after
//! it, checks the page and projects it with the cursor in one transaction
//! ([`DurabilityRoot::apply_platform_stream_page`]). A full page is followed at once. The
//! revocation puller also follows short nonempty pages immediately until it reads an empty page.
//! Failures back off like the Premium pull. All streams are off unless their variable is `true`,
//! and an enabled stream needs its own identity. The name lock stream
//! (`OTERYN_GAME_NAME_LOCK_STREAM_V1`) uses the same pages and its own switch.
pub mod enforcement;
pub mod ip_ban;
pub mod profile_b;

use crate::durability::platform_streams::{
    LoyaltySnapshot, NameLock, PageCounts, PageOutcome, PlatformStream, SanctionDecision,
    SecurityRevocation, SecurityRevocationAck, SecurityRevocationGap, StreamPage,
    security_revocation_cursor_position,
};
use crate::durability::{DurabilityError, DurabilityRoot};
pub use crate::premium::client::ClientConfigError;
use crate::premium::client::{
    IDENTITY_VAR, PLATFORM_CA_VAR, PULL_TIMEOUT, PremiumClientConfig, PullFailure, URL_VAR,
    platform_http, post_json,
};
use oteryn_protocol_oteryn::sanction_record as wire;
use rustls::pki_types::{CertificateDer, pem::PemObject};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const SECURITY_REVOCATION_STREAM_PATH: &str =
    "/internal/v1/identity/security-revocations/stream/read";
pub const SECURITY_REVOCATIONS_ENABLED_VAR: &str =
    "OTERYN_PLATFORM_SECURITY_REVOCATION_STREAM_ENABLED";
pub const SECURITY_REVOCATION_IDENTITY_VAR: &str =
    "OTERYN_PLATFORM_SECURITY_REVOCATION_STREAM_CLIENT_IDENTITY_PEM";
const SECURITY_REQUEST_SCHEMA: &str = "oteryn.security_revocation_stream_request.v1";
const SECURITY_PAGE_SCHEMA: &str = "oteryn.security_revocation_stream_page.v1";

pub const SANCTION_STREAM_PATH: &str = "/internal/v1/support/sanctions/stream/read";
pub const LOYALTY_STREAM_PATH: &str = "/internal/v1/products-entitlements/loyalty-snapshots/stream";
pub const SANCTION_REQUEST_SCHEMA: &str = "oteryn.sanction_stream_request.v1";
/// `OTERYN_GAME_NAME_LOCK_STREAM_V1`.
pub const NAME_LOCK_STREAM_PATH: &str = "/internal/v1/support/character-name-locks/stream/read";
pub const NAME_LOCK_REQUEST_SCHEMA: &str = "oteryn.character_name_lock_stream_request.v1";
pub const NAME_LOCK_PAGE_SCHEMA: &str = "oteryn.character_name_lock_stream_page.v1";
pub const NAME_LOCKS_ENABLED_VAR: &str = "OTERYN_PLATFORM_NAME_LOCK_STREAM_ENABLED";
pub const NAME_LOCK_IDENTITY_VAR: &str = "OTERYN_PLATFORM_NAME_LOCK_STREAM_CLIENT_IDENTITY_PEM";
pub const LOYALTY_REQUEST_SCHEMA: &str = "oteryn.loyalty_stream_request.v1";
pub const SANCTION_PAGE_SCHEMA: &str = "oteryn.sanction_stream_page.v1";
pub const LOYALTY_PAGE_SCHEMA: &str = "oteryn.loyalty_stream_page.v1";
/// `true` enables the stream; unset or `false` leaves it off; any other value is invalid.
pub const SANCTIONS_ENABLED_VAR: &str = "OTERYN_PLATFORM_SANCTION_STREAM_ENABLED";
pub const LOYALTY_ENABLED_VAR: &str = "OTERYN_PLATFORM_LOYALTY_STREAM_ENABLED";
/// Platform's private origin (`https://host:port`) and CA bundle (PEM file), shared by both streams.
pub const STREAMS_URL_VAR: &str = "OTERYN_PLATFORM_STREAMS_URL";
pub const STREAMS_PLATFORM_CA_VAR: &str = "OTERYN_PLATFORM_STREAMS_PLATFORM_CA_PEM";
/// Each stream's own client identity: a PEM file with its certificate chain and private key.
pub const SANCTION_IDENTITY_VAR: &str = "OTERYN_PLATFORM_SANCTION_STREAM_CLIENT_IDENTITY_PEM";
pub const LOYALTY_IDENTITY_VAR: &str = "OTERYN_PLATFORM_LOYALTY_STREAM_CLIENT_IDENTITY_PEM";
/// Records asked for per page; the contract allows 1..=500.
pub const PAGE_LIMIT: usize = 200;
pub const MAX_LIMIT: usize = 500;
/// The page body read cap, before parsing.
pub const MAX_PAGE_BYTES: usize = 262_144;
pub const MAX_CURSOR_BYTES: usize = 256;
/// The wait after a page shorter than the limit (caught up) or a superseded page.
pub const IDLE_POLL: Duration = Duration::from_secs(30);
const MAX_SPENT_PREMIUM_DAYS: i64 = 2_147_483_647;
const MAX_LOYALTY_POINTS: i64 = 2_147_483_647;

/// The request body of one page.
pub fn request_body(stream: PlatformStream, after: Option<&str>, limit: usize) -> Option<Vec<u8>> {
    if !(1..=MAX_LIMIT).contains(&limit) || after.is_some_and(|cursor| !valid_cursor(cursor)) {
        return None;
    }
    if stream == PlatformStream::SecurityRevocations {
        if after.is_some_and(|cursor| security_revocation_cursor_position(cursor).is_none()) {
            return None;
        }
        #[derive(Serialize)]
        struct Request<'a> {
            schema: &'static str,
            after: Option<&'a str>,
            limit: usize,
        }
        return serde_json::to_vec(&Request {
            schema: SECURITY_REQUEST_SCHEMA,
            after,
            limit,
        })
        .ok();
    }
    let schema = match stream {
        PlatformStream::Sanctions => SANCTION_REQUEST_SCHEMA,
        PlatformStream::Loyalty => LOYALTY_REQUEST_SCHEMA,
        PlatformStream::SecurityRevocations => SECURITY_REQUEST_SCHEMA,
        PlatformStream::NameLocks => NAME_LOCK_REQUEST_SCHEMA,
    };
    serde_json::to_vec(&serde_json::json!({
        "schema": schema,
        "after": after,
        "limit": limit,
    }))
    .ok()
}

/// A checked page: its records and the cursor to resume after (`None` keeps the stored one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub records: StreamPage,
    pub next_cursor: Option<String>,
    /// As many records as asked for: more may follow at once.
    pub full: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SanctionPageJson {
    schema: String,
    items: Vec<SanctionItemJson>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SanctionItemJson {
    sanction_stream_id: String,
    decision_revision: i64,
    account_id: String,
    character_id: Option<String>,
    kind: u8,
    reason_code: u16,
    reason_text: String,
    starts_at_ms: i64,
    ends_at_ms: Option<i64>,
    revoked: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoyaltyPageJson {
    schema: String,
    items: Vec<LoyaltyItemJson>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LoyaltyItemJson {
    account_id: String,
    spent_premium_days: i64,
    loyalty_points: i64,
    platform_revision: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameLockPageJson {
    schema: String,
    items: Vec<NameLockItemJson>,
    #[serde(deserialize_with = "Option::deserialize")]
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NameLockItemJson {
    character_id: String,
    sanction_stream_id: String,
    decision_revision: i64,
    state: String,
    reason_code: u16,
    // Present in every record: a lock that forgot its end must not become permanent.
    #[serde(deserialize_with = "Option::deserialize")]
    expires_at_ms: Option<i64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SecurityPageJson {
    schema: String,
    items: Vec<SecurityItemJson>,
    next_cursor: Option<String>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SecurityItemJson {
    revocation_id: String,
    account_id: String,
    native_security_generation: i64,
    cause: i16,
    effective_at_ms: i64,
}
fn uuid_v7(text: &str) -> Option<[u8; 16]> {
    let id = uuid(text)?;
    (id[6] >> 4 == 7 && id[8] & 0xc0 == 0x80).then_some(id)
}

/// Decode and check one page asked for with `limit`. Any record outside the export shape refuses
/// the whole page: nothing of it is projected and the cursor stays.
pub fn decode_page(stream: PlatformStream, raw: &[u8], limit: usize) -> Option<Page> {
    if raw.len() > MAX_PAGE_BYTES || !(1..=MAX_LIMIT).contains(&limit) {
        return None;
    }
    let (records, count, next_cursor) = match stream {
        PlatformStream::SecurityRevocations => {
            let page: SecurityPageJson = serde_json::from_slice(raw).ok()?;
            if page.schema != SECURITY_PAGE_SCHEMA
                || serde_json::to_vec(&page).ok()?.as_slice() != raw
                || page
                    .next_cursor
                    .as_deref()
                    .is_some_and(|cursor| security_revocation_cursor_position(cursor).is_none())
            {
                return None;
            }
            let count = page.items.len();
            if (count == 0) != page.next_cursor.is_none() {
                return None;
            }
            let items = page
                .items
                .into_iter()
                .map(|item| {
                    if item.native_security_generation <= 0
                        || item.effective_at_ms <= 0
                        || !(1..=4).contains(&item.cause)
                    {
                        return None;
                    }
                    Some(SecurityRevocation {
                        revocation_id: uuid_v7(&item.revocation_id)?,
                        account_id: uuid_v7(&item.account_id)?,
                        native_security_generation: item.native_security_generation,
                        cause: item.cause,
                        effective_at_ms: item.effective_at_ms,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            (
                StreamPage::SecurityRevocations(items),
                count,
                page.next_cursor,
            )
        }
        PlatformStream::Sanctions => {
            let page: SanctionPageJson = serde_json::from_slice(raw).ok()?;
            if page.schema != SANCTION_PAGE_SCHEMA {
                return None;
            }
            let count = page.items.len();
            let items = page
                .items
                .into_iter()
                .map(sanction)
                .collect::<Option<Vec<_>>>()?;
            (StreamPage::Sanctions(items), count, page.next_cursor)
        }
        PlatformStream::Loyalty => {
            let page: LoyaltyPageJson = serde_json::from_slice(raw).ok()?;
            if page.schema != LOYALTY_PAGE_SCHEMA {
                return None;
            }
            let count = page.items.len();
            let items = page
                .items
                .into_iter()
                .map(loyalty)
                .collect::<Option<Vec<_>>>()?;
            (StreamPage::Loyalty(items), count, page.next_cursor)
        }
        PlatformStream::NameLocks => {
            let page: NameLockPageJson = serde_json::from_slice(raw).ok()?;
            if page.schema != NAME_LOCK_PAGE_SCHEMA {
                return None;
            }
            let count = page.items.len();
            let items = page
                .items
                .into_iter()
                .map(name_lock)
                .collect::<Option<Vec<_>>>()?;
            (StreamPage::NameLocks(items), count, page.next_cursor)
        }
    };
    if count > limit
        || (count > 0 && next_cursor.is_none())
        || next_cursor
            .as_deref()
            .is_some_and(|cursor| !valid_cursor(cursor))
    {
        return None;
    }
    Some(Page {
        records,
        next_cursor,
        full: count == limit,
    })
}

fn sanction(item: SanctionItemJson) -> Option<SanctionDecision> {
    let stream_id = uuid(&item.sanction_stream_id)?;
    if stream_id[6] >> 4 != 7 || stream_id[8] & 0xc0 != 0x80 || item.decision_revision <= 0 {
        return None;
    }
    // One shape rule set: the record must fit the client reply it will be shown in.
    let entry = wire::SanctionEntry {
        kind: wire::SanctionKind::from_code(item.kind)?,
        character_scope: item.character_id.is_some(),
        revoked: item.revoked,
        reason_code: item.reason_code,
        starts_at_ms: item.starts_at_ms,
        ends_at_ms: item.ends_at_ms,
        reason: item.reason_text,
    };
    let character_id = match item.character_id.as_deref() {
        Some(text) => Some(uuid(text)?),
        None => None,
    };
    wire::encode_reply(&wire::SanctionRecord {
        more: false,
        entries: vec![entry.clone()],
    })?;
    Some(SanctionDecision {
        sanction_stream_id: stream_id,
        decision_revision: item.decision_revision,
        account_id: uuid(&item.account_id)?,
        character_id,
        kind: i16::from(item.kind),
        reason_code: i32::from(entry.reason_code),
        reason_text: entry.reason,
        starts_at_ms: entry.starts_at_ms,
        ends_at_ms: entry.ends_at_ms,
        revoked: entry.revoked,
    })
}

fn loyalty(item: LoyaltyItemJson) -> Option<LoyaltySnapshot> {
    if !(0..=MAX_SPENT_PREMIUM_DAYS).contains(&item.spent_premium_days)
        || !(0..=MAX_LOYALTY_POINTS).contains(&item.loyalty_points)
        || item.platform_revision <= 0
    {
        return None;
    }
    Some(LoyaltySnapshot {
        account_id: uuid(&item.account_id)?,
        spent_premium_days: item.spent_premium_days,
        loyalty_points: item.loyalty_points,
        platform_revision: item.platform_revision,
    })
}

fn name_lock(item: NameLockItemJson) -> Option<NameLock> {
    if item.decision_revision <= 0 || item.expires_at_ms.is_some_and(|end| end <= 0) {
        return None;
    }
    Some(NameLock {
        sanction_stream_id: uuid_v7(&item.sanction_stream_id)?,
        character_id: uuid_v7(&item.character_id)?,
        decision_revision: item.decision_revision,
        active: match item.state.as_str() {
            "ACTIVE" => true,
            "LIFTED" => false,
            _ => return None,
        },
        reason_code: item.reason_code,
        expires_at_ms: item.expires_at_ms,
    })
}

/// A canonical lowercase hyphenated UUID.
fn uuid(text: &str) -> Option<[u8; 16]> {
    let bytes = text.as_bytes();
    if bytes.len() != 36 || [8, 13, 18, 23].iter().any(|&at| bytes[at] != b'-') {
        return None;
    }
    let digits: Vec<u8> = bytes.iter().copied().filter(|&b| b != b'-').collect();
    if digits.len() != 32 {
        return None;
    }
    let nibble = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let mut id = [0u8; 16];
    for (slot, pair) in id.iter_mut().zip(digits.as_chunks::<2>().0) {
        *slot = (nibble(pair[0])? << 4) | nibble(pair[1])?;
    }
    Some(id)
}

/// Platform's opaque cursor: 1..=256 printable ASCII bytes without spaces.
fn valid_cursor(cursor: &str) -> bool {
    (1..=MAX_CURSOR_BYTES).contains(&cursor.len()) && cursor.bytes().all(|b| b.is_ascii_graphic())
}

/// Whether `value` of `var` turns its stream on.
pub fn enabled(
    var: &'static str,
    value: Option<std::ffi::OsString>,
) -> Result<bool, ClientConfigError> {
    let Some(value) = value else {
        return Ok(false);
    };
    match value.to_str() {
        Some("false") => Ok(false),
        Some("true") => Ok(true),
        _ => Err(ClientConfigError::Invalid(var)),
    }
}

/// Identity paths for active Platform peers. Each client validates its own activation
/// settings and required inputs when it starts. Premium has no separate activation flag.
pub fn enabled_identity_paths(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> impl Iterator<Item = (&'static str, std::ffi::OsString)> {
    use crate::premium::scroll_grants;
    use enforcement::transport::{READER_IDENTITY_VAR, RESULTS_IDENTITY_VAR};
    use profile_b::transport::{
        AUTHORITY_ENABLED_VAR, AUTHORITY_IDENTITY_VAR, CHANGES_ENABLED_VAR, CHANGES_IDENTITY_VAR,
    };
    [
        (Some(SANCTIONS_ENABLED_VAR), SANCTION_IDENTITY_VAR),
        (Some(LOYALTY_ENABLED_VAR), LOYALTY_IDENTITY_VAR),
        (
            Some(SECURITY_REVOCATIONS_ENABLED_VAR),
            SECURITY_REVOCATION_IDENTITY_VAR,
        ),
        (Some(NAME_LOCKS_ENABLED_VAR), NAME_LOCK_IDENTITY_VAR),
        (None, IDENTITY_VAR),
        (Some(enforcement::ENABLED_VAR), READER_IDENTITY_VAR),
        (Some(enforcement::ENABLED_VAR), RESULTS_IDENTITY_VAR),
        (Some(ip_ban::ENABLED_VAR), ip_ban::READER_IDENTITY_VAR),
        (Some(ip_ban::ENABLED_VAR), ip_ban::RESULTS_IDENTITY_VAR),
        (Some(AUTHORITY_ENABLED_VAR), AUTHORITY_IDENTITY_VAR),
        (Some(CHANGES_ENABLED_VAR), CHANGES_IDENTITY_VAR),
        (
            Some(scroll_grants::ENABLED_VAR),
            scroll_grants::CLIENT_IDENTITY_VAR,
        ),
    ]
    .into_iter()
    .filter_map(move |(flag, key)| {
        if flag.is_some_and(|flag| !enabled(flag, lookup(flag)).unwrap_or(false)) {
            return None;
        }
        lookup(key).map(|path| (key, path))
    })
}

/// The base64 body of the first certificate (the leaf) of a PEM identity, whitespace removed.
fn leaf_certificate(pem: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(pem).ok()?;
    let (_, rest) = text.split_once("-----BEGIN CERTIFICATE-----")?;
    let (body, _) = rest.split_once("-----END CERTIFICATE-----")?;
    let body: String = body.chars().filter(|c| !c.is_whitespace()).collect();
    (!body.is_empty()).then_some(body)
}

/// Every enabled stream's identity must carry a certificate that no other Platform client of
/// this node presents: not the Premium identity and not the other stream's. Platform answers a
/// repeated identity with 503, so a shared one is refused here instead.
pub fn check_identities(
    identities: &[(&'static str, &[u8])],
    premium_identity: Option<&[u8]>,
) -> Result<(), ClientConfigError> {
    check_identity_leaves(
        identities,
        premium_identity.and_then(leaf_certificate).as_deref(),
    )
}

fn check_identity_leaves(
    identities: &[(&'static str, &[u8])],
    premium_leaf: Option<&str>,
) -> Result<(), ClientConfigError> {
    let mut seen = Vec::new();
    for &(var, pem) in identities {
        let leaf = leaf_certificate(pem).ok_or(ClientConfigError::Invalid(var))?;
        if premium_leaf == Some(leaf.as_str()) || seen.contains(&leaf) {
            return Err(ClientConfigError::Invalid(var));
        }
        seen.push(leaf);
    }
    Ok(())
}

/// Prepare the optional Premium client and retain only its public certificate for separation.
pub fn prepare_premium_snapshot(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Result<Option<(crate::premium::client::PremiumSnapshotClient, String)>, ClientConfigError> {
    use crate::premium::client::PremiumSnapshotClient;
    let Some(config) = PremiumClientConfig::from_vars(
        lookup(URL_VAR),
        lookup(IDENTITY_VAR),
        lookup(PLATFORM_CA_VAR),
    )?
    else {
        return Ok(None);
    };
    let client = PremiumSnapshotClient::new(&config)?;
    let leaf =
        leaf_certificate(&config.identity_pem).ok_or(ClientConfigError::Invalid(IDENTITY_VAR))?;
    Ok(Some((client, leaf)))
}

/// One stream's puller.
#[derive(Debug, Clone)]
pub struct StreamPuller {
    stream: PlatformStream,
    http: reqwest::Client,
    endpoint: reqwest::Url,
    identity: (&'static str, CertificateDer<'static>),
}

impl StreamPuller {
    /// `config` carries this stream's own identity; `identity_var` names it in errors.
    pub fn new(
        config: &PremiumClientConfig,
        stream: PlatformStream,
        identity_var: &'static str,
    ) -> Result<Self, ClientConfigError> {
        let rename = |ClientConfigError::Invalid(var)| {
            ClientConfigError::Invalid(match var {
                URL_VAR => STREAMS_URL_VAR,
                PLATFORM_CA_VAR => STREAMS_PLATFORM_CA_VAR,
                _ => identity_var,
            })
        };
        let (http, origin) = platform_http(config).map_err(rename)?;
        let path = match stream {
            PlatformStream::Sanctions => SANCTION_STREAM_PATH,
            PlatformStream::Loyalty => LOYALTY_STREAM_PATH,
            PlatformStream::SecurityRevocations => SECURITY_REVOCATION_STREAM_PATH,
            PlatformStream::NameLocks => NAME_LOCK_STREAM_PATH,
        };
        let endpoint = origin
            .join(path)
            .map_err(|_| ClientConfigError::Invalid(STREAMS_URL_VAR))?;
        let identity = (
            identity_var,
            CertificateDer::from_pem_slice(&config.identity_pem)
                .map_err(|_| ClientConfigError::Invalid(identity_var))?,
        );
        Ok(Self {
            stream,
            http,
            endpoint,
            identity,
        })
    }

    /// The public leaf from the PEM already used to prepare this stream's client.
    pub fn prepared_identity(&self) -> (&'static str, &CertificateDer<'static>) {
        (self.identity.0, &self.identity.1)
    }

    /// The pullers the environment enables; none when all variables are unset or `false`.
    /// An enabled stream without its own valid identity, or with one another Platform client
    /// of this node presents, is a configuration error and starts no puller.
    pub fn from_env() -> Result<Vec<Self>, ClientConfigError> {
        Self::from_lookup(|key| std::env::var_os(key))
    }
    pub fn from_lookup(
        lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
    ) -> Result<Vec<Self>, ClientConfigError> {
        Self::load(
            &lookup,
            None,
            |_| Ok(()),
            || match lookup(IDENTITY_VAR) {
                Some(path) => crate::premium::client::read_platform_pem(
                    Some(path),
                    IDENTITY_VAR,
                    oteryn_gameplay_node_files::secure_file::FileClass::Secret,
                )
                .map(|pem| leaf_certificate(&pem)),
                None => Ok(None),
            },
        )
    }

    /// Keep mandatory security streams independent of unusable Loyalty configuration.
    /// A valid Loyalty client still participates in all configured identity checks.
    pub fn from_startup_lookup(
        lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
        loyalty_unavailable: impl Fn(ClientConfigError),
        premium_leaf: Option<&str>,
    ) -> Result<Vec<Self>, ClientConfigError> {
        Self::from_startup_lookup_with_native(lookup, loyalty_unavailable, premium_leaf, |_| Ok(()))
    }

    /// Check other prepared clients before evaluating the stream and Premium identity pairs.
    pub fn from_startup_lookup_with_native(
        lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
        loyalty_unavailable: impl Fn(ClientConfigError),
        premium_leaf: Option<&str>,
        check_native: impl FnOnce(&[Self]) -> Result<(), ClientConfigError>,
    ) -> Result<Vec<Self>, ClientConfigError> {
        Self::load(lookup, Some(&loyalty_unavailable), check_native, || {
            Ok(premium_leaf)
        })
    }

    fn load<P: AsRef<str>>(
        lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
        loyalty_unavailable: Option<&dyn Fn(ClientConfigError)>,
        check_native: impl FnOnce(&[Self]) -> Result<(), ClientConfigError>,
        premium_leaf: impl FnOnce() -> Result<Option<P>, ClientConfigError>,
    ) -> Result<Vec<Self>, ClientConfigError> {
        let mut streams = Vec::new();
        for (stream, enable_var, identity_var) in [
            (
                PlatformStream::Sanctions,
                SANCTIONS_ENABLED_VAR,
                SANCTION_IDENTITY_VAR,
            ),
            (
                PlatformStream::SecurityRevocations,
                SECURITY_REVOCATIONS_ENABLED_VAR,
                SECURITY_REVOCATION_IDENTITY_VAR,
            ),
            (
                PlatformStream::NameLocks,
                NAME_LOCKS_ENABLED_VAR,
                NAME_LOCK_IDENTITY_VAR,
            ),
            (
                PlatformStream::Loyalty,
                LOYALTY_ENABLED_VAR,
                LOYALTY_IDENTITY_VAR,
            ),
        ] {
            match enabled(enable_var, lookup(enable_var)) {
                Ok(true) => streams.push((stream, identity_var)),
                Ok(false) => {}
                Err(error)
                    if stream == PlatformStream::Loyalty
                        && let Some(unavailable) = loyalty_unavailable =>
                {
                    unavailable(error);
                }
                Err(error) => return Err(error),
            }
        }
        if streams.is_empty() {
            return Ok(Vec::new());
        }
        let read = |var: &'static str| {
            crate::premium::client::read_platform_pem(
                lookup(var),
                var,
                oteryn_gameplay_node_files::secure_file::FileClass::Secret,
            )
        };
        let origin = lookup(STREAMS_URL_VAR)
            .and_then(|v| v.into_string().ok())
            .ok_or(ClientConfigError::Invalid(STREAMS_URL_VAR))?;
        let platform_ca_pem = crate::premium::client::read_platform_pem(
            lookup(STREAMS_PLATFORM_CA_VAR),
            STREAMS_PLATFORM_CA_VAR,
            oteryn_gameplay_node_files::secure_file::FileClass::Trusted,
        )?;
        let premium_leaf = premium_leaf()?;
        let mut identities = Vec::new();
        let mut pullers = Vec::new();
        for (stream, var) in streams {
            let prepare = || {
                let config = PremiumClientConfig {
                    origin: origin.clone(),
                    identity_pem: read(var)?,
                    platform_ca_pem: platform_ca_pem.clone(),
                };
                let puller = Self::new(&config, stream, var)?;
                Ok((config.identity_pem, puller))
            };
            match prepare() {
                Ok((identity, puller)) => {
                    identities.push((var, identity));
                    pullers.push(puller);
                }
                Err(error)
                    if stream == PlatformStream::Loyalty
                        && let Some(unavailable) = loyalty_unavailable =>
                {
                    unavailable(error);
                }
                Err(error) => return Err(error),
            }
        }
        check_native(&pullers)?;
        check_identity_leaves(
            &identities
                .iter()
                .map(|(var, pem)| (*var, pem.as_slice()))
                .collect::<Vec<_>>(),
            premium_leaf.as_ref().map(AsRef::as_ref),
        )?;
        Ok(pullers)
    }

    fn name(&self) -> &'static str {
        match self.stream {
            PlatformStream::Sanctions => "sanctions",
            PlatformStream::Loyalty => "loyalty",
            PlatformStream::SecurityRevocations => "security_revocations",
            PlatformStream::NameLocks => "name_locks",
        }
    }
}

/// Why one pull did not advance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    NotIssued,
    CursorRead,
    RequestEncode,
    Pull(PullFailure),
    Malformed,
    ApplyRejected,
    Conflict,
    IssuedUnknown,
    /// Platform's page does not end where its record count requires.
    PositionGap(SecurityRevocationGap),
    /// Platform no longer returns the committed record at this cursor position.
    CounterRewound(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    More,
    Wait,
}

async fn pull_page(
    puller: &StreamPuller,
    after: Option<&str>,
    limit: usize,
) -> Result<Page, Failure> {
    let body = request_body(puller.stream, after, limit).ok_or(Failure::RequestEncode)?;
    let raw = tokio::time::timeout(
        PULL_TIMEOUT,
        post_json(&puller.http, &puller.endpoint, body, MAX_PAGE_BYTES),
    )
    .await
    .unwrap_or(Err(PullFailure::Timeout))
    .map_err(Failure::Pull)?;
    decode_page(puller.stream, &raw, limit).ok_or(Failure::Malformed)
}

/// The cursor just before `position`; `None` is the null origin.
fn cursor_before(position: i64) -> Option<String> {
    (position > 1).then(|| format!("v1:{}", position - 1))
}

/// The record at `position`, from the one-record page read after [`cursor_before`] it.
fn record_at(position: i64, page: Page) -> Option<SecurityRevocation> {
    let StreamPage::SecurityRevocations(mut items) = page.records else {
        return None;
    };
    let end = security_revocation_cursor_position(page.next_cursor.as_deref()?)?;
    (end == position && items.len() == 1)
        .then(|| items.pop())
        .flatten()
}

/// A restored Platform backup rewinds the position counter. Reads after the Game cursor then look
/// caught up, and later records reuse positions Game has already passed. Platform keeps its whole
/// journal, so it must still return the committed record at the cursor.
async fn check_checkpoint(
    root: &DurabilityRoot,
    puller: &StreamPuller,
    cursor: &str,
) -> Result<(), Failure> {
    let position = security_revocation_cursor_position(cursor).ok_or(Failure::RequestEncode)?;
    let page = pull_page(puller, cursor_before(position).as_deref(), 1).await?;
    let record = record_at(position, page).ok_or(Failure::CounterRewound(position))?;
    if root
        .security_revocation_receipted(record)
        .await
        .map_err(|_| Failure::CursorRead)?
    {
        Ok(())
    } else {
        Err(Failure::CounterRewound(position))
    }
}

/// `checked` holds only while full or nonempty pages follow each other without a wait. After a wait
/// or a failure the checkpoint is checked first, so the committed page is the last thing read from
/// Platform and its commit time never runs ahead of older evidence.
async fn pull_once(
    root: &DurabilityRoot,
    puller: &StreamPuller,
    event: fn(&str),
    checked: bool,
) -> Result<Step, Failure> {
    let after = root
        .platform_stream_cursor(puller.stream)
        .await
        .map_err(|_| Failure::CursorRead)?;
    if puller.stream == PlatformStream::SecurityRevocations
        && let Some(cursor) = after.as_deref()
        && !checked
    {
        check_checkpoint(root, puller, cursor).await?;
    }
    let page = match pull_page(puller, after.as_deref(), PAGE_LIMIT).await {
        // Platform was restored and does not know this cursor: read every lock again.
        Err(Failure::Pull(PullFailure::Status { status: 410, .. }))
            if puller.stream == PlatformStream::NameLocks
                && let Some(cursor) = &after =>
        {
            root.restart_name_lock_stream(cursor.clone())
                .await
                .map_err(classify_apply_failure)?;
            return Ok(Step::More);
        }
        page => page?,
    };
    match root
        .apply_platform_stream_page(after, page.records, page.next_cursor)
        .await
        .map_err(classify_apply_failure)?
    {
        PageOutcome::Advanced(counts) => {
            if counts != PageCounts::default() {
                event(&format!(
                    "event=platform_stream_page stream={} applied={} replayed={} stale={} skipped={}",
                    puller.name(),
                    counts.applied,
                    counts.replayed,
                    counts.stale,
                    counts.skipped
                ));
            }
            Ok(if page.full { Step::More } else { Step::Wait })
        }
        PageOutcome::NameLocksCommitted { counts, conflicts } => {
            if counts != PageCounts::default() || conflicts > 0 {
                event(&format!(
                    "event=platform_stream_page stream={} applied={} replayed={} stale={} conflicts={conflicts}",
                    puller.name(),
                    counts.applied,
                    counts.replayed,
                    counts.stale,
                ));
            }
            Ok(if page.full { Step::More } else { Step::Wait })
        }
        PageOutcome::SecurityRevocationsCommitted(ack) => {
            oteryn_error_codes::emit(
                "oteryn-game-server",
                &oteryn_error_codes::Line::new(
                    oteryn_error_codes::Level::Info,
                    "social",
                    "security_revocation_stream_page",
                )
                .field("result", oteryn_error_codes::FieldValue::Token("applied")),
            );
            oteryn_error_codes::emit("oteryn-game-server", &revocation_ack_line(&ack));
            // The byte budget can shorten a nonempty page. Only empty proves catch-up.
            Ok(if ack.caught_up() {
                Step::Wait
            } else {
                Step::More
            })
        }
        PageOutcome::SecurityRevocationConflict => Err(Failure::Conflict),
        PageOutcome::SecurityRevocationNotIssued => Err(Failure::NotIssued),
        PageOutcome::InvalidSecurityRevocationPage => Err(Failure::Malformed),
        PageOutcome::SecurityRevocationGap(gap) => Err(Failure::PositionGap(gap)),
        PageOutcome::Superseded => Ok(Step::Wait),
    }
}

fn classify_apply_failure(error: DurabilityError) -> Failure {
    match error {
        DurabilityError::Unavailable
        | DurabilityError::RootNotReady
        | DurabilityError::HolderBusy(_) => Failure::NotIssued,
        DurabilityError::CommitOutcomeUnknown | DurabilityError::RootTaskFailed => {
            Failure::IssuedUnknown
        }
        _ => Failure::ApplyRejected,
    }
}

fn revocation_ack_line(ack: &SecurityRevocationAck) -> oteryn_error_codes::Line<'_> {
    use oteryn_error_codes::{FieldValue, Level, Line};

    Line::new(Level::Info, "social", "security_revocation_stream_ack")
        .field(
            "result",
            FieldValue::Token(if ack.caught_up() {
                "caught_up"
            } else {
                "committed"
            }),
        )
        .field(
            "cursor",
            FieldValue::Token(ack.cursor.as_deref().unwrap_or("none")),
        )
        .field("page", FieldValue::U64(ack.page as u64))
        .field("read_at_ms", FieldValue::U64(ack.read_at_ms as u64))
        .field("applied", FieldValue::U64(ack.applied as u64))
        .field("replayed", FieldValue::U64(ack.replayed as u64))
        .field(
            "lag_ms",
            ack.lag_ms()
                .map_or(FieldValue::Token("none"), |ms| FieldValue::U64(ms as u64)),
        )
}

fn revocation_failure_line(failure: Failure) -> oteryn_error_codes::Line<'static> {
    use oteryn_error_codes::{FieldValue, Level, Line};

    let position = |position: i64| FieldValue::U64(position.unsigned_abs());
    let result = match failure {
        Failure::PositionGap(gap) => {
            return Line::new(Level::Error, "social", "security_revocation_stream_halted")
                .field("result", FieldValue::Token("position_gap"))
                .field("after", position(gap.after))
                .field("expected", position(gap.expected))
                .field("received", position(gap.received));
        }
        Failure::CounterRewound(after) => {
            return Line::new(Level::Error, "social", "security_revocation_stream_halted")
                .field("result", FieldValue::Token("counter_rewound"))
                .field("after", position(after));
        }
        Failure::NotIssued => "not_issued",
        Failure::RequestEncode => "request_encode",
        Failure::CursorRead | Failure::Pull(_) => "read_failed",
        Failure::Malformed => "invalid_page",
        Failure::ApplyRejected => "apply_rejected",
        Failure::Conflict => "idempotency_conflict",
        Failure::IssuedUnknown => "issued_unknown",
    };
    Line::new(Level::Warn, "social", "security_revocation_stream_failed")
        .field("result", FieldValue::Token(result))
}

async fn run(
    root: DurabilityRoot,
    puller: StreamPuller,
    event: fn(&str),
    heartbeat: oteryn_task_supervisor::Heartbeat,
) {
    let mut attempt = 0u32;
    let mut checked = false;
    loop {
        heartbeat.beat();
        let pulled = pull_once(&root, &puller, event, checked).await;
        checked = pulled == Ok(Step::More);
        let delay = match pulled {
            Ok(Step::More) => {
                attempt = 0;
                Duration::ZERO
            }
            Ok(Step::Wait) => {
                attempt = 0;
                if puller.stream == PlatformStream::SecurityRevocations {
                    Duration::from_secs(5)
                } else {
                    IDLE_POLL
                }
            }
            Err(failure) => {
                if puller.stream == PlatformStream::SecurityRevocations {
                    oteryn_error_codes::emit(
                        "oteryn-game-server",
                        &revocation_failure_line(failure),
                    );
                } else {
                    event(&format!(
                        "event=platform_stream_failed stream={} reason={failure:?}",
                        puller.name()
                    ));
                }
                let retry_after = match failure {
                    Failure::Pull(pull) => pull.retry_after(),
                    _ => None,
                };
                let delay = crate::premium::refresh::after_failure(
                    attempt,
                    retry_after,
                    crate::premium::refresh::jitter(),
                );
                attempt = attempt.saturating_add(1);
                delay
            }
        };
        let _idle = heartbeat.expected_idle();
        tokio::time::sleep(delay).await;
    }
}

/// The running pullers of one node. Dropping it (node shutdown) aborts every task.
#[derive(Default)]
pub struct PlatformStreams(Vec<tokio::task::JoinHandle<()>>);

impl PlatformStreams {
    /// Start one task per puller; must run inside the Tokio runtime.
    pub fn spawn(root: &DurabilityRoot, pullers: Vec<StreamPuller>, event: fn(&str)) -> Self {
        Self(
            pullers
                .into_iter()
                .map(|puller| {
                    let root = root.clone();
                    let name = match puller.stream {
                        PlatformStream::Sanctions => "platform_sanction_stream",
                        PlatformStream::Loyalty => "platform_loyalty_stream",
                        PlatformStream::SecurityRevocations => {
                            "platform_security_revocation_stream"
                        }
                        PlatformStream::NameLocks => "platform_name_lock_stream",
                    };
                    oteryn_task_supervisor::spawn_supervised_with_heartbeat(
                        name,
                        None,
                        move |heartbeat| run(root, puller, event, heartbeat),
                    )
                })
                .collect(),
        )
    }
}

impl Drop for PlatformStreams {
    fn drop(&mut self) {
        for task in &self.0 {
            task.abort();
        }
    }
}

#[cfg(test)]
#[path = "platform_streams/tests.rs"]
mod tests;
