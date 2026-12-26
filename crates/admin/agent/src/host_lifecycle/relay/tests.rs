use super::super::socket::{read_frame, write_frame};
use super::*;
use base64::engine::general_purpose::STANDARD;
use ed25519_dalek::SigningKey;
use oteryn_admin_contracts::{HostReceiptStatus, sign, signed_bytes};
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use serde_json::{Value, json};
use std::os::unix::fs::PermissionsExt;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, UnixListener},
};

const HOST: &str = "test-host";
const RECEIPT_KEY: &str = "test-receipt";

fn id(value: &str) -> Result<HostId, WireError> {
    Ok(HostId::try_from(value.to_owned())?)
}

/// A signed command with whitespace that no serializer of ours writes.
fn command(host: &str) -> Result<Vec<u8>, WireError> {
    let mut value = json!({
        "contract": "oteryn.admin-host-lifecycle.v1",
        "command_id": "status-1",
        "host_id": host,
        "node_id": "test-node",
        "action": { "verb": "status", "arguments": {} },
        "delegation": null,
        "environment": "test",
        "seq": 1,
        "not_before": 1_700_000_000,
        "expires_at": 1_700_000_120,
        "dry_run": false,
        "controls": {
            "requester": "test-admin",
            "reason": "test host status",
            "step_up_at": null,
            "approvals": [],
            "preview_digest": null,
            "target_confirmation": null
        },
        "signer_key_id": "test-ops"
    });
    value["signature"] = sign(&value, &SigningKey::from_bytes(&[31; 32]))?.into();
    Ok(serde_json::to_vec_pretty(&value)?)
}

fn receipt(wire: &[u8], status: &str, signer: &SigningKey) -> Result<Vec<u8>, WireError> {
    let envelope: HostEnvelope = serde_json::from_slice(wire)?;
    let rejected = status == "rejected";
    let mut value = json!({
        "contract": "oteryn.admin-host-lifecycle.v1",
        "command_id": envelope.command_id,
        "host_id": envelope.host_id,
        "node_id": envelope.node_id,
        "seq": envelope.seq,
        "request_digest": super::super::journal::hash(&signed_bytes(&envelope)?)?,
        "status": status,
        "state": if rejected { "unknown" } else { "running" },
        "safe_point": "before-effect",
        "error": rejected.then_some("expired"),
        "audit_id": "test-audit",
        "impact": null,
        "recorded_at": 1_700_000_001,
        "signer_key_id": RECEIPT_KEY
    });
    if rejected {
        value["last_consumed_seq"] = json!(0);
    }
    value["signature"] = sign(&value, signer)?.into();
    Ok(serde_json::to_vec_pretty(&value)?)
}

fn pem(label: &str, der: &[u8]) -> String {
    let body = STANDARD.encode(der);
    format!("-----BEGIN {label}-----\n{body}\n-----END {label}-----\n")
}

struct Platform {
    listener: TcpListener,
    directory: tempfile::TempDir,
    relay: Relay,
}

impl Platform {
    async fn new() -> Result<Self, WireError> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let directory = tempfile::tempdir()?;
        let relay = Relay {
            client: reqwest::Client::builder().no_proxy().build()?,
            origin: format!("http://{}", listener.local_addr()?),
            host_id: id(HOST)?,
            supervisor_socket: directory.path().join("command.sock"),
            supervisor_uid: oteryn_gameplay_node_files::secure_file::effective_uid(),
            receipt_key_id: id(RECEIPT_KEY)?,
            receipt_key: SigningKey::from_bytes(&[34; 32]).verifying_key(),
        };
        Ok(Self {
            listener,
            directory,
            relay,
        })
    }

    /// Answer one request and return its route and body.
    async fn answer(&self, status: u16, body: &[u8]) -> Result<(String, Vec<u8>), WireError> {
        let (mut socket, _) = self.listener.accept().await?;
        let mut reader = BufReader::new(&mut socket);
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        let route = line
            .strip_prefix("POST ")
            .and_then(|line| line.strip_suffix(" HTTP/1.1\r\n"))
            .ok_or("unexpected request line")?
            .to_owned();
        let mut headers = String::new();
        while !headers.ends_with("\r\n\r\n") {
            if reader.read_line(&mut headers).await? == 0 {
                return Err("request ended in its headers".into());
            }
        }
        let headers = headers.to_ascii_lowercase();
        assert!(headers.contains("content-type: application/json\r\n"));
        assert!(!headers.contains("-encoding"));
        let length = headers
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .ok_or("missing content length")?
            .parse()?;
        let mut request = vec![0; length];
        reader.read_exact(&mut request).await?;
        let length = if status == 204 {
            String::new()
        } else {
            format!("Content-Length: {}\r\n", body.len())
        };
        let head = format!("HTTP/1.1 {status} Test\r\n{length}Connection: close\r\n\r\n");
        socket.write_all(head.as_bytes()).await?;
        socket.write_all(body).await?;
        socket.shutdown().await?;
        Ok((route, request))
    }

    /// Run one pass against a supervisor that sends `replies`.
    async fn supervised(
        &self,
        wire: &[u8],
        replies: &[Vec<u8>],
        receipt_status: Option<u16>,
    ) -> Result<Supervised, WireError> {
        let path = self.directory.path().join("command.sock");
        let _ = std::fs::remove_file(&path);
        let socket = UnixListener::bind(&path)?;
        let supervisor = async {
            let (mut connection, _) = socket.accept().await?;
            let request = read_frame(&mut connection)
                .await
                .map_err(|error| format!("{error:?}"))?;
            for reply in replies {
                write_frame(&mut connection, reply)
                    .await
                    .map_err(|error| format!("{error:?}"))?;
            }
            Ok::<_, WireError>(request)
        };
        let platform = async {
            self.answer(200, wire).await?;
            Ok::<_, WireError>(match receipt_status {
                Some(status) => Some(self.answer(status, b"").await?),
                None => None,
            })
        };
        let (pass, request, returned) = timeout(Duration::from_secs(10), async {
            tokio::join!(self.relay.pass(), supervisor, platform)
        })
        .await?;
        Ok(Supervised {
            outcome: pass.map(|receipt| receipt.map(|receipt| receipt.status)),
            command: request?,
            returned: returned?,
        })
    }
}

struct Supervised {
    outcome: Result<Option<HostReceiptStatus>, Failure>,
    command: Vec<u8>,
    returned: Option<(String, Vec<u8>)>,
}

#[tokio::test]
async fn the_command_and_its_final_receipt_pass_unchanged() -> Result<(), WireError> {
    let platform = Platform::new().await?;
    let wire = command(HOST)?;
    let signer = SigningKey::from_bytes(&[34; 32]);
    for (status, expected) in [
        ("succeeded", HostReceiptStatus::Succeeded),
        ("rejected", HostReceiptStatus::Rejected),
    ] {
        let last = receipt(&wire, status, &signer)?;
        let replies = [receipt(&wire, "accepted", &signer)?, last.clone()];
        let done = platform.supervised(&wire, &replies, Some(204)).await?;
        assert_eq!(done.outcome, Ok(Some(expected)));
        assert_eq!(done.command, wire);
        assert_eq!(done.returned, Some((RECEIPTS.to_owned(), last)));
    }
    Ok(())
}

#[tokio::test]
async fn no_command_reaches_no_supervisor() -> Result<(), WireError> {
    let platform = Platform::new().await?;
    let (outcome, asked) = tokio::join!(platform.relay.pass(), platform.answer(204, b""));
    assert!(matches!(outcome, Ok(None)));
    let (route, body) = asked?;
    assert_eq!(route, PENDING);
    assert_eq!(
        serde_json::from_slice::<Value>(&body)?,
        json!({ "host_id": HOST })
    );
    Ok(())
}

#[tokio::test]
async fn platform_answers_that_are_no_command_for_this_host_stop_the_pass() -> Result<(), WireError>
{
    let platform = Platform::new().await?;
    let too_large = vec![b' '; HOST_MAX_FRAME + 1];
    for (status, body, step, http_status) in [
        (503, Vec::new(), "pending", 503),
        (200, too_large, "pending", 200),
        (200, b"{}".to_vec(), "command", 0),
        (200, command("other-host")?, "command", 0),
        // Valid, but no supervisor listens.
        (200, command(HOST)?, "supervisor", 0),
    ] {
        // The relay may close an oversized answer before its end.
        let (outcome, _) = tokio::join!(platform.relay.pass(), platform.answer(status, &body));
        assert_eq!(outcome.err(), Some(Failure { step, http_status }));
    }
    Ok(())
}

#[tokio::test]
async fn an_unverified_receipt_is_never_returned() -> Result<(), WireError> {
    let platform = Platform::new().await?;
    let wire = command(HOST)?;
    let forged = receipt(&wire, "succeeded", &SigningKey::from_bytes(&[35; 32]))?;
    let done = platform.supervised(&wire, &[forged], None).await?;
    assert_eq!(done.outcome, Err(Failure::at("supervisor_receipt")));
    // The supervisor refused before admission and closed the socket.
    let done = platform.supervised(&wire, &[], None).await?;
    assert_eq!(done.outcome, Err(Failure::at("supervisor")));
    Ok(())
}

#[tokio::test]
async fn a_receipt_that_platform_refuses_is_a_failure() -> Result<(), WireError> {
    let platform = Platform::new().await?;
    let wire = command(HOST)?;
    let last = receipt(&wire, "succeeded", &SigningKey::from_bytes(&[34; 32]))?;
    let done = platform.supervised(&wire, &[last], Some(409)).await?;
    assert_eq!(
        done.outcome,
        Err(Failure {
            step: "receipt",
            http_status: 409
        })
    );
    Ok(())
}

#[test]
fn failures_back_off_and_success_resets_the_wait() {
    let mut wait = POLL_INTERVAL;
    for seconds in [10, 20, 40, 60, 60] {
        wait = next_wait(wait, true);
        assert_eq!(wait, Duration::from_secs(seconds));
    }
    assert_eq!(next_wait(wait, false), POLL_INTERVAL);
}

#[test]
fn the_relay_is_off_until_a_complete_configuration_enables_it() -> Result<(), WireError> {
    let directory = tempfile::tempdir()?;
    let file = |name: &str| directory.path().join(name);
    let load = |text: &str| {
        std::fs::write(file("relay.toml"), text)?;
        Relay::load(&file("relay.toml"))
    };
    let template = include_str!(
        "../../../../../../deploy/admin-host-lifecycle/oteryn-host-relay.toml.template"
    );
    assert!(load(template)?.is_none());
    assert!(load("")?.is_none());
    assert!(load("enabled = \"yes\"").is_err());

    let ca_key = KeyPair::generate()?;
    let mut ca = CertificateParams::new(Vec::new())?;
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    std::fs::write(
        file("platform-ca.pem"),
        pem("CERTIFICATE", ca.self_signed(&ca_key)?.der()),
    )?;
    let key = KeyPair::generate()?;
    let leaf = CertificateParams::new(vec!["relay.test".to_owned()])?
        .signed_by(&key, &Issuer::new(ca, ca_key))?;
    std::fs::write(file("client.pem"), pem("CERTIFICATE", leaf.der()))?;
    std::fs::write(file("client.key"), pem("PRIVATE KEY", &key.serialize_der()))?;
    std::fs::set_permissions(file("client.key"), std::fs::Permissions::from_mode(0o600))?;
    let public = URL_SAFE_NO_PAD.encode(SigningKey::from_bytes(&[34; 32]).verifying_key());
    let enabled = template
        .replace("enabled = false", "enabled = true")
        .replace("REPLACE_PLATFORM_INTERNAL_ORIGIN", "platform.test")
        .replace("REPLACE_HOST_ID", HOST)
        .replace("REPLACE_RECEIPT_KEY_ID", RECEIPT_KEY)
        .replace("REPLACE_RECEIPT_PUBLIC_KEY", &public)
        .replace(
            "/etc/oteryn/host-relay",
            directory.path().to_str().ok_or("invalid test path")?,
        );
    let relay = load(&enabled)?.ok_or("the relay stayed off")?;
    assert_eq!(relay.origin, "https://platform.test");
    assert_eq!(relay.supervisor_uid, 0);
    for (from, to) in [
        ("https://", "http://"),
        ("platform.test", "platform.test/path"),
        ("\"/run/", "\"run/"),
        (public.as_str(), "short"),
        ("enabled = true", "enabled = true\nunknown = 1"),
        ("host_id = \"test-host\"", ""),
    ] {
        assert!(load(&enabled.replace(from, to)).is_err(), "{to}");
    }
    std::fs::set_permissions(file("client.key"), std::fs::Permissions::from_mode(0o644))?;
    assert!(load(&enabled).is_err());
    Ok(())
}
