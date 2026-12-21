use super::{Acknowledgement, Delivery, Locator, PATH, RecoveryLocatorDescriptor};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use serde_json::Value;
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../docs/contracts/fixtures/native-gateway-protocol3-v1/",
);
const TLS: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../../apps/game-server/tests/support/spell-save-tls-fixture/",
);

fn fixture(name: &str) -> Result<String, Box<dyn std::error::Error>> {
    Ok(std::fs::read_to_string(format!("{FIXTURES}{name}.json"))?)
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, Box<dyn std::error::Error>> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("missing fixture text {key}").into())
}

fn check_request(request: &str, expected: &str) -> TestResult {
    let (headers, body) = request
        .split_once("\r\n\r\n")
        .ok_or("malformed HTTP message")?;
    assert_eq!(
        headers.lines().next(),
        Some(format!("POST {PATH} HTTP/1.1").as_str())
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
        check_request(&request, &report)?;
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

async fn report_locator(report: String) -> TestResult {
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
    Ok(())
}

#[test]
fn recovery_locator_reports_platform_fixture_over_mtls() -> TestResult {
    let thread =
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                let run = || -> TestResult {
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()?;
                    runtime.block_on(report_locator(fixture("locator-report")?))
                };
                run().map_err(|error| error.to_string())
            })?;
    thread
        .join()
        .map_err(|_| "locator reporter thread panicked")??;
    Ok(())
}
