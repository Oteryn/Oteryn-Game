use super::*;
use crate::device_sessions::SessionKey;
use oteryn_gameplay_native_admission_source::recovery_locator::{
    Acknowledgement, Delivery, Locator, PATH, RecoveryLocatorDescriptor,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, BufReader};

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/contracts/fixtures/native-gateway-protocol3-v1/",
);
const TLS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../apps/game-server/tests/support/spell-save-tls-fixture/",
);

fn fixture(name: &str) -> Result<String, Box<dyn std::error::Error>> {
    Ok(std::fs::read_to_string(format!("{FIXTURES}{name}.json"))?)
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, Box<dyn std::error::Error>> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("missing fixture text {key}").into())
}

fn fixture_login<'a>(
    request: &'a Value,
    attempt_ref: &'a AttemptRef,
) -> Result<GatewayLogin<'a>, Box<dyn std::error::Error>> {
    Ok(GatewayLogin {
        attempt_ref,
        character_id: text(request, "character_id")?,
        channel_id: request["channel_id"].as_str(),
        client_build: text(&request["offer"], "client_build")?,
    })
}

#[test]
fn protocol3_login_keeps_one_world_and_three_distinct_channel_labels() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let expected_request = fixture("login-request")?;
    let request: Value = serde_json::from_str(&expected_request)?;
    let response = fixture("login-success")?;
    let expected: Value = serde_json::from_str(&response)?;
    let server = spawn_server(&runtime, vec![(200, "", response)])?;
    let client = client_for(&server)?;
    let attempt_ref = AttemptRef(text(&request, "attempt_ref")?.to_owned());
    let login = fixture_login(&request, &attempt_ref)?;
    let ticket = NativeTicket {
        secret: SecretText(text(&request, "game_login_ticket")?.to_owned()),
        ..ticket()
    };
    let result =
        runtime.block_on(client.gateway_login3(&ticket, &login, CancellationToken::new()))?;
    let channels = expected["channels"].as_array().ok_or("fixture channels")?;
    assert_eq!(channels.len(), 3);
    assert_eq!(result.admission.world_id, text(&expected, "world_id")?);
    assert_eq!(result.channel_selection, ChannelSelection::Automatic);
    assert!(result.recovery.is_some());
    for (actual, expected) in result.channels.iter().zip(channels) {
        assert_eq!(actual.channel_id, text(expected, "channel_id")?);
        assert_ne!(actual.channel_id, result.admission.world_id);
        assert_eq!(actual.key, text(expected, "key")?);
        assert_eq!(actual.label, text(expected, "label")?);
    }
    assert_eq!(result.channels.len(), channels.len());
    let requests = server.requests.lock().map_err(|_| "fixture log poisoned")?;
    assert_eq!(requests.len(), 1);
    check_request(&requests[0], "/v1/login", &expected_request)?;
    Ok(())
}

fn check_request(request: &str, path: &str, expected: &str) -> TestResult {
    let (headers, body) = request
        .split_once("\r\n\r\n")
        .ok_or("malformed HTTP message")?;
    assert_eq!(
        headers.lines().next(),
        Some(format!("POST {path} HTTP/1.1").as_str())
    );
    assert!(
        body.as_bytes() == expected.trim_end().as_bytes(),
        "request differs from Platform fixture"
    );
    Ok(())
}

async fn locator_peer(
    listener: TcpListener,
    acceptor: tokio_rustls::TlsAcceptor,
    report: String,
) -> TestResult {
    for fixture_name in ["locator-accepted", "locator-duplicate"] {
        let (connection, _) = listener.accept().await?;
        let mut stream = BufReader::new(acceptor.accept(connection).await?);
        assert!(stream.get_ref().get_ref().1.peer_certificates().is_some());
        let mut request = String::new();
        loop {
            let mut line = String::new();
            if stream.read_line(&mut line).await? == 0 {
                return Err("truncated locator HTTP headers".into());
            }
            request.push_str(&line);
            if line == "\r\n" {
                break;
            }
        }
        let length = request
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .ok_or("locator Content-Length")?
            .parse::<usize>()?;
        assert_eq!(length, report.trim_end().len());
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await?;
        request.push_str(std::str::from_utf8(&body)?);
        check_request(&request, PATH, &report)?;
        let answer = fixture(fixture_name)?;
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len(),
        );
        stream.write_all(reply.as_bytes()).await?;
        stream.shutdown().await?;
    }
    Ok(())
}

async fn report_locator(report: String) -> Result<Value, Box<dyn std::error::Error>> {
    let data: Value = serde_json::from_str(&report)?;
    let locator = Locator {
        source_authority: text(&data, "source_authority")?,
        assignment_epoch: data["assignment_epoch"]
            .as_i64()
            .ok_or("fixture assignment")?,
        scope_ownership_generation: data["scope_ownership_generation"]
            .as_u64()
            .ok_or("fixture ownership generation")?,
        world_id: text(&data, "world_id")?,
        channel_id: text(&data, "channel_id")?,
        account_id: text(&data, "account_id")?,
        character_id: text(&data, "character_id")?,
        present: data["present"].as_bool().ok_or("fixture presence")?,
        locator_revision: data["locator_revision"]
            .as_i64()
            .ok_or("fixture locator revision")?,
        committed_at: text(&data, "committed_at")?,
    };
    // Transport identity is test PKI. Application bodies are Platform fixture bytes.
    let mut client_roots = rustls::RootCertStore::empty();
    client_roots.add(CertificateDer::from(std::fs::read(format!("{TLS}ca.der"))?))?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
        Arc::new(client_roots),
        provider.clone(),
    )
    .build()?;
    let material = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])?;
    let certificate = material.cert.der().clone();
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_client_cert_verifier(verifier)
        .with_single_cert(
            vec![certificate.clone()],
            PrivatePkcs8KeyDer::from(material.signing_key.serialize_der()).into(),
        )?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let mut descriptor = RecoveryLocatorDescriptor::new(
        ("127.0.0.1".into(), listener.local_addr()?.port()),
        "localhost".into(),
        vec![certificate],
        vec![CertificateDer::from(std::fs::read(format!(
            "{TLS}client.der"
        ))?)],
        PrivateKeyDer::try_from(std::fs::read(format!("{TLS}client-key.der"))?)?,
        &[],
    )?;
    let send = async {
        for ack in [Acknowledgement::Accepted, Acknowledgement::Duplicate] {
            assert_eq!(
                descriptor.send(&locator).await?,
                Delivery::Acknowledged(ack)
            );
        }
        Ok(())
    };
    tokio::time::timeout(
        Duration::from_secs(5),
        futures::future::try_join(send, locator_peer(listener, acceptor, report)),
    )
    .await??;
    Ok(data)
}

#[test]
fn platform_fixture_locator_then_bound_recovery() -> TestResult {
    let thread =
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                locator_then_recover().map_err(|error| error.to_string())
            })?;
    thread
        .join()
        .map_err(|_| "recovery scenario thread panicked")??;
    Ok(())
}

fn locator_then_recover() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let locator = runtime.block_on(report_locator(fixture("locator-report")?))?;
    let recovery_request = fixture("recover-request-device-proof")?;
    let request: Value = serde_json::from_str(&recovery_request)?;
    let response = fixture("recover-success")?;
    let route: Value = serde_json::from_str(&response)?;
    assert_eq!(
        text(&locator, "character_id")?,
        text(&request, "character_id")?
    );
    assert_eq!(text(&locator, "world_id")?, text(&route, "world_id")?);
    assert_eq!(text(&locator, "channel_id")?, text(&route, "channel_id")?);
    let server = spawn_server(
        &runtime,
        vec![
            (
                409,
                "Retry-After: 1\r\n",
                fixture("recover-attempt-pending")?,
            ),
            (200, "", response),
            (200, "", fixture("recover-revoke-success")?),
        ],
    )?;
    let client = client_for(&server)?;
    // Platform's independent examples reuse the same attempt_ref. Restore the
    // in-memory login result as a test precondition, without replaying a fresh
    // login using the recovery attempt's ref on this peer.
    let previous: Value = serde_json::from_str(&fixture("login-request")?)?;
    let login_attempt = AttemptRef(text(&previous, "attempt_ref")?.to_owned());
    let login = fixture_login(&previous, &login_attempt)?;
    let handle = super::super::protocol3::login_success(
        fixture("login-success")?.as_bytes(),
        &login,
        &client.gateway,
        Instant::now(),
    )?
    .recovery
    .ok_or("fixture handle")?;
    // Synthetic signing seed used by Platform's admission/recovery_tests.rs.
    let key = SessionKey::from_fixture_seed(&[7; 32]);
    let attempt_ref = AttemptRef(text(&request, "attempt_ref")?.to_owned());
    let attempt = client.prepare_recovery(&handle, attempt_ref, login.client_build, &key)?;
    let grant = runtime.block_on(client.gateway_recover(&attempt, CancellationToken::new()))?;
    assert_eq!(grant.world_id(), text(&locator, "world_id")?);
    assert_eq!(grant.channel_id(), text(&locator, "channel_id")?);
    assert_eq!(
        grant.endpoint().tls_server_name,
        text(&route["endpoint"], "tls_server_name")?
    );
    assert!(grant.grant_bytes() == text(&route["grant"], "token")?.as_bytes());
    drop(attempt);
    runtime.block_on(client.revoke_recovery(handle, CancellationToken::new()))?;
    let requests = server.requests.lock().map_err(|_| "fixture log poisoned")?;
    assert_eq!(requests.len(), 3);
    for request in &requests[..2] {
        check_request(request, "/v1/recover", &recovery_request)?;
    }
    check_request(
        &requests[2],
        "/v1/recover/revoke",
        &fixture("recover-revoke-request")?,
    )?;
    Ok(())
}

#[test]
fn protocol3_channel_refusal_returns_platform_labels_without_retrying() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let request: Value = serde_json::from_str(&fixture("login-request")?)?;
    let success: Value = serde_json::from_str(&fixture("login-success")?)?;
    let refusal = fixture("login-channel-refusal")?;
    let expected: Value = serde_json::from_str(&refusal)?;
    let server = spawn_server(&runtime, vec![(409, "", refusal)])?;
    let client = client_for(&server)?;
    let attempt_ref = AttemptRef(text(&request, "attempt_ref")?.to_owned());
    let mut login = fixture_login(&request, &attempt_ref)?;
    login.channel_id = Some(text(&success, "channel_id")?);
    let ticket = NativeTicket {
        secret: SecretText(text(&request, "game_login_ticket")?.to_owned()),
        ..ticket()
    };
    let Err(NativeLoginError::ChannelUnavailable(channels)) =
        runtime.block_on(client.gateway_login3(&ticket, &login, CancellationToken::new()))
    else {
        return Err("expected a channel refusal".into());
    };
    assert_eq!(channels.len(), 1);
    assert_eq!(
        channels[0].channel_id,
        text(&expected["channels"][0], "channel_id")?
    );
    assert_eq!(channels[0].label, text(&expected["channels"][0], "label")?);
    assert_eq!(ticket.requests_sent.load(Ordering::Relaxed), 1);
    Ok(())
}
