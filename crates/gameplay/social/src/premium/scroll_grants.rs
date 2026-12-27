//! Premium scroll requests to Platform (`docs/contracts/OTERYN_GAME_PREMIUM_SCROLL_GRANT_V1.md`):
//! the wire, the switch and the mutual-TLS client. The outbox and its answers are durable in
//! [`crate::durability::item_use::premium_scroll`]; the composition root runs the publisher.

use super::client::{
    ClientConfigError, PLATFORM_CA_VAR, PULL_TIMEOUT, PremiumClientConfig, PullFailure, URL_VAR,
    platform_http, post_json, read_platform_pem,
};
use super::snapshot::canonical_uuid;
use crate::durability::item_use::premium_scroll::{PREMIUM_SCROLL_ANSWER_MAX, PremiumScrollGrant};
use crate::platform_streams::{
    self, STREAMS_PLATFORM_CA_VAR, STREAMS_URL_VAR, check_identities, enabled,
    enabled_identity_paths,
};
use oteryn_gameplay_node_files::secure_file::FileClass;
use rustls::pki_types::{CertificateDer, pem::PemObject};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::future::Future;

/// `true` sends the requests and lets scrolls be used; unset or `false` is off.
pub const ENABLED_VAR: &str = "OTERYN_PLATFORM_PREMIUM_SCROLL_GRANTS_ENABLED";
/// The publisher's own client identity: a PEM file with its certificate chain and private key.
pub const CLIENT_IDENTITY_VAR: &str = "OTERYN_PLATFORM_PREMIUM_SCROLL_GRANTS_CLIENT_IDENTITY_PEM";
pub const GRANT_PATH: &str = "/internal/v1/products-entitlements/premium-scroll-grants";
pub const REQUEST_SCHEMA: &str = "oteryn.premium_scroll_grant_request.v1";
pub const ANSWER_SCHEMA: &str = "oteryn.premium_scroll_grant_answer.v1";

/// Platform's stored decision of one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Granted,
    Refused,
}

/// The request body. The same grant has the same bytes on every attempt.
pub fn request_body(grant: &PremiumScrollGrant) -> Option<Vec<u8>> {
    #[derive(Serialize)]
    struct Request {
        schema: &'static str,
        receipt_id: String,
        account_id: String,
        character_id: String,
        world_id: String,
        item_instance_id: String,
        days: u16,
    }
    serde_json::to_vec(&Request {
        schema: REQUEST_SCHEMA,
        receipt_id: canonical_uuid(grant.receipt),
        account_id: canonical_uuid(grant.account),
        character_id: canonical_uuid(grant.character),
        world_id: canonical_uuid(grant.world),
        item_instance_id: canonical_uuid(grant.item),
        days: grant.days,
    })
    .ok()
}

/// The decision of a complete answer to `receipt`. Anything else is no decision, and the request
/// is sent again.
pub fn decode_answer(receipt: [u8; 16], body: &[u8]) -> Option<Decision> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Answer {
        schema: String,
        receipt_id: String,
        result: String,
        // Present in every answer: null, or why Platform refused.
        #[serde(deserialize_with = "Option::deserialize")]
        reason: Option<String>,
    }
    if body.len() > PREMIUM_SCROLL_ANSWER_MAX {
        return None;
    }
    let answer: Answer = serde_json::from_slice(body).ok()?;
    if answer.schema != ANSWER_SCHEMA || answer.receipt_id != canonical_uuid(receipt) {
        return None;
    }
    match (answer.result.as_str(), answer.reason.as_deref()) {
        ("GRANTED", None) => Some(Decision::Granted),
        ("REFUSED", Some("LIMIT_REACHED" | "ACCOUNT_NOT_ELIGIBLE")) => Some(Decision::Refused),
        _ => None,
    }
}

/// Where a request goes: Platform, or a test's stand-in.
pub trait Peer: Send + Sync {
    fn send(&self, body: Vec<u8>) -> impl Future<Output = Result<Vec<u8>, PullFailure>> + Send;
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    endpoint: reqwest::Url,
    leaf: CertificateDer<'static>,
}

/// A test target mounts this module beside the library, where these are two types.
fn named(
    platform_streams::ClientConfigError::Invalid(var): platform_streams::ClientConfigError,
) -> ClientConfigError {
    ClientConfigError::Invalid(var)
}

impl Client {
    /// `None` while the switch is off. A partial configuration is an error, never silently off.
    pub fn from_lookup(
        lookup: impl Fn(&str) -> Option<OsString>,
    ) -> Result<Option<Self>, ClientConfigError> {
        if !enabled(ENABLED_VAR, lookup(ENABLED_VAR)).map_err(named)? {
            return Ok(None);
        }
        let mut identities = Vec::new();
        for (var, path) in
            enabled_identity_paths(&lookup).filter(|(var, _)| *var != CLIENT_IDENTITY_VAR)
        {
            identities.push((var, read_platform_pem(Some(path), var, FileClass::Secret)?));
        }
        let identity_pem = read_platform_pem(
            lookup(CLIENT_IDENTITY_VAR),
            CLIENT_IDENTITY_VAR,
            FileClass::Secret,
        )?;
        identities.push((CLIENT_IDENTITY_VAR, identity_pem.clone()));
        check_identities(
            &identities
                .iter()
                .map(|(var, pem)| (*var, pem.as_slice()))
                .collect::<Vec<_>>(),
            None,
        )
        .map_err(named)?;
        let leaf = CertificateDer::from_pem_slice(&identity_pem)
            .map_err(|_| ClientConfigError::Invalid(CLIENT_IDENTITY_VAR))?;
        let origin = lookup(STREAMS_URL_VAR)
            .and_then(|value| value.into_string().ok())
            .ok_or(ClientConfigError::Invalid(STREAMS_URL_VAR))?;
        let platform_ca_pem = read_platform_pem(
            lookup(STREAMS_PLATFORM_CA_VAR),
            STREAMS_PLATFORM_CA_VAR,
            FileClass::Trusted,
        )?;
        let (http, origin) = platform_http(&PremiumClientConfig {
            origin,
            identity_pem,
            platform_ca_pem,
        })
        .map_err(|ClientConfigError::Invalid(var)| {
            ClientConfigError::Invalid(match var {
                URL_VAR => STREAMS_URL_VAR,
                PLATFORM_CA_VAR => STREAMS_PLATFORM_CA_VAR,
                _ => CLIENT_IDENTITY_VAR,
            })
        })?;
        let endpoint = origin
            .join(GRANT_PATH)
            .map_err(|_| ClientConfigError::Invalid(STREAMS_URL_VAR))?;
        Ok(Some(Self {
            http,
            endpoint,
            leaf,
        }))
    }

    /// The node's other Platform clients must not present this identity.
    pub fn check_other_identities(
        &self,
        others: &[(&'static str, Vec<u8>)],
    ) -> Result<(), ClientConfigError> {
        for (key, pem) in others {
            let other =
                CertificateDer::from_pem_slice(pem).map_err(|_| ClientConfigError::Invalid(key))?;
            if other == self.leaf {
                return Err(ClientConfigError::Invalid(CLIENT_IDENTITY_VAR));
            }
        }
        Ok(())
    }
}

impl Peer for Client {
    async fn send(&self, body: Vec<u8>) -> Result<Vec<u8>, PullFailure> {
        let exchange = post_json(&self.http, &self.endpoint, body, PREMIUM_SCROLL_ANSWER_MAX);
        tokio::time::timeout(PULL_TIMEOUT, exchange)
            .await
            .unwrap_or(Err(PullFailure::Timeout))
    }
}

/// A request that a person has to look at; it stays pending.
pub fn alarm(reason: &'static str) {
    oteryn_error_codes::emit(
        "oteryn-game-server",
        &oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "social",
            "premium_scroll_grant_alarm",
        )
        .field("reason", oteryn_error_codes::FieldValue::Token(reason)),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn fixture(name: &str) -> std::io::Result<Vec<u8>> {
        std::fs::read(format!(
            "{}/../../../docs/contracts/fixtures/premium-scroll-grant-v1/{name}.json",
            env!("CARGO_MANIFEST_DIR")
        ))
    }

    fn id(last: u8) -> [u8; 16] {
        let mut id = [0x01, 0x9b, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 0];
        id[15] = last;
        id
    }

    fn grant() -> PremiumScrollGrant {
        PremiumScrollGrant {
            receipt: id(1),
            account: id(2),
            character: id(3),
            world: id(4),
            item: id(5),
            days: 30,
        }
    }

    #[test]
    fn the_encoder_produces_the_request_fixture() -> TestResult {
        assert_eq!(request_body(&grant()), Some(fixture("request")?));
        Ok(())
    }

    #[test]
    fn only_a_complete_answer_to_this_request_is_a_decision() -> TestResult {
        let granted = fixture("granted")?;
        let refused = fixture("refused")?;
        assert_eq!(decode_answer(id(1), &granted), Some(Decision::Granted));
        assert_eq!(decode_answer(id(1), &refused), Some(Decision::Refused));
        assert_eq!(decode_answer(id(9), &granted), None);
        let refused = String::from_utf8(refused)?;
        for undecided in [
            refused.replace("REFUSED", "PENDING"),
            refused.replace("LIMIT_REACHED", "TRY_LATER"),
            refused.replace("REFUSED", "GRANTED"),
            refused.replace(",\"reason\":\"LIMIT_REACHED\"", ""),
            refused.replace("answer.v1", "answer.v2"),
            refused.replace("\"result\"", "\"extra\":1,\"result\""),
        ] {
            assert_eq!(decode_answer(id(1), undecided.as_bytes()), None);
        }
        let mut long = granted;
        long.resize(PREMIUM_SCROLL_ANSWER_MAX + 1, b' ');
        assert_eq!(decode_answer(id(1), &long), None);
        Ok(())
    }

    #[test]
    fn the_switch_is_off_until_it_is_exactly_true_and_complete() {
        assert!(matches!(Client::from_lookup(|_| None), Ok(None)));
        for (value, var) in [("yes", ENABLED_VAR), ("true", CLIENT_IDENTITY_VAR)] {
            assert!(matches!(
                Client::from_lookup(|key| (key == ENABLED_VAR).then(|| OsString::from(value))),
                Err(ClientConfigError::Invalid(key)) if key == var
            ));
        }
    }
}
