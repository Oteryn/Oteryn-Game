//! Contract v1 transport and wire format for the recovery locator producer.
use super::{
    CONNECT_DEADLINE_MS, EXCHANGE_DEADLINE_MS, HANDSHAKE_DEADLINE_MS, SourceError,
    descriptor::{Operation, ProducerDescriptor},
    http1_mtls::{BoundedHandshakeIo, read_response_bounded},
    runtime_status::{canonical_uuid, purpose_descriptor},
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use tokio::{io::AsyncWriteExt, net::TcpStream};

pub const PURPOSE: &str = "recovery-locator";
pub const PATH: &str = "/internal/v1/game-auth/native-recovery-locators";
pub const OPERATION: &str = "ReportRecoveryLocatorV1";
pub const REPORT_BYTES: usize = 1024;
const RESPONSE_BYTES: usize = 256;
pub const MAX_COUNTER: i64 = 9_007_199_254_740_991;

pub struct RecoveryLocatorDescriptor(ProducerDescriptor);

impl RecoveryLocatorDescriptor {
    pub fn new(
        endpoint: (String, u16),
        peer_name: String,
        roots: Vec<CertificateDer<'static>>,
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
        other_purposes: &[&[CertificateDer<'static>]],
    ) -> Result<Self, SourceError> {
        purpose_descriptor(
            PURPOSE,
            endpoint,
            peer_name,
            roots,
            chain,
            key,
            other_purposes,
        )
        .map(Self)
    }

    /// The single reporter holds the mutable descriptor through each exchange.
    pub async fn send(&mut self, locator: &Locator<'_>) -> Result<Delivery, SourceError> {
        let body = encode(locator)?;
        let descriptor = &self.0;
        let operation = Operation::ReportRecoveryLocatorV1;
        tokio::time::timeout(Duration::from_millis(EXCHANGE_DEADLINE_MS), async {
            let tcp = tokio::time::timeout(
                Duration::from_millis(CONNECT_DEADLINE_MS),
                TcpStream::connect(descriptor.connect_addr),
            )
            .await
            .map_err(|_| SourceError::Unavailable)??;
            let connector = tokio_rustls::TlsConnector::from(descriptor.tls.clone());
            let mut tls = tokio::time::timeout(
                Duration::from_millis(HANDSHAKE_DEADLINE_MS),
                connector.connect(descriptor.server_name.clone(), BoundedHandshakeIo::new(tcp)),
            )
            .await
            .map_err(|_| SourceError::Unavailable)??;
            tls.get_mut().0.finish_handshake();
            let request = format!(
                "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                operation.path(), descriptor.host_header, body.len(),
            );
            tls.write_all(request.as_bytes()).await?;
            let (status, raw) =
                read_response_bounded(&mut tls, false, RESPONSE_BYTES, false, &[200]).await?;
            Ok(classify_response(status, &raw))
        })
        .await
        .map_err(|_| SourceError::Unavailable)?
    }
}

#[derive(Serialize)]
pub struct Locator<'a> {
    pub source_authority: &'a str,
    pub assignment_epoch: i64,
    pub scope_ownership_generation: u64,
    pub world_id: &'a str,
    pub channel_id: &'a str,
    pub account_id: &'a str,
    pub character_id: &'a str,
    pub present: bool,
    pub locator_revision: i64,
    /// UTC, whole seconds, from the placement transaction.
    pub committed_at: &'a str,
}

#[derive(Serialize)]
struct Wire<'a> {
    contract_version: u8,
    operation: &'static str,
    #[serde(flatten)]
    locator: &'a Locator<'a>,
}

pub fn encode(locator: &Locator<'_>) -> Result<String, SourceError> {
    let counters = [locator.assignment_epoch, locator.locator_revision];
    let ids = [
        locator.world_id,
        locator.channel_id,
        locator.account_id,
        locator.character_id,
    ];
    if !(1..=MAX_COUNTER as u64).contains(&locator.scope_ownership_generation)
        || !counters.into_iter().all(|n| (1..=MAX_COUNTER).contains(&n))
        || !ids.into_iter().all(|id| canonical_uuid(id, Some(b'7')))
    {
        return Err(SourceError::InvalidInput);
    }
    let body = serde_json::to_string(&Wire {
        contract_version: 1,
        operation: OPERATION,
        locator,
    })
    .map_err(|_| SourceError::InvalidInput)?;
    if body.len() > REPORT_BYTES {
        return Err(SourceError::CapacityExceeded);
    }
    Ok(body)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Acknowledgement {
    Accepted,
    Superseded,
    Duplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Acknowledged(Acknowledgement),
    Malformed,
    Unauthorized,
    Conflict,
    RateLimited,
    Unavailable,
    InvalidResponse,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ack {
    contract_version: u8,
    result: String,
}

pub fn classify_response(status: u16, body: &[u8]) -> Delivery {
    match status {
        200 if body.len() <= RESPONSE_BYTES
            && body.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{') =>
        {
            match serde_json::from_slice::<Ack>(body) {
                Ok(Ack {
                    contract_version: 1,
                    result,
                }) => match result.as_str() {
                    "accepted" => Delivery::Acknowledged(Acknowledgement::Accepted),
                    "superseded" => Delivery::Acknowledged(Acknowledgement::Superseded),
                    "duplicate" => Delivery::Acknowledged(Acknowledgement::Duplicate),
                    _ => Delivery::InvalidResponse,
                },
                _ => Delivery::InvalidResponse,
            }
        }
        400 => Delivery::Malformed,
        401 => Delivery::Unauthorized,
        409 => Delivery::Conflict,
        429 => Delivery::RateLimited,
        503 => Delivery::Unavailable,
        _ => Delivery::InvalidResponse,
    }
}

#[cfg(test)]
#[path = "recovery_locator_fixture_tests.rs"]
mod fixture_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_locator_encodes_exact_bytes_and_bounds() -> Result<(), SourceError> {
        let mut locator = Locator {
            source_authority: "ready",
            assignment_epoch: 1,
            scope_ownership_generation: MAX_COUNTER as u64,
            world_id: "00000000-0000-7000-8000-000000000001",
            channel_id: "00000000-0000-7000-8000-000000000002",
            account_id: "00000000-0000-7000-8000-000000000003",
            character_id: "00000000-0000-7000-8000-000000000004",
            present: false,
            locator_revision: 2,
            committed_at: "2026-12-09T00:00:00Z",
        };
        let expected = concat!(
            r#"{"contract_version":1,"operation":"ReportRecoveryLocatorV1","source_authority":"ready","assignment_epoch":1,"scope_ownership_generation":9007199254740991,"#,
            r#""world_id":"00000000-0000-7000-8000-000000000001","channel_id":"00000000-0000-7000-8000-000000000002","#,
            r#""account_id":"00000000-0000-7000-8000-000000000003","character_id":"00000000-0000-7000-8000-000000000004","#,
            r#""present":false,"locator_revision":2,"committed_at":"2026-12-09T00:00:00Z"}"#,
        );
        assert_eq!(encode(&locator)?, expected);
        let authority = "x".repeat(REPORT_BYTES - expected.len() + locator.source_authority.len());
        locator.source_authority = &authority;
        assert_eq!(encode(&locator)?.len(), REPORT_BYTES);
        let oversized = format!("{authority}x");
        locator.source_authority = &oversized;
        assert!(matches!(
            encode(&locator),
            Err(SourceError::CapacityExceeded)
        ));
        locator.assignment_epoch = MAX_COUNTER + 1;
        assert!(matches!(encode(&locator), Err(SourceError::InvalidInput)));
        Ok(())
    }

    #[test]
    fn recovery_locator_rejects_an_externally_tagged_acknowledgement() {
        for result in ["accepted", "superseded", "duplicate"] {
            let body = format!(r#"{{"contract_version":1,"result":{{"{result}":null}}}}"#);
            assert_eq!(
                classify_response(200, body.as_bytes()),
                Delivery::InvalidResponse
            );
        }
    }

    #[test]
    fn recovery_locator_enforces_the_wire_generation_range() -> Result<(), SourceError> {
        let mut locator = Locator {
            source_authority: "ready",
            assignment_epoch: 1,
            scope_ownership_generation: MAX_COUNTER as u64,
            world_id: "00000000-0000-7000-8000-000000000001",
            channel_id: "00000000-0000-7000-8000-000000000002",
            account_id: "00000000-0000-7000-8000-000000000003",
            character_id: "00000000-0000-7000-8000-000000000004",
            present: true,
            locator_revision: 1,
            committed_at: "2026-12-09T00:00:00Z",
        };
        assert!(encode(&locator)?.contains("9007199254740991"));
        for generation in [0, (MAX_COUNTER as u64) + 1, u64::MAX] {
            locator.scope_ownership_generation = generation;
            assert!(matches!(encode(&locator), Err(SourceError::InvalidInput)));
        }
        Ok(())
    }

    #[test]
    fn recovery_locator_classifies_every_contract_response() {
        use Acknowledgement::*;
        use Delivery::*;
        for (body, result) in [
            ("accepted", Accepted),
            ("superseded", Superseded),
            ("duplicate", Duplicate),
        ] {
            let body = format!(r#"{{"contract_version":1,"result":"{body}"}}"#);
            assert_eq!(
                classify_response(200, body.as_bytes()),
                Acknowledged(result)
            );
        }
        for (status, result) in [
            (400, Malformed),
            (401, Unauthorized),
            (409, Conflict),
            (429, RateLimited),
            (503, Unavailable),
            (201, InvalidResponse),
            (500, InvalidResponse),
        ] {
            assert_eq!(classify_response(status, b""), result);
            assert_eq!(
                classify_response(status, br#"{"contract_version":1,"result":"accepted"}"#),
                result
            );
        }
        for body in [
            "",
            r#"{"contract_version":1,"result":"refreshed"}"#,
            r#"{"contract_version":1,"result":null}"#,
            r#"{"contract_version":1,"result":"accepted","extra":false}"#,
            r#"{"contract_version":1,"result":"accepted","result":"duplicate"}"#,
            r#"{"contract_version":1,"contract_version":1,"result":"accepted"}"#,
            r#"{"contract_version":2,"result":"accepted"}"#,
            r#"{"result":"accepted"}"#,
            r#"[1,"accepted"]"#,
        ] {
            assert_eq!(classify_response(200, body.as_bytes()), InvalidResponse);
        }
        let valid = r#"{"contract_version":1,"result":"accepted"}"#;
        let within = format!("{valid:RESPONSE_BYTES$}");
        assert_eq!(
            classify_response(200, within.as_bytes()),
            Acknowledged(Accepted)
        );
        assert_eq!(
            classify_response(200, format!("{within} ").as_bytes()),
            InvalidResponse
        );
    }
}
