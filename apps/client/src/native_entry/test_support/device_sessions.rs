//! The remembered-device routes of the local Platform. The client sends a device credential only
//! over HTTPS, so a TLS front answers these routes and passes every other request on.
use super::*;
use oteryn_platform_client::device_sessions::now;
use serde_json::{Value, json};

const DEVICES: &str = "POST /api/v1/game-auth/device-sessions";
/// Device sessions belong to a client id in this form only.
pub(crate) const CLIENT: &str = "019a5f4a-1000-7000-8000-000000000001";
const FAMILY: &str = "019a5f4a-1000-7000-8000-000000000002";
const DAY: u64 = 86_400;

/// The one remembered device: each use spends its credential and issues the next one.
struct Family {
    /// The credentials issued so far; the last one is the valid one.
    issued: usize,
    live: bool,
    expires: u64,
}

impl Family {
    fn credential(&self) -> String {
        let last = char::from(b"AEIMQUYcgkosw048"[self.issued % 16]);
        format!("otd1.{}{last}", "A".repeat(42))
    }

    fn answer(&mut self, route: &str, authorization: &str, body: &Value) -> Option<Value> {
        let allowed = if route.is_empty() {
            authorization == "Bearer access-1"
                && *body == json!({ "protocol_version": 1, "remember_device": true })
        } else {
            self.live
                && authorization == format!("OterynDevice {}", self.credential())
                && *body == json!({ "protocol_version": 1, "client_id": CLIENT })
        };
        if !allowed {
            return None;
        }
        if route == "/revoke" {
            self.live = false;
            return Some(json!({ "protocol_version": 1, "revoked": true }));
        }
        let time = now().ok()?;
        self.live = true;
        self.issued += 1;
        let mut reply = json!({
            "protocol_version": 1,
            "device_credential": self.credential(),
            "family_id": FAMILY,
            "absolute_expires_at": self.expires,
            "idle_expires_at": time + DAY,
        });
        match route {
            "" => {}
            "/native-characters" => {
                let roster = super::super::training_batch_tests::roster();
                let roster: Value = serde_json::from_str(&roster).ok()?;
                reply["characters"] = roster["characters"].clone();
            }
            "/tickets" => {
                reply["ticket"] = "device-ticket-1".into();
                reply["expires_in"] = 60.into();
                reply["expires_at"] = (time + 60).into();
            }
            _ => return None,
        }
        Some(reply)
    }
}

/// The certificate as text, the form that the system's certificate file has.
fn pem(certificate: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::from("-----BEGIN CERTIFICATE-----\n");
    for line in certificate.chunks(48) {
        for group in line.chunks(3) {
            let byte = |index: usize| u32::from(group.get(index).copied().unwrap_or_default());
            let bits = (byte(0) << 16) | (byte(1) << 8) | byte(2);
            for place in 0..4 {
                text.push(if place <= group.len() {
                    char::from(DIGITS[(bits >> (18 - 6 * place)) as usize % 64])
                } else {
                    '='
                });
            }
        }
        text.push('\n');
    }
    text + "-----END CERTIFICATE-----\n"
}

impl Stack {
    /// Serves this Platform and Gateway over HTTPS too: the address and its certificate. The
    /// request log holds `route status` for each device request.
    pub(crate) fn serve_https(&self) -> Result<(String, String), Box<dyn std::error::Error>> {
        let generated = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()])?;
        let certificate = generated.cert.der().clone();
        let text = pem(&certificate);
        let key = PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());
        let tls = rustls::ServerConfig::builder_with_provider(Arc::new(
            rustls::crypto::aws_lc_rs::default_provider(),
        ))
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![certificate], key.into())?;
        let acceptor = TlsAcceptor::from(Arc::new(tls));
        let front = self.servers.block_on(TcpListener::bind("127.0.0.1:0"))??;
        let url = format!("https://{}/", front.local_addr()?);
        let plain = self
            .http_url
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_owned();
        let log = Arc::clone(&self.requests);
        let family = Arc::new(Mutex::new(Family {
            issued: 0,
            live: false,
            expires: now()? + 30 * DAY,
        }));
        self.servers.spawn(async move {
            while let Ok((tcp, _peer)) = front.accept().await {
                let (acceptor, plain) = (acceptor.clone(), plain.clone());
                let (log, family) = (Arc::clone(&log), Arc::clone(&family));
                tokio::spawn(async move {
                    let Ok(mut stream) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let Some((request, head, body)) = read_request(&mut stream).await else {
                        return;
                    };
                    if let Some(rest) = head.strip_prefix(DEVICES) {
                        let reply = device_reply(rest, &body, &family, &log);
                        let _ = stream.write_all(reply.as_bytes()).await;
                    } else if let Ok(mut server) = tokio::net::TcpStream::connect(&plain).await {
                        let _ = server.write_all(&request).await;
                        let _ = tokio::io::copy(&mut server, &mut stream).await;
                    }
                    let _ = stream.shutdown().await;
                });
            }
        })?;
        Ok((url, text))
    }
}

/// The answer to a device request whose head starts with `rest` after the common path.
fn device_reply(
    rest: &str,
    body: &str,
    family: &Mutex<Family>,
    log: &Mutex<Vec<String>>,
) -> String {
    let route = rest.split(' ').next().unwrap_or_default();
    let authorization = rest
        .lines()
        .filter_map(|line| line.split_once(": "))
        .find_map(|(name, value)| name.eq_ignore_ascii_case("authorization").then_some(value))
        .unwrap_or_default();
    let body = serde_json::from_str(body).unwrap_or_default();
    let (status, reply) = family
        .lock()
        .ok()
        .and_then(|mut family| family.answer(route, authorization, &body))
        .map_or_else(
            || {
                (
                    401,
                    json!({ "error": "device_authorization_unavailable" }).to_string(),
                )
            },
            |reply| (200, reply.to_string()),
        );
    if let Ok(mut requests) = log.lock() {
        requests.push(format!("{DEVICES}{route} {status}"));
    }
    format!(
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
        reply.len()
    )
}
