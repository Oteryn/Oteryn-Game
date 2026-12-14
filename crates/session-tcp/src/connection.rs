//! Routed endpoint resolution, address fallback and one session admission.
use crate::{TcpConnect, TcpTlsStream, connect_with_nodelay};
use oteryn_session::{Admission, AdmissionQueue, Session, SessionError};
use rustls::pki_types::CertificateDer;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

/// Bounds endpoint lookup, TCP connect, TLS handshake and each admission read.
pub const CONNECT_DEADLINE: Duration = Duration::from_secs(10);

/// One connect and admission. `Err(Some(code))` is an admission refusal; `Err(None)` is any
/// other failure (lookup, connect, TLS, I/O, close, timeout), which is never retried.
pub async fn admit(
    host: &str,
    port: u16,
    server_name: &str,
    admission: Admission<'_>,
    root: &CertificateDer<'static>,
) -> Result<Session<TcpTlsStream>, Option<u32>> {
    admit_detailed(host, port, server_name, admission, root)
        .await
        .map_err(|refusal| refusal.map(|refusal| refusal.code))
}

/// Validated server refusal; queue metadata never grants admission or extends a grant.
#[derive(Debug, Clone, Copy)]
pub struct AdmissionRefusalInfo {
    pub code: u32,
    pub queue: Option<AdmissionQueue>,
    pub channel_full: bool,
    pub premium_trigger: Option<oteryn_session::premium_refusal::PremiumTriggerKind>,
}

/// One real TCP/TLS admission preserving authenticated capacity wait metadata.
pub async fn admit_detailed(
    host: &str,
    port: u16,
    server_name: &str,
    admission: Admission<'_>,
    root: &CertificateDer<'static>,
) -> Result<Session<TcpTlsStream>, Option<AdmissionRefusalInfo>> {
    admit_detailed_optimized(host, port, server_name, admission, root, false).await
}

/// Admission with optional low-latency TCP delivery; authorization and retry rules are unchanged.
pub async fn admit_optimized(
    host: &str,
    port: u16,
    server_name: &str,
    admission: Admission<'_>,
    root: &CertificateDer<'static>,
    optimized: bool,
) -> Result<Session<TcpTlsStream>, Option<u32>> {
    admit_detailed_optimized(host, port, server_name, admission, root, optimized)
        .await
        .map_err(|refusal| refusal.map(|refusal| refusal.code))
}

/// Preserves both authenticated queue metadata and the caller's TCP delivery preference.
pub async fn admit_detailed_optimized(
    host: &str,
    port: u16,
    server_name: &str,
    admission: Admission<'_>,
    root: &CertificateDer<'static>,
    optimized: bool,
) -> Result<Session<TcpTlsStream>, Option<AdmissionRefusalInfo>> {
    admit_detailed_optimized_wrapped(host, port, server_name, admission, root, optimized, |s| s)
        .await
}

/// [`admit_detailed_optimized`] with the connected stream passed through `wrap` before
/// admission, so the caller can observe the session's bytes (the client counts traffic).
pub async fn admit_detailed_optimized_wrapped<S: oteryn_session::SessionStream>(
    host: &str,
    port: u16,
    server_name: &str,
    admission: Admission<'_>,
    root: &CertificateDer<'static>,
    optimized: bool,
    wrap: impl FnOnce(TcpTlsStream) -> S,
) -> Result<Session<S>, Option<AdmissionRefusalInfo>> {
    let stream = connect_routed(host, port, server_name, root, optimized)
        .await
        .ok_or(None)?;
    Session::admit(wrap(stream), admission)
        .await
        .map_err(|error| refusal_info(&error))
}

/// The routed endpoint's first address that completes TCP connect and the TLS handshake;
/// `None` when the lookup, every connect or every handshake fails.
pub async fn connect_routed(
    host: &str,
    port: u16,
    server_name: &str,
    root: &CertificateDer<'static>,
    optimized: bool,
) -> Option<TcpTlsStream> {
    let addresses = resolve(host, port).await;
    connect_any_optimized(&addresses, server_name, root, optimized).await
}

/// The validated server refusal an admission failure carries; `None` for every other failure
/// (I/O, close, timeout, a server `ProtocolError` after acceptance, a malformed join).
#[must_use]
pub fn refusal_info(error: &SessionError) -> Option<AdmissionRefusalInfo> {
    match error {
        SessionError::ChannelFull { code } => Some(AdmissionRefusalInfo {
            code: *code,
            queue: None,
            channel_full: true,
            premium_trigger: None,
        }),
        SessionError::PremiumRequired(trigger) => Some(AdmissionRefusalInfo {
            code: oteryn_session::FoundationProtocolError::AdmissionPremiumRequired.code(),
            queue: None,
            channel_full: false,
            premium_trigger: Some(*trigger),
        }),
        SessionError::AdmissionRefused { code } => Some(AdmissionRefusalInfo {
            code: *code,
            queue: None,
            channel_full: false,
            premium_trigger: None,
        }),
        SessionError::AdmissionQueued { code, queue } => Some(AdmissionRefusalInfo {
            code: *code,
            queue: Some(*queue),
            channel_full: false,
            premium_trigger: None,
        }),
        _ => None,
    }
}

/// Every address of the routed endpoint, in resolver order; empty when the lookup fails.
async fn resolve(host: &str, port: u16) -> Vec<SocketAddr> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return vec![SocketAddr::new(ip, port)];
    }
    match tokio::time::timeout(CONNECT_DEADLINE, tokio::net::lookup_host((host, port))).await {
        Ok(Ok(addresses)) => addresses.collect(),
        _ => Vec::new(),
    }
}

/// The first address that completes TCP connect and the TLS handshake; later addresses are
/// tried when an earlier one fails.
pub async fn connect_any(
    addresses: &[SocketAddr],
    server_name: &str,
    root: &CertificateDer<'static>,
) -> Option<TcpTlsStream> {
    connect_any_optimized(addresses, server_name, root, false).await
}

async fn connect_any_optimized(
    addresses: &[SocketAddr],
    server_name: &str,
    root: &CertificateDer<'static>,
    optimized: bool,
) -> Option<TcpTlsStream> {
    for &address in addresses {
        if let Ok(stream) = connect_with_nodelay(
            TcpConnect {
                address,
                server_name,
                root_certificate: root,
                deadline: CONNECT_DEADLINE,
            },
            optimized,
        )
        .await
        {
            return Some(stream);
        }
    }
    None
}
