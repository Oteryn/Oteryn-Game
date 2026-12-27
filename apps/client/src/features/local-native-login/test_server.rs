//! Connection defaults of the hosted test server, for a client that nobody has configured.
use super::LoginSettings;
use oteryn_platform_client::PlatformClientConfig;
use oteryn_session_tcp::{RootCertificateError, load_root_certificate, parse_root_certificate};
use rustls::pki_types::CertificateDer;
use std::path::Path;

/// The address that accepts remembered devices; it sends the browser on to test.oteryn.com.
const PLATFORM: &str = "https://test-login.oteryn.com";
const GATEWAY: &str = "https://test-gateway.oteryn.com";
/// The public OAuth client of the native client; it is not a secret.
const OAUTH_CLIENT: &str = "019a0000-0000-7000-8000-0000000c11e7";
/// The public CA that issues the certificate of the test game server.
const ROOT: &[u8] = include_bytes!("isrg-root-x1.crt");
/// A release for players must never fall back to the test server.
const ENABLED: bool = match option_env!("OTERYN_CLIENT_UPDATE_CHANNEL") {
    Some(channel) => !matches!(channel.as_bytes(), b"stable"),
    None => true,
};

impl LoginSettings {
    /// The test server, or `None` in a release for players.
    pub fn test_server() -> Option<Self> {
        ENABLED.then(|| Self {
            platform_url: PLATFORM.into(),
            gateway_url: GATEWAY.into(),
            oauth_client_id: OAUTH_CLIENT.into(),
            ..Self::default()
        })
    }
}

/// Whether the test server offers remembered devices when the environment does not say. The
/// player still turns the choice on in the options.
pub(super) fn remembered_devices(platform: &str) -> Option<String> {
    (ENABLED && platform.trim_end_matches('/') == PLATFORM).then(|| "true".to_owned())
}

/// The trust root of the game connection: the configured file, or for the test server without
/// one the built-in public CA. Any other server still needs its own file.
pub(crate) fn trust_root(
    path: &Path,
    gateway: &str,
) -> Result<CertificateDer<'static>, RootCertificateError> {
    if ENABLED && path.as_os_str().is_empty() && is_test_gateway(gateway) {
        return parse_root_certificate(ROOT);
    }
    load_root_certificate(path)
}

fn is_test_gateway(gateway: &str) -> bool {
    match (
        PlatformClientConfig::new(gateway),
        PlatformClientConfig::new(GATEWAY),
    ) {
        (Ok(actual), Ok(test)) => actual.matches_gateway_login_endpoint(&test),
        _ => false,
    }
}
